use super::*;
mod controls;
pub use controls::Action;

const BLUE: u32 = 0xff9020;
const PANEL: u32 = 0x292423;
unsafe fn monitor_at((x, y): Point, fallback: Area) -> Area {
    let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(m, &mut info) == 0 {
        return fallback;
    }
    let r = info.rcMonitor;
    Area(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
unsafe fn fill(dc: HDC, Area(x, y, w, h): Area, c: u32) {
    SetDCBrushColor(dc, c);
    FillRect(
        dc,
        &RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        GetStockObject(DC_BRUSH),
    );
}
unsafe fn markers(dc: HDC, Area(x, y, w, h): Area) {
    if w.min(h) >= 24 {
        let old = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(WHITE_PEN));
        SetDCBrushColor(dc, BLUE);
        for a in [0, w / 2, w] {
            for b in [0, h / 2, h] {
                if a == w / 2 && b == h / 2 {
                    continue;
                }
                Ellipse(dc, x + a - 5, y + b - 5, x + a + 6, y + b + 6);
            }
        }
        SelectObject(dc, old);
        SelectObject(dc, pen);
    }
}

struct Toolbar {
    label_font: std::cell::OnceCell<HFONT>,
    key_font: std::cell::OnceCell<HFONT>,
    icon_font: std::cell::OnceCell<HFONT>,
    help_font: std::cell::OnceCell<HFONT>,
    key: (&'static str, u16),
    shortcuts: Vec<String>,
    ocr_hint: String,
    local: keys::Bindings,
    help: [(&'static str, String); 6],
    tools: Vec<usize>,
    selected: usize,
    bottom: bool,
    dpi: i32,
}
impl Drop for Toolbar {
    fn drop(&mut self) {
        for font in [
            &self.label_font,
            &self.key_font,
            &self.icon_font,
            &self.help_font,
        ] {
            if let Some(&f) = font.get() {
                unsafe {
                    DeleteObject(f);
                }
            }
        }
    }
}
impl Toolbar {
    unsafe fn new(cfg: &Settings, dpi: u32, mode: Option<usize>) -> Self {
        let tools: Vec<_> = CAPTURE_TOOLS.into_iter().filter(|&i| cfg.tool(i)).collect();
        use keys::Cmd::{Cycle, Lens, Pointer, Shot};
        let local = keys::Bindings::new(cfg);
        let pointers = [Pointer(0, -1), Pointer(-1, 0), Pointer(0, 1), Pointer(1, 0)]
            .map(|cmd| local.name(cmd))
            .map(|s| if s.is_empty() { "–".into() } else { s })
            .join(" ");
        let hint = |cmd: keys::Cmd| (cmd.title(), local.name(cmd));
        let mut bar = Self {
            help: [
                ("移动指针", pointers),
                hint(Lens),
                hint(Shot(Action::Copy)),
                hint(Shot(Action::Save)),
                hint(Shot(Action::Pin)),
                hint(Cycle),
            ],
            local,
            label_font: Default::default(),
            key_font: Default::default(),
            icon_font: Default::default(),
            help_font: Default::default(),
            key: cfg.toolbar_key(),
            ocr_hint: if tools.contains(&OCR) {
                cfg.command_label(40 + OCR as u32, "  ")
            } else {
                String::new()
            },
            shortcuts: std::iter::once("Screenshot")
                .chain(tools.iter().map(|&i| TOOLS[i].0))
                .map(|name| cfg.shortcut_text(name))
                .collect(),
            tools,
            selected: 0,
            bottom: false,
            dpi: dpi.max(96) as i32,
        };
        bar.selected = bar.slot(mode).unwrap_or(0);
        bar
    }
    fn slot(&self, mode: Option<usize>) -> Option<usize> {
        match mode {
            None => Some(0),
            Some(i) => self
                .tools
                .iter()
                .position(|&v| v == i)
                .map(|index| index + 1),
        }
    }
    fn mode_count(&self) -> usize {
        if self.tools.is_empty() {
            0
        } else {
            self.tools.len() + 1
        }
    }
    fn px(&self, size: i32) -> i32 {
        (size * self.dpi + 48) / 96
    }
    fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        std::iter::once("普通截图")
            .chain(self.tools.iter().map(|&i| TOOLS[i].1))
            .take(self.mode_count())
    }
    fn step(&self, width: i32) -> i32 {
        self.px(40).min(width / (self.mode_count() as i32 * 2 + 3))
    }
    fn area(&self, Area(x, y, w, h): Area) -> Area {
        let slots = self.mode_count() as i32 * 2 + 3;
        let width = slots * self.step(w);
        let height = self.px(32);
        let margin = self.px(10);
        let top = if self.bottom {
            y + h - height - margin
        } else {
            y + margin
        };
        Area(x + (w - width) / 2, top, width, height)
    }
    fn hit(&self, monitor: Area, p: Point) -> Option<usize> {
        let a = self.area(monitor);
        if !a.contains(p) {
            return None;
        }
        Some(((p.0 - a.0) / (2 * self.step(monitor.2))) as usize)
    }
    fn rect(&self, bounds: Area, monitor: Area) -> RECT {
        let Area(x, y, w, h) = self.area(monitor);
        let left = x - bounds.0;
        let top = y - bounds.1;
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }
    unsafe fn paint(&self, h: HWND, dc: HDC, bounds: Area, monitor: Area, p: Point) {
        let r = self.rect(bounds, monitor);
        render::batch(dc, r, None, || {
            let step = self.step(monitor.2);
            let pad = self.px(3);
            let hover = self.hit(monitor, p);
            let opacity = if hover.is_some() { 228 } else { 180 };
            panel::block_alpha(dc, r, 0x241c15, 0x241c15, self.px(14), opacity);
            let font = *self
                .help_font
                .get_or_init(|| panel::font(h, 13, 500, false));
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            for (i, name) in self
                .names()
                .chain(["快捷键", if self.bottom { "↑" } else { "↓" }])
                .enumerate()
            {
                let left = r.left + 2 * i as i32 * step;
                let r = RECT {
                    left: left + pad,
                    right: (left + 2 * step).min(r.right) - pad,
                    top: r.top + pad,
                    bottom: r.bottom - pad,
                };
                let selected = i < self.mode_count() && i == self.selected;
                if selected || hover == Some(i) {
                    let color = if selected { 0xd66816 } else { 0x544333 };
                    panel::block(dc, r, color, color, self.px(9));
                }
                SetTextColor(
                    dc,
                    if i < self.mode_count() {
                        0xffffff
                    } else {
                        0xffe9da
                    },
                );
                let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
                render::text(dc, name, r, flags);
            }
            SelectObject(dc, old);
        });
    }
}
pub struct Overlay {
    editor: Option<draw::Canvas>,
    toolbar: Toolbar,
    pub h: HWND,
    screen: Option<Bitmap>,
    pub bounds: Area,
    windows: Vec<Area>,
    start: Option<Point>,
    pub target: Option<Area>,
    pointer: Point,
    lens: bool,
    pub alt_alone: bool,
    monitor: Area,
}
unsafe extern "system" fn collect(h: HWND, p: isize) -> i32 {
    if IsWindowVisible(h) != 0 && IsIconic(h) == 0 && h != GetShellWindow() {
        let a = rect(h);
        if a.2.min(a.3) >= 100 {
            (*(p as *mut Vec<Area>)).push(a)
        }
    }
    1
}
#[test]
fn capture_controls_leave_source_unchanged() {
    unsafe {
        let mut cfg = Settings::default();
        for i in CAPTURE_TOOLS {
            cfg.0[TOOLS[i].0]["Enabled"] = true.into();
        }
        let bounds = Area(0, 0, 856, 528);
        let source = vec![0x91acb7; (bounds.2 * bounds.3) as usize];
        let h = CreateWindowExW(
            0,
            w!("Static"),
            null(),
            WS_POPUP,
            0,
            0,
            bounds.2,
            bounds.3,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let mut overlay = Overlay {
            h,
            editor: None,
            toolbar: Toolbar::new(&cfg, 96, Some(EDIT)),
            bounds,
            monitor: bounds,
            screen: Bitmap::from_pixels(bounds.2, &source),
            windows: vec![],
            start: None,
            target: Some(Area(405, 180, 340, 190)),
            pointer: (500, 300),
            lens: false,
            alt_alone: false,
        };
        let frame = Bitmap::from_pixels(bounds.2, &source).unwrap();
        overlay.paint(frame.dc);
        if std::env::var_os("DESKQUBE_PREVIEW").is_some() {
            let mut times = vec![];
            for _ in 0..30 {
                let start = Instant::now();
                overlay.paint(frame.dc);
                times.push(start.elapsed());
            }
            times.sort();
            println!("capture UI redraw p50 {:?}, p95 {:?}", times[14], times[28]);
        }
        let pixels = frame.pixels().unwrap();
        let count = |rows: std::ops::Range<usize>, columns: std::ops::Range<usize>| {
            pixels
                .chunks_exact(bounds.2 as usize)
                .enumerate()
                .filter(|(y, _)| rows.contains(y))
                .map(|(_, row)| {
                    row[columns.clone()]
                        .iter()
                        .filter(|&&p| p & 0xffffff == 0xffffff)
                        .count()
                })
                .sum::<usize>()
        };
        let Area(x, y, w, height) = overlay.toolbar.area(bounds);
        assert!(height <= 34 && w <= 610, "idle bar {w}×{height}");
        assert!(count(y as usize..(y + height) as usize, 0..856) > 10);
        assert!(overlay.help_rect().is_none());
        for row in 280..528 {
            let start = row * 856;
            assert_eq!(&pixels[start..start + 320], &source[start..start + 320]);
        }
        let sample = ((y + 3) * bounds.2 + x + 12) as usize;
        assert!(
            (0x33..0xb7).contains(&(pixels[sample] & 255)),
            "background should show through"
        );
        assert_eq!(overlay.screen().pixels().unwrap(), source);
        assert_eq!(overlay.toolbar.ocr_hint, "提取文字  Ctrl+E");
        cfg.0["Ocr"]["HotKeyData"] = 0x3004b.into();
        assert_eq!(
            Toolbar::new(&cfg, 96, None).ocr_hint,
            "提取文字  Ctrl+Shift+K"
        );
        cfg.0["Ocr"]["HotKeyData"] = 0.into();
        assert_eq!(Toolbar::new(&cfg, 96, None).ocr_hint, "提取文字");
        if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
            let _graphics = GraphicsRuntime::start().unwrap();
            let path = std::path::PathBuf::from(folder).join("DeskQube-capture.png");
            assert!(frame.save(path.to_str().unwrap()));
        }
        let hint_height = |o: &Overlay| {
            let r = o.help_rect().unwrap();
            r.bottom - r.top
        };
        let help = (x + w - 80, y + height / 2);
        overlay.update(help, false);
        assert!(overlay.choose(help));
        assert_eq!(overlay.mode(), Some(EDIT));
        overlay.paint(frame.dc);
        if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
            let _graphics = GraphicsRuntime::start().unwrap();
            let path = std::path::PathBuf::from(folder).join("DeskQube-capture-help.png");
            assert!(frame.save(path.to_str().unwrap()));
        }
        let edited_height = hint_height(&overlay);
        assert!(overlay.mode_hotkey(Some(PICK)).is_none());
        assert!(hint_height(&overlay) < edited_height);
        assert!(overlay.mode_hotkey(None).is_none());
        assert!(hint_height(&overlay) > edited_height);
        overlay.update((x + 40, y + height / 2), false);
        assert!(hint_height(&overlay) < edited_height);
        overlay.cycle();
        assert_eq!(overlay.mode(), Some(EDIT));
        assert!(overlay.choose((x + w - 20, y + height / 2)));
        assert!(overlay.help_rect().is_none());
        let bar = overlay.toolbar.area(bounds);
        assert!(bar.1 > bounds.3 / 2);
        overlay.update((help.0, bar.1 + height / 2), false);
        assert!(overlay.help_rect().unwrap().bottom <= bar.1);
        overlay.update((500, 300), false);
        assert!(overlay.help_rect().is_none());
        overlay.mode_hotkey(None);
        // A popup must disappear even if only its previous footprint is repainted.
        overlay.update((help.0, bar.1 + height / 2), false);
        overlay.paint(frame.dc);
        let popup = overlay.help_rect().unwrap();
        overlay.update((500, 300), false);
        let saved = SaveDC(frame.dc);
        IntersectClipRect(frame.dc, popup.left, popup.top, popup.right, popup.bottom);
        overlay.paint(frame.dc);
        RestoreDC(frame.dc, saved);
        let cleared = frame.pixels().unwrap();
        for row in popup.top..popup.bottom {
            let range =
                (row * bounds.2 + popup.left) as usize..(row * bounds.2 + popup.right) as usize;
            assert_eq!(cleared[range.clone()], source[range]);
        }
        // Check DPI scaling and negative virtual desktop coordinates without moving a real window.
        for (dpi, width, height) in [(96, 480, 320), (144, 1280, 720), (192, 1920, 1080)] {
            overlay.monitor = Area(-width, -height, width, height);
            overlay.bounds = Area(-width, -height, width * 2, height * 2);
            overlay.toolbar = Toolbar::new(&cfg, dpi, None);
            for bottom in [false, true] {
                overlay.toolbar.bottom = bottom;
                let Area(x, y, w, h) = overlay.toolbar.area(overlay.monitor);
                assert!(x >= -width && x + w <= 0 && y >= -height && y + h <= 0);
                let step = overlay.toolbar.step(width);
                for slot in 0..=overlay.toolbar.mode_count() {
                    overlay.pointer = (x + (2 * slot as i32 + 1) * step, y + h / 2);
                    assert_eq!(
                        overlay.toolbar.hit(overlay.monitor, overlay.pointer),
                        Some(slot)
                    );
                    let r = overlay.help_rect().unwrap();
                    assert!(r.left >= 0 && r.top >= 0 && r.right <= width && r.bottom <= height);
                }
            }
        }
        overlay.bounds = bounds;
        overlay.monitor = bounds;
        overlay.toolbar = Toolbar::new(&Settings::default(), 96, None);
        assert_eq!(overlay.toolbar.mode_count(), 0);
        let Area(x, y, w, height) = overlay.toolbar.area(bounds);
        assert!(w <= 120 && overlay.choose((x + 10, y + 10)));
        assert!(overlay.help_rect().is_some() && overlay.mode().is_none());
        assert!(!overlay.choose((x + w, y + height)));
        overlay.toolbar = Toolbar::new(&cfg, 96, None);
        overlay.pointer = (500, 300);
        // Repainting only the invalid rectangles must give the exact same frame as a full draw.
        overlay.start = Some((18, 25));
        overlay.target = Some(Area(18, 25, 801, 472));
        overlay.paint(frame.dc);
        let reference = Bitmap::from_pixels(bounds.2, &source).unwrap();
        let region = CreateRectRgn(0, 0, 0, 0);
        let strip = CreateRectRgn(0, 0, 0, 0);
        let repaint = |o: &mut Overlay, dst: HDC, p| {
            let old = o.target;
            o.update(p, false);
            SetRectRgn(region, 0, 0, 0, 0);
            for a in [old, o.target].into_iter().flatten() {
                o.frame_regions(a, |r| {
                    SetRectRgn(strip, r.left, r.top, r.right, r.bottom);
                    CombineRgn(region, region, strip, RGN_OR);
                });
            }
            SelectClipRgn(dst, region);
            o.paint(dst);
            SelectClipRgn(dst, null_mut());
        };
        for p in [(834, 502), (180, 94), (19, 26), (855, 527)] {
            repaint(&mut overlay, frame.dc, p);
            let center = PtInRegion(region, 420, 260);
            overlay.paint(reference.dc);
            assert!(
                frame.pixels().unwrap() == reference.pixels().unwrap(),
                "drag to {p:?}"
            );
            if p == (834, 502) {
                assert_eq!(center, 0);
            }
        }
        assert_eq!(overlay.output().map(|b| (b.w, b.h)), Some((837, 502)));
        overlay.target = Some(bounds);
        overlay.lock();
        assert!(matches!(overlay.mode_hotkey(Some(OCR)), Some(Action::Ocr)));
        assert!(matches!(
            overlay.mode_hotkey(Some(EDIT)),
            Some(Action::Tool(1))
        ));
        overlay.editor.as_mut().unwrap().drawing = true;
        assert!(overlay.mode_hotkey(Some(OCR)).is_none());
        overlay.editor.as_mut().unwrap().drawing = false;
        assert!(overlay.shortcut(VK_O.into(), false).is_none());
        cfg.0["LocalKeys"]["Copy"] = 0x3004b.into();
        cfg.0["LocalKeys"]["Rectangle"] = 0x2004c.into();
        cfg.0["LocalKeys"]["SaveAs"] = 0.into();
        overlay.toolbar = Toolbar::new(&cfg, 96, None);
        assert!(overlay.shortcut(0x20043, false).is_none());
        assert!(overlay.shortcut(0x20053, false).is_none());
        assert_eq!(overlay.shortcut(0x3004b, false), Some(Action::Copy));
        assert_eq!(overlay.shortcut(0x2004c, false), Some(Action::Tool(2)));
        assert!(overlay.shortcut(0x2004c, true).is_none());
        assert!(overlay.shortcut(VK_1.into(), false).is_none());
        assert!(overlay.hints().any(|v| v == ("复制", "Ctrl+Shift+K")));
        assert!(!overlay.hints().any(|v| v.0 == "另存为"));
        overlay.frame_regions(bounds, |r| {
            assert!(r.left <= 0 && r.top <= 0 && r.right >= bounds.2 && r.bottom >= bounds.3);
        });
        let edited = overlay.output().unwrap();
        assert_ne!(edited.dc, overlay.screen().dc);
        overlay.editor = None;
        overlay.start = Some((18, 25));
        if std::env::var_os("DESKQUBE_PREVIEW").is_some() {
            overlay.bounds = Area(0, 0, 3840, 2160);
            overlay.monitor = overlay.bounds;
            overlay.screen = Some(Bitmap::section(3840, 2160, null_mut()).unwrap().0);
            let dst = Bitmap::section(3840, 2160, null_mut()).unwrap().0;
            let mut times = Vec::new();
            for i in 0..41 {
                let start = Instant::now();
                repaint(&mut overlay, dst.dc, (3710 + i, 2010 + i));
                GdiFlush();
                times.push(start.elapsed());
            }
            times.sort();
            println!("4K selection drag p50 {:?}, p95 {:?}", times[20], times[38]);
        }
        DeleteObject(strip);
        DeleteObject(region);
        overlay.target = Some(overlay.bounds);
        let screen = overlay.screen().dc;
        let pin = overlay.finish().unwrap();
        assert_eq!(
            pin.dc, screen,
            "a full unedited capture should reuse the bitmap"
        );
        assert_eq!(IsWindow(h), 0);
        assert_ne!(GetPixel(pin.dc, 0, 0), CLR_INVALID);
    }
}
impl Overlay {
    pub fn screen(&self) -> &Bitmap {
        self.screen
            .as_ref()
            .expect("screen is only taken on finish")
    }

    pub unsafe fn finish(mut self) -> Option<Bitmap> {
        if !self.locked() && self.target == Some(self.bounds) {
            return self.screen.take();
        }
        self.output()
    }

    pub fn mode(&self) -> Option<usize> {
        self.toolbar
            .selected
            .checked_sub(1)
            .map(|i| self.toolbar.tools[i])
    }
    unsafe fn invalidate_controls(&self) {
        InvalidateRect(self.h, &self.toolbar.rect(self.bounds, self.monitor), 0);
        if let Some(r) = self.help_rect() {
            InvalidateRect(self.h, &r, 0);
        }
    }
    unsafe fn select_slot(&mut self, slot: usize, p: Point) {
        if self.start.is_some() || self.locked() {
            return;
        }
        self.invalidate_controls();
        self.toolbar.selected = slot;
        self.update(p, false);
        self.invalidate_controls();
        SetTimer(self.h, 6, 30_000, None);
    }
    pub unsafe fn mode_hotkey(&mut self, mode: Option<usize>) -> Option<Action> {
        let slot = self.toolbar.slot(mode)?;
        if let Some(editor) = &self.editor {
            if self.start.is_some() || editor.drawing {
                return None;
            }
            return match mode {
                Some(OCR) => Some(Action::Ocr),
                Some(EDIT) if editor.kind != 1 => Some(Action::Tool(1)),
                _ => None,
            };
        }
        self.select_slot(slot, self.pointer);
        None
    }
    pub unsafe fn choose(&mut self, p: Point) -> bool {
        if self.start.is_some() {
            return false;
        }
        let Some(slot) = self.toolbar.hit(self.monitor, p) else {
            return false;
        };
        if slot > self.toolbar.mode_count() {
            self.invalidate_controls();
            self.toolbar.bottom = !self.toolbar.bottom;
            self.update(p, false);
            self.invalidate_controls();
            self.invalidate_lens();
        } else if slot < self.toolbar.mode_count() {
            self.select_slot(slot, p);
        } else {
            self.update(p, false);
        }
        true
    }
    pub unsafe fn cycle(&mut self) {
        if !self.toolbar.tools.is_empty() {
            self.select_slot(
                (self.toolbar.selected + 1) % (self.toolbar.tools.len() + 1),
                self.pointer,
            );
        }
    }
    fn lens_origin(&self) -> Point {
        let Area(l, t, w, h) = self.monitor;
        let (x, y) = self.pointer;
        let place = |a: i32, start: i32, length: i32, size: i32| {
            let p = if a + 24 + size <= start + length {
                a + 24
            } else {
                a - 24 - size
            };
            p.max(start + 1)
        };
        (
            place(x, l, w, 170) - self.bounds.0,
            place(y, t, h, 220) - self.bounds.1,
        )
    }
    unsafe fn invalidate_lens(&self) {
        if self.lens && !self.h.is_null() {
            let (x, y) = self.lens_origin();
            InvalidateRect(
                self.h,
                &RECT {
                    left: x - 1,
                    top: y - 1,
                    right: x + 169,
                    bottom: y + 217,
                },
                0,
            );
        }
    }
    pub unsafe fn toggle_lens(&mut self) {
        if !self.lens && self.editor.as_ref().is_some_and(draw::Canvas::masked) {
            return;
        }
        self.invalidate_lens();
        self.lens = !self.lens;
        self.invalidate_lens();
    }
    unsafe fn paint_lens(&self, dc: HDC) {
        let (x, y) = self.lens_origin();
        let (cx, cy) = self.pointer;
        fill(dc, Area(x, y, 168, 216), PANEL);
        let c = self
            .screen()
            .magnify(dc, (x, y), (cx - self.bounds.0, cy - self.bounds.1));
        for d in [0, 89] {
            fill(dc, Area(x + d, y + 84, 79, 1), BLUE);
            fill(dc, Area(x + 84, y + d, 1, 79), BLUE);
        }
        outline(dc, Area(x + 79, y + 79, 10, 10), 0xffffff);
        outline(dc, Area(x - 1, y - 1, 170, 170), 0xffffff);
        label(dc, x + 8, y + 173, &format!("X {cx}   Y {cy}"));
        fill(dc, Area(x + 8, y + 195, 13, 13), c);
        outline(dc, Area(x + 8, y + 195, 13, 13), 0xffffff);
        label(
            dc,
            x + 28,
            y + 193,
            &format!(
                "#{:02X}{:02X}{:02X}    8×",
                c & 255,
                (c >> 8) & 255,
                (c >> 16) & 255
            ),
        );
    }
    fn thickness(&self) -> i32 {
        let dpi = unsafe { GetDpiForWindow(self.h) }.max(96);
        ((3 * dpi + 48) / 96) as i32
    }
    pub unsafe fn cancel_drag(&mut self) {
        self.start = None;
        InvalidateRect(self.h, null(), 0);
    }
    pub unsafe fn begin(cfg: &Settings, mode: Option<usize>) -> Option<Self> {
        let bounds = desktop();
        let mut windows = Vec::new();
        EnumWindows(Some(collect), &mut windows as *mut _ as isize);
        let screen = Bitmap::capture(bounds)?;
        let h = popup(bounds, true, 0)?;
        let pt = cursor();
        let target = if mode == Some(PICK) {
            None
        } else {
            select(pt, pt, &windows).and_then(|r| r.clip(bounds))
        };
        Some(Self {
            editor: None,
            toolbar: Toolbar::new(cfg, GetDpiForWindow(h), mode),
            monitor: monitor_at(pt, bounds),
            pointer: pt,
            lens: true,
            alt_alone: false,
            h,
            screen: Some(screen),
            bounds,
            windows,
            start: None,
            target,
        })
    }
    pub unsafe fn update(&mut self, p: Point, down: bool) {
        if self.pointer != p {
            let moved_monitor = !self.monitor.contains(p);
            let changed = self.start.is_none()
                && (moved_monitor
                    || self.toolbar.hit(self.monitor, self.pointer)
                        != self.toolbar.hit(self.monitor, p));
            if changed {
                self.invalidate_controls();
            }
            self.invalidate_lens();
            self.pointer = p;
            if moved_monitor {
                self.monitor = monitor_at(p, self.bounds);
            }
            if changed {
                self.invalidate_controls();
            }
            self.invalidate_lens();
        }
        if down {
            self.invalidate_controls();
            SetCapture(self.h);
            self.start = Some(p)
        }
        let next = if self.mode() == Some(PICK)
            || (self.start.is_none() && self.toolbar.hit(self.monitor, p).is_some())
        {
            None
        } else {
            select(self.start.unwrap_or(p), p, &self.windows).and_then(|r| r.clip(self.bounds))
        };
        if self.target != next {
            for a in [self.target, next].into_iter().flatten() {
                self.invalidate_target(a);
            }
            self.target = next;
        }
    }
    fn target_rect(&self, Area(x, y, w, h): Area, margin: i32) -> RECT {
        let left = x - self.bounds.0;
        let top = y - self.bounds.1;
        RECT {
            left: (left - margin).min(self.bounds.2 - 135),
            top: top - margin - 24,
            right: left + w.max(180) + margin,
            bottom: top + h + margin + 26,
        }
    }
    unsafe fn invalidate_target(&self, a: Area) {
        if !self.h.is_null() {
            self.frame_regions(a, |r| {
                InvalidateRect(self.h, &r, 0);
            });
        }
    }

    fn frame_regions(&self, a: Area, mut visit: impl FnMut(RECT)) {
        let margin = self.thickness() + 6;
        let outer = self.target_rect(a, margin);
        // Only the frame, handles and size label move. Annotations can cover the entire crop.
        let left = a.0 - self.bounds.0 + margin;
        let right = a.0 - self.bounds.0 + a.2 - margin;
        let top = a.1 - self.bounds.1 + margin + 24;
        let bottom = a.1 - self.bounds.1 + a.3 - margin;
        if self.locked() || left >= right || top >= bottom {
            return visit(outer);
        }
        visit(RECT {
            bottom: top,
            ..outer
        });
        visit(RECT {
            top: bottom,
            ..outer
        });
        visit(RECT {
            top,
            bottom,
            right: left,
            ..outer
        });
        visit(RECT {
            top,
            bottom,
            left: right,
            ..outer
        });
    }

    pub unsafe fn paint(&self, dc: HDC) {
        let Area(l, t, w, h) = self.bounds;
        self.screen().draw(dc, Area(0, 0, w, h));
        let state = SaveDC(dc);
        let font = *self
            .toolbar
            .label_font
            .get_or_init(|| CreateFontW(-14, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI")));
        SelectObject(dc, font);
        let thickness = self.thickness();
        if let Some(Area(x, y, w, h)) = self
            .target
            .filter(|a| RectVisible(dc, &self.target_rect(*a, thickness + 6)) != 0)
        {
            let x = x - l;
            let y = y - t;
            let margin = thickness + 1;
            // Paint outside the crop, moving the frame inward only at screen edges.
            let left = (x - margin).max(0);
            let top = (y - margin).max(0);
            let right = (x + w + margin).min(self.bounds.2);
            let bottom = (y + h + margin).min(self.bounds.3);
            let layers = margin
                .min((right - left + 1) / 2)
                .min((bottom - top + 1) / 2);
            for d in 0..layers {
                outline(
                    dc,
                    Area(
                        left + d,
                        top + d,
                        right - left - 2 * d,
                        bottom - top - 2 * d,
                    ),
                    if d == 0 { 0x402010 } else { 0xff9020 },
                );
            }
            markers(dc, Area(x, y, w, h));
            let label_y = if y >= margin + 24 {
                y - margin - 24
            } else if bottom + 25 <= self.bounds.3 {
                bottom + 2
            } else {
                (y + 6).max(0)
            };
            let label_x = x.min((self.bounds.2 - 135).max(0));
            label(dc, label_x, label_y, &format!("  {w} × {h} px  "));
        }
        if self.editor.is_some() {
            self.paint_editor(dc);
        } else if self.start.is_none() {
            self.toolbar
                .paint(self.h, dc, self.bounds, self.monitor, self.pointer);
            self.paint_help(dc);
        }
        if self.lens
            && (self.locked()
                || self.start.is_some()
                || self.toolbar.hit(self.monitor, self.pointer).is_none())
        {
            self.paint_lens(dc);
        }
        RestoreDC(dc, state);
    }
}
pub struct Pin {
    pub h: HWND,
    pub bmp: Bitmap,
    zoom: i32,
    compact: Option<Point>,
    drag: Option<Point>,
}
impl Pin {
    pub unsafe fn new(bmp: Bitmap, x: i32, y: i32) -> Option<Self> {
        let h = popup(Area(x, y, bmp.w, bmp.h), false, 0)?;
        Some(Self {
            h,
            bmp,
            zoom: 100,
            compact: None,
            drag: None,
        })
    }
    fn scaled(&self) -> Point {
        Area(0, 0, self.bmp.w, self.bmp.h).scaled(self.zoom)
    }
    pub unsafe fn set_topmost(&self, top: bool) {
        SetWindowPos(
            self.h,
            if top { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }
    unsafe fn resize(&self) {
        let (w, h) = if self.compact.is_some() {
            (50, 50)
        } else {
            self.scaled()
        };
        SetWindowPos(
            self.h,
            null_mut(),
            0,
            0,
            w,
            h,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(self.h, null(), 0);
    }
    pub unsafe fn paint(&self, dc: HDC) {
        let (w, h) = self.scaled();
        if let Some((x, y)) = self.compact {
            PatBlt(dc, 0, 0, 50, 50, BLACKNESS);
            self.bmp.draw(dc, Area(25 - x, 25 - y, w, h));
            outline(dc, Area(0, 0, 50, 50), 0xffffff);
        } else {
            self.bmp.draw(dc, Area(0, 0, w, h));
            if w.min(h) > 24 {
                PatBlt(dc, 0, 0, 48, 2, WHITENESS);
                PatBlt(dc, 0, 0, 2, 48, WHITENESS);
            }
        }
    }
    pub unsafe fn input(&mut self, msg: u32, w: usize, p: Point) {
        match msg {
            WM_LBUTTONDBLCLK => {
                let Area(x, y, _, _) = rect(self.h);
                let (dx, dy) = if let Some((a, b)) = self.compact.take() {
                    (25 - a, 25 - b)
                } else {
                    let (a, b) = (p.0 - x, p.1 - y);
                    self.compact = Some((a, b));
                    (a - 25, b - 25)
                };
                SetWindowPos(
                    self.h,
                    null_mut(),
                    x + dx,
                    y + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER,
                );
                self.resize();
            }
            WM_MOUSEWHEEL if w & 8 != 0 && self.compact.is_none() => {
                let delta = (w >> 16) as i16 as i32;
                self.zoom =
                    (self.zoom + delta.signum() * (delta.abs() / 120).max(1) * 10).clamp(10, 500);
                self.resize();
            }
            _ => drag_window(self.h, &mut self.drag, msg, w, p),
        }
    }
    pub unsafe fn action(&mut self, cmd: u32) -> bool {
        match cmd {
            30 => return true,
            31 | 32 => {
                if !self.bmp.copy(self.h) {
                    warn("未能复制图片，贴片已保留。请稍后重试。")
                } else {
                    return cmd == 32;
                }
            }
            33 => {
                if let Some(path) = file(self.h, true) {
                    if !self.bmp.save(&path) {
                        warn("保存失败，请检查文件名和写入权限。")
                    }
                }
            }
            34..=37 => {
                if cmd == 34 {
                    self.zoom = 100
                } else if !self.bmp.transform(
                    [Rotate90FlipNone, RotateNoneFlipX, RotateNoneFlipY][(cmd - 35) as usize],
                ) {
                    warn("变换失败");
                    return false;
                }
                self.compact = None;
                self.resize();
            }
            _ => (),
        }
        false
    }
}
impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.h);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        render::release();
        unsafe {
            KillTimer(self.h, 6);
            if GetCapture() == self.h {
                ReleaseCapture();
            }
            DestroyWindow(self.h);
        }
    }
}
