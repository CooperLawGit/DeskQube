use super::*;
use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};
pub fn usage() -> Option<u32> {
    stats().map(|v| v.0)
}
fn stats() -> Option<(u32, u64)> {
    use windows_sys::Win32::System::SystemInformation::*;
    unsafe {
        let mut s: MEMORYSTATUSEX = zeroed();
        s.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut s) != 0).then_some((s.dwMemoryLoad, s.ullAvailPhys))
    }
}
pub unsafe fn foreground() -> u32 {
    let mut id = 0;
    GetWindowThreadProcessId(GetForegroundWindow(), &mut id);
    id
}
pub unsafe fn clean(front: u32) -> String {
    let me = GetCurrentProcessId();
    let mut session = 0;
    if ProcessIdToSessionId(me, &mut session) == 0 {
        return "会话不可用".into();
    }

    let mut ids = vec![0; 1024];
    let mut bytes = 0;
    loop {
        let capacity = (ids.len() * 4) as u32;
        if K32EnumProcesses(ids.as_mut_ptr(), capacity, &mut bytes) == 0 {
            return "读取失败".into();
        }
        if bytes < capacity {
            break;
        }
        ids.resize(ids.len() * 2, 0);
    }
    let before = stats().map(|s| s.1);
    let mut count = 0;

    let mut attempted = false;
    for &id in &ids[..bytes as usize / 4] {
        let mut sid = 0;
        if id == 0
            || id == me
            || id == front
            || ProcessIdToSessionId(id, &mut sid) == 0
            || sid != session
            || id == foreground()
        {
            continue;
        }
        attempted = true;
        let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            continue;
        }
        count += u32::from(K32EmptyWorkingSet(process) != 0);
        CloseHandle(process);
    }
    if count > 0 {
        summary(count, before, stats().map(|s| s.1))
    } else if attempted {
        "清理失败".into()
    } else {
        "无需清理".into()
    }
}
fn summary(count: u32, before: Option<u64>, after: Option<u64>) -> String {
    let mb = before
        .zip(after)
        .map_or(0, |(a, b)| b.saturating_sub(a) >> 20);
    if mb > 0 {
        format!("内存已清理 · {count} 项 · 可用 +{mb} MB")
    } else {
        format!("内存已清理 · {count} 项")
    }
}

#[derive(Default)]
struct CtrlTap {
    down: Option<(u32, u32)>,
    last: Option<u32>,
}
impl CtrlTap {
    fn event(&mut self, key: u32, down: bool, t: u32) -> bool {
        if key == 0 {
            *self = Self::default();
            return false;
        }
        if down {
            if let Some((k, _)) = self.down {
                if k != key {
                    *self = Self::default();
                }
            } else {
                self.down = Some((key, t));
            }
            return false;
        }
        if !self
            .down
            .take()
            .is_some_and(|(k, start)| k == key && t.wrapping_sub(start) <= 350)
        {
            self.last = None;
            return false;
        }
        if self
            .last
            .take()
            .is_some_and(|last| t.wrapping_sub(last) <= 400)
        {
            return true;
        }
        self.last = Some(t);
        false
    }
}
#[test]
#[ignore = "briefly install and remove the real shared keyboard hook"]
fn shared_shortcut_hook_is_released() {
    unsafe {
        let h = CreateWindowExW(
            0,
            w!("STATIC"),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        shortcut(h, false, true);
        let hook = HOOK.get();
        assert!(!hook.is_null());
        shortcut(h, true, true);
        assert_eq!(HOOK.get(), hook);
        assert!(DOUBLE_CTRL.get() && WIN_SEARCH.get());
        post_search();
        let mut msg = zeroed();
        assert_ne!(
            PeekMessageW(&mut msg, h, WM_HOTKEY, WM_HOTKEY, PM_REMOVE),
            0
        );
        let mut cfg = Settings::default();
        cfg.0["Search"]["Enabled"] = serde_json::json!(true);
        assert!(cfg.matches_hotkey(msg.wParam, msg.lParam));
        shortcut(h, true, false);
        assert_eq!(HOOK.get(), hook);
        assert!(!WIN_SEARCH.get());
        shortcut(h, false, false);
        assert!(HOOK.get().is_null());
        DestroyWindow(h);
    }
}

#[test]
fn only_win_f_is_consumed() {
    let mut state = None;
    for flags in [
        0,
        MOD_CONTROL,
        MOD_WIN | MOD_ALT,
        MOD_WIN | MOD_SHIFT,
        MOD_WIN | MOD_CONTROL,
    ] {
        assert_eq!(search_event(&mut state, true, flags), None);
        assert_eq!(search_event(&mut state, true, MOD_WIN), None);
        assert_eq!(search_event(&mut state, false, 0), None);
    }
    assert_eq!(search_event(&mut state, true, MOD_WIN), Some(true));
    assert_eq!(search_event(&mut state, true, MOD_WIN), Some(false));
    assert_eq!(search_event(&mut state, true, 0), Some(false));
    assert_eq!(search_event(&mut state, false, 0), Some(false));
    assert_eq!(search_event(&mut state, false, 0), None);
    assert_eq!(search_event(&mut state, true, MOD_WIN), Some(true));
}
// Latch the initial chord until F is released. Only the first captured down opens search.
fn search_event(held: &mut Option<bool>, down: bool, modifiers: u32) -> Option<bool> {
    if !down {
        return held.take().unwrap_or(false).then_some(false);
    }
    let first = held.is_none();
    held.get_or_insert(modifiers == MOD_WIN).then_some(first)
}
thread_local! {
 static HOOK:std::cell::Cell<HHOOK>=const{std::cell::Cell::new(null_mut())};
 static TAP:RefCell<CtrlTap>=RefCell::default();
 static OWNER:std::cell::Cell<HWND>=const{std::cell::Cell::new(null_mut())};
 static DOUBLE_CTRL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
 static WIN_SEARCH:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
 static HELD_F:std::cell::Cell<Option<bool>>=const{std::cell::Cell::new(None)};
}
pub fn cancel_tap() {
    TAP.replace(CtrlTap::default());
}
unsafe fn post_search() {
    PostMessageW(
        OWNER.get(),
        WM_HOTKEY,
        47,
        ((VK_F as isize) << 16) | MOD_WIN as isize,
    );
}
unsafe extern "system" fn keyboard(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        if WIN_SEARCH.get() && k.vkCode == VK_F as u32 && k.flags & LLKHF_INJECTED == 0 {
            let down = k.flags & LLKHF_UP == 0;
            let mut held = HELD_F.get();
            let mut flags = 0;
            if down && held.is_none() {
                for (key, mask) in [
                    (VK_LWIN, MOD_WIN),
                    (VK_RWIN, MOD_WIN),
                    (VK_CONTROL, MOD_CONTROL),
                    (VK_MENU, MOD_ALT),
                    (VK_SHIFT, MOD_SHIFT),
                ] {
                    if GetAsyncKeyState(key as i32) < 0 {
                        flags |= mask;
                    }
                }
            }
            let action = search_event(&mut held, down, flags);
            HELD_F.set(held);
            if let Some(first) = action {
                if first {
                    cancel_tap();
                    // An unassigned virtual key prevents the remaining Win-up opening Start.
                    let mut mask: [INPUT; 2] = zeroed();
                    for input in &mut mask {
                        input.r#type = INPUT_KEYBOARD;
                        input.Anonymous.ki.wVk = 0xe8;
                    }
                    mask[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
                    SendInput(2, mask.as_ptr(), size_of::<INPUT>() as i32);
                    post_search();
                }
                return 1;
            }
        }
        if !DOUBLE_CTRL.get() {
            return CallNextHookEx(null_mut(), code, w, l);
        }
        let key = if !matches!(k.vkCode, 162 | 163)
            || k.flags & LLKHF_INJECTED != 0
            || [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|v| GetAsyncKeyState(*v as i32) < 0)
        {
            0
        } else {
            k.vkCode
        };
        if TAP.with_borrow_mut(|tap| tap.event(key, k.flags & LLKHF_UP == 0, k.time)) {
            PostMessageW(OWNER.get(), taskbar::CLEAN, 0, 0);
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}
pub unsafe fn shortcut(owner: HWND, double_ctrl: bool, win_search: bool) {
    let on = double_ctrl || win_search;
    DOUBLE_CTRL.set(double_ctrl);
    if WIN_SEARCH.replace(win_search) != win_search {
        HELD_F.set((win_search && GetAsyncKeyState(VK_F as i32) < 0).then_some(false));
    }
    cancel_tap();
    OWNER.set(owner);
    if on == !HOOK.get().is_null() {
        return;
    }
    if on {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), GetModuleHandleW(null()), 0);
        if hook.is_null() {
            warn("无法启用键盘监听，Win + F 或双击 Ctrl 无法工作。请从托盘打开功能或在设置中更换快捷键。");
        }
        HOOK.set(hook);
    } else {
        UnhookWindowsHookEx(HOOK.replace(null_mut()));
    }
}
