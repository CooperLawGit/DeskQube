use super::*;
#[cfg(test)]
mod tests;
use windows::{
    core::{Result, HSTRING},
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::*,
};

fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

// The Windows Chinese recognizer separates even consecutive ideographs with spaces.
fn clean(line: &str) -> String {
    let punctuation = |c| "，。！？；：、）】》」”".contains(c);
    let mut out = String::with_capacity(line.len());
    let mut chars = line.trim().chars().peekable();
    let mut prev = '\0';
    while let Some(c) = chars.next() {
        if c == ' '
            && chars.peek().is_some_and(|&next| {
                (han(prev) || punctuation(prev)) && han(next)
                    || punctuation(next)
                    || "（【《「“".contains(prev)
            })
        {
            continue;
        }
        out.push(c);
        prev = c;
    }
    out
}

fn prefer_english(text: &str) -> bool {
    !text.chars().any(han) && (text.is_empty() || text.bytes().any(|b| b.is_ascii_alphanumeric()))
}

fn gray(p: u32) -> u8 {
    (((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29) >> 8) as u8
}

fn can_enlarge(w: usize, h: usize, limit: usize) -> bool {
    w * h <= 1_250_000 && w.max(h) * 2 <= limit
}

fn prepare(
    w: usize,
    h: usize,
    pixels: &[u32],
    limit: usize,
    english: bool,
) -> (usize, usize, Vec<u8>) {
    let mut hist = [0usize; 256];
    let mut fringes = [0; 2];
    let (mut run, mut tallest) = (0, 0);
    for row in pixels.chunks_exact(w) {
        let before = fringes;
        for &p in row {
            hist[gray(p) as usize] += 1;
            let (red, blue) = ((p >> 16) as u8, p as u8);
            if red.abs_diff(blue) > 32 {
                fringes[usize::from(red > blue)] += 1;
            }
        }
        run = if before == fringes { 0 } else { run + 1 };
        tallest = tallest.max(run);
    }
    let tail = |start: usize| {
        let mut count = 0;
        (0..256)
            .find(|&i| {
                count += hist[i];
                count > start
            })
            .unwrap_or(255)
    };
    let trim = pixels.len() / 100;
    let (mut lo, mut hi) = (tail(trim), tail(pixels.len() - 1 - trim));
    if hi - lo < 24 {
        (lo, hi) = (tail(0), tail(pixels.len() - 1));
    }
    let dark = hist
        .iter()
        .enumerate()
        .map(|(i, n)| (i as u64) * (*n as u64))
        .sum::<u64>()
        * 2
        < (lo + hi) as u64 * pixels.len() as u64;
    // Reconstruct horizontal ClearType samples for small Chinese text only.
    let scale = if !english
        && tallest < 14
        && pixels.len() <= 350_000
        && w.max(h) * 3 <= limit
        && fringes.iter().all(|&n| n > pixels.len() / 300)
    {
        3
    } else if can_enlarge(w, h, limit) {
        2
    } else {
        1
    };
    let pad = 12.min((limit - w.max(h) * scale) / 2);
    let (width, height) = (w * scale + 2 * pad, h * scale + 2 * pad);
    let mut out = vec![255; width * height];
    if lo == hi {
        return (width, height, out);
    }
    let contrast = 255. / (hi - lo) as f32;
    for y in 0..h * scale {
        let row = y / scale;
        let other = if y % scale == 0 {
            row.saturating_sub(1)
        } else {
            (row + 1).min(h - 1)
        };
        let a = &pixels[row * w..][..w];
        let b = &pixels[other * w..][..w];
        let dst = &mut out[(y + pad) * width + pad..][..w * scale];
        for (x, target) in dst.iter_mut().enumerate() {
            let i = x / scale;
            let v = match scale {
                3 => {
                    let channel = |p: u32| (p >> (16 - 8 * (x % 3))) as u8 as f32;
                    if y % 3 == 1 {
                        channel(a[i])
                    } else {
                        (channel(a[i]) * 2. + channel(b[i])) / 3.
                    }
                }
                2 => {
                    let j = if x % 2 == 0 {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(w - 1)
                    };
                    let blend = |row: &[u32]| gray(row[i]) as u16 * 3 + gray(row[j]) as u16;
                    (blend(a) * 3 + blend(b)) as f32 / 16.
                }
                _ => gray(a[i]) as f32,
            };
            let ink = if dark { hi as f32 - v } else { v - lo as f32 };
            *target = if english && scale == 2 {
                if ink * 2. < (hi - lo) as f32 {
                    0
                } else {
                    255
                }
            } else {
                (ink * contrast) as u8
            };
        }
    }
    (width, height, out)
}

fn bitmap((w, h, p): (usize, usize, Vec<u8>)) -> Result<SoftwareBitmap> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(&p)?;
    drop(p);
    SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        w as i32,
        h as i32,
    )
}

fn recognize(engine: &OcrEngine, bmp: &SoftwareBitmap) -> Result<String> {
    let result = engine.RecognizeAsync(bmp)?.get()?;
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let s = clean(&line.Text()?.to_string());
        if !s.is_empty() {
            lines.push(s);
        }
    }
    Ok(lines.join("\r\n"))
}

fn read(w: i32, h: i32, p: &[u32]) -> Result<String> {
    let max = OcrEngine::MaxImageDimension()? as usize;
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || w.max(h) > max || w.checked_mul(h) != Some(p.len()) {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            format!("无效的图片尺寸，最长边不能超过 {max} 像素。"),
        ));
    }
    let engine = |lang: &str| {
        OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(lang))?)
    };
    let primary = engine("zh-Hans")
        .or_else(|_| OcrEngine::TryCreateFromUserProfileLanguages())
        .or_else(|_| engine("en-US"))?;
    let lang = primary.RecognizerLanguage()?.LanguageTag()?.to_string();
    let image = bitmap(prepare(w, h, p, max, lang.starts_with("en")))?;
    let first = recognize(&primary, &image)?;
    if lang.starts_with("zh") && prefer_english(&first) {
        drop(primary);
        // Only small crops need a second bitmap. Large captures reuse the grayscale pixels.
        let retry = |en: OcrEngine| {
            if can_enlarge(w, h, max) {
                drop(image);
                recognize(&en, &bitmap(prepare(w, h, p, max, true))?)
            } else {
                recognize(&en, &image)
            }
        };
        if let Ok(second) = engine("en-US").and_then(retry) {
            if !second.is_empty() && second.chars().count() * 2 >= first.chars().count() {
                return Ok(second);
            }
        }
    }
    Ok(first)
}

pub struct Job {
    task: std::thread::JoinHandle<std::result::Result<String, String>>,
    area: Area,
}
pub unsafe fn start(owner: HWND, current: &mut Option<Job>, b: &Bitmap, area: Area) {
    if current.is_some() {
        return warn("正在识别上一张图片。");
    }
    let Some(p) = b.pixels() else {
        return warn("图片太大或无法读取。");
    };
    let (w, h) = (b.w, b.h);
    match std::thread::Builder::new().spawn(move || {
        RoInitialize(RO_INIT_MULTITHREADED).map_err(|e| e.to_string())?;
        let result = read(w, h, &p).map_err(|e| e.to_string());
        RoUninitialize();
        result
    }) {
        Ok(job) => {
            if SetTimer(owner, 15, 30, None) != 0 {
                *current = Some(Job { task: job, area });
            } else {
                warn("无法接收 OCR 结果。")
            }
        }
        Err(e) => warn(&e.to_string()),
    }
}
pub unsafe fn poll(app: &mut App) {
    if app.ocr.as_ref().is_some_and(|j| j.task.is_finished()) {
        KillTimer(app.owner, 15);
        let job = app.ocr.take().unwrap();
        let result = job.task.join();
        if !app.cfg.tool(OCR) {
            return;
        }
        match result {
            Ok(Ok(s)) if s.trim().is_empty() => warn("未识别到文字。"),
            Ok(Ok(s)) => panel::ocr_result::show(app.owner, job.area, &s),
            Ok(Err(e)) => warn(&format!(
                "OCR 失败，请检查 Windows OCR 语言包和图片尺寸。{e}"
            )),
            Err(_) => warn("OCR 任务异常。"),
        }
    }
}
