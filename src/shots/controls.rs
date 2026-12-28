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
    (Tool(15), "\u{e712}"),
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
    pub(super) fn quick(&self) -> bool {
        self.toolbar.quick != QuickEdit::Off
    }
    fn busy(&self) -> bool {
        self.start.is_some() || self.editor.as_ref().is_some_and(|c| c.drawing)
    }
    fn buttons(&self) -> impl Iterator<Item = &'static (Action, &'static str)> + '_ {
        let quick = self.quick();
        let tools = quick || self.toolbar.slot(Some(EDIT)).is_some();
        let ocr = self.toolbar.slot(Some(OCR)).is_some();
        BUTTONS.iter().filter(move |(cmd, _)| {
            if quick {
                if !self.locked() && !matches!(cmd, Tool(1..=7 | 14 | 15)) {
                    return false;
                }
                if !self.toolbar.more {
                    return matches!(cmd, Tool(1..=4 | 6 | 8 | 10 | 15));
                }
            }
            match cmd {
                Tool(15) => quick,
                Tool(_) => tools,
                Ocr => ocr,
                _ => true,
            }
        })
    }
    pub(super) fn strip(&self) -> Area {
        let Area(l, t, mw, mh) = self.monitor;
        let Area(x, y, w, h) = if self.quick() && !self.locked() && self.start.is_none() {
            Area(l, t + mh, mw, 0)
        } else {
            self.target.unwrap_or(Area(l, t + mh, mw, 0))
        };
        let count = self.buttons().count() as i32 + if self.quick() { 3 } else { 0 };
        let unit = self
            .toolbar
            .px(if self.quick() { 36 } else { 42 })
            .min((mw - 16) / count)
            .max(1);
        let width = unit * count;
        let left = if self.quick() {
            x + (w - width) / 2
        } else {
            x + w - width
        }
        .clamp(l + 8, (l + mw - width - 8).max(l + 8));
        let top = if y + h + unit + 14 <= t + mh {
            y + h + 10
        } else if y - unit - 10 >= t {
            y - unit - 10
        } else {
            t + mh - unit - 8
        };
        Area(left, top, width, unit)
    }
    pub(super) fn slot(a: Area, p: Point) -> Option<usize> {
        if !a.contains(p) {
            return None;
        }
        Some(((p.0 - a.0) / a.3) as usize)
    }
    fn button(&self, strip: Area, p: Point) -> Option<Action> {
        self.buttons().nth(Self::slot(strip, p)?).map(|v| v.0)
    }
    pub fn locked(&self) -> bool {
        self.editor.is_some()
    }
    pub fn wants_editor(&self) -> bool {
        self.mode() == Some(EDIT) || (self.mode().is_none() && self.quick())
    }
    pub fn is_toolbar_key(&self, vk: u16) -> bool {
        vk == self.toolbar.key.1 && self.mode().is_none() && (!self.locked() || self.quick())
    }
    pub unsafe fn suspend_hold(&mut self) {
        if self.toolbar.hints.fixed || self.toolbar.hints.cycle_key.is_some() {
            self.stop_hints();
            self.update(self.pointer, false);
            self.invalidate_controls();
        }
        if self.quick() {
            if self.locked() {
                self.toolbar.quick = QuickEdit::Paused;
                self.invalidate_strip();
            } else {
                self.toolbar_key(self.toolbar.key.1, false);
            }
        }
    }
    pub unsafe fn toolbar_key(&mut self, vk: u16, down: bool) -> Option<Action> {
        if !self.is_toolbar_key(vk) || down == (self.toolbar.quick == QuickEdit::Held) {
            return None;
        }
        if self.locked() {
            self.toolbar.quick = if down {
                QuickEdit::Held
            } else if self.busy() {
                QuickEdit::FinishStroke
            } else {
                QuickEdit::Paused
            };
            self.invalidate_strip();
            return (self.toolbar.quick == QuickEdit::Paused).then_some(Pin);
        }
        if down {
            self.toolbar.more = false;
            self.invalidate_controls();
            self.stop_hints();
            if self.lens {
                self.toggle_lens()
            }
            self.toolbar.tool = 4;
            self.toolbar.quick = QuickEdit::Held;
            self.invalidate_strip();
        } else {
            self.invalidate_strip();
            self.toolbar.quick = QuickEdit::Off;
            self.track_hints();
            self.invalidate_controls();
        }
        None
    }
    pub unsafe fn lock(&mut self) {
        let Some(a) = self.target else { return };
        self.invalidate_controls();
        self.invalidate_lens();
        if self.quick() {
            self.invalidate_strip();
        }
        self.stop_hints();
        self.start = None;
        let mut editor = draw::Canvas::embedded(self.h, a);
        if self.quick() {
            editor.kind = self.toolbar.tool;
        } else if self.mode() == Some(EDIT) {
            editor.kind = 1
        }
        self.editor = Some(editor);
        self.lens = false;
        KillTimer(self.h, 6);
        self.invalidate_strip();
    }
    pub(super) unsafe fn preview_button(&mut self, p: Point) -> bool {
        if !self.quick() {
            return false;
        }
        let strip = self.strip();
        if let Some(Tool(id)) = self.button(strip, p) {
            if id == 15 {
                self.invalidate_strip_at(strip);
                self.toolbar.more = !self.toolbar.more;
            } else {
                self.toolbar.tool = id;
            }
            self.invalidate_strip();
        }
        strip.contains(p)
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
        if self.source_pin.is_some() {
            return;
        }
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
    pub(super) unsafe fn invalidate_strip(&self) {
        self.invalidate_strip_at(self.strip());
    }
    pub(super) unsafe fn invalidate_strip_at(&self, Area(x, y, w, u): Area) {
        InvalidateRect(
            self.h,
            &box_at(x - self.bounds.0, y - self.bounds.1 - u, w, u * 3),
            0,
        );
    }
    pub unsafe fn shortcut(&mut self, key: u32, repeat: bool) -> Option<Action> {
        use keys::Cmd;
        let busy = self.busy();
        let crop = matches!(self.mode(), None | Some(EDIT));
        let find = |key| self.toolbar.local.find(keys::Scope::Capture, key);
        let cmd = find(key).or_else(|| {
            if self.toolbar.quick != QuickEdit::Held {
                return None;
            }
            let modifier = match self.toolbar.key.1 {
                VK_SHIFT => 0x10000,
                VK_CONTROL => 0x20000,
                _ => return None,
            };
            find(key & !modifier).filter(|cmd| matches!(cmd, Cmd::Shot(_)))
        });
        match cmd {
            Some(Cmd::Pointer(dx, dy)) => {
                let (x, y) = self.pointer;
                SetCursorPos(x + dx, y + dy);
            }
            Some(Cmd::Lens) if !repeat => self.toggle_lens(),
            Some(Cmd::Cycle) if !repeat && !self.locked() && !busy => self.hold_modes(key),
            Some(Cmd::Shot(action)) if !repeat && !busy && crop => {
                if !matches!(action, Tool(_))
                    || (self.locked() && (self.quick() || self.toolbar.slot(Some(EDIT)).is_some()))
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
        let action = self.edit_input(m, w, p);
        if self.toolbar.quick == QuickEdit::FinishStroke && !self.busy() {
            self.toolbar.quick = QuickEdit::Paused;
            self.invalidate_strip();
            return (m == WM_LBUTTONUP).then_some(Pin);
        }
        action
    }
    unsafe fn edit_input(&mut self, m: u32, w: usize, p: Point) -> Option<Action> {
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
            let old = Self::slot(strip, self.pointer);
            let next = Self::slot(strip, p);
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
            let strip = self.strip();
            if strip.contains(p) {
                return self.button(strip, p);
            }
            if !a.contains(p) {
                return None;
            }
            if self.editor.as_ref()?.kind == 0 {
                if self.source_pin.is_some() {
                    return None;
                }
                if m == WM_LBUTTONDBLCLK {
                    return Some(Pin);
                }
                SetCapture(self.h);
                self.start = Some(p);
                return None;
            }
        }
        if drawing || matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
            let editor = self.editor.as_mut()?;
            let w = if self.toolbar.quick == QuickEdit::Held && self.toolbar.key.1 == VK_SHIFT {
                w & !4 // Shift is the toolbar key, not a shape constraint.
            } else {
                w
            };
            editor.input(m, w, p);
            // The text dialog can receive the key-up while it owns the keyboard.
            if editor.kind == 5
                && self.toolbar.quick == QuickEdit::Held
                && GetKeyState(self.toolbar.key.1 as i32) >= 0
            {
                return self.toolbar_key(self.toolbar.key.1, false);
            }
        }
        None
    }
    pub unsafe fn tool(&mut self, id: u32) {
        if id == 15 {
            self.invalidate_strip();
            self.toolbar.more = !self.toolbar.more;
            if self.source_pin.is_some() && !self.pin_region() {
                self.toolbar.more = !self.toolbar.more;
            }
            self.invalidate_strip();
            return;
        }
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
        self.paint_strip(dc);
    }
    pub(super) unsafe fn paint_strip(&self, dc: HDC) {
        let editor = self.editor.as_ref();
        let kind = editor.map_or(self.toolbar.tool, |c| c.kind);
        let strip @ Area(x, y, width, u) = self.strip();
        let (x, y) = (x - self.bounds.0, y - self.bounds.1);
        if RectVisible(dc, &box_at(x, y - u, width, u * 3)) == 0 {
            return;
        }
        let hover = self.button(strip, self.pointer);
        let state = SaveDC(dc);
        SetBkMode(dc, TRANSPARENT as i32);
        panel::block(dc, box_at(x, y, width, u), PANEL, EDGE, self.toolbar.px(18));
        let font = *self
            .toolbar
            .icon_font
            .get_or_init(|| panel::font(self.h, 17, 400, true));
        let old = SelectObject(dc, font);
        let mut tip = None;
        for (i, &(cmd, glyph)) in self.buttons().enumerate() {
            let left = x + i as i32 * u;
            if hover == Some(cmd) && editor.is_some_and(|c| !c.drawing) && self.source_pin.is_none()
            {
                let text = match cmd {
                    Ocr => self.toolbar.ocr_hint.clone(),
                    Cancel => "取消  Esc".into(),
                    Tool(15) => if self.toolbar.more {
                        "收起"
                    } else {
                        "更多工具"
                    }
                    .into(),
                    Tool(8) if kind == 6 => format!(
                        "{}  {}",
                        editor.unwrap().color_hint(),
                        self.toolbar.local.label(keys::Cmd::Shot(cmd), "  ")
                    ),
                    _ => self.toolbar.local.label(keys::Cmd::Shot(cmd), "  "),
                };
                tip = Some((left, text));
            }
            if RectVisible(dc, &box_at(left, y, u, u)) == 0 {
                continue;
            }
            let active = cmd == Tool(kind) || (cmd == Tool(15) && self.toolbar.more);
            if hover == Some(cmd) || active {
                let bg = if active { ACTIVE } else { HOVER };
                let pad = self.toolbar.px(4).min(u / 4);
                panel::block(
                    dc,
                    box_at(left + pad, y + pad, u - 2 * pad, u - 2 * pad),
                    bg,
                    bg,
                    self.toolbar.px(12),
                );
            }
            if matches!(cmd, Tool(2) | Pin | Cancel) {
                fill(dc, Area(left, y + u / 4, 1, u / 2), DIVIDER);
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
                            SetDCBrushColor(dc, editor.map_or(0x3535ff, |c| c.swatch()));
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
        if self.quick() && RectVisible(dc, &box_at(x + width - u * 3, y, 3 * u, u)) != 0 {
            let left = x + width - u * 3;
            fill(dc, Area(left, y + u / 4, 1, u / 2), DIVIDER);
            SelectObject(dc, self.toolbar.label(self.h));
            caption(
                dc,
                box_at(left, y, 3 * u, u),
                &if !self.locked() {
                    "框选后标注".into()
                } else if self.toolbar.quick != QuickEdit::Paused {
                    format!("松开 {} 贴图", self.toolbar.key.0)
                } else {
                    format!("按 {} 贴图", self.toolbar.key.0)
                },
                0xffeee0,
            );
            SelectObject(dc, old);
        }
        if let Some((left, text)) = tip {
            let r = self.tip_rect(left, x, y, width, u);
            panel::block(dc, r, PANEL, EDGE, self.toolbar.px(12));
            caption(dc, r, &text, 0xffffff);
        }
        RestoreDC(dc, state);
    }
}
