use super::form::{add_exe, app_names, form_proc};
use super::*;
#[test]
fn gesture_pages_and_editors() {
    unsafe {
        InitCommonControls();
        let mut g = defaults();
        g["Enabled"] = true.into();
        g["MatchCustom"] = json!([{"Name":"浏览器","Match":["chrome.exe","msedge.exe"],"IgnoreGlobal":false,"List":[g["MatchGlobal"][0],g["MatchGlobal"][3]]}]);
        let state = RefCell::new(Editor {
            value: g.clone(),
            original: g.clone(),
            rows: Vec::new(),
            selected: None,
            page: 0,
            group: 0,
            offset: 0,
            dark: false,
        });
        let h = CreateDialogParamW(
            GetModuleHandleW(null()),
            9 as _,
            null_mut(),
            Some(dialog),
            &state as *const _ as isize,
        );
        assert!(!h.is_null());
        let click = |id| SendDlgItemMessageW(h, id, BM_CLICK, 0, 0);
        let visible = |id| GetWindowLongW(GetDlgItem(h, id), GWL_STYLE) as u32 & WS_VISIBLE != 0;
        assert!(visible(20) && !visible(100));
        render::preview(h, "gesture-settings");
        SendDlgItemMessageW(h, 94, TBM_SETPOS, 1, 21);
        SendMessageW(h, WM_HSCROLL, 0, GetDlgItem(h, 94) as isize);
        assert_eq!(text(h, 34), "21");
        set(h, 34, "15");
        assert_eq!(SendDlgItemMessageW(h, 94, TBM_GETPOS, 0, 0), 15);
        click(11);
        assert_eq!(state.borrow().value["StartDistance"], 15);
        assert!(visible(100) && visible(119) && !visible(20));
        assert_eq!(text(h, 100), "UP");
        SendMessageW(h, WM_MOUSEWHEEL, ((-120i16) as u16 as usize) << 16, 0);
        assert_eq!(
            text(h, 100),
            "UP",
            "only the pagination buttons change pages"
        );
        render::preview(h, "gesture-list");
        click(18);
        assert_eq!(text(h, 100), "Z");
        click(17);
        assert_eq!(text(h, 100), "UP");
        click(12);
        assert_eq!(SendDlgItemMessageW(h, 50, LB_GETCOUNT, 0, 0), 12);
        render::preview(h, "gesture-actions");
        click(54);
        assert_eq!(state.borrow().rules()[0]["Valid"], false);
        click(13);
        assert_eq!(SendDlgItemMessageW(h, 50, LB_GETCOUNT, 0, 0), 12);
        assert_eq!(state.borrow().rules().len(), 2);
        SendDlgItemMessageW(h, 50, LB_SETCURSEL, 2, 0);
        SendMessageW(h, WM_COMMAND, 50 | ((LBN_SELCHANGE as usize) << 16), 0);
        assert_eq!(text(h, 52), "设为专用");
        assert_eq!(IsWindowEnabled(GetDlgItem(h, 53)), 0);
        render::preview(h, "gesture-specific");
        // Disabled overrides still run an enabled global binding unless the group opts out.
        SendDlgItemMessageW(h, 50, LB_SETCURSEL, 1, 0);
        click(54);
        assert_eq!(state.borrow().row(1).unwrap()["Valid"], false);
        assert!(state.borrow().rows[1].action.contains("通用"));
        assert!(state.borrow().rows[1].action.contains("Alt+Right"));
        click(65);
        assert!(!state.borrow().rows[1].action.contains("通用"));
        click(65);
        click(54);
        assert!(!state.borrow().rows[1].action.contains("通用"));
        {
            let mut editor = state.borrow_mut();
            let mut custom = editor.row(2).unwrap().clone();
            let path = custom["Path"].as_str().unwrap().to_string();
            custom["Name"] = json!("浏览器专用");
            assert_eq!(editor.store_entry(10, None, &mut custom), Ok(2));
            assert_eq!(
                lookup(&editor.value, "chrome.exe", &path).unwrap()["Name"],
                "浏览器专用"
            );
            assert_ne!(
                lookup(&editor.value, "other.exe", &path).unwrap()["Name"],
                "浏览器专用"
            );
            editor.rules_mut().pop();
            let mut existing =
                json!({"Name":"Chrome","Match":["CHROME.exe"],"List":[],"IgnoreGlobal":false});
            assert_eq!(editor.store_entry(11, None, &mut existing), Ok(0));
            assert_eq!(editor.groups().len(), 1);
            existing["Match"] = json!(["app.exe", "chrome.exe"]);
            assert!(editor.store_entry(11, None, &mut existing).is_err());
            assert_eq!(editor.groups().len(), 1);
        }
        click(65);
        assert_eq!(state.borrow().groups()[0]["IgnoreGlobal"], true);
        assert_eq!(SendDlgItemMessageW(h, 50, LB_GETCOUNT, 0, 0), 2);
        state.borrow_mut().value["MatchCustom"] = json!([]);
        click(13);
        assert!(visible(61) && !visible(50));
        render::preview(h, "gesture-empty");
        state.borrow_mut().dark = true;
        setup(h, true);
        click(10);
        render::preview(h, "gesture-settings-dark");
        click(11);
        render::preview(h, "gesture-list-dark");
        DestroyWindow(h);
        for kind in 10..=12 {
            let entry = match kind {
                10 => g["MatchGlobal"][0].clone(),
                11 => g["MatchCustom"][0].clone(),
                _ => json!({"Sign":"","Path":""}),
            };
            let mut form = Form {
                kind,
                new_shape: kind == 12,
                entry,
                pending: None,
                shapes: g["Gestures"].as_array().unwrap().clone(),
                dark: false,
                settings: StrokeSettings::new(&state.borrow().value),
                drawing: None,
            };
            let data = RefCell::new(&mut form);
            let h = CreateDialogParamW(
                GetModuleHandleW(null()),
                kind as _,
                null_mut(),
                Some(form_proc),
                &data as *const _ as isize,
            );
            assert!(!h.is_null());
            if kind == 10 {
                assert_eq!(text(h, 73), "发送快捷键");
                assert_eq!(
                    GetWindowLongW(GetDlgItem(h, 78), GWL_STYLE) as u32 & WS_VISIBLE,
                    0
                );
                SendDlgItemMessageW(h, 83, BM_CLICK, 0, 0);
                assert_ne!(
                    GetWindowLongW(GetDlgItem(h, 78), GWL_STYLE) as u32 & WS_VISIBLE,
                    0
                );
                SendDlgItemMessageW(h, 83, BM_CLICK, 0, 0);
                SendDlgItemMessageW(h, 80, LB_SETCURSEL, 0, 0);
                SendMessageW(h, WM_COMMAND, 80 | ((LBN_SELCHANGE as usize) << 16), 0);
                SendDlgItemMessageW(h, 75, BM_CLICK, 0, 0);
                assert_eq!(
                    data.borrow().entry["Actions"][1],
                    json!(["SendKeys", "Ctrl+C"])
                );
            } else if kind == 11 {
                set(h, 78, "");
                set(h, 72, "");
                SendMessageW(h, WM_COMMAND, 84 | ((CBN_DROPDOWN as usize) << 16), 0);
                combo(h, 84, ["选择运行中的软件…", "Example.EXE"].into_iter(), 1);
                SendMessageW(h, WM_COMMAND, 84 | ((CBN_SELENDOK as usize) << 16), 0);
                assert_eq!(text(h, 78), "Example.EXE");
                add_exe(h, r"C:\Program Files\Demo\Example.EXE");
                add_exe(h, "example.exe");
                assert_eq!(text(h, 78), "Example.EXE");
                assert_eq!(text(h, 72), "Example");
                set(h, 72, "浏览器");
                set(h, 78, "chrome.exe\r\nmsedge.exe");
                SendDlgItemMessageW(h, 84, CB_SETCURSEL, 0, 0);
            } else if kind == 12 {
                let input = |m, x: isize, y: isize| SendDlgItemMessageW(h, 71, m, 0, x | (y << 16));
                input(WM_LBUTTONDOWN, 10, 10);
                input(WM_LBUTTONUP, 23, 10);
                assert_eq!(data.borrow().entry["Path"], "", "start distance is 15 px");
                input(WM_LBUTTONDOWN, 10, 10);
                input(WM_MOUSEMOVE, 32, 22);
                input(WM_LBUTTONUP, 80, 42);
                assert_eq!(data.borrow().entry["Path"], "R");
                input(WM_LBUTTONDOWN, 10, 10);
                input(WM_MOUSEMOVE, 80, 10);
                input(WM_LBUTTONUP, 80, 70);
                assert_eq!(data.borrow().entry["Path"], "RD");
                input(WM_LBUTTONDOWN, 10, 10);
                input(WM_MOUSEMOVE, 28, 10);
                input(WM_LBUTTONUP, 18, 10);
                assert_eq!(data.borrow().entry["Path"], "", "discard invalid redraws");
            }
            if kind == 10 {
                let choose = |i| {
                    SendDlgItemMessageW(h, 80, LB_SETCURSEL, i, 0);
                    SendMessageW(h, WM_COMMAND, 80 | ((LBN_SELCHANGE as usize) << 16), 0);
                };
                choose(2);
                assert_eq!(text(h, 74), "Ctrl+C");
                set(h, 74, "Ctrl+V");
                SendDlgItemMessageW(h, 75, BM_CLICK, 0, 0);
                assert_eq!(
                    data.borrow().entry["Actions"][1],
                    json!(["SendKeys", "Ctrl+V"])
                );
                choose(2);
                SendDlgItemMessageW(h, 81, BM_CLICK, 0, 0);
                assert_eq!(
                    data.borrow().entry["Actions"],
                    g["MatchGlobal"][0]["Actions"]
                );
                choose(1);
                set(h, 74, "Ctrl+L");
                choose(0);
                assert_eq!(data.borrow().entry["Actions"][0][1], "Ctrl+L");
                choose(1);
                set(h, 74, "PageUp");
                SendDlgItemMessageW(h, 75, BM_CLICK, 0, 0);
                render::preview(h, "gesture-editor-10");
                let select = |id, i| {
                    SendDlgItemMessageW(h, id, CB_SETCURSEL, i, 0);
                    SendMessageW(
                        h,
                        WM_COMMAND,
                        id as usize | ((CBN_SELCHANGE as usize) << 16),
                        0,
                    );
                };
                select(73, 1);
                assert_eq!(text(h, 73), "窗口操作");
                assert_eq!(text(h, 86), "最大化");
                assert_eq!(
                    GetWindowLongW(GetDlgItem(h, 74), GWL_STYLE) as u32 & WS_VISIBLE,
                    0
                );
                select(86, 3);
                choose(0);
                assert_eq!(
                    data.borrow().entry["Actions"][0],
                    json!(["Window", "Center"])
                );
                choose(1);
                assert_eq!(text(h, 86), "居中");
                assert_eq!(action_label(&data.borrow().entry["Actions"]), "窗口 · 居中");
                set(h, 72, "窗口居中");
                render::preview(h, "gesture-editor-window");
                select(73, 2);
                assert_ne!(
                    GetWindowLongW(GetDlgItem(h, 87), GWL_STYLE) as u32 & WS_VISIBLE,
                    0
                );
                set(h, 74, r"C:\Tools\Example.exe");
                choose(0);
                assert_eq!(
                    data.borrow().entry["Actions"][0],
                    json!(["Execute", r"C:\Tools\Example.exe"])
                );
                select(73, 4);
                select(86, 2);
                SendDlgItemMessageW(h, 83, BM_CLICK, 0, 0);
                assert_eq!(
                    data.borrow().entry["Actions"][1],
                    json!(["Screenshot", "OCR"])
                );
                SendDlgItemMessageW(h, 83, BM_CLICK, 0, 0);
                choose(2);
                assert_eq!(text(h, 86), TOOLS[OCR].1);
            } else {
                render::preview(h, &format!("gesture-editor-{kind}"));
            }
            DestroyWindow(h);
        }
    }
}

#[test]
fn software_names_are_normalized_and_checked() {
    assert_eq!(
        app_names(" \"D:\\Test App\\My Tool.exe\" ; MY TOOL.EXE，Code\nApp.exe").unwrap(),
        ["My Tool.exe", "Code.exe", "App.exe"]
    );
    for invalid in [
        "",
        "   .exe",
        "C:\\Tools\\ .exe",
        "a.cmd",
        r"C:\folder\",
        ".exe",
        "bad*.exe",
        "demo.exe.exe /flag",
    ] {
        assert!(app_names(invalid).is_err(), "{invalid}");
    }
}
