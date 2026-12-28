use super::*;

impl Pin {
    pub unsafe fn wants_editor(&self, m: u32, w: usize, cfg: &Settings) -> bool {
        const HOLD: usize = 19;
        if m == WM_MOUSEMOVE {
            return false;
        }
        let key = cfg.toolbar_key().1;
        let timer = m == WM_TIMER && w == HOLD;
        if timer {
            if KillTimer(self.h, HOLD) == 0
                || GetForegroundWindow() != self.h
                || GetKeyState(key as i32) >= 0
            {
                return false;
            }
        } else {
            if key != VK_SPACE {
                KillTimer(self.h, HOLD);
            }
            if m != WM_KEYDOWN || w != key as usize {
                return false;
            }
        }
        if !cfg.enabled(0)
            || !GetCapture().is_null()
            || [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                .into_iter()
                .any(|vk| vk != key && GetKeyState(vk as i32) < 0)
        {
            return false;
        }
        // Give combinations like Ctrl+wheel priority over a bare modifier.
        if !timer && key != VK_SPACE {
            SetTimer(self.h, HOLD, 300, None);
            return false;
        }
        true
    }
}

// Use the existing pin as the source. The temporary window only covers the image and toolbar.
impl Overlay {
    pub unsafe fn for_pin(cfg: &Settings, pin: &Pin) -> Option<Self> {
        let Area(x, y, w, h) = rect(pin.h);
        let monitor = monitor_at((x + w / 2, y + h / 2), desktop());
        let (w, h) = if pin.compact.is_some() {
            pin.scaled()
        } else {
            (w, h)
        };
        let mut toolbar = Toolbar::new(cfg, GetDpiForWindow(pin.h), None);
        let max_h = (monitor.3 - toolbar.px(36) - 20).max(1);
        let scale = 1.0_f64
            .min(monitor.2 as f64 / w as f64)
            .min(max_h as f64 / h as f64);
        let w = ((w as f64 * scale) as i32).max(1);
        let h = ((h as f64 * scale) as i32).max(1);
        let x = x.clamp(monitor.0, monitor.0 + monitor.2 - w);
        let mut y = y.clamp(monitor.1, monitor.1 + monitor.3 - h);
        if y + h + toolbar.px(36) + 14 > monitor.1 + monitor.3
            && y - toolbar.px(36) - 10 < monitor.1
        {
            y = monitor.1
        }
        toolbar.quick = QuickEdit::Held;
        let mut o = Self {
            h: popup(monitor, true, 0)?,
            source_pin: Some(pin.h),
            bounds: monitor,
            monitor,
            toolbar,
            screen: None,
            editor: None,
            windows: Vec::new(),
            start: None,
            target: Some(Area(x, y, w, h)),
            pointer: cursor(),
            lens: false,
            alt_alone: false,
        };
        o.lock();
        o.pin_region().then_some(o)
    }
    pub(super) unsafe fn pin_region(&self) -> bool {
        let region = |Area(x, y, w, h): Area| {
            let (l, t) = (x - self.bounds.0, y - self.bounds.1);
            CreateRectRgn(l, t, l + w, t + h)
        };
        let r = region(self.target.unwrap());
        let strip = region(self.strip());
        let ok = !r.is_null()
            && !strip.is_null()
            && CombineRgn(r, r, strip, RGN_OR) != 0
            && SetWindowRgn(self.h, r, 1) != 0;
        if !ok && !r.is_null() {
            DeleteObject(r);
        }
        if !strip.is_null() {
            DeleteObject(strip);
        }
        ok
    }
    pub unsafe fn paint_pin(&self, dc: HDC, bmp: &Bitmap) {
        let Area(x, y, w, h) = self.target.unwrap();
        let (l, t) = (x - self.bounds.0, y - self.bounds.1);
        let r = RECT {
            left: l,
            top: t,
            right: l + w,
            bottom: t + h,
        };
        if RectVisible(dc, &r) != 0 {
            bmp.draw(dc, Area(l, t, w, h))
        }
        self.paint_editor(dc)
    }
    pub fn unmarked(&self) -> bool {
        self.editor.as_ref().is_none_or(draw::Canvas::is_empty)
    }
    pub unsafe fn pin_output(&self, source: &Bitmap) -> Option<Bitmap> {
        let editor = self.editor.as_ref()?;
        let Area(_, _, w, h) = self.target?;
        let copy = source.part(Area(0, 0, source.w, source.h))?;
        if (w, h) != (copy.w, copy.h)
            && (SetMapMode(copy.dc, MM_ANISOTROPIC) == 0
                || SetWindowExtEx(copy.dc, w, h, null_mut()) == 0
                || SetViewportExtEx(copy.dc, copy.w, copy.h, null_mut()) == 0)
        {
            return None;
        }
        let ok = editor.render(copy.dc);
        SetMapMode(copy.dc, MM_TEXT);
        ok.then_some(copy)
    }
}
