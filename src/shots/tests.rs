use super::*;

pub(super) unsafe fn sample(cfg: &Settings, bounds: Area) -> Overlay {
    let h = CreateWindowExW(
        0,
        w!("STATIC"),
        null(),
        WS_POPUP,
        bounds.0,
        bounds.1,
        bounds.2,
        bounds.3,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    assert!(!h.is_null());
    Overlay {
        source_pin: None,
        h,
        editor: None,
        toolbar: Toolbar::new(cfg, 96, None),
        bounds,
        monitor: bounds,
        screen: Some(Bitmap::section(bounds.2, bounds.3, null_mut()).unwrap().0),
        windows: vec![bounds],
        start: None,
        target: Some(bounds),
        pointer: (400, 200),
        lens: false,
        alt_alone: false,
    }
}
pub(super) fn enabled() -> Settings {
    let mut cfg = Settings::default();
    for i in CAPTURE_TOOLS {
        cfg.0[TOOLS[i].0]["Enabled"] = true.into();
    }
    cfg
}

#[test]
fn capture_tabs_fit_their_labels_and_cycle_key() {
    unsafe {
        let mut cfg = enabled();
        let screen = Area(0, 0, 1200, 675);
        let bar = Toolbar::new(&cfg, 96, None);
        let Area(x, y, width, height) = bar.area(screen);
        assert_eq!(bar.tabs[0].shortcut, "Ctrl+`");
        assert_eq!(bar.cycle, "Tab");
        assert_eq!((x * 2 + width, width, height), (1200, 552, 36));
        for (slot, center) in [42, 108, 180, 265, 345, 424].into_iter().enumerate() {
            assert_eq!(bar.hit(screen, (x + center, y + 18)), Some(slot));
        }
        assert_eq!(bar.hit(screen, (x + 145, y + 18)), Some(2));
        assert_eq!(bar.hit(screen, (x + 472, y + 18)), None);
        cfg.0["LocalKeys"]["Cycle"] = 0x3004b.into();
        let chord = Toolbar::new(&cfg, 96, None);
        assert_eq!(chord.cycle, "Ctrl+Shift+K");
        assert!(chord.area(screen).2 > width + 45);
        cfg.0["LocalKeys"]["Cycle"] = 0.into();
        let disabled = Toolbar::new(&cfg, 96, None);
        assert!(disabled.cycle.is_empty());
        assert!(disabled.area(screen).2 < width - 75);
    }
}

#[test]
fn hints_do_not_eat_clicks() {
    unsafe {
        let mut o = sample(&enabled(), Area(0, 0, 900, 570));
        assert!(o.help_rect().is_some(), "the shortcut list starts visible");
        o.update((70, 506), false);
        assert!(o.help_rect().is_none());
        assert!(!o.choose((70, 506)));
        o.update((450, 20), false);
        assert!(!o.choose((450, 20)));
        assert_eq!(o.toolbar.hints.tabs.alpha, 0);
        o.update((450, 110), false);
        o.hint_timer(17);
        assert_eq!(o.toolbar.hints.tabs.alpha, 0);
        std::thread::sleep(Duration::from_millis(310));
        o.hint_timer(17);
        assert_eq!(o.toolbar.hints.tabs.alpha, 255);
        assert!(o.help_rect().is_some());
        assert_eq!(KillTimer(o.h, 17), 0);
        o.update((450, 20), true);
        assert!(o.help_rect().is_none());
        assert_eq!(o.target, Some(o.bounds));
    }
}

#[test]
fn space_preview_and_release_order() {
    unsafe {
        let mut o = sample(&Settings::default(), Area(0, 0, 900, 560));
        assert!(o.toolbar_key(VK_SPACE, true).is_none());
        assert!(o.quick() && !o.locked() && o.help_rect().is_none());
        o.update((50, 60), true);
        o.update((440, 410), false);
        assert_eq!(o.toolbar_key(VK_SPACE, false), None);
        assert!(!o.wants_editor());
        o.toolbar_key(VK_SPACE, true);
        assert!(o.wants_editor());
        ReleaseCapture();
        o.lock();
        assert_eq!(o.editor.as_ref().unwrap().kind, 4);
        o.edit(WM_LBUTTONDOWN, 0, (210, 210));
        assert_eq!(o.toolbar_key(VK_SPACE, false), None);
        assert_eq!(o.edit(WM_LBUTTONUP, 0, (310, 330)), Some(Action::Pin));
        assert_eq!(
            o.edit(WM_MOUSEMOVE, 0, (310, 330)),
            None,
            "no automatic retry"
        );
        assert_eq!(o.edit(WM_LBUTTONUP, 0, (310, 330)), None);
        assert!(!o.editor.as_ref().unwrap().is_empty());
        assert!(o
            .output()
            .unwrap()
            .pixels()
            .unwrap()
            .iter()
            .any(|p| *p != 0));
    }
}

#[test]
fn switching_modes_resets_the_preview() {
    unsafe {
        let mut cfg = enabled();
        cfg.0["Screenshot"]["ToolbarKey"] = "Ctrl".into();
        let mut o = sample(&cfg, Area(0, 0, 900, 560));
        o.toolbar_key(VK_CONTROL, true);
        assert!(o.wants_editor());
        o.mode_hotkey(Some(OCR));
        assert!(!o.wants_editor());
        o.mode_hotkey(Some(EDIT));
        o.lock();
        assert_eq!(o.toolbar_key(VK_CONTROL, false), None);
        assert!(o.locked() && !o.quick());
        assert_eq!(o.shortcut(0x20043, false), Some(Action::Copy));
    }
}

#[test]
fn quick_toolbar_does_not_draw_on_the_image() {
    unsafe {
        let mut o = sample(&enabled(), Area(0, 0, 900, 560));
        o.toolbar_key(VK_SPACE, true);
        o.lock();
        let Area(x, y, w, h) = o.strip();
        assert_eq!(o.edit(WM_LBUTTONDOWN, 0, (x + w - 10, y + h / 2)), None);
        assert!(o.unmarked());
    }
}

#[test]
fn temporary_keys_do_not_block_shortcuts_or_stick_after_focus_loss() {
    unsafe {
        let mut cfg = enabled();
        cfg.0["Screenshot"]["ToolbarKey"] = "Ctrl".into();
        let mut o = sample(&cfg, Area(0, 0, 900, 560));
        o.toolbar_key(VK_CONTROL, true);
        o.lock();
        assert_eq!(o.shortcut(0x20031, false), Some(Action::Tool(2)));
        assert_eq!(o.shortcut(0x20043, false), Some(Action::Copy));
        let h = o.h;
        let mut app = App {
            cfg,
            overlay: Some(o),
            ..Default::default()
        };
        app.event(h, WM_KILLFOCUS, 0, 0);
        let o = app.overlay.as_ref().unwrap();
        assert!(o.toolbar.quick == QuickEdit::Paused && o.locked());
        let o = app.overlay.as_mut().unwrap();
        o.edit(WM_LBUTTONDOWN, 0, (100, 100));
        assert_eq!(o.edit(WM_LBUTTONUP, 0, (200, 200)), None);
    }
}

#[test]
#[ignore = "opt-in: test native pin and capture windows"]
fn quick_pin_windows() {
    if std::env::var_os("DESKQUBE_PIN_TEST").is_none() {
        return;
    }
    unsafe {
        assert!(register_class());
        let mut app = App::default();
        let mut o = sample(&app.cfg, Area(100, 100, 500, 320));
        DestroyWindow(o.h);
        let h = popup(o.bounds, true, 0).unwrap();
        o.h = h;
        app.overlay = Some(o);
        APP.set(Some(app));
        ShowWindow(h, SW_SHOW);
        let pos = |x, y| (x | (y << 16)) as isize;
        SendMessageW(h, WM_LBUTTONDOWN, 0, pos(30, 40));
        SendMessageW(h, WM_MOUSEMOVE, 1, pos(330, 200));
        SendMessageW(h, WM_KEYDOWN, VK_SPACE as usize, 0);
        SendMessageW(h, WM_LBUTTONUP, 0, pos(330, 200));
        APP.with_borrow(|a| assert!(a.as_ref().unwrap().overlay.as_ref().unwrap().locked()));
        SendMessageW(h, WM_KEYUP, VK_SPACE as usize, 0);
        let pin = APP.with_borrow(|a| {
            let app = a.as_ref().unwrap();
            assert_eq!(app.pins.len(), 1);
            let p = &app.pins[0];
            assert_eq!((p.bmp.w, p.bmp.h), (300, 160));
            p.h
        });
        SendMessageW(pin, WM_KEYDOWN, VK_SPACE as usize, 0);
        let (editor, x, y) = APP.with_borrow(|a| {
            let o = a.as_ref().unwrap().overlay.as_ref().unwrap();
            let Area(x, y, ..) = o.target.unwrap();
            (o.h, x - o.bounds.0, y - o.bounds.1)
        });
        UpdateWindow(editor);
        SendMessageW(editor, WM_LBUTTONDOWN, 0, pos(x + 30, y + 30));
        SendMessageW(editor, WM_KEYUP, VK_SPACE as usize, 0);
        SendMessageW(editor, WM_LBUTTONUP, 0, pos(x + 180, y + 100));
        APP.with_borrow_mut(|a| {
            let app = a.as_mut().unwrap();
            assert!(app.overlay.is_none());
            assert_eq!(app.pins.len(), 1);
            assert!(app.pins[0].bmp.pixels().unwrap().iter().any(|&v| v != 0));
            app.cfg.0["Screenshot"]["ToolbarKey"] = "Ctrl".into();
        });
        SendMessageW(pin, WM_KEYDOWN, VK_CONTROL as usize, 0);
        SendMessageW(pin, WM_MOUSEWHEEL, (120 << 16) | 8, 0);
        SendMessageW(pin, WM_KEYUP, VK_CONTROL as usize, 0);
        let app = APP.take().unwrap();
        assert!(app.overlay.is_none());
        assert_eq!(app.pins[0].zoom, 110);
    }
}

#[test]
fn modifier_shortcuts_still_work_after_the_hold_delay() {
    unsafe {
        assert!(register_class());
        let mut app = App::default();
        app.cfg.0["Screenshot"]["ToolbarKey"] = "Ctrl".into();
        let source = Bitmap::from_pixels(200, &vec![0xeeeeee; 200 * 100]).unwrap();
        let pin = Pin::new(source, 100, 100).unwrap();
        app.pins.push(pin);
        let editor = Overlay::for_pin(&app.cfg, &app.pins[0]).unwrap();
        let h = editor.h;
        app.overlay = Some(editor);
        app.event(h, WM_MOUSEWHEEL, (120 << 16) | 8, 0);
        assert!(app.overlay.is_none());
        assert_eq!(app.pins[0].zoom, 110);
    }
}

#[test]
fn pin_edits_preserve_the_window_and_source_resolution() {
    unsafe {
        assert!(register_class());
        let mut app = App::default();
        let source = vec![0xeeeeee; 320 * 240];
        let mut pin = Pin::new(Bitmap::from_pixels(320, &source).unwrap(), 100, 100).unwrap();
        pin.zoom = 50;
        pin.resize();
        let (h, dc) = (pin.h, pin.bmp.dc);
        app.pins.push(pin);
        for (mark, key) in [(false, VK_SPACE), (true, VK_ESCAPE), (true, VK_SPACE)] {
            let mut o = Overlay::for_pin(&app.cfg, &app.pins[0]).unwrap();
            let Area(x, y, w, height) = o.target.unwrap();
            assert_eq!((w, height), (160, 120));
            assert!(o.screen.is_none());
            if mark {
                o.edit(WM_LBUTTONDOWN, 0, (x + 20, y + 60));
                o.edit(WM_LBUTTONUP, 0, (x + 130, y + 60));
            }
            let window = o.h;
            app.overlay = Some(o);
            app.event(window, WM_KEYUP, key as usize, 0);
            assert!(app.overlay.is_none() && IsWindow(window) == 0);
            assert_eq!(app.pins.len(), 1);
            let p = &app.pins[0];
            assert_eq!((p.h, p.zoom, p.bmp.w, p.bmp.h), (h, 50, 320, 240));
            let changed = mark && key == VK_SPACE;
            assert_eq!(p.bmp.dc != dc, changed);
            let pixels = p.bmp.pixels().unwrap();
            assert_eq!(pixels != source, changed);
            assert_eq!(pixels[120 * 320 + 185] != 0xeeeeee, changed);
        }
    }
}

#[test]
fn capture_preview_and_export() {
    unsafe {
        let _graphics = GraphicsRuntime::start().unwrap();
        let bounds = Area(0, 0, 1200, 675);
        let mut o = sample(&enabled(), bounds);
        let out = std::env::var_os("DESKQUBE_PREVIEW").map(std::path::PathBuf::from);
        if let Some(path) = out
            .as_ref()
            .map(|d| d.join("lake.png"))
            .filter(|p| p.exists())
        {
            Image::load(path.to_str().unwrap())
                .unwrap()
                .draw(o.screen().dc, bounds);
        }
        let clean = o.screen().pixels().unwrap();
        let frame = Bitmap::section(bounds.2, bounds.3, null_mut()).unwrap().0;
        let save = |b: &Bitmap, name: &str| {
            if let Some(dir) = &out {
                assert!(b.save(dir.join(format!("DeskQube-{name}.png")).to_str().unwrap()));
            }
        };
        o.target = None;
        o.paint(frame.dc);
        save(&frame, "ready");
        let full = frame.pixels().unwrap();
        let bar = Area(300, 0, 600, 66);
        if out.is_some() {
            save(&frame.part(bar).unwrap(), "modes");
        }
        o.update((432, 32), false);
        o.target = None;
        o.paint(frame.dc);
        assert_eq!(&frame.pixels().unwrap()[..66 * 1200], &clean[..66 * 1200]);
        o.shortcut(VK_TAB.into(), false);
        o.hint_timer(18);
        o.paint(frame.dc);
        let hover = 23 * 1200 + 425;
        assert_ne!(frame.pixels().unwrap()[hover], full[hover]);
        if out.is_some() {
            save(&frame.part(bar).unwrap(), "modes-held");
        }
        assert!(o.release_mode_key(VK_TAB));
        o.stop_hints();
        o.update((96, 590), false);
        o.target = None;
        o.paint(frame.dc);
        let hidden = frame.pixels().unwrap();
        assert_eq!(&hidden[500 * 1200..], &clean[500 * 1200..]);
        assert_eq!(&hidden[..50 * 1200], &full[..50 * 1200]);
        o.stop_hints();
        o.paint(frame.dc);
        assert!(full == frame.pixels().unwrap());
        o.mode_hotkey(Some(OCR));
        o.target = None;
        o.paint(frame.dc);
        assert_ne!(
            full[540 * 1200 + 24],
            frame.pixels().unwrap()[540 * 1200 + 24]
        );
        o.mode_hotkey(None);
        o.update((288, 126), true);
        o.toolbar_key(VK_SPACE, true);
        o.update((924, 524), false);
        ReleaseCapture();
        o.lock();
        o.edit(WM_LBUTTONDOWN, 0, (748, 386));
        o.edit(WM_LBUTTONUP, 0, (627, 301));
        o.paint(frame.dc);
        save(&frame, "edit");
        assert_eq!(o.toolbar_key(VK_SPACE, false), Some(Action::Pin));
        let result = o.output().unwrap();
        assert_eq!((result.w, result.h), (636, 398));
        save(&result, "result");
        assert!(clean == o.screen().pixels().unwrap());
        let expected = o.screen().part(o.target.unwrap()).unwrap();
        let marked = result.pixels().unwrap();
        let original = expected.pixels().unwrap();
        assert_eq!(&marked[..150 * 636], &original[..150 * 636]);
        assert!(marked != original);
    }
}

#[test]
fn tap_or_hold_cycle_uses_binding() {
    unsafe {
        let mut cfg = enabled();
        cfg.0["LocalKeys"]["Cycle"] = serde_json::json!(VK_F8);
        let mut o = sample(&cfg, Area(0, 0, 900, 560));
        o.shortcut(VK_TAB.into(), false);
        assert!(!o.release_mode_key(VK_TAB));
        o.shortcut(VK_F8.into(), false);
        assert!(o.release_mode_key(VK_F8));
        assert_eq!(o.mode(), Some(EDIT));
        o.shortcut(VK_F8.into(), false);
        o.hint_timer(18);
        let Area(x, y, _, _) = o.toolbar.area(o.monitor);
        assert!(o.choose((x + 8, y + 8)));
        assert!(o.release_mode_key(VK_F8));
        assert_eq!(o.mode(), None);
        assert!(!o.choose((x + 8, y + 8)));
    }
}

#[test]
#[ignore = "4K real window invalidation and offscreen painting"]
fn annotation_redraws() {
    unsafe {
        // USER32 discards invalidations for invisible windows. Keep the window offscreen.
        let bounds = Area(-30000, -30000, 3840, 2160);
        let mut o = sample(&enabled(), bounds);
        ShowWindow(o.h, SW_SHOWNOACTIVATE);
        o.lock();
        o.tool(4);
        let frame = Bitmap::section(bounds.2, bounds.3, null_mut()).unwrap().0;
        o.paint(frame.dc);
        let region = CreateRectRgn(0, 0, 0, 0);
        let p = |x, y| (bounds.0 + x, bounds.1 + y);
        o.edit(WM_LBUTTONDOWN, 0, p(1100, 810));
        let mut times = vec![];
        let mut clip: RECT = zeroed();
        for i in 0..65 {
            ValidateRect(o.h, null());
            let start = Instant::now();
            o.edit(WM_MOUSEMOVE, 1, p(1390 + i, 990 + i));
            assert!(GetUpdateRgn(o.h, region, 0) > 1);
            GetRgnBox(region, &mut clip);
            SelectClipRgn(frame.dc, region);
            o.paint(frame.dc);
            SelectClipRgn(frame.dc, null_mut());
            GdiFlush();
            times.push(start.elapsed());
        }
        times.sort();
        println!(
            "4K arrow p50 {:?} p95 {:?}, damage {}x{}",
            times[32],
            times[61],
            clip.right - clip.left,
            clip.bottom - clip.top
        );
        o.edit(WM_LBUTTONUP, 0, p(1454, 1054));
        let reference = Bitmap::section(bounds.2, bounds.3, null_mut()).unwrap().0;
        o.paint(reference.dc);
        assert!(frame.pixels().unwrap() == reference.pixels().unwrap());
        DeleteObject(region);
        assert!(clip.right - clip.left < 500 && clip.bottom - clip.top < 400);
    }
}
