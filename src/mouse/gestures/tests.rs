use super::*;

// These cases read real Win32 button state. Wait for a quiet interval before starting a case.
unsafe fn idle_mouse(require_target: bool) -> (HWND, Point) {
    let start = Instant::now();
    loop {
        let target = GetForegroundWindow();
        let p = cursor();
        std::thread::sleep(Duration::from_millis(30));
        if unmodified()
            && target == GetForegroundWindow()
            && (!require_target || (p == cursor() && target_at(p) == Some(target)))
        {
            return (target, p);
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "no stable unmodified mouse target"
        );
    }
}

#[test]
fn live_tip_changes_while_the_button_is_held() {
    unsafe {
        let mut app = App::default();
        let g = &mut app.cfg.0["MouseGesture"];
        g["Enabled"] = true.into();
        g["DrawTrace"] = false.into();
        g["AddMode"] = true.into();
        let mut s = Stroke::new((0, 0), 0, null_mut(), g);
        APP.set(Some(app));
        let mut tip = None;
        let mut advance = |p| {
            s.update(p, 10);
            s.preview(&mut tip);
            assert!(s.bounds().is_none());
            tip.as_ref().map(|t| t.text.clone())
        };
        assert_eq!(advance((1, 2)), None);
        assert_eq!(advance((0, 10)).as_deref(), Some("未识别手势"));
        assert_eq!(advance((0, 70)).as_deref(), Some("向下翻页"));
        assert_eq!(advance((75, 70)).as_deref(), Some("关闭标签"));
        assert_eq!(advance((75, 0)).as_deref(), Some("未识别手势"));
        assert!(
            !s.preview(&mut tip),
            "unchanged shape should not repaint the label"
        );
        assert!(NEW_PATH.take().is_none() && actions::SENT.take().is_empty());
        s.cancelled = true;
        assert!(s.preview(&mut tip) && tip.is_none());
        APP.take();
    }
}

#[test]
fn live_tip_obeys_result_setting_and_software_overrides() {
    unsafe {
        let mut app = App::default();
        let cfg = &mut app.cfg.0["MouseGesture"];
        cfg["DrawResult"] = false.into();
        cfg["MatchCustom"] = json!([{"Name":"编辑器","Match":["edit.exe"],"IgnoreGlobal":false,"List":[
            {"Valid":true,"Path":"R","Name":"复制","Actions":[["SendKeys","Ctrl+C"]]}
        ]}]);
        let mut s = Stroke::new((0, 0), 0, null_mut(), cfg);
        s.exe = Some("EDIT.EXE".into());
        APP.set(Some(app));
        s.update((50, 0), 1);
        let mut tip = None;
        assert!(!s.preview(&mut tip) && tip.is_none() && s.bounds().is_some());
        APP.with_borrow_mut(|a| {
            a.as_mut().unwrap().cfg.0["MouseGesture"]["DrawResult"] = true.into()
        });
        assert!(s.preview(&mut tip) && tip.as_ref().unwrap().pending());
        assert!(s.preview(&mut tip));
        assert_eq!(tip.as_ref().unwrap().text, "复制");
        s.update((-24, 0), 2);
        assert!(s.preview(&mut tip));
        assert_eq!(tip.as_ref().unwrap().text, "到开头");
        s.update((-24, 80), 3);
        assert!(s.preview(&mut tip));
        assert_eq!(tip.unwrap().text, "未识别手势");
        assert!(actions::SENT.take().is_empty());
        APP.take();
    }
}

#[test]
#[ignore = "briefly shows the two nonactivating gesture windows, sends no system input"]
fn live_tip_and_trace_paint_together_then_fade_or_cancel() {
    unsafe {
        assert!(register_class());
        let owner = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let (target, _) = idle_mouse(true);
        let mut app = App {
            owner,
            ..App::default()
        };
        let cfg = &mut app.cfg.0["MouseGesture"];
        cfg["Enabled"] = true.into();
        cfg["MatchGlobal"] = json!([{"Valid":true,"Path":"DR","Name":"测试动作","Actions":[["Internal","Settings"]]}]);
        APP.set(Some(app));
        let start = || {
            let s = APP.with_borrow(|a| {
                Stroke::new(
                    (40, 40),
                    GetTickCount(),
                    target,
                    &a.as_ref().unwrap().cfg.0["MouseGesture"],
                )
            });
            GESTURE.with_borrow_mut(|g| {
                g.owner = owner;
                g.gestures = true;
                g.stroke = Some(s);
                g.right_button(WM_MOUSEMOVE, (40, 120), GetTickCount());
            });
            refresh();
        };
        let mut msg = zeroed();
        let take = |m, id| PeekMessageW(m, owner, id, id, PM_REMOVE) != 0;
        start();
        let (trace, tip) = GESTURE.with_borrow(|g| {
            assert_eq!(g.tip.as_ref().unwrap().text, "未识别手势");
            assert!(g.dirty && g.fade.is_none());
            (g.frame, g.tip_frame)
        });
        assert_ne!(trace, tip);
        for h in [trace, tip] {
            assert_ne!(IsWindowVisible(h), 0);
            let mask = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            assert_eq!(GetWindowLongW(h, GWL_EXSTYLE) as u32 & mask, mask);
            let Area(_, _, w, height) = rect(h);
            let bmp = Bitmap::from_pixels(w, &vec![0; (w * height) as usize]).unwrap();
            assert!(super::super::paint(h, bmp.dc));
            assert!(bmp.pixels().unwrap().iter().any(|&px| px != 0));
        }
        refresh();
        GESTURE.with_borrow_mut(|g| {
            assert_eq!(g.tip.as_ref().unwrap().text, "未绑定动作");
            g.right_button(WM_MOUSEMOVE, (100, 120), GetTickCount());
        });
        refresh();
        assert!(!take(&mut msg, OPEN) && !take(&mut msg, DONE));
        GESTURE.with_borrow_mut(|g| {
            assert_eq!(g.tip.as_ref().unwrap().text, "测试动作");
            assert!(g.right_button(WM_RBUTTONUP, (100, 120), GetTickCount()));
        });
        assert!(take(&mut msg, DONE));
        DispatchMessageW(&msg);
        refresh();
        assert!(take(&mut msg, OPEN) && !take(&mut msg, OPEN));
        assert_eq!(IsWindowVisible(trace), 0);
        assert_ne!(IsWindowVisible(tip), 0);
        GESTURE.with_borrow_mut(|g| {
            assert_eq!(g.tip.as_ref().unwrap().text, "测试动作");
            assert!(g.fade.is_some());
            g.fade = Some(Instant::now() - Duration::from_secs(2));
        });
        refresh();
        assert_eq!(IsWindowVisible(tip), 0);
        start();
        GESTURE.with_borrow_mut(|g| {
            g.stroke.as_mut().unwrap().time = GetTickCount().wrapping_sub(2000)
        });
        refresh();
        assert_eq!(IsWindowVisible(trace), 0);
        assert_eq!(IsWindowVisible(tip), 0);
        assert_eq!(target, GetForegroundWindow());
        assert!(enable(owner, 0, false));
        assert_eq!(IsWindow(trace) | IsWindow(tip), 0);
        APP.take();
        GESTURE.take();
        DestroyWindow(owner);
    }
}

#[test]
fn native_menus_and_captures_keep_mouse_input() {
    let mut gui: GUITHREADINFO = unsafe { zeroed() };
    assert!(!busy(&gui));
    for flag in [
        GUI_INMENUMODE,
        GUI_POPUPMENUMODE,
        GUI_SYSTEMMENUMODE,
        GUI_INMOVESIZE,
    ] {
        gui.flags = flag | GUI_CARETBLINKING;
        assert!(busy(&gui));
    }
    gui.flags = GUI_CARETBLINKING;
    assert!(!busy(&gui));
    gui.hwndCapture = std::ptr::dangling_mut();
    assert!(busy(&gui));
    gui.hwndCapture = null_mut();
    gui.hwndMenuOwner = std::ptr::dangling_mut();
    assert!(busy(&gui));
}

#[test]
#[ignore = "reads the foreground window, records input instead of sending it"]
fn right_click_does_not_refresh_the_overlay_or_run_inside_the_hook() {
    unsafe {
        assert!(register_class());
        let h = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let (target, p) = idle_mouse(true);
        let mut app = App {
            owner: h,
            ..App::default()
        };
        app.cfg.0["MouseGesture"]["Enabled"] = true.into();
        APP.set(Some(app));
        let mut msg = zeroed();
        let next = |msg: &mut MSG, id| PeekMessageW(msg, h, id, id, PM_REMOVE) != 0;
        for i in 0..3 {
            GESTURE.with_borrow_mut(|g| {
                g.owner = h;
                assert!(g.right_button(WM_RBUTTONDOWN, p, 100));
                assert!(!g.right_button(WM_MOUSEMOVE, (p.0 + 2, p.1 - 1), 110));
                assert!(g.right_button(WM_RBUTTONUP, p, 120));
                assert!(!g.right_button(WM_RBUTTONUP, p, 121));
            });
            assert!(
                actions::SENT.take().is_empty(),
                "click was re-injected inside the physical release hook"
            );
            assert!(
                !next(&mut msg, REFRESH),
                "ordinary click requested an overlay redraw"
            );
            assert!(next(&mut msg, DONE));
            if i == 2 {
                GESTURE.with_borrow_mut(|g| {
                    g.right_button(WM_LBUTTONDOWN, p, 121);
                });
            }
            DispatchMessageW(&msg);
            dispatch(h);
            let sent = actions::SENT.take();
            if i == 2 {
                assert!(
                    sent.is_empty(),
                    "a later button press invalidated the pending click"
                );
            } else {
                assert_eq!(sent, [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP]);
            }
            assert!(!next(&mut msg, DONE));
            assert_eq!(GetForegroundWindow(), target);
        }
        KillTimer(h, 3);
        GESTURE.take();
        APP.take();
        DestroyWindow(h);
    }
}

#[test]
fn an_ordinary_click_needs_no_overlay_work() {
    unsafe {
        assert!(register_class());
        let owner = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let mut g = Gesture {
            owner,
            ..Gesture::default()
        };
        let mut click = stroke();
        click.target = idle_mouse(false).0;
        g.stroke = Some(click);
        assert!(!g.right_button(WM_MOUSEMOVE, (2, 1), 10));
        assert!(!g.dirty, "jitter should not touch the gesture window");
        assert!(g.right_button(WM_RBUTTONUP, (3, 2), 15));
        let mut msg = zeroed();
        assert_eq!(
            PeekMessageW(&mut msg, owner, REFRESH, REFRESH, PM_REMOVE),
            0
        );
        assert_ne!(PeekMessageW(&mut msg, owner, DONE, DONE, PM_REMOVE), 0);
        assert!(g.done.as_ref().is_some_and(Stroke::click));
        assert!(actions::SENT.take().is_empty());
        assert!(!g.right_button(WM_RBUTTONUP, (3, 2), 16));
        assert_eq!(PeekMessageW(&mut msg, owner, DONE, DONE, PM_REMOVE), 0);
        assert!(!g.right_button(WM_LBUTTONDOWN, (3, 2), 17));
        assert!(g.done.is_none());
        DestroyWindow(owner);
    }
}

#[test]
fn replay_stays_near_the_release_and_in_the_original_window() {
    let mut s = stroke();
    let window = std::ptr::dangling_mut();
    s.target = window;
    assert!(s.release().can_click((0, 0), Some(window)));
    assert!(!s.release().can_click((0, 0), None));
    assert!(!s.release().can_click((0, 0), Some(null_mut())));
    assert!(!s.release().can_click((80, 60), Some(window)));
    s.update((2, 1), 3);
    assert!(s.release().can_click((3, 2), Some(window)));
    s.update((60, 100), 4);
    assert!(s.release().can_click((60, 101), Some(window)));
    assert!(!s.release().can_click((0, 0), Some(window)));
}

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
            let end = (p.0 - 60, p.1 + 29);
            assert!(g.right_button(WM_RBUTTONDOWN, p, 100));
            assert!(!g.right_button(WM_MOUSEMOVE, (p.0 - 17, p.1 + 14), 110));
            assert!(!g.right_button(WM_MOUSEMOVE, end, 120));
            assert_eq!(g.stroke.as_ref().unwrap().path().as_deref(), Some("L"));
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
        assert_eq!(s.path().as_deref(), Some(path), "{item}");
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

fn replay(cfg: &Value, points: &[Point]) -> Stroke {
    let mut stroke = Stroke::new((0, 0), 0, null_mut(), cfg);
    for (i, &p) in points.iter().enumerate() {
        stroke.update(p, i as u32 + 1);
    }
    stroke
}

#[test]
fn tilted_swipes_across_speeds_and_directions() {
    let cfg = defaults();
    let mut total = 0;
    let mut correct = 0;
    let mut wrong_actions = 0;
    for expected in ["R", "L", "D", "U"] {
        let expected_action = lookup(&cfg, "", expected).unwrap();
        let (x, y) = vector(expected.chars().next().unwrap());
        for length in [48, 110, 240, 480] {
            for slope in [-55, -42, -23, 0, 23, 42, 55] {
                for bow in [-8, 0, 8] {
                    for stride in [1, 4, 11, 31] {
                        let mut points = Vec::new();
                        for d in (1..length).step_by(stride).chain([length]) {
                            let jitter = if d == length { 0 } else { (d * 13 % 5) - 2 };
                            let drift =
                                (slope * d + bow * 4 * d * (length - d) / length) / 100 + jitter;
                            points.push((x * d - y * drift, y * d + x * drift));
                        }
                        let stroke = replay(&cfg, &points);
                        let path = stroke.path();
                        total += 1;
                        let action = path.as_deref().and_then(|p| lookup(&cfg, "", p));
                        if action == Some(expected_action) {
                            correct += 1;
                        } else if action.is_some() {
                            wrong_actions += 1;
                        }
                    }
                }
            }
        }
    }
    println!("tilted swipes: {correct}/{total}, wrong actions: {wrong_actions}");
    assert_eq!((correct, wrong_actions), (1344, 0));
}

#[test]
fn local_drift_does_not_turn_a_swipe_into_an_action_sequence() {
    for show in [true, false] {
        let mut cfg = defaults();
        cfg["DrawTrace"] = show.into();
        let cases: &[(&str, &[Point])] = &[
            (
                "U",
                &[
                    (-8, -10),
                    (-16, -22),
                    (-16, -39),
                    (-13, -70),
                    (-3, -98),
                    (4, -112),
                ],
            ),
            (
                "D",
                &[(2, 22), (10, 34), (22, 48), (28, 80), (24, 118), (29, 133)],
            ),
            (
                "L",
                &[
                    (-10, 6),
                    (-25, 10),
                    (-55, 17),
                    (-70, 11),
                    (-105, 10),
                    (-116, 16),
                ],
            ),
            (
                "R",
                &[
                    (20, -7),
                    (40, -14),
                    (52, -23),
                    (74, -29),
                    (97, -29),
                    (103, -34),
                ],
            ),
            ("D", &[(0, 55), (2, 80), (9, 86), (14, 92)]),
            (
                "L",
                &[(-30, 1), (-63, -9), (-81, -17), (-94, -23), (-90, -22)],
            ),
        ];
        for &(expected, points) in cases {
            assert_eq!(
                replay(&cfg, points).path().as_deref(),
                Some(expected),
                "{points:?}"
            );
        }
    }
}

#[test]
fn intentional_diagonals_corners_reversals_and_unknowns_stay_distinct() {
    let cfg = defaults();
    let cases: &[(&str, &[Point])] = &[
        ("C", &[(21, 15), (45, 36), (67, 50), (106, 80)]),
        ("Q", &[(-10, -12), (-31, -38), (-54, -69)]),
        ("Z", &[(-16, 12), (-48, 39), (-72, 60)]),
        ("E", &[(10, -11), (29, -32), (57, -69)]),
        (
            "DR",
            &[(4, 30), (6, 57), (11, 67), (20, 73), (32, 76), (80, 78)],
        ),
        (
            "UL",
            &[(-1, -30), (-4, -59), (-8, -69), (-20, -77), (-72, -84)],
        ),
        (
            "DU",
            &[(1, 58), (4, 85), (10, 90), (14, 84), (18, 27), (19, 6)],
        ),
        ("RL", &[(30, 3), (85, 16), (97, 16), (83, 13), (22, 8)]),
        ("DRU", &[(6, 70), (82, 76), (88, 12)]),
        ("RC", &[(65, 0), (120, 55)]),
        ("RDL", &[(78, -8), (83, 60), (6, 67)]),
    ];
    for &(expected, points) in cases {
        assert_eq!(
            replay(&cfg, points).path().as_deref(),
            Some(expected),
            "{points:?}"
        );
    }
}

#[test]
fn short_hooks_and_boundary_moves_are_safe() {
    let mut cfg = defaults();
    assert_eq!(
        replay(&cfg, &[(0, 80), (1, 120), (12, 121)])
            .path()
            .as_deref(),
        Some("D")
    );
    assert_eq!(
        replay(&cfg, &[(0, 80), (1, 120), (23, 121)])
            .path()
            .as_deref(),
        Some("DR")
    );
    assert_eq!(replay(&cfg, &[(12, 0), (4, 4)]).path(), None);
    assert_eq!(replay(&cfg, &[(10, 0)]).path().as_deref(), Some("R"));
    assert!(replay(&cfg, &[(9, 9)]).click());
    assert_eq!(
        replay(&cfg, &[(0, -42), (0, 0)]).path().as_deref(),
        Some("UD")
    );
    assert_eq!(replay(&cfg, &[(100, 60)]).path().as_deref(), Some("R"));
    assert_eq!(replay(&cfg, &[(100, 70)]).path().as_deref(), Some("C"));
    assert!(lookup(&cfg, "", "C").is_none());
    cfg["Sensitive"] = 100.into();
    assert_eq!(
        replay(&cfg, &[(0, 60), (8, 60)]).path().as_deref(),
        Some("DR")
    );
    assert_eq!(
        replay(&cfg, &[(8, 0), (8, 60)]).path().as_deref(),
        Some("D")
    );
    cfg["Sensitive"] = 0.into();
    assert_eq!(
        replay(&cfg, &[(0, 60), (8, 60)]).path().as_deref(),
        Some("D")
    );
}

#[test]
fn long_swipes_keep_last_turn_and_reject_too_many_legs() {
    let cfg = defaults();
    let mut points = (1..=4000).map(|y| (y / 4, y)).collect::<Vec<_>>();
    points.push((1120, 4000));
    assert_eq!(replay(&cfg, &points).path().as_deref(), Some("DR"));
    let reversals = (0..33)
        .map(|i| (if i % 2 == 0 { 50 } else { 0 }, 0))
        .collect::<Vec<_>>();
    assert_eq!(
        replay(&cfg, &reversals[..32]).path().as_deref(),
        Some("RL".repeat(16).as_str())
    );
    assert_eq!(replay(&cfg, &reversals).path(), None);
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
    assert_eq!(draw(&[(-24, 0)]).path().as_deref(), Some("L"));
    assert_eq!(
        draw(&[(32, 1), (68, -4), (80, -2)]).path().as_deref(),
        Some("R")
    );
    assert_eq!(
        draw(&[(3, 38), (2, 68), (34, 70)]).path().as_deref(),
        Some("DR")
    );
    assert_eq!(draw(&[(60, 60)]).path().as_deref(), Some("C"));
    assert_eq!(
        draw(&[(0, 50), (50, 50), (50, 0)]).path().as_deref(),
        Some("DRU")
    );
    let mut s = draw(&[(0, 50)]);
    s.update((40, 50), 1100);
    assert_eq!(s.path().as_deref(), None);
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
    assert_eq!(s.path().as_deref(), Some("R"));
    let start = Instant::now();
    for _ in 0..10_000 {
        std::hint::black_box(std::hint::black_box(&s).path());
    }
    println!(
        "recognition per 1000-point swipe: {:?}",
        start.elapsed() / 10_000
    );
}

#[test]
fn trace_bounds_include_corners_and_endpoint() {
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
        s.settings.arrow = false;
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
    assert_eq!(s.path().as_deref(), Some("L"));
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
        assert_eq!(s.path().as_deref(), Some(path));
    }
}
