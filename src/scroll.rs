use super::*;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
fn shift(a: &[u64], b: &[u64]) -> Option<usize> {
    let n = a.len();
    if n != b.len() || n < 24 {
        return None;
    }
    if a == b {
        return Some(0);
    }
    // Require a unique match with enough detail to reject repeating list backgrounds.
    let mut found = None;
    for d in 1..=n - n.div_ceil(4).max(16) {
        let len = n - d;
        let mut bad = 0;
        for (x, y) in a[d..].iter().zip(b) {
            if x != y {
                bad += 1;
                if bad > len / 25 {
                    break;
                }
            }
        }
        if bad <= len / 25 && b[..len].windows(2).filter(|r| r[0] != r[1]).take(6).count() == 6 {
            if found.is_some() {
                return None;
            }
            found = Some(d);
        }
    }
    found
}
fn hashes(p: &[u32], w: usize) -> Vec<u64> {
    p.chunks_exact(w)
        .map(|row| {
            row.iter().step_by((w / 192).max(1)).fold(0u64, |a, &c| {
                a.wrapping_mul(16777619) ^ u64::from(c & 0xffffff)
            })
        })
        .collect()
}
struct Frame {
    bitmap: Bitmap,
    bits: *mut u32,
}
impl Frame {
    unsafe fn new(w: i32, h: i32) -> Option<Self> {
        let (bitmap, bits) = Bitmap::section(w, h, null_mut())?;
        Some(Self { bitmap, bits })
    }

    unsafe fn read(&mut self, src: HDC, x: i32, y: i32, rop: u32) -> Option<&[u32]> {
        let Bitmap { dc, w, h, .. } = self.bitmap;
        if BitBlt(dc, 0, 0, w, h, src, x, y, rop) == 0 || GdiFlush() == 0 {
            return None;
        }
        // The top-down DIB owns these pixels until the next capture.
        Some(std::slice::from_raw_parts(self.bits, (w * h) as usize))
    }
}
pub struct Scroll {
    area: Area,
    frame: Frame,
    pixels: Vec<u32>,
    undo: Vec<usize>,
    rows: Vec<u64>,
    last: Vec<u64>,
    pub h: HWND,
}
#[test]
fn scroll_frame_and_alignment() {
    unsafe {
        let pixels = (0..128 * 100).collect::<Vec<u32>>();
        let src = Bitmap::from_pixels(128, &pixels).unwrap();
        let mut frame = Frame::new(100, 64).unwrap();
        let a = frame.read(src.dc, 8, 0, SRCCOPY).unwrap();
        assert_eq!(a[0], 8);
        let rows = hashes(a, 100);
        let b = frame.read(src.dc, 8, 22, SRCCOPY).unwrap();
        assert_eq!(b[6399], 85 * 128 + 107);
        assert_eq!(shift(&rows, &rows), Some(0));
        assert_eq!(shift(&rows, &hashes(b, 100)), Some(22));
        assert_eq!(shift(&rows, &[0; 64]), None);
        let striped = (0..64).map(|i| i % 2).collect::<Vec<_>>();
        let mut reversed = striped.clone();
        reversed.reverse();
        assert_eq!(shift(&striped, &reversed), None);
        assert!(Frame::new(8000, 5000).is_none());
        assert!(frame.read(null_mut(), 0, 0, SRCCOPY).is_none());
    }
}

#[test]
#[ignore = "offscreen 4K scrolling capture and row hashes"]
fn scroll_frame_benchmark() {
    unsafe {
        let src = Bitmap::from_pixels(3840, &vec![0x123456; 3840 * 2160]).unwrap();
        let mut frame = Frame::new(3840, 2160).unwrap();
        let mut samples = Vec::new();
        for _ in 0..31 {
            let start = std::time::Instant::now();
            let pixels = frame.read(src.dc, 0, 0, SRCCOPY).unwrap();
            let rows = hashes(pixels, 3840);
            samples.push(start.elapsed());
            assert_eq!(rows.len(), 2160);
            assert_ne!(rows[100], 0);
        }
        samples.sort();
        println!("4K frame p50 {:?} p95 {:?}", samples[15], samples[29]);
    }
}

#[test]
fn scroll_preview_preserves_pixels() {
    unsafe {
        let mut s = Scroll {
            area: Area(0, 0, 96, 128),
            frame: Frame::new(96, 128).unwrap(),
            pixels: vec![0x377cbd; 96 * 128],
            undo: vec![],
            rows: vec![],
            last: vec![],
            h: null_mut(),
        };
        s.h = CreateDialogParamW(
            GetModuleHandleW(null()),
            5 as _,
            null_mut(),
            Some(dialog),
            &mut s as *mut _ as isize,
        );
        assert!(!s.h.is_null());
        render::preview(s.h, "scroll");
        assert_eq!(s.pixels, vec![0x377cbd; 96 * 128]);
    }
}
impl Scroll {
    pub unsafe fn new(a: Area, b: &Bitmap, owner: HWND) -> Option<Box<Self>> {
        if a.2 < 16 || a.3 < 24 {
            return None;
        }
        let p = b.pixels()?;
        let mut s = Box::new(Self {
            area: a,
            frame: Frame::new(a.2, a.3)?,
            rows: hashes(&p, a.2 as usize),
            pixels: p,
            undo: vec![],
            last: vec![],
            h: null_mut(),
        });
        s.h = CreateDialogParamW(
            GetModuleHandleW(null()),
            5 as _,
            owner,
            Some(dialog),
            &mut *s as *mut _ as isize,
        );
        if s.h.is_null() {
            return None;
        }
        let Area(x, y, w, _) = a;
        let Area(_, _, width, height) = rect(s.h);
        let Area(l, t, sw, sh) = desktop();
        let pos = if x + w + width < l + sw {
            x + w + 6
        } else {
            (x - width - 6).max(l)
        };
        SetWindowPos(
            s.h,
            HWND_TOPMOST,
            pos,
            y.min(t + sh - height).max(t),
            0,
            0,
            SWP_NOSIZE,
        );
        if SetWindowDisplayAffinity(s.h, WDA_EXCLUDEFROMCAPTURE) == 0 && rect(s.h).clip(a).is_some()
        {
            return None;
        }
        ShowWindow(s.h, SW_SHOWNOACTIVATE);
        if SetTimer(s.h, 1, 280, None) == 0 {
            return None;
        }
        Some(s)
    }
    pub unsafe fn finish(&self) -> Option<Pin> {
        Pin::new(
            Bitmap::from_pixels(self.area.2, &self.pixels)?,
            self.area.0,
            self.area.1,
        )
    }
    unsafe fn status(&self, s: &str) {
        SetDlgItemTextW(
            self.h,
            11,
            wide(&format!(
                "{} × {}   {}",
                self.area.2,
                self.pixels.len() / self.area.2 as usize,
                s
            ))
            .as_ptr(),
        );
        InvalidateRect(GetDlgItem(self.h, 10), null(), 1);
    }
    unsafe fn tick(&mut self) {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return self.status("捕获失败");
        }
        let pixels = self
            .frame
            .read(screen, self.area.0, self.area.1, SRCCOPY | CAPTUREBLT);
        ReleaseDC(null_mut(), screen);
        let Some(p) = pixels else {
            return self.status("捕获失败");
        };
        let w = self.area.2 as usize;
        let next = hashes(p, w);
        if self.last == next {
            return;
        }
        self.last = next;
        match shift(&self.rows, &self.last) {
            Some(0) => self.status("继续向下滚动"),
            Some(d)
                if self.pixels.len() + d * w <= 32_000_000
                    && self.pixels.len() / w + d <= 32000 =>
            {
                self.undo.push(self.pixels.len());
                self.pixels.extend_from_slice(&p[p.len() - d * w..]);
                self.rows.clone_from(&self.last);
                self.status("已拼接")
            }
            Some(_) => self.status("已达上限，请完成"),
            None => self.status("未匹配，请回滚一些"),
        }
    }
}

impl Drop for Scroll {
    fn drop(&mut self) {
        unsafe {
            if !self.h.is_null() {
                KillTimer(self.h, 1);
                DestroyWindow(self.h);
            }
        }
    }
}
unsafe extern "system" fn dialog(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if let Some(result) = panel::utility(h, m, w, l) {
        return result;
    }
    if m == WM_INITDIALOG {
        SetWindowLongPtrW(h, GWLP_USERDATA, l as _);
        return 1;
    }
    let p = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Scroll;
    if p.is_null() {
        return 0;
    }
    match m {
        WM_TIMER if w == 1 => (*p).tick(),
        WM_DRAWITEM if w == 10 => {
            let s = &*p;
            let d = &*(l as *const DRAWITEMSTRUCT);
            let (width, height) = (s.area.2, (s.pixels.len() / s.area.2 as usize) as i32);
            let r = d.rcItem;
            FillRect(d.hDC, &r, GetSysColorBrush(COLOR_WINDOW));
            let scale = (r.right as f64 / width as f64).min(r.bottom as f64 / height as f64);
            SetStretchBltMode(d.hDC, HALFTONE);
            StretchDIBits(
                d.hDC,
                0,
                0,
                (width as f64 * scale) as i32,
                (height as f64 * scale) as i32,
                0,
                0,
                width,
                height,
                s.pixels.as_ptr().cast(),
                &Bitmap::info(width, height),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
        WM_COMMAND if w == 12 => {
            let s = &mut *p;
            if let Some(n) = s.undo.pop() {
                s.pixels.truncate(n);
                s.rows = hashes(
                    &s.pixels[n - (s.area.2 * s.area.3) as usize..],
                    s.area.2 as usize,
                );
                s.status("已撤销，请回滚")
            }
        }
        WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w == 1 || w == 2 => {
            PostMessageW(
                GetWindow(h, GW_OWNER),
                SCROLL_END,
                (m == WM_COMMAND && w == 1) as usize,
                h as isize,
            );
        }
        _ => return 0,
    }
    1
}
