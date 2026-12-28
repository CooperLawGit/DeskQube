use super::*;
use windows::{
    core::{Error, Owned, Result, PCWSTR},
    Win32::{
        Foundation::HANDLE as Section,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
    },
};

// Keep the target and text formats on the UI thread only. No per-window device or render loop.
thread_local! {
    static CACHE:RefCell<Option<Renderer>>=const {RefCell::new(None)};
    static ACTIVE:std::cell::Cell<Option<(HDC,i32,i32)>>=const {std::cell::Cell::new(None)};
}

type FontKey = ([u16; 32], i32, i32, u32);

struct Renderer {
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    writer: IDWriteFactory,
    formats: Vec<(FontKey, IDWriteTextFormat)>,
    canvas: Bitmap,
    _section: Owned<Section>,
    failed: bool,
}

fn color(c: u32) -> D2D1_COLOR_F {
    let channel = |i: u32| ((c >> i) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: channel(0),
        g: channel(8),
        b: channel(16),
        a: 1.,
    }
}

impl Renderer {
    unsafe fn new(w: i32, h: i32, old: Option<Self>) -> Result<Self> {
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, PAGE_READWRITE};
        // WIC and GDI share one top-down DIB. Keep its mapping alive until both views drop.
        let mapping = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            null(),
            PAGE_READWRITE,
            0,
            (w * h * 4) as u32,
            null(),
        );
        if mapping.is_null() {
            return Err(Error::from_win32());
        }
        let section = Owned::new(Section(mapping));
        let (canvas, _) = Bitmap::section(w, h, mapping).ok_or_else(Error::from_win32)?;
        let bitmap = WICCreateBitmapFromSectionEx(
            w as u32,
            h as u32,
            &GUID_WICPixelFormat32bppPBGRA,
            *section,
            (w * 4) as u32,
            0,
            WICSectionAccessLevelReadWrite,
        )?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let (writer, formats) = if let Some(previous) = old {
            (previous.writer, previous.formats)
        } else {
            (
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?,
                Vec::new(),
            )
        };
        let target = factory.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = target.CreateSolidColorBrush(&color(0), None)?;
        Ok(Self {
            target,
            brush,
            writer,
            formats,
            canvas,
            _section: section,
            failed: false,
        })
    }

    unsafe fn format(&mut self, font: LOGFONTW, flags: u32) -> Result<IDWriteTextFormat> {
        let key = (font.lfFaceName, font.lfHeight, font.lfWeight, flags);
        if let Some((_, fmt)) = self.formats.iter().find(|(k, _)| k == &key) {
            return Ok(fmt.clone());
        }
        let fmt = self.writer.CreateTextFormat(
            PCWSTR(font.lfFaceName.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT(font.lfWeight.max(1)),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font.lfHeight.unsigned_abs() as f32,
            windows::core::w!("zh-CN"),
        )?;
        if flags & DT_SINGLELINE != 0 {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        }
        if flags & DT_VCENTER != 0 {
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }
        if flags & DT_CENTER != 0 {
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        } else if flags & DT_RIGHT != 0 {
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        }
        if flags & (DT_END_ELLIPSIS | DT_PATH_ELLIPSIS) != 0 {
            let path = flags & DT_PATH_ELLIPSIS != 0;
            let sign = self.writer.CreateEllipsisTrimmingSign(&fmt)?;
            fmt.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: if path { 92 } else { 0 },
                    delimiterCount: u32::from(path),
                },
                &sign,
            )?;
        }
        if self.formats.len() >= 48 {
            self.formats.remove(0);
        }
        self.formats.push((key, fmt.clone()));
        Ok(fmt)
    }
}

pub fn release() {
    if ACTIVE.get().is_none() {
        CACHE.set(None);
    }
}

unsafe fn begin(r: RECT, bg: Option<u32>) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return false;
    }
    CACHE.with_borrow_mut(|slot| {
        let (cw, ch) = slot.as_ref().map_or((0, 0), |s| (s.canvas.w, s.canvas.h));
        if w > cw || h > ch {
            let (width, height) = ((w.max(cw) + 63) & !63, (h.max(ch) + 63) & !63);
            if width * height > 4_194_304 {
                return false;
            }
            *slot = Renderer::new(width, height, slot.take()).ok();
        }
        let Some(renderer) = slot else { return false };
        let bounds = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: w as f32,
            bottom: h as f32,
        };
        renderer.target.BeginDraw();
        renderer
            .target
            .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
        let clear = bg.map(color).unwrap_or_default();
        renderer.target.Clear(Some(&clear));
        renderer.failed = false;
        true
    })
}

pub unsafe fn blend(dc: HDC, r: RECT, src: HDC, opacity: u8) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let blend = BLENDFUNCTION {
        BlendOp: 0,
        BlendFlags: 0,
        SourceConstantAlpha: opacity,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    GdiAlphaBlend(dc, r.left, r.top, w, h, src, 0, 0, w, h, blend) != 0
}

// Keep a premultiplied copy so fading a static panel only requires one blend per frame.
pub unsafe fn layer(w: i32, h: i32, paint: impl FnOnce(HDC, RECT)) -> Option<Bitmap> {
    let (bmp, _) = Bitmap::section(w, h, null_mut())?;
    let r = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    if ACTIVE.get().is_some() || !begin(r, None) {
        return None;
    }
    ACTIVE.set(Some((bmp.dc, 0, 0)));
    paint(bmp.dc, r);
    ACTIVE.set(None);
    end(bmp.dc, r, true, 255).then_some(bmp)
}

unsafe fn end(dc: HDC, r: RECT, opaque: bool, opacity: u8) -> bool {
    CACHE.with_borrow_mut(|slot| {
        let renderer = slot.as_mut().unwrap();
        renderer.target.PopAxisAlignedClip();
        if renderer.target.EndDraw(None, None).is_err() {
            *slot = None;
            return false;
        }
        if renderer.failed {
            return false;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let src = renderer.canvas.dc;
        let drawn = if opaque {
            BitBlt(dc, r.left, r.top, w, h, src, 0, 0, SRCCOPY) != 0
        } else {
            blend(dc, r, src, opacity)
        };
        GdiFlush();
        drawn
    })
}

pub unsafe fn batch(dc: HDC, r: RECT, bg: Option<u32>, paint: impl Fn()) {
    batch_alpha(dc, r, bg, 255, paint)
}

pub unsafe fn batch_alpha(dc: HDC, r: RECT, bg: Option<u32>, opacity: u8, paint: impl Fn()) {
    if opacity == 0 || RectVisible(dc, &r) == 0 {
        return;
    }
    if ACTIVE.get().is_none() && begin(r, bg) {
        ACTIVE.set(Some((dc, r.left, r.top)));
        paint();
        ACTIVE.set(None);
        if end(dc, r, bg.is_some(), opacity) {
            return;
        }
    }
    if let Some(bg) = bg {
        SetDCBrushColor(dc, bg);
        FillRect(dc, &r, GetStockObject(DC_BRUSH));
    }
    paint();
}

unsafe fn draw(
    dc: HDC,
    r: RECT,
    paint: impl FnOnce(&mut Renderer, D2D_RECT_F) -> Result<()>,
) -> bool {
    if r.left >= r.right || r.top >= r.bottom || RectVisible(dc, &r) == 0 {
        return true;
    }
    let active = ACTIVE.get();
    let (x, y) = if let Some((target, x, y)) = active {
        if target != dc {
            return false;
        }
        (x, y)
    } else {
        if !begin(r, None) {
            return false;
        }
        (r.left, r.top)
    };
    let bounds = D2D_RECT_F {
        left: (r.left - x) as f32,
        top: (r.top - y) as f32,
        right: (r.right - x) as f32,
        bottom: (r.bottom - y) as f32,
    };
    CACHE.with_borrow_mut(|slot| {
        let renderer = slot.as_mut().unwrap();
        if paint(renderer, bounds).is_err() {
            renderer.failed = true;
        }
    });
    active.is_some() || end(dc, r, false, 255)
}
pub unsafe fn rounded(dc: HDC, r: RECT, fill: u32, edge: u32, diameter: i32, opacity: u8) -> bool {
    draw(dc, r, |renderer, mut rect| {
        let radius = diameter as f32 / 2.;
        if fill != edge {
            rect.left += 0.5;
            rect.top += 0.5;
            rect.right -= 0.5;
            rect.bottom -= 0.5;
        }
        let shape = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        renderer.brush.SetColor(&D2D1_COLOR_F {
            a: f32::from(opacity) / 255.,
            ..color(fill)
        });
        renderer
            .target
            .FillRoundedRectangle(&shape, &renderer.brush);
        if fill != edge {
            renderer.brush.SetColor(&color(edge));
            renderer
                .target
                .DrawRoundedRectangle(&shape, &renderer.brush, 1., None);
        }
        Ok(())
    })
}

pub unsafe fn text(dc: HDC, s: &str, r: RECT, flags: u32) {
    let input = wide(s);
    text16(dc, &input[..input.len() - 1], r, flags);
}

pub unsafe fn text16(dc: HDC, input: &[u16], r: RECT, flags: u32) {
    highlighted(dc, input, r, flags, &[], 0);
}

pub unsafe fn highlighted(
    dc: HDC,
    input: &[u16],
    mut r: RECT,
    flags: u32,
    ranges: &[std::ops::Range<u32>],
    accent: u32,
) {
    if input.is_empty() {
        return;
    }
    let mut font: LOGFONTW = zeroed();
    let loaded = GetObjectW(
        GetCurrentObject(dc, OBJ_FONT as u32),
        size_of::<LOGFONTW>() as i32,
        (&mut font as *mut LOGFONTW).cast(),
    );
    if (loaded == 0 || font.lfHeight == 0)
        && ACTIVE.get().is_some_and(|(target, _, _)| target == dc)
    {
        // Replay the control outside the batch so GDI fallback cannot be overwritten by EndDraw.
        CACHE.with_borrow_mut(|slot| slot.as_mut().unwrap().failed = true);
        return;
    }
    if loaded != 0
        && font.lfHeight != 0
        && draw(dc, r, |renderer, rect| {
            let fmt = renderer.format(font, flags)?;
            renderer.brush.SetColor(&color(GetTextColor(dc)));
            if ranges.is_empty() {
                renderer.target.DrawText(
                    input,
                    &fmt,
                    &rect,
                    &renderer.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            } else {
                let brush = renderer
                    .target
                    .CreateSolidColorBrush(&color(accent), None)?;
                let layout = renderer.writer.CreateTextLayout(
                    input,
                    &fmt,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                )?;
                for range in ranges {
                    layout.SetDrawingEffect(
                        &brush,
                        DWRITE_TEXT_RANGE {
                            startPosition: range.start,
                            length: range.end - range.start,
                        },
                    )?;
                }
                renderer.target.DrawTextLayout(
                    D2D_POINT_2F {
                        x: rect.left,
                        y: rect.top,
                    },
                    &layout,
                    &renderer.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            Ok(())
        })
    {
        return;
    }
    DrawTextW(dc, input.as_ptr(), input.len() as i32, &mut r, flags);
}

#[cfg(test)]
pub unsafe fn preview(h: HWND, name: &str) {
    let mut r = zeroed();
    GetClientRect(h, &mut r);
    let bmp = Bitmap::from_pixels(r.right, &vec![0; (r.right * r.bottom) as usize]).unwrap();
    SendMessageW(h, WM_ERASEBKGND, bmp.dc as usize, 0);
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        if GetWindowLongW(c, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
            let Area(x, y, w, height) = rect(c);
            let mut pt = POINT { x, y };
            ScreenToClient(h, &mut pt);
            let saved = SaveDC(bmp.dc);
            SetViewportOrgEx(bmp.dc, pt.x, pt.y, null_mut());
            IntersectClipRect(bmp.dc, 0, 0, w, height);
            SendMessageW(
                c,
                WM_PRINT,
                bmp.dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN | PRF_NONCLIENT) as isize,
            );
            RestoreDC(bmp.dc, saved);
        }
        c = GetWindow(c, GW_HWNDNEXT);
    }
    let pixels = bmp.pixels().unwrap();
    assert!(pixels.iter().filter(|&&p| p != pixels[0]).count() > 250);
    if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
        let _graphics = GraphicsRuntime::start().unwrap();
        let path = std::path::PathBuf::from(folder).join(format!("DeskQube-{name}.png"));
        assert!(bmp.save(path.to_str().unwrap()));
    }
}

#[test]
fn shared_renderer_and_release() {
    unsafe {
        let bmp = Bitmap::from_pixels(256, &[0x202020; 256 * 78]).unwrap();
        let dc = bmp.dc;
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(dc, font);
        let r = RECT {
            left: 4,
            top: 5,
            right: 250,
            bottom: 70,
        };
        panel::block(dc, r, 0x663311, 0x885533, 18);
        let first = bmp.pixels().unwrap();
        assert_eq!(first[0] & 0xffffff, 0x202020);
        assert_eq!(first[256 * 5 + 4] & 0xffffff, 0x202020);
        assert_eq!(first[256 * 40 + 80] & 0xffffff, 0x113366);
        SetTextColor(dc, 0xffffff);
        SetBkMode(dc, TRANSPARENT as i32);
        text(
            dc,
            "中文 DeskQube",
            r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        let second = bmp.pixels().unwrap();
        assert!(second.iter().zip(&first).filter(|(a, b)| a != b).count() > 60);
        assert_eq!(second[0], first[0]);
        assert_eq!(second[256 * 40 + 80], first[256 * 40 + 80]);
        let clip = SaveDC(dc);
        IntersectClipRect(dc, 0, 0, 32, 78);
        panel::block(dc, r, 0x00ff00, 0x00ff00, 6);
        RestoreDC(dc, clip);
        let third = bmp.pixels().unwrap();
        assert_eq!(third[256 * 40 + 16] & 0xffffff, 0x00ff00);
        assert_eq!(third[256 * 40 + 48], second[256 * 40 + 48]);
        batch(dc, r, Some(0x202020), || {
            highlighted(
                dc,
                &wide("中文文件")[..4],
                r,
                DT_SINGLELINE | DT_VCENTER,
                &[0..2, 3..4],
                0x0000ff,
            );
        });
        let fourth = bmp.pixels().unwrap();
        assert!(
            fourth
                .iter()
                .filter(|&&p| p & 0x00ff0000 > 0x00a00000 && p & 255 < 64)
                .count()
                > 20
        );
        assert!(fourth.iter().filter(|&&p| p & 255 > 150).count() > 10);
        assert!(CACHE.with_borrow(|c| c.as_ref().is_some_and(|c| !c.formats.is_empty())));
        release();
        assert!(CACHE.with_borrow(Option::is_none));
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
