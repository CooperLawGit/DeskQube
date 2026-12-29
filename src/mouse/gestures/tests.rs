use super::*;

#[test]
#[ignore = "requires a foreground app; only dispatches to the hidden test window"]
fn release_dispatches_once_to_the_owner() {
    unsafe {
        assert!(register_class());
        let h = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        // Exercise hit testing without injecting input or changing the foreground application.
        let start = Instant::now();
        let (target, p) = loop {
            let target = GetForegroundWindow();
            let Area(x, y, w, height) = rect(target);
            let p = POINT {
                x: x + w / 2,
                y: y + height / 2,
            };
            if !target.is_null()
                && unmodified()
                && GetAncestor(WindowFromPoint(p), GA_ROOT) == target
            {
                break (target, (p.x, p.y));
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "no unmodified foreground target"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let exe = actions::executable(target).unwrap();
        let mut app = App {
            owner: h,
            ..App::default()
        };
        let g = &mut app.cfg.0["MouseGesture"];
        g["Enabled"] = true.into();
        g["DrawResult"] = false.into();
        g["MatchGlobal"] = json!([]);
        g["MatchCustom"] = json!([{"Name":"测试","Match":[exe],"IgnoreGlobal":true,"List":[
            {"Valid":true,"Path":"L","Name":"设置","Actions":[["Internal","Settings"]]}
        ]}]);
        assert!(valid(g));
        APP.set(Some(app));
        GESTURE.with_borrow_mut(|g| {
            g.owner = h;
            let end = (p.0 - 60, p.1);
            assert!(g.right_button(WM_RBUTTONDOWN, p, 100));
            assert!(!g.right_button(WM_MOUSEMOVE, end, 120));
            assert_eq!(g.stroke.as_ref().unwrap().path(), Some("L"));
            assert!(g.right_button(WM_RBUTTONUP, end, 130));
            assert!(!g.right_button(WM_RBUTTONUP, end, 140));
            assert!(
                g.done.is_some(),
                "check foreground and modifier keys at release"
            );
        });
        let mut msg = zeroed();
        assert_ne!(PeekMessageW(&mut msg, h, DONE, DONE, PM_REMOVE), 0);
        DispatchMessageW(&msg);
        assert_ne!(PeekMessageW(&mut msg, h, OPEN, OPEN, PM_REMOVE), 0);
        dispatch(h);
        assert_eq!(PeekMessageW(&mut msg, h, OPEN, OPEN, PM_REMOVE), 0);
        GESTURE.with_borrow_mut(|g| {
            let end = (p.0 - 60, p.1);
            assert!(g.right_button(WM_RBUTTONDOWN, p, 200));
            assert!(!g.right_button(WM_MOUSEMOVE, end, 220));
            assert!(!g.right_button(WM_MOUSEWHEEL, end, 230));
            assert!(g.right_button(WM_RBUTTONUP, end, 240));
        });
        assert_eq!(PeekMessageW(&mut msg, h, DONE, DONE, PM_REMOVE), 0);
        KillTimer(h, 3);
        APP.take();
        GESTURE.take();
        DestroyWindow(h);
    }
}

#[test]
fn preset_paths_match_their_arrows_and_do_not_alias() {
    let g = defaults();
    assert!(valid(&g));
    assert!(g["Gestures"].as_array().unwrap().len() >= 20);
    for item in g["Gestures"].as_array().unwrap() {
        let path = item["Path"].as_str().unwrap();
        let mut s = stroke();
        let mut p = (0, 0);
        for ch in path.chars() {
            let (x, y) = vector(ch);
            for _ in 0..47 {
                p = (p.0 + x, p.1 + y);
                s.update(p, 20);
            }
        }
        assert_eq!(s.path(), Some(path), "{item}");
    }
}

#[test]
fn groups_override_fall_back_and_follow_renames() {
    let mut g = defaults();
    let rule = json!({"Path":"L","Name":"复制","Valid":true,"Actions":[["SendKeys","Ctrl+C"]]});
    g["MatchCustom"] = json!([{"Name":"编辑器","Match":["Code.exe","notepad.exe","Éditeur.exe"],"IgnoreGlobal":false,"List":[rule]}]);
    assert!(valid(&g));
    assert_eq!(lookup(&g, "éditeur.EXE", "L").unwrap()["Name"], "复制");
    assert_eq!(lookup(&g, "CODE.EXE", "L").unwrap()["Name"], "复制");
    assert_eq!(lookup(&g, "code.exe", "R").unwrap()["Name"], "前进");
    assert_eq!(lookup(&g, "other.exe", "L").unwrap()["Name"], "后退");
    g["Gestures"][2]["Sign"] = json!("LEFT2");
    g["MatchCustom"][0]["IgnoreGlobal"] = true.into();
    assert!(lookup(&g, "Code.exe", "R").is_none());
    assert_eq!(lookup(&g, "notepad.exe", "L").unwrap()["Name"], "复制");
    g["MatchCustom"][0]["List"][0]["Valid"] = false.into();
    assert!(lookup(&g, "Code.exe", "L").is_none());
    remove_shape(&mut g, 2);
    assert!(lookup(&g, "other.exe", "L").is_none());
    assert!(g["MatchCustom"][0]["List"].as_array().unwrap().is_empty());
    assert!(valid(&g));
}

#[test]
fn invalid_shapes_groups_and_actions_are_rejected() {
    let g = defaults();
    for field in ["Gestures", "MatchCustom", "MatchGlobal"] {
        let mut bad = g.clone();
        bad[field] = json!([null]);
        assert!(!valid(&bad));
    }
    for actions in [
        json!([]),
        json!([["SendKeys", "Ctrl++"]]),
        json!([["Bad"]]),
        json!([["Window", "?"]]),
        json!([["SendKeys", "Ctrl+Alt"]]),
    ] {
        let mut bad = g.clone();
        bad["MatchGlobal"][0]["Actions"] = actions;
        assert!(!valid(&bad));
    }
    let mut dup = g.clone();
    dup["Gestures"][1]["Path"] = json!("U");
    assert!(!valid(&dup));
}

fn stroke() -> Stroke {
    Stroke::new((0, 0), 0, null_mut(), &defaults())
}

#[test]
fn click_jitter_turns_and_unknown_paths() {
    let draw = |points: &[Point]| {
        let mut s = stroke();
        for &p in points {
            s.update(p, 10);
        }
        s
    };
    assert!(draw(&[]).click());
    assert!(draw(&[(3, 2), (-4, -6)]).click());
    assert_eq!(draw(&[(-24, 0)]).path(), Some("L"));
    assert_eq!(draw(&[(32, 1), (68, -4), (80, -2)]).path(), Some("R"));
    assert_eq!(draw(&[(3, 38), (2, 68), (34, 70)]).path(), Some("DR"));
    assert_eq!(draw(&[(60, 60)]).path(), Some("C"));
    assert_eq!(draw(&[(0, 50), (50, 50), (50, 0)]).path(), Some("DRU"));
    let mut s = draw(&[(0, 50)]);
    s.update((40, 50), 1100);
    assert_eq!(s.path(), None);
    assert!(!s.click());
}

#[test]
#[ignore = "measure the redraw bounds of a long stroke"]
fn trace_bounds_benchmark() {
    let mut s = stroke();
    for i in 1..=1000 {
        s.update((3 * i, -i), i as u32);
    }
    assert_eq!(s.bounds(), Some(Area(-24, -1024, 3048, 1048)));
    let start = Instant::now();
    for _ in 0..100_000 {
        std::hint::black_box(std::hint::black_box(&s).bounds());
    }
    println!("100k bounds, 1000 samples: {:?}", start.elapsed());
}

#[test]
fn trace_bounds_include_corners_and_unsampled_endpoint() {
    let mut s = stroke();
    for (i, p) in [(-40, 0), (-40, 90), (100, 90), (100, -30), (102, -32)]
        .into_iter()
        .enumerate()
    {
        s.update(p, i as u32);
    }
    assert_eq!(s.bounds(), Some(Area(-64, -56, 190, 170)));
}

#[test]
#[ignore = "offscreen paint of a long mouse gesture"]
fn gesture_paint_benchmark() {
    unsafe {
        let bmp = Bitmap::from_pixels(1200, &vec![0; 1200 * 300]).unwrap();
        let mut samples = Vec::new();
        for _ in 0..101 {
            let start = std::time::Instant::now();
            draw_path(
                bmp.dc,
                (0..1024).map(|x| (x + 20, 20 + (x % 360 - 180i32).abs())),
                4,
                0x123456,
                true,
            );
            GdiFlush();
            samples.push(start.elapsed());
        }
        samples.sort();
        assert!(bmp.pixels().unwrap().iter().any(|&p| p != 0));
        println!("1024 points p50 {:?} p95 {:?}", samples[50], samples[95]);
    }
}

#[test]
fn arrows_have_a_head_and_trace_can_be_disabled() {
    let mut s = stroke();
    assert_eq!(s.bounds(), None);
    s.update((-100, 0), 5);
    let Area(x, y, w, h) = s.bounds().unwrap();
    unsafe {
        let paint = |s: &Stroke| {
            let bmp = Bitmap::from_pixels(w, &vec![0; (w * h) as usize]).unwrap();
            s.paint(bmp.dc, x, y);
            bmp.pixels().unwrap()
        };
        let arrow = paint(&s);
        s.arrow = false;
        let line = paint(&s);
        assert_ne!(line[(-y * w - 50 - x) as usize], 0);
        // The start dot alone is wider than the line. Only the tip should gain pixels.
        let mut wings = [false; 2];
        for (i, (&a, b)) in arrow.iter().zip(line).enumerate() {
            if a != b {
                let dx = i as i32 % w + x + 100;
                let dy = i as i32 / w + y;
                assert!((0..=9).contains(&dx));
                if dy.abs() >= 2 {
                    wings[usize::from(dy > 0)] = true;
                }
            }
        }
        assert_eq!(wings, [true, true]);
    }
    let mut g = defaults();
    g["DrawTrace"] = false.into();
    let mut s = Stroke::new((0, 0), 0, null_mut(), &g);
    s.update((-100, 0), 1);
    assert_eq!(s.bounds(), None);
    assert_eq!(s.path(), Some("L"));
}

#[test]
fn short_second_leg_and_clock_wrap() {
    let mut cfg = defaults();
    cfg["StartDistance"] = 24.into();
    for (end, path) in [((24, 47), "DR"), ((0, 23), "DU")] {
        let mut s = Stroke::new((0, 0), u32::MAX - 100, null_mut(), &cfg);
        for y in 1..=47 {
            s.update((0, y), y as u32);
        }
        s.update(end, 60);
        assert_eq!(s.path(), Some(path));
    }
}
