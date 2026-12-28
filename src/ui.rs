use super::*;
pub unsafe fn rect(h: HWND) -> Area {
    let mut r = zeroed();
    GetWindowRect(h, &mut r);
    Area(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
pub unsafe fn drag_window(h: HWND, offset: &mut Option<Point>, m: u32, w: usize, p: Point) {
    match m {
        WM_LBUTTONDOWN => {
            let a = rect(h);
            *offset = Some((p.0 - a.0, p.1 - a.1));
            SetCapture(h);
        }
        WM_MOUSEMOVE if w & 1 != 0 && GetCapture() == h => {
            if let Some((x, y)) = *offset {
                SetWindowPos(
                    h,
                    null_mut(),
                    p.0 - x,
                    p.1 - y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER,
                );
            }
        }
        WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED => {
            *offset = None;
            if GetCapture() == h {
                ReleaseCapture();
            }
        }
        _ => (),
    }
}
pub unsafe fn desktop() -> Area {
    Area(
        GetSystemMetrics(SM_XVIRTUALSCREEN),
        GetSystemMetrics(SM_YVIRTUALSCREEN),
        GetSystemMetrics(SM_CXVIRTUALSCREEN),
        GetSystemMetrics(SM_CYVIRTUALSCREEN),
    )
}
pub unsafe fn cursor() -> Point {
    let mut p = zeroed();
    GetCursorPos(&mut p);
    (p.x, p.y)
}
pub unsafe fn popup(Area(x, y, w, h): Area, top: bool, flags: u32) -> Option<HWND> {
    let win = CreateWindowExW(
        WS_EX_TOOLWINDOW | flags | if top { WS_EX_TOPMOST } else { 0 },
        NAME,
        NAME,
        WS_POPUP,
        x,
        y,
        w,
        h,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    (!win.is_null()).then_some(win)
}
pub unsafe fn outline(dc: HDC, Area(x, y, w, h): Area, color: u32) {
    let brush = GetStockObject(DC_BRUSH);
    SetDCBrushColor(dc, color);
    FrameRect(
        dc,
        &RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        brush,
    );
}
pub unsafe fn label(dc: HDC, x: i32, y: i32, s: &str) {
    SetTextColor(dc, 0xffffff);
    SetBkColor(dc, 0x292423);
    let txt = wide(s);
    let mut size = zeroed();
    GetTextExtentPoint32W(dc, txt.as_ptr(), (txt.len() - 1) as i32, &mut size);
    let r = RECT {
        left: x,
        top: y,
        right: x + size.cx + 4,
        bottom: y + size.cy,
    };
    SetDCBrushColor(dc, 0x292423);
    FillRect(dc, &r, GetStockObject(DC_BRUSH));
    render::text16(dc, &txt[..txt.len() - 1], r, DT_SINGLELINE | DT_VCENTER);
}
// Each PNG is prefixed with its little-endian u16 length. The app icon closes the turn.
thread_local! {static FRAMES: std::cell::Cell<&'static [u8]> = const { std::cell::Cell::new(&[]) };}
unsafe fn cube_frame() -> HICON {
    let [lo, hi, rest @ ..] = FRAMES.get() else {
        return null_mut();
    };
    let size = u16::from_le_bytes([*lo, *hi]);
    let Some((png, remaining)) = rest.split_at_checked(size as usize) else {
        return null_mut();
    };
    FRAMES.set(remaining);
    CreateIconFromResourceEx(
        png.as_ptr(),
        size.into(),
        1,
        0x30000,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        0,
    )
}
pub unsafe fn app_icon() -> HICON {
    LoadImageW(
        GetModuleHandleW(null()),
        1 as _,
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        LR_SHARED,
    )
}
pub unsafe fn spin(h: HWND) {
    FRAMES.set(include_bytes!("../assets/spin.bin"));
    SetTimer(h, 8, 60, Some(rotate));
}
pub unsafe fn animations_enabled() -> bool {
    let mut enabled = 0i32;
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        (&mut enabled as *mut i32).cast(),
        0,
    ) != 0
        && enabled != 0
}
pub unsafe fn spin_if_enabled(h: HWND) {
    if animations_enabled() {
        spin(h);
    }
}
unsafe extern "system" fn rotate(h: HWND, _: u32, id: usize, _: u32) {
    let icon = cube_frame();
    if icon.is_null() {
        KillTimer(h, id);
        notify_icon(h, NIM_MODIFY, app_icon());
    } else {
        notify_icon(h, NIM_MODIFY, icon);
        DestroyIcon(icon);
    }
}
pub unsafe fn tray(h: HWND, cmd: u32) -> bool {
    if cmd == NIM_DELETE {
        KillTimer(h, 8);
    }
    let ok = notify_icon(h, cmd, app_icon());
    if ok && cmd == NIM_ADD {
        spin_if_enabled(h);
    }
    ok
}
unsafe fn notify_icon(h: HWND, cmd: u32, icon: HICON) -> bool {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = h;
    data.uID = 1;
    data.uFlags = NIF_ICON;
    data.hIcon = icon;
    if cmd == NIM_ADD {
        data.uFlags |= NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_APP;
        let tip = wide("DeskQube · 桌面魔方");
        let mut buffer = [0u16; 128];
        buffer[..tip.len()].copy_from_slice(&tip);
        data.szTip = buffer;
    }
    Shell_NotifyIconW(cmd, &data) != 0
}
pub unsafe fn item(m: HMENU, id: u32, text: &str, checked: bool) {
    AppendMenuW(
        m,
        if checked { MF_CHECKED } else { 0 },
        id as usize,
        wide(text).as_ptr(),
    );
}
#[test]
fn pin_menu_tracks_configured_keys() {
    unsafe {
        let mut cfg = Settings::default();
        let labels = |cfg: &Settings| {
            let m = build_menu(cfg, true, &[], false);
            let read = |id| {
                let mut text = [0u16; 128];
                let len = GetMenuStringW(m, id, text.as_mut_ptr(), 128, MF_BYCOMMAND);
                String::from_utf16_lossy(&text[..len as usize])
            };
            let pair = [read(48), read(49)];
            assert_eq!(read(31), "复制\tCtrl+C");
            assert_eq!(read(35), "旋转 90°\tCtrl+Shift+K");
            assert_eq!(read(36), "水平翻转");
            DestroyMenu(m);
            pair
        };
        cfg.0["LocalKeys"]["Rotate"] = 0x3004b.into();
        cfg.0["LocalKeys"]["FlipH"] = 0.into();
        assert_eq!(labels(&cfg), ["", ""]);
        cfg.0["Ocr"]["Enabled"] = true.into();
        cfg.0["Annotate"]["Enabled"] = true.into();
        assert_eq!(labels(&cfg), ["提取文字\tCtrl+E", "标注\tCtrl+1"]);
        cfg.0["Ocr"]["HotKeyData"] = 0x3004b.into();
        cfg.0["Annotate"]["HotKeyData"] = 0x4004d.into();
        assert_eq!(labels(&cfg), ["提取文字\tCtrl+Shift+K", "标注\tAlt+M"]);
        cfg.0["Ocr"]["HotKeyData"] = 0.into();
        cfg.0["Annotate"]["HotKeyData"] = 0.into();
        assert_eq!(labels(&cfg), ["提取文字", "标注"]);
        cfg.0["Modules"]["ScreenshotEnabled"] = false.into();
        assert_eq!(labels(&cfg), ["", ""]);
    }
}
unsafe fn build_menu(cfg: &Settings, pin: bool, bin: &[Pin], paused: bool) -> HMENU {
    let m = CreatePopupMenu();
    let global = |id, checked| item(m, id, &cfg.command_label(id, "\t"), checked);
    if pin {
        let local = keys::Bindings::new(cfg);
        item(m, 30, "关闭\tEsc", false);
        for id in 31..=37 {
            item(m, id, &local.label(keys::Cmd::pin(id), "\t"), false)
        }
        for (tool, cmd) in [(OCR, 48), (EDIT, 49)] {
            if cfg.tool(tool) {
                item(m, cmd, &cfg.command_label(40 + tool as u32, "\t"), false)
            }
        }
    } else {
        global(13, false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        for i in 0..3 {
            global(1 + i as u32, cfg.enabled(i))
        }
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        if cfg.enabled(0) {
            global(5, false)
        }
        if cfg.enabled(2) {
            global(6, false)
        }
        for i in STANDALONE {
            if cfg.tool(i) {
                global(40 + i as u32, false)
            }
        }
        if cfg.tool(HISTORY) {
            global(50, paused)
        }
        if cfg.tool(LIVE) {
            global(53, false)
        }
        item(m, 9, "开机自启", startup());
    }
    if !bin.is_empty() {
        if !pin {
            global(52, false);
        }
        let sub = CreatePopupMenu();
        for (i, p) in bin.iter().enumerate().rev() {
            item(
                sub,
                100 + i as u32,
                &format!("{} · {} × {}", i + 1, p.bmp.w, p.bmp.h),
                false,
            )
        }
        item(sub, 10, &cfg.command_label(10, "\t"), false);
        AppendMenuW(m, MF_POPUP, sub as usize, w!("回收站"));
    }
    global(11, false);
    if !pin {
        global(12, false)
    }
    m
}
pub unsafe fn menu(h: HWND, cfg: &Settings, pin: bool, bin: &[Pin], paused: bool) -> u32 {
    let m = build_menu(cfg, pin, bin, paused);
    let (x, y) = cursor();
    SetForegroundWindow(h);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, null());
    DestroyMenu(m);
    PostMessageW(h, WM_NULL, 0, 0);
    id as u32
}
