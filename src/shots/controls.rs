use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Save,
    Pin,
    Cancel,
    Ocr,
    Tool(u32),
}
use Action::*;

const BUTTONS: &[(Action, &str)] = &[
    (Tool(8), ""),
    (Tool(9), "\u{e8fd}"),
    (Tool(2), ""),
    (Tool(3), ""),
    (Tool(4), ""),
    (Tool(14), ""),
    (Tool(1), "\u{e70f}"),
    (Tool(6), "\u{e80a}"),
    (Tool(5), "\u{e8d2}"),
    (Tool(7), ""),
    (Tool(10), "\u{e7a7}"),
    (Pin, "\u{e718}"),
    (Ocr, ""),
    (Save, "\u{e896}"),
    (Cancel, "\u{e711}"),
    (Copy, "\u{e73e}"),
];
fn box_at(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
unsafe fn caption(dc: HDC, r: RECT, s: &str, color: u32) {
    SetTextColor(dc, color);
    render::text(
        dc,
        s,
        r,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
}
impl Overlay {
    fn buttons(&self) -> impl Iterator<Item = &'static (Action, &'static str)> + '_ {
        BUTTONS.iter().filter(|(cmd, _)| match cmd {
            Tool(_) => self.toolbar.tools.contains(&EDIT),
            Ocr => self.toolbar.tools.contains(&OCR),
            _ => true,
        })
    }
    fn strip(&self) -> Area {
        let Area(x, y, w, h) = self.target.unwrap();
        let Area(l, t, mw, mh) = self.monitor;
        let count = self.buttons().count() as i32;
        let unit = self.toolbar.px(42).min((mw - 16) / count).max(1);
        let width = unit * count;
        let left = (x + w - width).clamp(l + 8, (l + mw - width - 8).max(l + 8));
        let top = if y + h + unit + 14 <= t + mh {
            y + h + 10
        } else if y - unit - 10 >= t {
            y - unit - 10
        } else {
            t + mh - unit - 8
        };
        Area(left, top, width, unit)
    }
    fn slot(&self, a: Area, p: Point) -> Option<usize> {
        if !a.contains(p) {
            return None;
        }
        Some(((p.0 - a.0) / a.3) as usize)
    }
    fn button(&self, p: Point) -> Option<Action> {
        self.buttons().nth(self.slot(self.strip(), p)?).map(|v| v.0)
    }
    pub fn locked(&self) -> bool {
        self.editor.is_some()
    }
    pub unsafe fn wants_editor(&self) -> bool {
        match self.mode() {
            Some(EDIT) => true,
            None => GetKeyState(self.toolbar.key.1 as i32) < 0,
            _ => false,
        }
    }
    pub unsafe fn lock(&mut self) {
        let Some(a) = self.target else { return };
        self.start = None;
        self.editor = Some(draw::Canvas::embedded(self.h, a));
        if self.mode() == Some(EDIT) {
            self.tool(1);
        }
        self.lens = false;
        KillTimer(self.h, 6);
        InvalidateRect(self.h, null(), 0);
    }
    pub unsafe fn output(&self) -> Option<Bitmap> {
        let Area(x, y, w, h) = self.target?;
        let b = self
            .screen()
            .part(Area(x - self.bounds.0, y - self.bounds.1, w, h))?;
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.render(b.dc))
        {
            return None;
        }
        Some(b)
    }
    pub unsafe fn nudge(&mut self, dx: i32, dy: i32) {
        let Some(Area(x, y, w, h)) = self.target else {
            return;
        };
        let Area(l, t, mw, mh) = self.bounds;
        let a = Area(
            (x + dx).clamp(l, l + mw - w),
            (y + dy).clamp(t, t + mh - h),
            w,
            h,
        );
        if self.target == Some(a) {
            return;
        }
        self.invalidate_editor();
        self.target = Some(a);
        if let Some(c) = &mut self.editor {
            c.region = Some(a);
        }
        self.invalidate_editor();
    }
    unsafe fn invalidate_editor(&self) {
        self.invalidate_target(self.target.unwrap());
        self.invalidate_strip();
    }
    unsafe fn invalidate_strip(&self) {
        let Area(x, y, w, u) = self.strip();
        InvalidateRect(
            self.h,
            &box_at(x - self.bounds.0, y - self.bounds.1 - u, w, u * 3),
            0,
        );
    }
    pub unsafe fn shortcut(&mut self, key: u32, repeat: bool) -> Option<Action> {
        use keys::Cmd;
        let busy = self.start.is_some() || self.editor.as_ref().is_some_and(|c| c.drawing);
        let crop = matches!(self.mode(), None | Some(EDIT));
        match self.toolbar.local.find(keys::Scope::Capture, key) {
            Some(Cmd::Pointer(dx, dy)) => {
                let (x, y) = self.pointer;
                SetCursorPos(x + dx, y + dy);
            }
            Some(Cmd::Lens) if !repeat => self.toggle_lens(),
            Some(Cmd::Cycle) if !repeat && !self.locked() && !busy => self.cycle(),
            Some(Cmd::Shot(action)) if !repeat && !busy && crop => {
                if !matches!(action, Tool(_))
                    || (self.locked() && self.toolbar.tools.contains(&EDIT))
                {
                    return Some(action);
                }
            }
            None if !busy && crop && self.target.is_some() => {
                let (dx, dy) = match u16::try_from(key).ok()? {
                    VK_UP => (0, -1),
                    VK_DOWN => (0, 1),
                    VK_LEFT => (-1, 0),
                    VK_RIGHT => (1, 0),
                    _ => return None,
                };
                if !self.locked() {
                    self.lock();
                }
                self.nudge(dx, dy);
            }
            _ => (),
        }
        None
    }
    pub unsafe fn edit(&mut self, m: u32, w: usize, p: Point) -> Option<Action> {
        let a = self.target?;
        let drawing = self.editor.as_ref()?.drawing;
        if let Some(anchor) = self.start {
            if matches!(m, WM_MOUSEMOVE | WM_LBUTTONUP) {
                self.invalidate_lens();
                self.pointer = p;
                let (dx, dy) = (p.0 - anchor.0, p.1 - anchor.1);
                self.nudge(dx, dy);
                self.invalidate_lens();
                self.start = Some((
                    anchor.0 + self.target?.0 - a.0,
                    anchor.1 + self.target?.1 - a.1,
                ));
            }
            if matches!(m, WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE) {
                self.start = None;
                if GetCapture() == self.h {
                    ReleaseCapture();
                }
                if !self.monitor.contains(self.pointer) {
                    self.invalidate_strip();
                    self.invalidate_lens();
                    self.monitor = monitor_at(self.pointer, self.bounds);
                    self.invalidate_strip();
                    self.invalidate_lens();
                }
            }
            return None;
        }
        if m == WM_MOUSEMOVE {
            let strip = self.strip();
            let old = self.slot(strip, self.pointer);
            let next = self.slot(strip, p);
            self.invalidate_lens();
            self.pointer = p;
            self.invalidate_lens();
            if old != next {
                let Area(x, y, w, u) = strip;
                for slot in [old, next].into_iter().flatten() {
                    let left = x - self.bounds.0 + slot as i32 * u;
                    let top = y - self.bounds.1;
                    InvalidateRect(self.h, &box_at(left, top, u, u), 0);
                    InvalidateRect(
                        self.h,
                        &self.tip_rect(left, x - self.bounds.0, top, w, u),
                        0,
                    );
                }
            }
        }
        if matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) && !drawing {
            if let Some(cmd) = self.button(p) {
                return Some(cmd);
            }
            if !a.contains(p) {
                return None;
            }
            if self.editor.as_ref()?.kind == 0 {
                if m == WM_LBUTTONDBLCLK {
                    return Some(Pin);
                }
                SetCapture(self.h);
                self.start = Some(p);
                return None;
            }
        }
        if drawing || matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
            self.editor.as_mut()?.input(m, w, p);
        }
        None
    }
    pub unsafe fn tool(&mut self, id: u32) {
        if id == 6 && self.lens {
            self.toggle_lens();
        }
        if let Some(c) = self.editor.as_mut() {
            if c.kind == id {
                c.kind = 0;
            } else {
                c.command(id);
            }
            self.invalidate_strip();
        }
    }
    fn tip_rect(&self, left: i32, x: i32, y: i32, width: i32, u: i32) -> RECT {
        let tw = (6 * u).min(width);
        let tx = (left + u / 2 - tw / 2).clamp(x, x + width - tw);
        let ty = if y + 2 * u <= self.monitor.1 + self.monitor.3 - self.bounds.1 {
            y + u + 3
        } else {
            y - u + 3
        };
        box_at(tx, ty, tw, u - 6)
    }
    pub(super) unsafe fn paint_editor(&self, dc: HDC) {
        let c = self.editor.as_ref().unwrap();
        let Area(x, y, w, h) = self.target.unwrap();
        let (x, y) = (x - self.bounds.0, y - self.bounds.1);
        if RectVisible(dc, &box_at(x, y, w, h)) != 0 {
            let state = SaveDC(dc);
            SetViewportOrgEx(dc, x, y, null_mut());
            IntersectClipRect(dc, 0, 0, w, h);
            c.render(dc);
            RestoreDC(dc, state);
        }
        let Area(x, y, width, u) = self.strip();
        let (x, y) = (x - self.bounds.0, y - self.bounds.1);
        if RectVisible(dc, &box_at(x, y - u, width, u * 3)) == 0 {
            return;
        }
        let hover = self.button(self.pointer);
        let state = SaveDC(dc);
        SetBkMode(dc, TRANSPARENT as i32);
        panel::block(dc, box_at(x, y, width, u), 0x242221, 0x484443, 14);
        let font = *self
            .toolbar
            .icon_font
            .get_or_init(|| panel::font(self.h, 17, 400, true));
        let old = SelectObject(dc, font);
        let mut tip = None;
        for (i, &(cmd, glyph)) in self.buttons().enumerate() {
            let left = x + i as i32 * u;
            if hover == Some(cmd) && !c.drawing {
                let text = match cmd {
                    Ocr => self.toolbar.ocr_hint.clone(),
                    Cancel => "取消  Esc".into(),
                    Tool(8) if c.kind == 6 => format!(
                        "{}  {}",
                        c.color_hint(),
                        self.toolbar.local.label(keys::Cmd::Shot(cmd), "  ")
                    ),
                    _ => self.toolbar.local.label(keys::Cmd::Shot(cmd), "  "),
                };
                tip = Some((left, text));
            }
            if RectVisible(dc, &box_at(left, y, u, u)) == 0 {
                continue;
            }
            let active = cmd == Tool(c.kind);
            if hover == Some(cmd) || active {
                let bg = if active { 0xb96520 } else { 0x45413e };
                panel::block(dc, box_at(left + 3, y + 3, u - 6, u - 6), bg, bg, 10);
            }
            if matches!(cmd, Tool(2) | Pin | Cancel) {
                fill(dc, Area(left, y + u / 4, 1, u / 2), 0x514e49);
            }
            let color = match cmd {
                Cancel => 0x4764ff,
                Copy => 0x69dc42,
                _ => 0xfff6ee,
            };
            let (cx, cy, r) = (left + u / 2, y + u / 2, u / 5);
            if matches!(cmd, Tool(7) | Ocr) {
                SelectObject(dc, old);
                caption(
                    dc,
                    box_at(left, y, u, u),
                    if cmd == Ocr { "[T]" } else { "①" },
                    color,
                );
                SelectObject(dc, font);
            } else if glyph.is_empty() {
                let save = SaveDC(dc);
                let pen = CreatePen(PS_SOLID, (u / 22).max(1), color);
                SelectObject(dc, pen);
                SelectObject(dc, GetStockObject(NULL_BRUSH));
                match cmd {
                    Tool(2) => {
                        Rectangle(dc, cx - r, cy - r, cx + r, cy + r);
                    }
                    Tool(3 | 8) => {
                        if cmd == Tool(8) {
                            SelectObject(dc, GetStockObject(DC_BRUSH));
                            SetDCBrushColor(dc, c.swatch());
                        }
                        Ellipse(dc, cx - r, cy - r, cx + r, cy + r);
                    }
                    _ => {
                        MoveToEx(dc, cx - r, cy + r, null_mut());
                        LineTo(dc, cx + r, cy - r);
                        if cmd == Tool(4) {
                            LineTo(dc, cx + r, cy);
                            MoveToEx(dc, cx + r, cy - r, null_mut());
                            LineTo(dc, cx, cy - r);
                        }
                    }
                }
                RestoreDC(dc, save);
                DeleteObject(pen);
            } else {
                caption(dc, box_at(left, y, u, u), glyph, color);
            }
        }
        SelectObject(dc, old);
        if let Some((left, text)) = tip {
            let r = self.tip_rect(left, x, y, width, u);
            panel::block(dc, r, PANEL, 0x464341, 10);
            caption(dc, r, &text, 0xffffff);
        }
        RestoreDC(dc, state);
    }
    pub(super) fn hints(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let normal = self.mode().is_none();
        let crop = normal || self.mode() == Some(EDIT);
        let [pointer, lens, copy, save, pin, cycle] = self
            .toolbar
            .help
            .each_ref()
            .map(|(label, key)| (*label, key.as_str()));
        [
            Some(pointer),
            crop.then_some(("微调选区", "← ↑ ↓ →")),
            Some(lens),
            normal.then_some(("按住打开工具栏", self.toolbar.key.0)),
            crop.then_some(copy),
            crop.then_some(save),
            crop.then_some(pin),
            (crop && self.toolbar.tools.contains(&EDIT))
                .then_some(("正方形、圆、直线", "Shift+拖动")),
            (!self.toolbar.tools.is_empty()).then_some(cycle),
        ]
        .into_iter()
        .flatten()
        .filter(|(_, key)| !key.is_empty())
        .chain(
            self.toolbar
                .names()
                .zip(self.toolbar.shortcuts.iter().map(String::as_str))
                .take(if self.monitor.3 >= self.toolbar.px(380) {
                    self.toolbar.mode_count()
                } else {
                    0
                }),
        )
    }

    pub(super) fn help_rect(&self) -> Option<RECT> {
        if self.start.is_some() || self.locked() {
            return None;
        }
        let slot = self.toolbar.hit(self.monitor, self.pointer)?;
        let Area(l, _, w, h) = self.monitor;
        let Area(bx, by, bw, bh) = self.toolbar.area(self.monitor);
        let row = self.toolbar.px(20);
        let (x, width, height) = if slot < self.toolbar.mode_count() {
            let n = self.toolbar.shortcuts[slot].chars().count() as i32;
            let width = (row * 3).max(row + n * row * 2 / 5);
            let center = bx + (2 * slot as i32 + 1) * self.toolbar.step(w);
            (center - width / 2, width, row * 7 / 5)
        } else if slot == self.toolbar.mode_count() {
            let (count, longest) = self.hints().fold((0, 0), |(n, max), (_, key)| {
                (n + 1, max.max(key.chars().count() as i32))
            });
            let width = row * 10 + (longest - 11).max(0) * row * 2 / 5;
            (bx + bw - width, width, row * count + 12)
        } else {
            return None;
        };
        if w < width + 16 || h < height + bh + self.toolbar.px(20) {
            return None;
        }
        let x = x.clamp(l + 8, l + w - width - 8);
        let y = if self.toolbar.bottom {
            by - height - 5
        } else {
            by + bh + 5
        };
        Some(box_at(x - self.bounds.0, y - self.bounds.1, width, height))
    }

    pub(super) unsafe fn paint_help(&self, dc: HDC) {
        let Some(r) = self.help_rect() else { return };
        let row = self.toolbar.px(20);
        render::batch(dc, r, None, || {
            panel::block_alpha(dc, r, 0x241c15, 0x241c15, 12, 228);
            let font = *self
                .toolbar
                .help_font
                .get_or_init(|| panel::font(self.h, 13, 500, false));
            let key_font = *self
                .toolbar
                .key_font
                .get_or_init(|| panel::font(self.h, 12, 400, false));
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            if let Some(slot) = self
                .toolbar
                .hit(self.monitor, self.pointer)
                .filter(|&i| i < self.toolbar.mode_count())
            {
                SelectObject(dc, key_font);
                caption(dc, r, &self.toolbar.shortcuts[slot], 0xffffff);
                SelectObject(dc, old);
                return;
            }
            for (i, (label, key)) in self.hints().enumerate() {
                let y = r.top + 6 + i as i32 * row;
                let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                SetTextColor(dc, 0xffffff);
                render::text(dc, label, box_at(r.left + row / 2, y, row * 5, row), flags);
                SelectObject(dc, key_font);
                SetTextColor(dc, 0xffe4cd);
                render::text(
                    dc,
                    key,
                    box_at(r.left + row * 11 / 2, y, r.right - r.left - row * 6, row),
                    flags | DT_RIGHT,
                );
                SelectObject(dc, font);
            }
            SelectObject(dc, old);
        });
    }
}
