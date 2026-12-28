use super::*;

const RESTORE: usize = 17;
const HOLD: usize = 18;

pub(super) struct Fade {
    pub alpha: u8,
    layer: std::cell::OnceCell<Option<Bitmap>>,
    restore: Option<Instant>,
}

impl Fade {
    fn shown() -> Self {
        Self {
            alpha: 255,
            layer: Default::default(),
            restore: None,
        }
    }
    pub unsafe fn paint(&self, dc: HDC, r: RECT, dynamic: bool, paint: impl Fn(HDC, RECT)) {
        if self.alpha == 0 || RectVisible(dc, &r) == 0 {
            return;
        }
        if !dynamic {
            let layer = self
                .layer
                .get_or_init(|| render::layer(r.right - r.left, r.bottom - r.top, &paint));
            if layer
                .as_ref()
                .is_some_and(|bmp| render::blend(dc, r, bmp.dc, self.alpha))
            {
                return;
            }
        }
        render::batch_alpha(dc, r, None, self.alpha, || paint(dc, r))
    }
    fn track(&mut self, distance: i32, dpi: i32, fixed: bool) -> bool {
        let before = self.alpha;
        if fixed {
            self.alpha = 255;
            self.restore = None;
        } else if distance * 96 <= 12 * dpi {
            self.alpha = 0;
            self.restore = None;
        } else if self.alpha == 0 {
            if distance * 96 > 28 * dpi {
                self.restore.get_or_insert_with(Instant::now);
            } else {
                self.restore = None;
            }
        }
        before != self.alpha
    }
    fn advance(&mut self, animate: bool) -> bool {
        let Some(start) = self.restore else {
            return false;
        };
        let ms = start.elapsed().as_millis();
        if ms < 180 {
            return false;
        }
        let alpha = if animate {
            ((ms - 180).min(120) * 255 / 120) as u8
        } else {
            255
        };
        if alpha == 255 {
            self.restore = None
        }
        std::mem::replace(&mut self.alpha, alpha) != alpha
    }
}

pub(super) struct Visibility {
    pub tabs: Fade,
    list: Fade,
    list_rect: std::cell::OnceCell<RECT>,
    pub cycle_key: Option<u16>,
    pub fixed: bool,
    animate: bool,
}

impl Visibility {
    pub unsafe fn new() -> Self {
        Self {
            tabs: Fade::shown(),
            list: Fade::shown(),
            list_rect: Default::default(),
            cycle_key: None,
            fixed: false,
            animate: animations_enabled(),
        }
    }
    pub fn clear_cache(&mut self) {
        self.tabs.layer.take();
        self.list.layer.take();
        self.list_rect.take();
    }
    fn waiting(&self) -> bool {
        self.tabs.restore.is_some() || self.list.restore.is_some()
    }
}

impl Overlay {
    pub(super) fn hint_rows(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let [pointer, lens, copy, save, pin] = self
            .toolbar
            .help
            .each_ref()
            .map(|(name, key)| (*name, key.as_str()));
        let crop = matches!(self.mode(), None | Some(EDIT));
        [
            Some(pointer),
            Some(lens),
            self.mode()
                .is_none()
                .then_some(("按住标注", self.toolbar.key.0)),
            crop.then_some(copy),
            crop.then_some(save),
            crop.then_some(pin),
            (crop && (self.mode().is_some() || self.toolbar.key.1 != VK_SHIFT))
                .then_some(("约束形状", "Shift+拖动")),
            (!crop).then_some(("取消截图", "Esc")),
        ]
        .into_iter()
        .flatten()
        .filter(|(_, key)| !key.is_empty())
    }
    fn list_rect(&self) -> RECT {
        let bar = &self.toolbar;
        *bar.hints.list_rect.get_or_init(|| {
            let Area(l, t, w, h) = self.monitor;
            let pad = bar.px(16);
            let (count, longest) = self.hint_rows().fold((0, 0), |(n, len), (_, key)| {
                (n + 1, len.max(key.chars().count() as i32))
            });
            let height = (bar.px(16) + count * bar.px(22)).min((h - 2 * pad - bar.px(42)).max(0));
            let width = bar
                .px(186 + (longest - 10).max(0) * 8)
                .min((w - 2 * pad).max(0));
            let left = l - self.bounds.0 + pad;
            let bottom = t - self.bounds.1 + h - pad;
            RECT {
                left,
                top: bottom - height,
                right: left + width,
                bottom,
            }
        })
    }
    pub(super) fn help_rect(&self) -> Option<RECT> {
        (self.start.is_none()
            && !self.locked()
            && !self.quick()
            && self.toolbar.hints.list.alpha != 0)
            .then(|| self.list_rect())
    }
    pub(super) unsafe fn track_hints(&mut self) {
        if self.start.is_some() || self.locked() || self.quick() {
            return;
        }
        let (x, y) = (
            self.pointer.0 - self.bounds.0,
            self.pointer.1 - self.bounds.1,
        );
        let distance = |r: RECT| {
            (r.left - x)
                .max(x - r.right)
                .max(r.top - y)
                .max(y - r.bottom)
        };
        let (tabs, list) = (
            self.toolbar.rect(self.bounds, self.monitor),
            self.list_rect(),
        );
        let dpi = self.toolbar.dpi;
        let visible = self.toolbar.mode_count() != 0;
        let v = &mut self.toolbar.hints;
        let was = v.waiting();
        if visible && v.tabs.track(distance(tabs), dpi, v.fixed) {
            InvalidateRect(self.h, &tabs, 0);
        }
        if v.list.track(distance(list), dpi, false) {
            InvalidateRect(self.h, &list, 0);
        }
        if was != v.waiting() {
            if was {
                KillTimer(self.h, RESTORE);
            } else if SetTimer(self.h, RESTORE, 16, None) == 0 {
                if v.tabs.restore.is_some() {
                    v.tabs = Fade::shown()
                }
                if v.list.restore.is_some() {
                    v.list = Fade::shown()
                }
                self.invalidate_controls();
            }
        }
    }
    pub(super) unsafe fn stop_hints(&mut self) {
        let v = &mut self.toolbar.hints;
        if v.waiting() {
            KillTimer(self.h, RESTORE);
        }
        if v.cycle_key.take().is_some() {
            KillTimer(self.h, HOLD);
        }
        v.fixed = false;
        v.tabs = Fade::shown();
        v.list = Fade::shown();
    }
    pub(super) unsafe fn hold_modes(&mut self, key: u32) {
        if self.toolbar.mode_count() == 0 || self.quick() {
            return;
        }
        if SetTimer(self.h, HOLD, 300, None) != 0 {
            self.toolbar.hints.cycle_key = Some((key & 255) as u16);
        } else {
            self.cycle()
        }
    }
    pub unsafe fn release_mode_key(&mut self, vk: u16) -> bool {
        if self.toolbar.hints.cycle_key != Some(vk) {
            return false;
        }
        KillTimer(self.h, HOLD);
        self.toolbar.hints.cycle_key = None;
        if self.toolbar.hints.fixed {
            self.toolbar.hints.fixed = false;
            self.update(self.pointer, false);
            InvalidateRect(self.h, &self.toolbar.rect(self.bounds, self.monitor), 0);
        } else {
            self.cycle()
        }
        true
    }
    pub unsafe fn hint_timer(&mut self, id: usize) {
        match id {
            HOLD => {
                KillTimer(self.h, HOLD);
                if self.toolbar.hints.cycle_key.is_some() {
                    self.toolbar.hints.fixed = true;
                    self.update(self.pointer, false);
                    InvalidateRect(self.h, &self.toolbar.rect(self.bounds, self.monitor), 0);
                }
            }
            RESTORE => {
                let v = &mut self.toolbar.hints;
                let tabs = v.tabs.advance(v.animate);
                let list = v.list.advance(v.animate);
                if !v.waiting() {
                    KillTimer(self.h, RESTORE);
                }
                if tabs {
                    InvalidateRect(self.h, &self.toolbar.rect(self.bounds, self.monitor), 0);
                }
                if list {
                    InvalidateRect(self.h, &self.list_rect(), 0);
                }
            }
            _ => (),
        }
    }

    pub(super) unsafe fn paint_help(&self, dc: HDC) {
        let Some(r) = self.help_rect() else { return };
        let b = &self.toolbar;
        let px = |n| b.px(n);
        b.hints.list.paint(dc, r, false, |dc, r| {
            panel::block_alpha(dc, r, PANEL, EDGE, px(18), 194);
            let old = SelectObject(dc, b.label(self.h));
            SetBkMode(dc, TRANSPARENT as i32);
            let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
            for (i, (title, key)) in self.hint_rows().enumerate() {
                let top = r.top + px(8) + i as i32 * px(22);
                if top + px(22) > r.bottom {
                    break;
                }
                let left = r.right - px(76);
                SetTextColor(dc, 0xfff6ed);
                render::text(
                    dc,
                    title,
                    RECT {
                        left,
                        top,
                        right: r.right - px(4),
                        bottom: top + px(22),
                    },
                    flags,
                );
                let mut end = left - px(10);
                let sep = if i == 0 { ' ' } else { '+' };
                for part in key.rsplit(sep) {
                    if end < left - px(10) && sep == '+' {
                        SetTextColor(dc, 0xdccab6);
                        render::text(
                            dc,
                            "+",
                            RECT {
                                left: end - px(8),
                                top,
                                right: end,
                                bottom: top + px(22),
                            },
                            flags | DT_CENTER,
                        );
                        end -= px(9);
                    }
                    let width = px(Toolbar::key_width(part));
                    let keybox = RECT {
                        left: (end - width).max(r.left + px(4)),
                        top: top + px(3),
                        right: end,
                        bottom: top + px(20),
                    };
                    if keybox.left >= end {
                        break;
                    }
                    b.keycap(self.h, dc, part, keybox);
                    end = keybox.left - px(2);
                }
            }
            SelectObject(dc, old);
        });
    }
}
