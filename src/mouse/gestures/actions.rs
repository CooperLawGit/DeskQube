use super::*;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub(super) enum Step {
    Keys(u32),
    Window(String),
    Execute(String, String),
    Internal(String),
    Capture(Option<usize>),
    Clipboard(String),
    Click(String),
    Delay(u32),
}
fn chord(s: &str) -> Option<u32> {
    let mut keys = s.split('+').map(|s| s.trim().to_ascii_uppercase());
    let last = keys.next_back()?;
    let vk = match last.as_str() {
        "LEFT" => VK_LEFT,
        "RIGHT" => VK_RIGHT,
        "UP" => VK_UP,
        "DOWN" => VK_DOWN,
        "TAB" => VK_TAB,
        "PGUP" | "PAGEUP" => VK_PRIOR,
        "PGDN" | "PAGEDOWN" => VK_NEXT,
        "HOME" => VK_HOME,
        "END" => VK_END,
        "ENTER" => VK_RETURN,
        "SPACE" => VK_SPACE,
        "DEL" | "DELETE" => VK_DELETE,
        "ESC" => VK_ESCAPE,
        "BACKSPACE" => VK_BACK,
        "MINUS" | "-" => VK_OEM_MINUS,
        "PLUS" | "=" => VK_OEM_PLUS,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => s.as_bytes()[0] as u16,
        s => {
            VK_F1
                + s.strip_prefix('F')?
                    .parse::<u16>()
                    .ok()
                    .filter(|n| (1..=24).contains(n))?
                - 1
        }
    };
    let mut key = u32::from(vk);
    for part in keys {
        let mask = match part.as_str() {
            "CTRL" | "CONTROL" => 0x20000,
            "ALT" => 0x40000,
            "SHIFT" => 0x10000,
            "WIN" => 0x80000,
            _ => return None,
        };
        if key & mask != 0 {
            return None;
        }
        key |= mask;
    }
    Some(key)
}

pub(super) fn parse(v: &Value) -> Option<Vec<Step>> {
    let list = v.as_array()?;
    if !(1..=32).contains(&list.len()) {
        return None;
    }
    list.iter()
        .map(|row| {
            let parts = row.as_array()?;
            let name = parts.first()?.as_str()?;
            let arg = parts.get(1)?.as_str()?;
            if arg.is_empty()
                || arg.len() > 4096
                || arg.contains('\0')
                || !(parts.len() == 2 || parts.len() == 3 && name == "Execute")
            {
                return None;
            }
            Some(match name {
                "SendKeys" => Step::Keys(chord(arg)?),
                "Window"
                    if matches!(
                        arg,
                        "Maximize" | "Minimize" | "Restore" | "Top" | "Center" | "Close"
                    ) =>
                {
                    Step::Window(arg.into())
                }
                "Execute" if arg.to_ascii_lowercase().ends_with(".exe") && !arg.contains('"') => {
                    let args = if parts.len() == 3 {
                        parts[2].as_str()?
                    } else {
                        ""
                    };
                    if args.len() > 4096 || args.contains('\0') {
                        return None;
                    }
                    Step::Execute(arg.into(), args.into())
                }
                "Internal" if matches!(arg, "Settings" | "Search" | "ClipboardMenu" | "Pen") => {
                    Step::Internal(arg.into())
                }
                "Screenshot" => Step::Capture(match arg {
                    "Stick" => None,
                    "OCR" => Some(OCR),
                    "PiP" => Some(LIVE),
                    "Edit" => Some(EDIT),
                    "Picker" => Some(PICK),
                    "Scroll" => Some(SCROLL),
                    _ => return None,
                }),
                "SetClipboard" => Step::Clipboard(arg.into()),
                "SendClick" if matches!(arg, "left" | "middle" | "right") => {
                    Step::Click(arg.into())
                }
                "Delay" => Step::Delay(
                    arg.parse::<u32>()
                        .ok()
                        .filter(|ms| (1..=10000).contains(ms))?,
                ),
                _ => return None,
            })
        })
        .collect()
}

pub(super) unsafe fn executable(target: HWND) -> Option<String> {
    let mut pid = 0;
    GetWindowThreadProcessId(target, &mut pid);
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let mut long = Vec::new();
    let path = if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0 {
        Some(&buf[..len as usize])
    } else if GetLastError() == ERROR_INSUFFICIENT_BUFFER {
        long.resize(32768, 0);
        len = long.len() as u32;
        (QueryFullProcessImageNameW(handle, 0, long.as_mut_ptr(), &mut len) != 0)
            .then(|| &long[..len as usize])
    } else {
        None
    };
    CloseHandle(handle);
    String::from_utf16(path?.rsplit(|&c| c == b'\\' as u16).next()?).ok()
}

fn chord_inputs(key: u32) -> Vec<INPUT> {
    let mut inputs = Vec::with_capacity(10);
    for (mask, code) in [
        (0x80000, VK_LWIN),
        (0x20000, VK_CONTROL),
        (0x40000, VK_MENU),
        (0x10000, VK_SHIFT),
        (255, (key & 255) as u16),
    ] {
        if key & mask != 0 {
            let mut input: INPUT = unsafe { zeroed() };
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = code;
            if matches!(code, VK_PRIOR..=VK_DOWN | VK_DELETE | VK_LWIN) {
                input.Anonymous.ki.dwFlags = KEYEVENTF_EXTENDEDKEY;
            }
            inputs.push(input);
        }
    }
    for i in (0..inputs.len()).rev() {
        let mut input = inputs[i];
        unsafe { input.Anonymous.ki.dwFlags |= KEYEVENTF_KEYUP };
        inputs.push(input);
    }
    inputs
}
#[cfg(test)]
thread_local! { pub(super) static SENT: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) }; }
#[cfg(test)]
unsafe fn send(inputs: &[INPUT]) -> bool {
    SENT.with_borrow_mut(|sent| {
        for input in inputs {
            assert_eq!(input.r#type, INPUT_MOUSE);
            sent.push(input.Anonymous.mi.dwFlags);
        }
    });
    true
}
#[cfg(not(test))]
unsafe fn send(inputs: &[INPUT]) -> bool {
    let n = inputs.len();
    let sent = SendInput(n as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) as usize;
    if sent > 0 && sent < n {
        let releases = &inputs[sent.max(n - sent)..];
        SendInput(
            releases.len() as u32,
            releases.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    }
    sent == n
}
pub(super) unsafe fn click(button: &str) -> bool {
    let flags = match button {
        "left" => [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP],
        "middle" => [MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP],
        _ => [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP],
    };
    send(&flags.map(|flag| {
        let mut input: INPUT = zeroed();
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi.dwFlags = flag;
        input
    }))
}

type Sequence = (Release, std::vec::IntoIter<Step>);
thread_local! {static WAITING:RefCell<Option<Sequence>>=const{RefCell::new(None)};}
pub(crate) unsafe fn cancel(owner: HWND) {
    if WAITING.take().is_some() {
        KillTimer(owner, 19);
    }
}
unsafe extern "system" fn resume(h: HWND, _: u32, _: usize, _: u32) {
    KillTimer(h, 19);
    if let Some((release, steps)) = WAITING.take() {
        run(h, release, steps)
    }
}
pub(super) unsafe fn run(owner: HWND, release: Release, mut steps: std::vec::IntoIter<Step>) {
    let target = release.target;
    while let Some(step) = steps.next() {
        if GetForegroundWindow() != target || !unmodified() {
            return;
        }
        let ok = match step {
            Step::Keys(key) => send(&chord_inputs(key)),
            Step::Click(button) => {
                if !release.at_cursor() {
                    return;
                }
                click(&button)
            }
            Step::Clipboard(text) => bitmap::text(owner, &text),
            Step::Execute(path, args) => {
                ShellExecuteW(
                    owner,
                    w!("open"),
                    wide(&path).as_ptr(),
                    wide(&args).as_ptr(),
                    null(),
                    SW_SHOWNORMAL,
                ) as isize
                    > 32
            }
            Step::Delay(ms) => {
                if SetTimer(owner, 19, ms, Some(resume)) != 0 {
                    WAITING.set(Some((release, steps)));
                    return;
                }
                false
            }
            Step::Window(cmd) => match cmd.as_str() {
                "Close" => PostMessageW(target, WM_CLOSE, 0, 0) != 0,
                "Center" => {
                    let mut info: MONITORINFO = zeroed();
                    info.cbSize = size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(
                        MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST),
                        &mut info,
                    ) == 0
                    {
                        return;
                    }
                    let Area(_, _, w, h) = rect(target);
                    let r = info.rcWork;
                    SetWindowPos(
                        target,
                        null_mut(),
                        (r.left + r.right - w) / 2,
                        (r.top + r.bottom - h) / 2,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
                    ) != 0
                }
                "Top" => {
                    SetWindowPos(
                        target,
                        if GetWindowLongW(target, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0 {
                            HWND_TOPMOST
                        } else {
                            HWND_NOTOPMOST
                        },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
                    ) != 0
                }
                _ => {
                    ShowWindowAsync(
                        target,
                        match cmd.as_str() {
                            "Minimize" => SW_MINIMIZE,
                            "Maximize" => SW_MAXIMIZE,
                            _ => SW_RESTORE,
                        },
                    ) != 0
                }
            },
            Step::Internal(cmd) => match cmd.as_str() {
                "Settings" => PostMessageW(owner, OPEN, 0, 0) != 0,
                _ => APP.with(|app| {
                    let Ok(mut a) = app.try_borrow_mut() else {
                        return false;
                    };
                    let Some(a) = a.as_mut() else { return false };
                    let tool = match cmd.as_str() {
                        "Search" => SEARCH,
                        "Pen" => PEN,
                        _ => HISTORY,
                    };
                    if !a.cfg.tool(tool) {
                        return false;
                    }
                    a.launch(tool, target);
                    true
                }),
            },
            Step::Capture(mode) => {
                APP.with(|app| {
                    let Ok(a) = app.try_borrow() else {
                        return false;
                    };
                    a.as_ref()
                        .is_some_and(|a| a.cfg.enabled(0) && mode.is_none_or(|m| a.cfg.tool(m)))
                }) && PostMessageW(owner, HOTKEY_CAPTURE, mode.map_or(5, |m| 40 + m), 0) != 0
            }
        };
        if !ok {
            warn("手势动作执行失败，请检查目标窗口、程序路径或相应功能是否开启。");
            return;
        }
    }
}

#[test]
fn delayed_click_must_not_follow_the_cursor_to_another_window() {
    unsafe {
        assert!(register_class());
        let other = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let mut stroke = Stroke::new((0, 0), 0, other, &defaults());
        stroke.update((75, 0), 1);
        assert!(!stroke.release().at_cursor());
        DestroyWindow(other);
    }
}

#[test]
fn new_right_press_cancels_delayed_actions() {
    unsafe {
        assert!(register_class());
        let owner = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let mut g = Gesture {
            owner,
            ..Gesture::default()
        };
        let steps = vec![Step::Click("left".into())].into_iter();
        let release = Stroke::new((0, 0), 0, owner, &defaults()).release();
        WAITING.set(Some((release, steps)));
        g.right_button(WM_RBUTTONDOWN, (0, 0), 100);
        assert!(
            WAITING.take().is_none(),
            "old actions could dismiss the next menu"
        );
        DestroyWindow(owner);
    }
}

#[test]
fn shortcuts_press_modifiers_and_release_in_reverse_order() {
    assert_eq!(chord("Ctrl+Shift+Tab"), Some(0x30009));
    assert_eq!(chord("Alt+Left"), Some(0x40025));
    assert!(chord("Ctrl+Ctrl+C").is_none());
    for (_, _, _, text) in DEFAULTS.iter().filter(|v| !v.3.is_empty()) {
        let key = chord(text).unwrap();
        let inputs = chord_inputs(key);
        let n = inputs.len() / 2;
        unsafe {
            assert_eq!(inputs[n - 1].Anonymous.ki.wVk, (key & 255) as u16);
            for (down, up) in inputs[..n].iter().zip(inputs[n..].iter().rev()) {
                let (down, up) = (down.Anonymous.ki, up.Anonymous.ki);
                assert_eq!(down.wVk, up.wVk);
                assert_eq!(down.dwFlags | KEYEVENTF_KEYUP, up.dwFlags);
            }
        }
    }
}
