//! Opt-in check of DeskQube.exe with its own settings. No global input injection.
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr::{null, null_mut},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::core::w;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn until(label: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(5), "{label}");
        sleep(Duration::from_millis(15));
    }
}

struct Instance(Child);

struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        let folder = self.0.join("DeskQube");
        for name in ["settings.json", "settings.json.new"] {
            let _ = fs::remove_file(folder.join(name));
        }
        let _ = fs::remove_dir(folder);
        let _ = fs::remove_dir(&self.0);
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Instance {
    fn start(root: &Path) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_DeskQube"))
                .env("LOCALAPPDATA", root)
                .spawn()
                .unwrap(),
        )
    }
    unsafe fn window(&self, title: &str) -> HWND {
        let mut h = null_mut();
        let name = wide(title);
        until(title, || {
            h = null_mut();
            loop {
                h = FindWindowExW(null_mut(), h, null(), name.as_ptr());
                if h.is_null() {
                    return false;
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, &mut pid);
                if pid == self.0.id() && (title == "DeskQube" || IsWindowVisible(h) != 0) {
                    return true;
                }
            }
        });
        h
    }
    unsafe fn stop(mut self, owner: HWND) {
        assert_ne!(PostMessageW(owner, WM_CLOSE, 0, 0), 0);
        until("exit", || self.0.try_wait().unwrap().is_some());
        assert!(self.0.wait().unwrap().success());
    }
}

unsafe fn send(h: HWND, msg: u32, w: usize, l: isize) -> usize {
    let mut result = 0;
    assert!(!h.is_null());
    assert_ne!(
        SendMessageTimeoutW(h, msg, w, l, SMTO_ABORTIFHUNG, 3000, &mut result),
        0,
        "message {msg} to control {}",
        GetDlgCtrlID(h)
    );
    result
}

unsafe fn text(h: HWND, id: i32) -> String {
    let mut buf = [0u16; 256];
    let n = send(
        GetDlgItem(h, id),
        WM_GETTEXT,
        buf.len(),
        buf.as_mut_ptr() as isize,
    );
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn set(h: HWND, id: i32, value: &str) {
    assert_ne!(
        send(
            GetDlgItem(h, id),
            WM_SETTEXT,
            0,
            wide(value).as_ptr() as isize
        ),
        0
    );
}

unsafe fn click(h: HWND, id: i32) {
    let c = GetDlgItem(h, id);
    assert_ne!(IsWindowVisible(c), 0, "control {id}");
    send(c, BM_CLICK, 0, 0);
}

unsafe fn close(h: HWND, id: i32) {
    let parent = GetWindow(h, GW_OWNER);
    click(h, id);
    until("dialog result", || {
        IsWindow(h) == 0 && IsWindowEnabled(parent) != 0
    });
}

// A non-activating test window gives the process picker a known, non-private entry.
unsafe fn select_running_app(group: HWND) {
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_str().unwrap();
    let target = CreateWindowExW(
        WS_EX_NOACTIVATE,
        w!("Static"),
        w!("DeskQube test"),
        WS_POPUP | WS_VISIBLE,
        -100,
        -100,
        1,
        1,
        null_mut(),
        null_mut(),
        null_mut(),
        null(),
    );
    assert!(!target.is_null());
    let picker = GetDlgItem(group, 84);
    send(picker, CB_SHOWDROPDOWN, 1, 0);
    DestroyWindow(target);
    let index = send(
        picker,
        CB_FINDSTRINGEXACT,
        usize::MAX,
        wide(name).as_ptr() as isize,
    );
    assert!((index as isize) > 0, "missing running app");
    send(picker, CB_SETCURSEL, index, 0);
    send(
        group,
        WM_COMMAND,
        84 | ((CBN_SELENDOK as usize) << 16),
        picker as isize,
    );
    send(picker, CB_SHOWDROPDOWN, 0, 0);
    assert_eq!(text(group, 78), name);
    assert_eq!(text(group, 72), exe.file_stem().unwrap().to_str().unwrap());
}

#[test]
#[ignore = "requires a Windows tray and no other DeskQube instance"]
fn gesture_settings_survive_restart() {
    if std::env::var_os("DESKQUBE_GESTURE_TEST").is_none() {
        return;
    }
    let dir = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("gestures-{}", std::process::id()));
    let folder = dir.join("DeskQube");
    let path = folder.join("settings.json");
    fs::create_dir(&dir).unwrap();
    let profile = Profile(dir);
    fs::create_dir(&folder).unwrap();
    let rule = json!({"Path":"U","Valid":true,"Name":"测试","Actions":[["Delay","50"]]});
    let seed = json!({"Modules":{"ScreenshotEnabled":false,"MouseSelectionEnabled":false,"EyeCareEnabled":false},
        "MouseGesture":{"MatchGlobal":[rule]}});
    fs::write(&path, seed.to_string()).unwrap();
    for restart in [false, true] {
        unsafe {
            let app = Instance::start(&profile.0);
            let owner = app.window("DeskQube");
            assert_ne!(PostMessageW(owner, WM_APP, 1, WM_LBUTTONUP as isize), 0);
            let main = app.window("DeskQube · 桌面魔方");
            click(main, 105);
            assert_eq!(
                send(GetDlgItem(main, 118), BM_GETCHECK, 0, 0),
                restart as usize
            );
            let open = |h, id, title| {
                let button = GetDlgItem(h, id);
                assert_ne!(IsWindowVisible(button), 0, "open {id}");
                assert_ne!(PostMessageW(button, BM_CLICK, 0, 0), 0);
                app.window(title)
            };
            let editor = open(main, if restart { 175 } else { 172 }, "鼠标手势 · DeskQube");
            if !restart {
                click(editor, 20);
                set(editor, 34, "17");
                click(editor, 11);
                assert_eq!(text(editor, 100), "UP");
                send(editor, WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, 0);
                assert_eq!(text(editor, 100), "UP");
                click(editor, 18);
                assert_eq!(text(editor, 100), "Z");
                click(editor, 17);
                assert_eq!(text(editor, 100), "UP");
                let shape = open(editor, 19, "编辑手势");
                set(shape, 72, "测试折线");
                let canvas = GetDlgItem(shape, 71);
                send(canvas, WM_LBUTTONDOWN, 1, 30 | (30 << 16));
                send(canvas, WM_MOUSEMOVE, 1, 100 | (30 << 16));
                send(canvas, WM_MOUSEMOVE, 1, 100 | (110 << 16));
                send(canvas, WM_LBUTTONUP, 0, 30 | (110 << 16));
                close(shape, IDOK);
                assert_eq!(text(editor, 104), "测试折线");
                click(editor, 12);
                assert_eq!(send(GetDlgItem(editor, 50), LB_GETCOUNT, 0, 0), 1);
                click(editor, 13);
                let group = open(editor, 61, "添加软件");
                select_running_app(group);
                set(group, 72, "");
                set(group, 78, "C:\\Apps\\Demo.exe\r\nDEMO.EXE\r\nSample");
                close(group, IDOK);
                assert_eq!(text(editor, 60), "Demo");
                let duplicate = open(editor, 61, "添加软件");
                set(duplicate, 78, "demo.exe");
                close(duplicate, IDOK);
                assert_eq!(send(GetDlgItem(editor, 60), CB_GETCOUNT, 0, 0), 1);
                let manage = open(editor, 62, "管理软件");
                set(manage, 72, "验收组");
                close(manage, IDOK);
                assert_eq!(text(editor, 60), "验收组");
                assert_eq!(text(editor, 52), "设为专用");
                let action = open(editor, 52, "编辑手势动作");
                assert_eq!(text(action, 74), "50");
                set(action, 74, "160");
                close(action, IDOK);
                assert_eq!(text(editor, 52), "修改动作");
                close(editor, IDOK);
                assert_eq!(send(GetDlgItem(main, 118), BM_GETCHECK, 0, 0), 1);
                close(main, IDOK);
            } else {
                assert_eq!(text(editor, 66), "Demo.exe、Sample.exe");
                assert_eq!(text(editor, 60), "验收组");
                let action = open(editor, 52, "编辑手势动作");
                assert_eq!(text(action, 74), "160");
                set(action, 74, "999");
                close(action, IDCANCEL);
                click(editor, 10);
                assert_eq!(text(editor, 34), "17");
                close(editor, IDOK);
                close(main, IDOK);
            }
            app.stop(owner);
        }
        let cfg: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let g = &cfg["MouseGesture"];
        assert_eq!(g["Enabled"], true);
        assert_eq!(g["Gestures"][24], json!({"Path":"RDL","Sign":"测试折线"}));
        assert_eq!(g["StartDistance"], 17);
        assert_eq!(
            g["MatchCustom"][0]["Match"],
            json!(["Demo.exe", "Sample.exe"])
        );
        assert_eq!(
            g["MatchCustom"][0]["List"][0]["Actions"],
            json!([["Delay", "160"]])
        );
        assert_eq!(g["MatchGlobal"][0], rule);
    }
    drop(profile);
    assert!(!folder.exists());
}
