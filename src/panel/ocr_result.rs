use super::*;
use windows_sys::Win32::UI::Controls::*;

thread_local! {
    static ACTIVE: std::cell::Cell<HWND> = const {std::cell::Cell::new(null_mut())};
}

fn position(
    Area(l, t, mw, mh): Area,
    Area(x, y, w, h): Area,
    (width, height): Point,
    gap: i32,
) -> Point {
    let right = l + mw - width;
    let bottom = t + mh - height;
    let left = x - gap - width;
    let next = x + w + gap;
    let top = y.clamp(t, bottom);
    if left >= l && left <= right {
        return (left, top);
    }
    if next >= l && next <= right {
        return (next, top);
    }
    let below = y + h + gap;
    let above = y - gap - height;
    let top = if below <= bottom {
        below.max(t)
    } else if above >= t {
        above.min(bottom)
    } else {
        top
    };
    (x.clamp(l, right), top)
}

unsafe fn create(owner: HWND, area: Area, text: &str) -> HWND {
    let h = CreateDialogParamW(GetModuleHandleW(null()), 8 as _, owner, Some(dialog), 0);
    if h.is_null() {
        return h;
    }
    let Area(x, y, w, height) = area;
    let r = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + height,
    };
    let monitor = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    let work = if GetMonitorInfoW(monitor, &mut info) != 0 {
        let a = info.rcWork;
        Area(a.left, a.top, a.right - a.left, a.bottom - a.top)
    } else {
        desktop()
    };
    if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != monitor {
        SetWindowPos(
            h,
            null_mut(),
            work.0,
            work.1,
            0,
            0,
            SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    let size = (scale(h, 340).min(work.2), scale(h, 444).min(work.3));
    let (x, y) = position(work, area, size, scale(h, 8));
    SetWindowPos(h, HWND_TOPMOST, x, y, size.0, size.1, SWP_NOACTIVATE);
    let edit = GetDlgItem(h, 10);
    SendMessageW(edit, EM_SETLIMITTEXT, 0, 0);
    if SetWindowTextW(edit, wide(text).as_ptr()) == 0 {
        DestroyWindow(h);
        return null_mut();
    }
    SendMessageW(edit, EM_SETSEL, 0, 0);
    scrollbar(edit);
    h
}

unsafe fn scrollbar(edit: HWND) {
    let mut r = zeroed();
    GetClientRect(edit, &mut r);
    let dc = GetDC(edit);
    let old = SelectObject(dc, SendMessageW(edit, WM_GETFONT, 0, 0) as HFONT);
    let mut metrics = zeroed();
    GetTextMetricsW(dc, &mut metrics);
    SelectObject(dc, old);
    ReleaseDC(edit, dc);
    let lines = SendMessageW(edit, EM_GETLINECOUNT, 0, 0);
    let needed = lines > (r.bottom / metrics.tmHeight.max(1)) as isize;
    if needed != (GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL != 0) {
        ShowScrollBar(edit, SB_VERT, needed as i32);
    }
}

pub unsafe fn show(owner: HWND, area: Area, text: &str) {
    let h = create(owner, area, text);
    if h.is_null() {
        return warn("无法显示识别结果。");
    }
    ShowWindow(h, SW_SHOW);
    SetForegroundWindow(h);
    SetFocus(GetDlgItem(h, 10));
}

unsafe fn contents(edit: HWND) -> Option<String> {
    let len = GetWindowTextLengthW(edit);
    if len <= 0 {
        return None;
    }
    let mut text = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(edit, text.as_mut_ptr(), len + 1);
    if n != len {
        return None;
    }
    let (mut a, mut b) = (0u32, 0u32);
    SendMessageW(
        edit,
        EM_GETSEL,
        &mut a as *mut _ as usize,
        &mut b as *mut _ as isize,
    );
    let selected = if a < b && b <= n as u32 {
        a as usize..b as usize
    } else {
        0..n as usize
    };
    Some(String::from_utf16_lossy(&text[selected]))
}

pub unsafe fn translate(msg: &MSG) -> bool {
    if !(WM_KEYFIRST..=WM_KEYLAST).contains(&msg.message) {
        return false;
    }
    let h = ACTIVE.get();
    if h.is_null() || (h != msg.hwnd && IsChild(h, msg.hwnd) == 0) {
        return false;
    }
    if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
        SendMessageW(h, WM_CLOSE, 0, 0);
        return true;
    }
    if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let vk = msg.wParam as u16;
        if keys::command(keys::Scope::Result, vk).is_some() {
            if msg.lParam & (1 << 30) == 0 {
                SendMessageW(h, WM_COMMAND, IDOK as usize, 0);
            }
            return true;
        }
        if keys::chord(vk) == 0x20041 {
            SendDlgItemMessageW(h, 10, EM_SETSEL, 0, -1);
            return true;
        }
    }
    IsDialogMessageW(h, msg) != 0
}

unsafe fn layout(h: HWND) {
    let mut r = zeroed();
    GetClientRect(h, &mut r);
    let (w, height) = (r.right, r.bottom);
    let p = |n| scale(h, n);
    let move_to = |id, x, y, width: i32, ht: i32| {
        MoveWindow(GetDlgItem(h, id), x, y, width.max(1), ht.max(1), 1);
    };
    move_to(14, p(18), p(10), w - p(68), p(32));
    move_to(IDCANCEL, w - p(38), p(12), p(26), p(26));
    move_to(10, p(22), p(53), w - p(44), height - p(118));
    let row = height - p(50);
    move_to(13, p(18), row, w - p(202), p(34));
    move_to(11, w - p(172), row, p(72), p(34));
    move_to(IDOK, w - p(88), row, p(72), p(34));
    let radius = p(34);
    let region = CreateRoundRectRgn(0, 0, w + 1, height + 1, radius, radius);
    if !region.is_null() && SetWindowRgn(h, region, 1) == 0 {
        DeleteObject(region);
    }
}

unsafe fn draw_item(h: HWND, item: &DRAWITEMSTRUCT, p: &Palette) {
    let id = item.CtlID as i32;
    let (dc, r) = (item.hDC, item.rcItem);
    let pressed = item.itemState & ODS_SELECTED != 0;
    let focus = item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS;
    let (size, weight, ink) = match id {
        14 => (16, 600, p.text),
        13 | IDCANCEL => (12, 400, p.muted),
        IDOK if item.itemState & ODS_DISABLED != 0 => (14, 400, p.muted),
        IDOK => (14, 600, 0xffffff),
        _ => (14, 400, p.text),
    };
    let f = font(h, size, weight, id == IDCANCEL);
    let old = SelectObject(dc, f);
    SetTextColor(dc, ink);
    SetBkMode(dc, TRANSPARENT as i32);
    let text = if id == IDCANCEL {
        "\u{e711}".into()
    } else {
        caption(item.hwndItem)
    };
    render::batch(dc, r, Some(p.surface), || {
        let align = if matches!(id, 13 | 14) {
            DT_LEFT
        } else {
            let bg = match (id, pressed) {
                (IDOK, _) if item.itemState & ODS_DISABLED != 0 => p.line,
                (IDOK, true) => 0xae5314,
                (IDOK, false) => 0xe57a1c,
                (_, true) => p.tint,
                _ => p.line,
            };
            block(dc, r, bg, if focus { p.blue } else { bg }, r.bottom);
            DT_CENTER
        };
        render::text(
            dc,
            &text,
            r,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
        );
    });
    SelectObject(dc, old);
    DeleteObject(f);
}

unsafe extern "system" fn dialog(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let colors = || palette(dark(APP_THEME.get()));
    match m {
        WM_INITDIALOG | WM_SETTINGCHANGE => {
            let is_dark = dark(APP_THEME.get());
            title(h, is_dark);
            SetWindowTheme(
                GetDlgItem(h, 10),
                if is_dark {
                    w!("DarkMode_Explorer")
                } else {
                    w!("Explorer")
                },
                null(),
            );
            if m == WM_INITDIALOG {
                SetWindowTextW(h, w!("识别结果"));
                layout(h);
            }
            RedrawWindow(
                h,
                null(),
                null_mut(),
                RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
        WM_SIZE => layout(h),
        WM_ACTIVATE => {
            if w & 0xffff != 0 {
                ACTIVE.set(h)
            } else if ACTIVE.get() == h {
                ACTIVE.set(null_mut())
            }
        }
        WM_ERASEBKGND => {
            let p = colors();
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            block(w as HDC, r, p.surface, p.off, scale(h, 34));
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let p = colors();
            let dc = w as HDC;
            SetTextColor(dc, p.text);
            SetBkColor(dc, p.surface);
            SetDCBrushColor(dc, p.surface);
            return GetStockObject(DC_BRUSH) as isize;
        }
        WM_DRAWITEM if l != 0 => draw_item(h, &*(l as *const DRAWITEMSTRUCT), &colors()),
        WM_LBUTTONDOWN => {
            ReleaseCapture();
            SendMessageW(
                h,
                WM_NCLBUTTONDOWN,
                HTCAPTION as usize,
                GetMessagePos() as isize,
            );
        }
        WM_COMMAND => {
            let edit = GetDlgItem(h, 10);
            match (w & 65535) as i32 {
                IDCANCEL => {
                    DestroyWindow(h);
                }
                11 if w >> 16 == BN_CLICKED as usize => {
                    let editing = GetWindowLongW(edit, GWL_STYLE) & ES_READONLY != 0;
                    SendMessageW(edit, EM_SETREADONLY, (!editing) as usize, 0);
                    SetDlgItemTextW(h, 11, if editing { w!("完成") } else { w!("编辑") });
                    SetDlgItemTextW(
                        h,
                        13,
                        if editing {
                            w!("编辑中")
                        } else {
                            w!("Windows OCR")
                        },
                    );
                    SetFocus(edit);
                }
                IDOK if w >> 16 == BN_CLICKED as usize => {
                    if let Some(text) = contents(edit) {
                        SetDlgItemTextW(
                            h,
                            13,
                            if bitmap::text(h, &text) {
                                w!("已复制")
                            } else {
                                w!("复制失败，请重试")
                            },
                        );
                    }
                }
                10 if w >> 16 == EN_CHANGE as usize => {
                    scrollbar(edit);
                    EnableWindow(GetDlgItem(h, IDOK), (GetWindowTextLengthW(edit) > 0) as i32);
                    SetDlgItemTextW(h, 13, w!("编辑中"));
                }
                _ => return 0,
            }
        }
        WM_CLOSE => {
            DestroyWindow(h);
        }
        WM_DESTROY => {
            if ACTIVE.get() == h {
                ACTIVE.set(null_mut());
            }
            render::release();
        }
        _ => return 0,
    }
    1
}

#[test]
fn stays_beside_the_selection_and_within_work_area() {
    let work = Area(-1280, 0, 1280, 720);
    let size = (340, 444);
    assert_eq!(
        position(work, Area(-600, 120, 400, 80), size, 8),
        (-948, 120)
    );
    assert_eq!(
        position(work, Area(-1270, 550, 360, 80), size, 8),
        (-902, 276)
    );
    assert_eq!(
        position(work, Area(-1280, 45, 1280, 90), size, 8),
        (-1280, 143)
    );
    assert_eq!(
        position(work, Area(-1280, 600, 1280, 90), size, 8),
        (-1280, 148)
    );
}

#[test]
fn editing_copy_selection_and_close() {
    unsafe {
        let original =
            "[09:28:39] FileNotFoundException: Could not find file\r\n资源目录 D:/Game/Assets";
        let h = create(null_mut(), Area(450, 80, 500, 48), original);
        assert!(!h.is_null());
        let e = GetDlgItem(h, 10);
        assert_ne!(GetWindowLongW(e, GWL_STYLE) & ES_READONLY, 0);
        assert_eq!(contents(e).unwrap(), original);
        assert_eq!(SendMessageW(e, EM_GETSEL, 0, 0), 0);
        assert_eq!(GetWindowLongW(e, GWL_STYLE) as u32 & WS_VSCROLL, 0);
        SendMessageW(e, EM_SETSEL, 1, 9);
        assert_eq!(contents(e).unwrap(), "09:28:39");
        SendMessageW(e, EM_SETSEL, 0, 0);
        render::preview(h, "ocr-result");
        SendDlgItemMessageW(h, 11, BM_CLICK, 0, 0);
        assert_eq!(GetWindowLongW(e, GWL_STYLE) & ES_READONLY, 0);
        SetWindowTextW(e, w!("修正后的识别结果\r\n示例 😀"));
        SendDlgItemMessageW(h, 11, BM_CLICK, 0, 0);
        assert_ne!(GetWindowLongW(e, GWL_STYLE) & ES_READONLY, 0);
        assert_eq!(contents(e).unwrap(), "修正后的识别结果\r\n示例 😀");
        let long = "下载完成。 Read file ".repeat(3000);
        let other = create(null_mut(), Area(0, 0, 200, 30), &long);
        let editor = GetDlgItem(other, 10);
        assert_ne!(GetWindowLongW(editor, GWL_STYLE) as u32 & WS_VSCROLL, 0);
        assert_eq!(contents(editor).unwrap(), long);
        SendMessageW(other, WM_ACTIVATE, WA_ACTIVE as usize, 0);
        let esc = MSG {
            hwnd: editor,
            message: WM_KEYDOWN,
            wParam: VK_ESCAPE as usize,
            ..zeroed()
        };
        assert!(translate(&esc));
        assert_eq!(IsWindow(other), 0);
        assert!(ACTIVE.get().is_null());
        SendDlgItemMessageW(h, IDCANCEL, BM_CLICK, 0, 0);
        assert_eq!(IsWindow(h), 0);
    }
}
