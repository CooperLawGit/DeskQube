use super::*;
pub mod ocr_result;
use windows_sys::Win32::{
    Graphics::Dwm::*,
    System::{Registry::*, SystemInformation::GetTickCount},
};
pub const THEMES: [&str; 3] = ["system", "light", "dark"];
pub unsafe fn dark(mode: &str) -> bool {
    if mode != "system" {
        return mode == "dark";
    }
    preference_is_zero(w!("AppsUseLightTheme"))
}
pub unsafe fn preference_is_zero(key: *const u16) -> bool {
    let mut value = 1u32;
    let mut len = 4;
    RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        key,
        RRF_RT_REG_DWORD,
        null_mut(),
        (&mut value as *mut u32).cast(),
        &mut len,
    ) == 0
        && value == 0
}
pub unsafe fn title(h: HWND, dark: bool) {
    let flag = dark as i32;
    DwmSetWindowAttribute(
        h,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&flag as *const i32).cast(),
        4,
    );
    DwmSetWindowAttribute(
        h,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        (&DWMWCP_ROUND as *const i32).cast(),
        4,
    );
}

thread_local! {static APP_THEME:std::cell::Cell<&'static str>=const{std::cell::Cell::new("system")};}
pub fn set_theme(mode: &str) {
    APP_THEME.set(
        THEMES
            .iter()
            .copied()
            .find(|&m| m == mode)
            .unwrap_or("system"),
    );
}

// Small utility dialogs share the same chrome and keep their native edit and button semantics.
pub unsafe fn utility(h: HWND, msg: u32, w: usize, l: isize) -> Option<isize> {
    use windows_sys::Win32::UI::Controls::{SetWindowTheme, DRAWITEMSTRUCT, ODS_SELECTED};
    if msg == WM_DESTROY {
        render::release();
        return None;
    }
    if !matches!(
        msg,
        WM_SETTINGCHANGE
            | WM_INITDIALOG
            | WM_ERASEBKGND
            | WM_CTLCOLOREDIT
            | WM_CTLCOLORSTATIC
            | WM_CTLCOLORLISTBOX
            | WM_CTLCOLORBTN
            | WM_DRAWITEM
    ) {
        return None;
    }
    let dark = dark(APP_THEME.get());
    let p = palette(dark);
    match msg {
        WM_SETTINGCHANGE | WM_INITDIALOG => {
            title(h, dark);
            let theme = if dark {
                w!("DarkMode_Explorer")
            } else {
                w!("Explorer")
            };
            let mut c = GetWindow(h, GW_CHILD);
            while !c.is_null() {
                SetWindowTheme(c, theme, null());
                if class_is(c, "Button") {
                    SetWindowSubclass(c, Some(utility_button), 1, 0);
                }
                c = GetWindow(c, GW_HWNDNEXT);
            }
            RedrawWindow(
                h,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
            None
        }
        WM_ERASEBKGND => {
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            fill(w as HDC, r, p.bg);
            Some(1)
        }
        WM_DRAWITEM if w == 11 && l != 0 => {
            let item = &*(l as *const DRAWITEMSTRUCT);
            let selected = item.itemState & ODS_SELECTED != 0;
            let dc = item.hDC;
            let mut r = item.rcItem;
            fill(dc, r, p.surface);
            let index = item.itemID as usize;
            if item.itemID == u32::MAX {
                return Some(1);
            }
            let len = SendMessageW(item.hwndItem, LB_GETTEXTLEN, index, 0);
            if !(0..=512).contains(&len) {
                return Some(1);
            }
            let mut text = vec![0; len as usize + 1];
            if SendMessageW(item.hwndItem, LB_GETTEXT, index, text.as_mut_ptr() as isize) != len {
                return Some(1);
            }
            let old = SelectObject(dc, SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT);
            SetTextColor(dc, p.text);
            SetBkMode(dc, TRANSPARENT as i32);
            InflateRect(&mut r, -2, -1);
            render::batch(dc, r, Some(p.surface), || {
                if selected {
                    block(dc, r, p.tint, p.tint, scale(h, 10));
                }
                let bounds = RECT {
                    left: r.left + scale(h, 10),
                    right: r.right - scale(h, 8),
                    ..r
                };
                render::text16(
                    dc,
                    &text[..len as usize],
                    bounds,
                    DT_END_ELLIPSIS | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            });
            SelectObject(dc, old);
            Some(1)
        }
        WM_DRAWITEM => None,
        _ => {
            let dc = w as HDC;
            let bg = if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) {
                p.surface
            } else {
                p.bg
            };
            SetTextColor(dc, p.text);
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            Some(GetStockObject(DC_BRUSH) as isize)
        }
    }
}

unsafe extern "system" fn utility_button(
    c: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(c, Some(utility_button), 1);
    }
    if !matches!(msg, WM_PAINT | WM_PRINTCLIENT | WM_PRINT) {
        let result = DefSubclassProc(c, msg, w, l);
        if matches!(msg, BM_SETSTATE | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE) {
            InvalidateRect(c, null(), 0);
        }
        return result;
    }
    let mut ps = zeroed();
    let dc = if msg == WM_PAINT {
        BeginPaint(c, &mut ps)
    } else {
        w as HDC
    };
    let p = palette(dark(APP_THEME.get()));
    let primary = GetDlgCtrlID(c) == IDOK;
    let down = SendMessageW(c, BM_GETSTATE, 0, 0) & BST_PUSHED as isize != 0;
    let bg = if down {
        p.tint
    } else if primary {
        p.blue
    } else {
        p.surface
    };
    let mut r = zeroed();
    GetClientRect(c, &mut r);
    let old = SelectObject(dc, SendMessageW(c, WM_GETFONT, 0, 0) as HFONT);
    SetTextColor(
        dc,
        if IsWindowEnabled(c) == 0 {
            p.muted
        } else if primary && !down {
            p.surface
        } else {
            p.text
        },
    );
    SetBkMode(dc, TRANSPARENT as i32);
    let label = caption(c).replace('&', "");
    let edge = if GetFocus() == c {
        p.text
    } else if primary {
        bg
    } else {
        p.off
    };
    render::batch(dc, r, Some(p.bg), || {
        block(dc, r, bg, edge, scale(c, 10));
        render::text(
            dc,
            &label,
            r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    });
    SelectObject(dc, old);
    if msg == WM_PAINT {
        EndPaint(c, &ps);
    }
    0
}

use windows_sys::Win32::UI::Controls::{
    IsDlgButtonChecked, BST_CHECKED, HKM_GETHOTKEY, HKM_SETHOTKEY,
};
pub unsafe fn font(h: HWND, size: i32, weight: i32, icon: bool) -> HFONT {
    static FLUENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    CreateFontW(
        -scale(h, size),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        if icon
            && *FLUENT.get_or_init(|| {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts"),
                    w!("Segoe Fluent Icons (TrueType)"),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                ) == 0
            })
        {
            w!("Segoe Fluent Icons")
        } else if icon {
            w!("Segoe MDL2 Assets")
        } else {
            w!("Microsoft YaHei UI")
        },
    )
}
pub(super) unsafe fn scale(h: HWND, n: i32) -> i32 {
    (n * GetDpiForWindow(h) as i32 + 48) / 96
}
pub(super) struct Palette {
    pub bg: u32,
    pub surface: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub blue: u32,
    pub tint: u32,
    pub field: u32,
    pub off: u32,
    pub warning: u32,
}
pub(super) fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: 0x231b15,
            surface: 0x312720,
            line: 0x483a30,
            text: 0xf9f3ea,
            muted: 0xcdbaaa,
            blue: 0xffb373,
            tint: 0x553820,
            field: 0x281f18,
            off: 0x746252,
            warning: 0x78bcff,
        }
    } else {
        Palette {
            bg: 0xfbf8f5,
            surface: 0xffffff,
            line: 0xf1e8e1,
            text: 0x503523,
            muted: 0x846951,
            blue: 0xd16a15,
            tint: 0xfff5e9,
            field: 0xfcfaf7,
            off: 0xd6c9bd,
            warning: 0x1461c1,
        }
    }
}
pub(super) unsafe fn block(dc: HDC, r: RECT, color: u32, border: u32, radius: i32) {
    block_alpha(dc, r, color, border, radius, 255);
}
pub(super) unsafe fn block_alpha(
    dc: HDC,
    r: RECT,
    color: u32,
    border: u32,
    radius: i32,
    opacity: u8,
) {
    if render::rounded(dc, r, color, border, radius, opacity) {
        return;
    }
    let old = SelectObject(dc, GetStockObject(DC_BRUSH));
    let pen = SelectObject(dc, GetStockObject(DC_PEN));
    SetDCBrushColor(dc, color);
    SetDCPenColor(dc, border);
    RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(dc, old);
    SelectObject(dc, pen);
}
unsafe fn fill(dc: HDC, r: RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FillRect(dc, &r, GetStockObject(DC_BRUSH));
}
unsafe fn bounds(h: HWND, x: i32, y: i32, w: i32, height: i32) -> RECT {
    let mut r = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + height,
    };
    MapDialogRect(h, &mut r);
    r
}
pub unsafe fn background(h: HWND, dc: HDC, dark: bool) {
    let p = palette(dark);
    let mut client = zeroed();
    GetClientRect(h, &mut client);
    fill(dc, client, p.surface);
    let side = bounds(h, 0, 0, 112, 304);
    let header = bounds(h, 112, 0, 504, 36);
    fill(
        dc,
        RECT {
            left: side.right,
            right: side.right + 1,
            ..side
        },
        p.line,
    );
    fill(
        dc,
        RECT {
            top: header.bottom,
            bottom: header.bottom + 1,
            ..header
        },
        p.line,
    );
    let divider = |y| {
        let mut r = bounds(h, 138, y, 452, 1);
        r.bottom = r.top + 1;
        fill(dc, r, p.line);
    };
    if IsDlgButtonChecked(h, 104) != 0 {
        divider(105);
        divider(205);
    } else if IsDlgButtonChecked(h, 105) != 0 {
        divider(107);
        divider(244);
    } else if IsDlgButtonChecked(h, 103) != 0 {
        divider(79);
        divider(247);
    } else if GetWindowLongW(GetDlgItem(h, 76), GWL_STYLE) as u32 & WS_VISIBLE == 0 {
        divider(168);
    }
}
fn is_edit(id: i32) -> bool {
    matches!(id, 13..=16 | 61 | 63 | 74 | 128 | 133)
}
fn is_hotkey(id: i32) -> bool {
    matches!(id, 11 | 48 | 98 | 120..=127 | 180..=188 | 190..=191)
}
fn is_combo(id: i32) -> bool {
    matches!(id, 68 | 71 | 94 | 131 | 171)
}
pub unsafe fn control_color(c: HWND, dc: HDC, dark: bool) -> isize {
    let p = palette(dark);
    let id = GetDlgCtrlID(c);
    let bg = if is_edit(id) { p.field } else { p.surface };
    SetBkColor(dc, bg);
    SetTextColor(
        dc,
        match id {
            158 => p.warning,
            140 | 99 => p.blue,
            38 | 49 | 51 | 69 | 130 | 142 | 150..=169 | 177..=178 | 216 | 245 | 246 => p.muted,
            _ => p.text,
        },
    );
    SetDCBrushColor(dc, bg);
    GetStockObject(DC_BRUSH) as isize
}
pub(super) unsafe fn caption(h: HWND) -> String {
    let mut buf = [0; 96];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), 96);
    String::from_utf16_lossy(&buf[..len as usize])
}
pub unsafe fn shortcut(key: u32) -> String {
    if key & 255 == 0 {
        return "未设置".into();
    }
    let mut name = String::new();
    for (mask, label) in [(512, "Ctrl+"), (1024, "Alt+"), (256, "Shift+")] {
        if key & mask != 0 {
            name.push_str(label)
        }
    }
    if key & 255 == VK_OEM_3 as u32 {
        name.push('`');
        return name;
    }
    let scan = MapVirtualKeyW(key & 255, MAPVK_VK_TO_VSC) << 16;
    let mut buf = [0; 64];
    let n = GetKeyNameTextW((scan | ((key & 2048) << 13)) as i32, buf.as_mut_ptr(), 64);
    name.push_str(&String::from_utf16_lossy(&buf[..n as usize]));
    name
}
const NAV: [&str; 8] = [
    "\u{e721}", "\u{e765}", "\u{e722}", "\u{e962}", "\u{e77f}", "\u{e7b3}", "\u{e950}", "\u{e713}",
];
const SWITCH_WIDTH: i32 = 34;
pub unsafe fn draw(c: HWND, dc: HDC, cfg: &Settings, focus: bool) {
    let id = GetDlgCtrlID(c);
    let h = GetParent(c);
    let dark = dark(cfg.theme());
    let p = palette(dark);
    let mut r: RECT = zeroed();
    GetClientRect(c, &mut r);
    let mid = r.bottom / 2;
    let px = |n| scale(h, n);
    let saved = SaveDC(dc);
    SetBkMode(dc, TRANSPARENT as i32);
    let text = |s: &str,
                left: i32,
                right: i32,
                size: i32,
                weight: i32,
                color: u32,
                flags: u32,
                icon: bool| {
        let f = font(h, size, weight, icon);
        let old = SelectObject(dc, f);
        let area = RECT { left, right, ..r };
        SetTextColor(dc, color);
        render::text(
            dc,
            s,
            area,
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | flags,
        );
        SelectObject(dc, old);
        DeleteObject(f);
    };
    let icon = |s: &str, x: i32, color| text(s, px(x), px(x + 24), 17, 400, color, DT_CENTER, true);
    let checked = || SendMessageW(c, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
    let label = || caption(c);
    let active = IsWindowEnabled(c) != 0;
    fill(dc, r, p.surface);
    match id {
        40 => {
            let size = px(28);
            let img = LoadImageW(
                GetModuleHandleW(null()),
                1 as _,
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            );
            DrawIconEx(
                dc,
                0,
                mid - size / 2,
                img,
                size,
                size,
                0,
                null_mut(),
                DI_NORMAL,
            );
            text(&label(), px(38), r.right, 21, 700, p.text, DT_LEFT, false);
        }
        39 => text("外观", 0, r.right, 13, 400, p.muted, DT_LEFT, false),
        43 => {
            let tab = (102..=109)
                .find(|&i| IsDlgButtonChecked(h, i) != 0)
                .unwrap_or(104);
            text(
                &caption(GetDlgItem(h, tab)),
                0,
                r.right,
                19,
                600,
                p.text,
                DT_LEFT,
                false,
            );
        }
        20..=22 => {
            let on = cfg.theme() == THEMES[(id - 20) as usize];
            if on {
                block(dc, r, p.tint, p.tint, px(12))
            }
            text(
                ["\u{e7f4}", "\u{e706}", "\u{e708}"][(id - 20) as usize],
                0,
                r.right,
                18,
                400,
                if on { p.blue } else { p.muted },
                DT_CENTER,
                true,
            );
        }
        102..=109 => {
            let on = checked();
            let color = if on { p.blue } else { p.text };
            if on {
                fill(dc, r, p.tint);
                fill(
                    dc,
                    RECT {
                        left: r.right - px(3),
                        ..r
                    },
                    p.blue,
                )
            }
            icon(
                NAV[(id - 102) as usize],
                18,
                if on { p.blue } else { p.muted },
            );
            text(
                &label(),
                px(54),
                r.right - px(6),
                15,
                if on { 600 } else { 400 },
                color,
                DT_LEFT,
                false,
            );
        }
        12 | 30..=32 | 34 | 110..=118 | 42 | 44 | 45 | 136..=139 | 220 | 230..=236 => {
            let switch = is_switch(id);
            let x = (r.right - px(SWITCH_WIDTH)).max(0);
            if switch {
                let on = active && checked();
                let color = if on { 0xe57a1c } else { p.off };
                block(
                    dc,
                    RECT {
                        left: x,
                        top: mid - px(9),
                        right: r.right,
                        bottom: mid + px(9),
                    },
                    color,
                    color,
                    px(18),
                );
                let mut started = 0;
                GetWindowSubclass(c, Some(paint_control), CONTROL, &mut started);
                let remaining = remaining_motion(started, GetTickCount());
                let offset = ((r.right - x - 2 * px(9)) as f32 * remaining).round() as i32;
                let x = if on {
                    r.right - px(9) - offset
                } else {
                    x + px(9) + offset
                };
                block(
                    dc,
                    RECT {
                        left: x - px(6),
                        top: mid - px(6),
                        right: x + px(6),
                        bottom: mid + px(6),
                    },
                    0xffffff,
                    0xffffff,
                    px(12),
                );
            }
            // Capture modes have separate labels, leaving the hotkey field clickable.
            if !matches!(id, 110 | 111 | 113 | 115 | 116) {
                let source = if id >= 230 {
                    GetDlgItem(h, id - 120)
                } else {
                    c
                };
                text(
                    &caption(source),
                    0,
                    if switch { x - px(5) } else { r.right },
                    match id {
                        12 => 14,
                        137 => 19,
                        _ => 17,
                    },
                    if id == 12 { 400 } else { 600 },
                    if active { p.text } else { p.muted },
                    DT_LEFT,
                    false,
                );
            }
        }
        37 | 46 | 47 | 214 | 215 => {
            let on = checked();
            let ink = if active && on { p.blue } else { p.muted };
            let dot = |size| RECT {
                left: px(6) - px(size),
                right: px(6) + px(size),
                top: mid - px(size),
                bottom: mid + px(size),
            };
            block(dc, dot(6), p.surface, if on { ink } else { p.off }, px(12));
            if on {
                block(dc, dot(3), ink, ink, px(6));
            }
            text(&label(), px(18), r.right, 12, 400, ink, DT_LEFT, false);
            r.left = px(12);
            r.top = mid - px(13);
            r.bottom = mid + px(13);
        }
        240..=243 => {
            let on = checked();
            if on {
                block(dc, r, p.tint, p.tint, px(10));
            }
            text(
                &label(),
                0,
                r.right,
                15,
                if on { 600 } else { 400 },
                if on { p.blue } else { p.muted },
                DT_CENTER,
                false,
            );
        }
        _ if is_hotkey(id) || id == 171 || (250..=261).contains(&id) => {
            // Keep the native hit target and editing area, size only the visible key.
            let combo = id == 171;
            let row = (250..=261).contains(&id);
            let recording = row && checked();
            let mut title = String::new();
            let key = if row {
                let raw = label();
                let (name, key) = raw.split_once('\t').unwrap_or_default();
                title = name.to_owned();
                if recording {
                    "按下快捷键".into()
                } else {
                    key.to_owned()
                }
            } else if combo {
                label()
            } else {
                shortcut(SendMessageW(c, HKM_GETHOTKEY, 0, 0) as u32)
            };
            let chars: Vec<_> = key.encode_utf16().collect();
            let f = font(h, 12, 400, false);
            let old = SelectObject(dc, f);
            let mut size = zeroed();
            GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32, &mut size);
            let arrow = if combo { px(16) } else { 0 };
            let width = (size.cx + px(12) + arrow).min(r.right);
            let left = if row || matches!(id, 120 | 121 | 123 | 125 | 126) {
                r.right - width
            } else {
                0
            };
            let keycap = RECT {
                left,
                right: left + width,
                top: mid - px(8),
                bottom: mid + px(8),
            };
            let bg = if recording {
                p.tint
            } else if dark {
                p.line
            } else {
                p.bg
            };
            block(dc, keycap, bg, bg, px(7));
            SetTextColor(dc, if recording { p.blue } else { p.muted });
            render::text16(
                dc,
                &chars,
                RECT {
                    right: keycap.right - arrow,
                    ..keycap
                },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(dc, old);
            DeleteObject(f);
            if row {
                text(
                    &title,
                    0,
                    left - px(6),
                    15,
                    500,
                    if recording { p.blue } else { p.text },
                    DT_LEFT,
                    false,
                );
            }
            if combo {
                text(
                    "\u{e70d}",
                    keycap.right - arrow - px(3),
                    keycap.right - px(3),
                    9,
                    400,
                    p.muted,
                    DT_CENTER,
                    true,
                );
                r = keycap;
                InflateRect(&mut r, 3, 3);
            }
        }
        _ if is_edit(id) || is_combo(id) => {
            let right = r.right - px(if is_combo(id) { 26 } else { 8 });
            block(dc, r, p.field, p.line, px(10));
            text(
                &label(),
                px(10),
                right,
                14,
                400,
                if active { p.text } else { p.muted },
                DT_LEFT,
                false,
            );
            if is_combo(id) {
                text(
                    "\u{e70d}",
                    right,
                    r.right - px(4),
                    12,
                    400,
                    p.muted,
                    DT_CENTER,
                    true,
                );
            }
        }
        _ => {
            let primary = id == IDOK;
            let on = matches!(id,33|35..=36|80..=93) && checked();
            let (bg, edge, ink) = if primary {
                (0xd66816, 0xd66816, 0xffffff)
            } else if on {
                (p.tint, p.blue, p.blue)
            } else {
                (p.surface, p.off, p.text)
            };
            block(dc, r, bg, edge, px(11));
            if primary {
                icon("\u{e74e}", 12, ink)
            }
            text(
                &label(),
                if primary { px(20) } else { 0 },
                r.right,
                14,
                if primary { 600 } else { 400 },
                ink,
                DT_CENTER,
                false,
            );
        }
    }
    if focus && SendMessageW(c, WM_QUERYUISTATE, 0, 0) & UISF_HIDEFOCUS as isize == 0 {
        InflateRect(&mut r, -3, -3);
        DrawFocusRect(dc, &r);
    }
    RestoreDC(dc, saved);
}
pub(super) unsafe fn class_is(c: HWND, class: &str) -> bool {
    let mut buf = [0; 16];
    let n = GetClassNameW(c, buf.as_mut_ptr(), 16);
    buf[..n as usize].iter().copied().eq(class.encode_utf16())
}
fn is_switch(id: i32) -> bool {
    matches!(id,12|30..=32|34|110..=118)
}
fn remaining_motion(start: usize, now: u32) -> f32 {
    if start == 0 {
        return 0.;
    }
    let elapsed = now.wrapping_sub(start as u32);
    (1. - (elapsed as f32 / 120.).min(1.)).powi(3)
}
#[test]
fn switch_motion_stops_and_handles_clock_wrap() {
    assert_eq!(remaining_motion(0, 0), 0.);
    assert_eq!(remaining_motion(40, 40), 1.);
    assert_eq!(remaining_motion(40, 100), 0.125);
    assert_eq!(remaining_motion(40, 160), 0.);
    assert_eq!(remaining_motion(u32::MAX as usize, 59), 0.125);
}
const CONTROL: usize = 1;
pub(super) const LABEL: usize = 2;
// Keep native dialog button semantics, keyboard navigation and accessibility.
pub unsafe fn decorate(c: HWND) {
    let id = GetDlgCtrlID(c);
    if is_edit(id) || is_hotkey(id) {
        SetWindowLongW(
            c,
            GWL_EXSTYLE,
            GetWindowLongW(c, GWL_EXSTYLE) & !(WS_EX_CLIENTEDGE as i32),
        );
        SetWindowLongW(
            c,
            GWL_STYLE,
            GetWindowLongW(c, GWL_STYLE) & !(WS_BORDER as i32),
        );
        SetWindowPos(
            c,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
        );
    } else if is_combo(id) {
        SendMessageW(c, CB_SETITEMHEIGHT, usize::MAX, scale(c, 29) as isize);
    } else if class_is(c, "Static") && GetWindowLongW(c, GWL_STYLE) & 31 == 0 {
        SetWindowSubclass(c, Some(paint_control), LABEL, 0);
        return;
    } else if !matches!(id, 1 | 2 | 12 | 18 | 30..=37 | 42 | 44..=47 | 50 | 76 | 79..=93 | 102..=118 | 136..=139 | 143..=144 | 172..=175 | 214..=215 | 220 | 230..=236 | 240..=244 | 250..=261)
    {
        return;
    }
    SetWindowSubclass(c, Some(paint_control), CONTROL, 0);
}
pub(super) unsafe extern "system" fn paint_control(
    c: HWND,
    msg: u32,
    w: usize,
    l: isize,
    kind: usize,
    data: usize,
) -> isize {
    let id = GetDlgCtrlID(c);
    const SWITCH_TIMER: usize = 72;
    if (250..=261).contains(&id)
        && matches!(msg, WM_GETDLGCODE | WM_KILLFOCUS | WM_KEYFIRST..=WM_KEYLAST)
    {
        if let Some(result) = shortcuts::record(c, msg, w, l) {
            return result;
        }
    }
    if msg == WM_NCDESTROY {
        if is_switch(id) {
            KillTimer(c, SWITCH_TIMER);
        }
        RemoveWindowSubclass(c, Some(paint_control), kind);
        return DefSubclassProc(c, msg, w, l);
    }
    if is_switch(id) {
        if msg == BM_SETCHECK
            && IsWindowVisible(c) != 0
            && SendMessageW(c, BM_GETCHECK, 0, 0) != w as isize
            && animations_enabled()
            && SetTimer(c, SWITCH_TIMER, 15, None) != 0
        {
            SetWindowSubclass(c, Some(paint_control), kind, GetTickCount() as usize);
        }
        if msg == WM_TIMER && w == SWITCH_TIMER {
            if remaining_motion(data, GetTickCount()) == 0. || IsWindowVisible(c) == 0 {
                KillTimer(c, SWITCH_TIMER);
                SetWindowSubclass(c, Some(paint_control), kind, 0);
            }
            let mut r = zeroed();
            GetClientRect(c, &mut r);
            r.left = (r.right - scale(c, SWITCH_WIDTH + 1)).max(0);
            InvalidateRect(c, &r, 0);
            return 0;
        }
    }
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT | WM_PRINT)
        && !((is_edit(id) || is_hotkey(id)) && GetFocus() == c)
    {
        let cfg = GetWindowLongPtrW(GetParent(c), GWLP_USERDATA) as *const Settings;
        if !cfg.is_null() {
            let mut ps = zeroed();
            let dc = if msg == WM_PAINT {
                BeginPaint(c, &mut ps)
            } else {
                w as HDC
            };
            if kind == LABEL {
                let mut r = zeroed();
                GetClientRect(c, &mut r);
                let saved = SaveDC(dc);
                control_color(c, dc, dark((*cfg).theme()));
                let text = caption(c);
                SelectObject(dc, SendMessageW(c, WM_GETFONT, 0, 0) as HFONT);
                SetBkMode(dc, TRANSPARENT as i32);
                render::batch(dc, r, Some(GetBkColor(dc)), || {
                    render::text(
                        dc,
                        &text,
                        r,
                        DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                });
                RestoreDC(dc, saved);
            } else {
                draw(c, dc, &*cfg, GetFocus() == c);
            }
            if msg == WM_PAINT {
                EndPaint(c, &ps);
            }
            return 0;
        }
    }
    let result = DefSubclassProc(c, msg, w, l);
    if matches!(
        msg,
        BM_SETCHECK
            | BM_SETSTATE
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_ENABLE
            | WM_THEMECHANGED
            | WM_LBUTTONUP
            | WM_KEYUP
            | HKM_SETHOTKEY
            | WM_SETTEXT
            | CB_SETCURSEL
            | CB_SHOWDROPDOWN
    ) {
        InvalidateRect(c, null(), 0);
    }
    result
}
