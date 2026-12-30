use super::*;
const CARD_COLOR: u32 = 0x382920;

#[derive(Default)]
pub struct Eye {
    pub h: HWND,
    until: Option<Instant>,
    background: Option<Image>,
    text_rect: std::cell::Cell<Option<RECT>>,
    skips: u32,
    automatic: bool,
    locked: bool,
}
#[test]
fn eye_countdown_card() {
    unsafe {
        let h = CreateWindowExW(
            0,
            w!("Static"),
            null(),
            WS_POPUP,
            0,
            0,
            860,
            430,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let eye = Eye {
            h,
            until: Some(Instant::now() + Duration::from_secs(20)),
            ..Default::default()
        };
        let bmp = Bitmap::from_pixels(860, &vec![0; 860 * 430]).unwrap();
        eye.paint(bmp.dc, &Settings::default());
        let pixels = bmp.pixels().unwrap();
        assert_eq!(pixels[0] & 0xffffff, 0);
        assert!(pixels.iter().filter(|&&p| p & 0xffffff == 0xffffff).count() > 100);
        if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
            let _graphics = GraphicsRuntime::start().unwrap();
            let path = std::path::PathBuf::from(folder).join("DeskQube-eye.png");
            assert!(bmp.save(path.to_str().unwrap()));
        }
        DestroyWindow(h);
    }
}
#[test]
fn countdown_repaints_only_the_card_over_a_picture() {
    unsafe {
        assert!(register_class());
        // USER32 discards invalidations for invisible windows.
        let h = popup(Area(-30000, -30000, 1280, 720), false, 0).unwrap();
        ShowWindow(h, SW_SHOWNOACTIVATE);
        let cfg = Settings::default();
        let mut eye = Eye {
            h,
            until: Some(Instant::now() + Duration::from_secs(20)),
            background: Some(Image::load("assets/quick-search.png").unwrap()),
            ..Default::default()
        };
        let (frame, _) = Bitmap::section(1280, 720, null_mut()).unwrap();
        eye.paint(frame.dc, &cfg);
        let first = frame.pixels().unwrap();
        assert!(first[..1280 * 100].iter().any(|p| p & 0xffffff != 0));
        ValidateRect(h, null());
        eye.until = Some(Instant::now() + Duration::from_secs(9));
        eye.tick(h, &cfg);
        let mut dirty: RECT = zeroed();
        assert_ne!(GetUpdateRect(h, &mut dirty, 0), 0);
        IntersectClipRect(frame.dc, dirty.left, dirty.top, dirty.right, dirty.bottom);
        eye.paint(frame.dc, &cfg);
        let (reference, _) = Bitmap::section(1280, 720, null_mut()).unwrap();
        eye.paint(reference.dc, &cfg);
        DestroyWindow(h);
        assert!(
            dirty.left > 0 && dirty.top > 0 && dirty.right < 1280 && dirty.bottom < 720,
            "countdown invalidated {}x{}",
            dirty.right - dirty.left,
            dirty.bottom - dirty.top
        );
        let updated = frame.pixels().unwrap();
        assert!(first != updated);
        assert!(updated == reference.pixels().unwrap());
    }
}
impl Eye {
    pub unsafe fn reset(&mut self, owner: HWND, c: &Settings) {
        KillTimer(owner, 1);
        if !c.enabled(2) {
            self.locked = false;
        }
        if !self.h.is_null() {
            DestroyWindow(self.h);
            render::release();
            self.h = null_mut()
        }
        self.background = None;
        self.text_rect.set(None);
        self.until = None;
        if c.enabled(2) && !self.locked {
            SetTimer(owner, 1, (c.seconds(true) * 1000.) as u32, None);
        }
    }
    pub unsafe fn session(&mut self, owner: HWND, c: &Settings, event: u32) {
        if matches!(
            event,
            WTS_SESSION_LOCK | WTS_SESSION_UNLOCK | WTS_SESSION_LOGON
        ) {
            self.locked = event == WTS_SESSION_LOCK;
            self.reset(owner, c);
        }
    }
    pub unsafe fn show(&mut self, owner: HWND, c: &Settings, auto: bool) {
        if !self.h.is_null() || self.locked || !c.enabled(2) {
            return;
        }
        let e = &c.0["EyeCare"];
        let a = if e["ScreenScope"] == 1 {
            desktop()
        } else {
            Area(
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            )
        };
        let Some(h) = popup(a, true, 0) else {
            return warn("无法打开护眼屏");
        };
        self.h = h;
        self.automatic = auto;
        self.background = e["BackgroundMediaPath"]
            .as_str()
            .and_then(|s| Image::load(s));
        self.until = Some(Instant::now() + Duration::from_secs_f64(c.seconds(false)));
        SetTimer(owner, 1, 1000, None);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
    }
    pub unsafe fn tick(&mut self, owner: HWND, c: &Settings) {
        if let Some(t) = self.until {
            if Instant::now() >= t {
                self.skips = 0;
                self.reset(owner, c)
            } else {
                let text = self.text_rect.get();
                InvalidateRect(self.h, text.as_ref().map_or(null(), std::ptr::from_ref), 0);
            }
        } else {
            self.show(owner, c, true)
        }
    }
    pub unsafe fn skip(&mut self, owner: HWND, c: &Settings) {
        if self.automatic {
            self.skips += 1
        }
        self.reset(owner, c)
    }
    unsafe fn paint_background(&self, dc: HDC, w: i32, h: i32) {
        PatBlt(dc, 0, 0, w, h, BLACKNESS);
        if let Some(bg) = &self.background {
            let (mut x, mut y) = (0, 0);
            GdipGetImageWidth(bg.0, &mut x);
            GdipGetImageHeight(bg.0, &mut y);
            if x > 0 && y > 0 {
                let s = (w as f64 / x as f64).min(h as f64 / y as f64);
                let (a, b) = ((s * x as f64) as i32, (s * y as f64) as i32);
                bg.draw(dc, Area((w - a) / 2, (h - b) / 2, a, b));
            }
        }
    }
    unsafe fn text_bounds(dc: HDC, text: &str, w: i32, h: i32) -> RECT {
        let width = (w - 64).clamp(1, 800);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        DrawTextW(
            dc,
            wide(text).as_ptr(),
            -1,
            &mut r,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        let height = (r.bottom + 12).min((h - 56).max(1));
        RECT {
            left: (w - width) / 2,
            top: (h - height) / 2,
            right: (w + width) / 2,
            bottom: (h + height) / 2,
        }
    }
    pub unsafe fn paint(&self, dst: HDC, c: &Settings) {
        let Area(_, _, w, h) = rect(self.h);
        let mut clip = zeroed();
        GetClipBox(dst, &mut clip);
        let text_only = self
            .text_rect
            .get()
            .is_some_and(|r| EqualRect(&r, &clip) != 0);
        // Compose full repaints offscreen. Timer ticks only replace the opaque text area.
        let frame = if text_only {
            None
        } else {
            Bitmap::section(w, h, null_mut())
        };
        let dc = frame.as_ref().map_or(dst, |(bmp, _)| bmp.dc);
        let left = self.until.map_or(0, |t| {
            t.saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil() as u64
        });
        let tips = c.0["EyeCare"]["Tips"].as_str().unwrap_or_default();
        let mut text = format!("{tips}\n\n{left} 秒\n\n双击或 Esc 提前关闭");
        if self.skips > 0 {
            text.push_str(&format!("\n已提前关闭 {} 次", self.skips))
        }
        let font = CreateFontW(
            -32,
            0,
            0,
            0,
            500,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(dc, font);
        SetTextColor(dc, 0xffffff);
        SetBkColor(dc, CARD_COLOR);
        let r = if text_only {
            clip
        } else {
            self.paint_background(dc, w, h);
            let r = Self::text_bounds(dc, &text, w, h);
            self.text_rect.set(Some(r));
            let mut card = r;
            InflateRect(&mut card, 20, 16);
            panel::block(dc, card, CARD_COLOR, 0x574538, 28);
            r
        };
        SetBkMode(dc, TRANSPARENT as i32);
        render::batch(dc, r, Some(CARD_COLOR), || {
            render::text(
                dc,
                &text,
                r,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_VCENTER,
            );
        });
        SelectObject(dc, old);
        DeleteObject(font);
        if let Some((bmp, _)) = frame {
            bmp.draw(dst, Area(0, 0, w, h));
        }
    }
}
