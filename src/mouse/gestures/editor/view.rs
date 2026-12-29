use super::*;
use panel::{block, caption, scale, Palette};

pub(super) unsafe fn setup(h: HWND, dark: bool) {
    panel::title(h, dark);
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        SetWindowTheme(
            c,
            if dark {
                w!("DarkMode_Explorer")
            } else {
                w!("Explorer")
            },
            null(),
        );
        let id = GetDlgCtrlID(c);
        let style = GetWindowLongW(c, GWL_STYLE);
        let kind = if panel::class_is(c, "Button") {
            match style & 15 {
                BS_AUTOCHECKBOX => 1,
                BS_PUSHBUTTON | BS_DEFPUSHBUTTON => {
                    SendMessageW(c, BM_SETSTYLE, BS_OWNERDRAW as usize, 0);
                    0
                }
                _ => 0,
            }
        } else if panel::class_is(c, "ComboBox") {
            SendMessageW(
                c,
                CB_SETITEMHEIGHT,
                usize::MAX,
                bounds(h, 0, 0, 0, 16).bottom as isize,
            );
            2
        } else if (90..=95).contains(&id) {
            3
        } else if panel::class_is(c, "Edit") || matches!(id, 50 | 80) {
            SetWindowLongW(
                c,
                GWL_EXSTYLE,
                GetWindowLongW(c, GWL_EXSTYLE) & !(WS_EX_CLIENTEDGE as i32),
            );
            SetWindowLongW(c, GWL_STYLE, style & !(WS_BORDER as i32));
            SetWindowPos(
                c,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
            );
            if matches!(id, 50 | 80) || style & ES_MULTILINE != 0 {
                0
            } else {
                SendMessageW(c, EM_SETMARGINS, 3, 6 | (6 << 16));
                4
            }
        } else {
            0
        };
        if kind != 0 {
            SetWindowSubclass(c, Some(field), kind, dark as usize);
        }
        c = GetWindow(c, GW_HWNDNEXT);
    }
}

fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) unsafe fn with_font(
    h: HWND,
    dc: HDC,
    size: i32,
    bold: bool,
    icon: bool,
    paint: impl FnOnce(),
) {
    let f = panel::font(h, size, if bold { 600 } else { 400 }, icon);
    let old = SelectObject(dc, f);
    paint();
    SelectObject(dc, old);
    DeleteObject(f);
}

unsafe fn switch(c: HWND, dc: HDC, r: RECT, p: &Palette) {
    let id = GetDlgCtrlID(c);
    let px = |n| scale(c, n);
    let big = id == 20;
    let checked = SendMessageW(c, BM_GETCHECK, 0, 0) != 0;
    let active = IsWindowEnabled(c) != 0;
    let color = if active { p.text } else { p.muted };
    let bg = if big && checked {
        p.tint
    } else if (20..=26).contains(&id) || id == 65 {
        p.surface
    } else {
        p.bg
    };
    let hint = match id {
        20 => "按住右键划动，松开执行。按住 Shift 可临时跳过手势。",
        21 => "划动时显示路径",
        22 => "标记划动方向",
        23 => "松开后显示动作名称",
        24 => "画出新手势时提示保存",
        26 => "未匹配时打开右键菜单",
        _ => "",
    };
    let mid = r.bottom / 2;
    let right = r.right - if big { px(20) } else { 0 };
    let width = px(if big { 44 } else { 34 });
    let th = px(if big { 24 } else { 19 });
    let x = right - width;
    let track = if checked && active { 0xf2842e } else { p.off };
    let pad = px(3);
    let dot = if checked { right - th + pad } else { x + pad };
    let s = caption(c);
    render::batch(dc, r, Some(bg), || {
        let left = if big { px(78) } else { 0 };
        let title = area(left, 0, x - px(4), if big { mid + px(7) } else { r.bottom });
        if big {
            block(
                dc,
                area(px(17), mid - px(22), px(61), mid + px(22)),
                p.blue,
                p.blue,
                px(14),
            );
            with_font(c, dc, 23, false, true, || {
                label_text(
                    dc,
                    area(px(17), 0, px(61), r.bottom),
                    "\u{e962}",
                    0xffffff,
                    DT_CENTER,
                )
            });
            with_font(c, dc, 18, true, false, || {
                label_text(dc, title, &s, color, DT_LEFT)
            });
            label_text(
                dc,
                area(left, mid - px(3), x, r.bottom - px(4)),
                hint,
                p.muted,
                DT_LEFT,
            );
        } else {
            label_text(dc, title, &s, color, DT_LEFT);
            if !hint.is_empty() {
                with_font(c, dc, 12, false, false, || {
                    label_text(
                        dc,
                        area(px(79), 0, x - px(4), r.bottom),
                        hint,
                        p.muted,
                        DT_LEFT,
                    )
                });
            }
        }
        block(
            dc,
            area(x, mid - th / 2, right, mid - th / 2 + th),
            track,
            track,
            th,
        );
        block(
            dc,
            area(
                dot,
                mid - th / 2 + pad,
                dot + th - 2 * pad,
                mid - th / 2 + th - pad,
            ),
            0xffffff,
            0xffffff,
            th,
        );
    });
}

unsafe extern "system" fn field(
    c: HWND,
    m: u32,
    w: usize,
    l: isize,
    kind: usize,
    dark: usize,
) -> isize {
    if m == WM_NCDESTROY {
        RemoveWindowSubclass(c, Some(field), kind);
    }
    if !matches!(m, WM_PAINT | WM_PRINT | WM_PRINTCLIENT) || (kind == 4 && GetFocus() == c) {
        let result = DefSubclassProc(c, m, w, l);
        if matches!(
            m,
            CB_SETCURSEL
                | WM_SETFOCUS
                | WM_KILLFOCUS
                | WM_KEYUP
                | CB_SHOWDROPDOWN
                | WM_ENABLE
                | WM_LBUTTONUP
                | BM_SETCHECK
                | WM_SETTEXT
                | TBM_SETPOS
        ) {
            InvalidateRect(c, null(), 0);
        }
        return result;
    }
    let mut ps = zeroed();
    let dc = if m == WM_PAINT {
        BeginPaint(c, &mut ps)
    } else {
        w as HDC
    };
    let p = panel::palette(dark != 0);
    let mut r = zeroed();
    GetClientRect(c, &mut r);
    let saved = SaveDC(dc);
    let id = GetDlgCtrlID(c);
    SetBkMode(dc, TRANSPARENT as i32);
    with_font(c, dc, 14, false, false, || match kind {
        1 => switch(c, dc, r, &p),
        3 => {
            let mut thumb: RECT = zeroed();
            SendMessageW(c, TBM_GETTHUMBRECT, 0, &mut thumb as *mut _ as isize);
            let x = (thumb.left + thumb.right) / 2;
            let y = r.bottom / 2;
            let radius = scale(c, 7);
            render::batch(dc, r, Some(p.surface), || {
                block(
                    dc,
                    area(radius, y - 2, r.right - radius, y + 2),
                    p.line,
                    p.line,
                    4,
                );
                block(
                    dc,
                    area(radius, y - 2, x.max(radius + 1), y + 2),
                    p.blue,
                    p.blue,
                    4,
                );
                block(
                    dc,
                    area(x - radius, y - radius, x + radius, y + radius),
                    p.field,
                    p.blue,
                    2 * radius,
                );
            });
        }
        _ => {
            let mut name = caption(c);
            let hint = if id == 72 && name.is_empty() {
                if !GetDlgItem(GetParent(c), 84).is_null() {
                    "留空使用软件名"
                } else if !GetDlgItem(GetParent(c), 70).is_null() {
                    "留空使用动作名"
                } else {
                    "输入手势名称"
                }
            } else {
                ""
            };
            if !hint.is_empty() {
                name = hint.into();
            }
            let combo = kind == 2;
            let unit = match id {
                30..=32 | 34 => "px",
                33 => "ms",
                35 => "%",
                _ => "",
            };
            let pad = scale(c, 8);
            render::batch(dc, r, None, || {
                block(
                    dc,
                    r,
                    p.field,
                    if GetFocus() == c { p.blue } else { p.line },
                    8,
                );
                let suffix = if combo { "⌄" } else { unit };
                let gap = if suffix.is_empty() { 0 } else { scale(c, 28) };
                label_text(
                    dc,
                    area(pad, 0, r.right - pad - gap, r.bottom),
                    &name,
                    if hint.is_empty() && IsWindowEnabled(c) != 0 {
                        p.text
                    } else {
                        p.muted
                    },
                    if id <= 41 { DT_CENTER } else { DT_LEFT },
                );
                if gap > 0 {
                    label_text(
                        dc,
                        area(r.right - gap - pad, 0, r.right - pad, r.bottom),
                        suffix,
                        p.muted,
                        DT_CENTER,
                    );
                }
            });
        }
    });
    if kind != 2
        && GetFocus() == c
        && SendMessageW(c, WM_QUERYUISTATE, 0, 0) & UISF_HIDEFOCUS as isize == 0
    {
        InflateRect(&mut r, -2, -2);
        DrawFocusRect(dc, &r);
    }
    RestoreDC(dc, saved);
    if m == WM_PAINT {
        EndPaint(c, &ps);
    }
    0
}

pub(super) unsafe fn background(
    h: HWND,
    m: u32,
    w: usize,
    dark: bool,
    page: Option<usize>,
) -> Option<isize> {
    let p = panel::palette(dark);
    let dc = w as HDC;
    match m {
        WM_ERASEBKGND => {
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let fill = |r: RECT, color| {
                SetDCBrushColor(dc, color);
                FillRect(dc, &r, GetStockObject(DC_BRUSH));
            };
            fill(r, p.bg);
            if let Some(page) = page {
                fill(bounds(h, 0, 0, 124, 328), p.surface);
                fill(bounds(h, 124, 0, 532, 34), p.surface);
                let card =
                    |x, y, w, height| block(dc, bounds(h, x, y, w, height), p.surface, p.line, 14);
                if page == 0 {
                    let bg = if IsDlgButtonChecked(h, 20) != 0 {
                        p.tint
                    } else {
                        p.surface
                    };
                    block(dc, bounds(h, 141, 44, 498, 40), bg, p.line, 14);
                    card(141, 94, 239, 145);
                    card(392, 94, 247, 145);
                    card(141, 248, 498, 70);
                } else if page == 3
                    && GetWindowLongW(GetDlgItem(h, 60), GWL_STYLE) as u32 & WS_VISIBLE != 0
                {
                    card(141, 60, 498, 53);
                }
            }
            Some(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let bg = if matches!(m, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) {
                p.field
            } else {
                p.bg
            };
            SetTextColor(dc, p.text);
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            Some(GetStockObject(DC_BRUSH) as isize)
        }
        _ => None,
    }
}

pub(super) unsafe fn label_text(dc: HDC, r: RECT, text: &str, color: u32, align: u32) {
    SetTextColor(dc, color);
    render::text(
        dc,
        text,
        r,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | align,
    );
}
pub(super) unsafe fn button(item: &DRAWITEMSTRUCT, p: &panel::Palette) {
    let dc = item.hDC;
    let mut r = item.rcItem;
    let primary = matches!(item.CtlID, 1 | 19 | 51 | 61 | 75 | 85);
    let disabled = item.itemState & ODS_DISABLED != 0;
    let fill = if primary && !disabled {
        0xd66816
    } else if item.itemState & ODS_SELECTED != 0 {
        p.tint
    } else {
        p.surface
    };
    panel::block(dc, r, fill, if primary { fill } else { p.off }, 8);
    let title = panel::caption(item.hwndItem);
    label_text(
        dc,
        r,
        &title,
        if disabled {
            p.off
        } else if primary {
            0xffffff
        } else {
            p.text
        },
        DT_CENTER,
    );
    if item.itemState & ODS_FOCUS != 0 {
        InflateRect(&mut r, -3, -3);
        DrawFocusRect(dc, &r);
    }
}
pub(super) unsafe fn diagram(dc: HDC, r: RECT, path: &str, ink: u32) {
    let mut points = [(0, 0); 33];
    let (mut x, mut y, mut l, mut t, mut right, mut bottom) = (0, 0, 0, 0, 0, 0);
    for (i, ch) in path.chars().enumerate() {
        let (a, b) = vector(ch);
        x += a * 10;
        y += b * 10;
        points[i + 1] = (x, y);
        l = l.min(x);
        t = t.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
    }
    let span = (right - l).max(bottom - t).max(1);
    let side = (r.right - r.left).min(r.bottom - r.top);
    let scale = side * 3 / 4;
    let cx = (r.left + r.right) / 2;
    let cy = (r.top + r.bottom) / 2;
    // Spread the endpoints of a reversal so the arrow and starting dot are both visible.
    if path.len() == 2 && points[0] == points[2] {
        if x == right && x == l {
            points[0].0 -= 1;
            points[2].0 += 1
        } else {
            points[0].1 -= 1;
            points[2].1 += 1
        }
    }
    draw_path(
        dc,
        points.into_iter().take(path.len() + 1).map(|(a, b)| {
            (
                cx + (2 * a - l - right) * scale / (2 * span),
                cy + (2 * b - t - bottom) * scale / (2 * span),
            )
        }),
        (side / 24).clamp(2, 3),
        ink,
        true,
    );
}
impl Editor {
    pub(super) unsafe fn draw(&self, h: HWND, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as i32;
        let p = panel::palette(self.dark);
        let dc = item.hDC;
        let r = item.rcItem;
        let save = SaveDC(dc);
        let font = panel::font(
            h,
            match id {
                9 | 14 => 18,
                44..=46 => 16,
                8 | 66 => 13,
                _ => 14,
            },
            if matches!(id,9..=14|44..=46) {
                600
            } else {
                400
            },
            false,
        );
        SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        let px = |n| scale(h, n);
        let fill = |color| {
            SetDCBrushColor(dc, color);
            FillRect(dc, &r, GetStockObject(DC_BRUSH));
        };
        match id {
            7 | 8 | 9 | 14 | 44..=48 | 66 => {
                fill(if matches!(id, 7 | 8) { p.bg } else { p.surface });
                let title = panel::caption(item.hwndItem);
                let muted = matches!(id, 7 | 8 | 66);
                let mut title_area = r;
                if (44..=46).contains(&id) || id == 9 {
                    let symbol = match id {
                        9 => "\u{e962}",
                        44 => "\u{e7f4}",
                        45 => "\u{e790}",
                        _ => "\u{e9d9}",
                    };
                    with_font(h, dc, 17, false, true, || {
                        label_text(dc, r, symbol, p.blue, DT_LEFT)
                    });
                    title_area.left = px(26);
                }
                label_text(
                    dc,
                    title_area,
                    &title,
                    if muted { p.muted } else { p.text },
                    if id == 7 { DT_CENTER } else { DT_LEFT },
                );
                if id == 46 {
                    with_font(h, dc, 12, false, false, || {
                        label_text(
                            dc,
                            r,
                            "灵敏度越高，识别转折所需的距离越短。",
                            p.muted,
                            DT_RIGHT,
                        )
                    });
                }
            }
            42 | 43 => {
                fill(p.surface);
                let value = rgb(&json!(text(h, id - 2))).unwrap_or(0).swap_bytes() >> 8;
                let mut swatch = r;
                InflateRect(&mut swatch, -px(2), -px(4));
                panel::block(
                    dc,
                    swatch,
                    value,
                    if item.itemState & ODS_FOCUS != 0 {
                        p.blue
                    } else {
                        p.line
                    },
                    px(8),
                );
            }
            67 => {
                fill(p.bg);
                panel::block(dc, r, p.surface, p.line, px(14));
                let mid = r.bottom / 2 + px(48);
                with_font(h, dc, 36, false, true, || {
                    label_text(
                        dc,
                        RECT {
                            top: mid - px(128),
                            bottom: mid - px(60),
                            ..r
                        },
                        "\u{e7f4}",
                        p.blue,
                        DT_CENTER,
                    )
                });
                with_font(h, dc, 19, true, false, || {
                    label_text(
                        dc,
                        RECT {
                            top: mid - px(57),
                            bottom: mid - px(19),
                            ..r
                        },
                        "为软件设置专用手势",
                        p.text,
                        DT_CENTER,
                    )
                });
                label_text(
                    dc,
                    RECT {
                        top: mid - px(15),
                        bottom: mid + px(17),
                        ..r
                    },
                    "选择正在运行的软件或本地程序，然后从通用动作中挑选要修改的手势。",
                    p.muted,
                    DT_CENTER,
                );
            }
            10..=13 => {
                let selected = id as usize == 10 + self.page;
                fill(if selected { p.tint } else { p.surface });
                let color = if selected { p.blue } else { p.text };
                label_text(
                    dc,
                    RECT { left: px(53), ..r },
                    TITLES[(id - 10) as usize],
                    color,
                    DT_LEFT,
                );
                let icon = panel::font(h, 15, 400, true);
                let old = SelectObject(dc, icon);
                label_text(
                    dc,
                    RECT { left: px(25), ..r },
                    ["\u{e713}", "\u{f0e2}", "\u{e8ab}", "\u{e7f4}"][(id - 10) as usize],
                    color,
                    DT_LEFT,
                );
                SelectObject(dc, old);
                DeleteObject(icon);
                if selected {
                    SetDCBrushColor(dc, p.blue);
                    FillRect(
                        dc,
                        &RECT {
                            left: r.right - px(3),
                            ..r
                        },
                        GetStockObject(DC_BRUSH),
                    );
                }
            }
            100..=119 => {
                fill(p.bg);
                if let Some(shape) = self.shapes().get(self.offset + (id - 100) as usize) {
                    let focus = item.itemState & (ODS_SELECTED | ODS_FOCUS) != 0;
                    panel::block(dc, r, p.surface, if focus { p.blue } else { p.line }, px(8));
                    let row = RECT {
                        left: px(13),
                        right: r.right - px(13),
                        top: r.bottom - px(33),
                        bottom: r.bottom - px(7),
                    };
                    panel::block(dc, row, p.field, p.line, px(6));
                    label_text(dc, row, shape["Sign"].as_str().unwrap(), p.text, DT_CENTER);
                    let size = row.top - px(8);
                    let left = (r.right - size) / 2;
                    let pad = RECT {
                        top: px(4),
                        bottom: row.top - px(4),
                        left,
                        right: left + size,
                    };
                    panel::block(dc, pad, p.bg, p.bg, 3);
                    diagram(dc, pad, shape["Path"].as_str().unwrap(), 0xff8e36);
                    label_text(
                        dc,
                        RECT {
                            left: r.right - px(30),
                            right: r.right,
                            top: 0,
                            bottom: px(27),
                        },
                        "×",
                        p.muted,
                        DT_CENTER,
                    );
                }
            }
            55 | 56 => {
                fill(p.bg);
                let mut area = zeroed();
                GetClientRect(GetDlgItem(h, 50), &mut area);
                for (x, title) in [(3, "状态"), (10, "手势"), (35, "名称"), (55, "动作")] {
                    label_text(
                        dc,
                        RECT {
                            left: area.right * x / 100,
                            ..r
                        },
                        title,
                        p.muted,
                        DT_LEFT,
                    );
                }
            }
            50 => {
                if let Some(rule) = self.row(item.itemID as usize) {
                    let row = &self.rows[item.itemID as usize];
                    fill(if item.itemState & ODS_SELECTED != 0 {
                        p.tint
                    } else {
                        p.surface
                    });
                    let col = |a, b| RECT {
                        left: r.left + (r.right - r.left) * a / 100,
                        right: r.left + (r.right - r.left) * b / 100,
                        ..r
                    };
                    let on = rule["Valid"] == true;
                    label_text(
                        dc,
                        col(1, 9),
                        if row.inherited {
                            "通用"
                        } else if !on {
                            "停用"
                        } else if self.page == 3 {
                            "专用"
                        } else {
                            "启用"
                        },
                        if on && !row.inherited {
                            p.blue
                        } else {
                            p.muted
                        },
                        DT_CENTER,
                    );
                    if let Some(shape) = self.shapes().get(row.shape) {
                        diagram(dc, col(10, 16), shape["Path"].as_str().unwrap(), p.blue);
                        label_text(
                            dc,
                            col(17, 34),
                            shape["Sign"].as_str().unwrap(),
                            p.text,
                            DT_LEFT,
                        );
                    }
                    label_text(
                        dc,
                        col(35, 54),
                        rule["Name"].as_str().unwrap(),
                        p.text,
                        DT_LEFT,
                    );
                    label_text(dc, col(55, 99), &row.action, p.muted, DT_LEFT);
                }
            }
            _ => button(item, &p),
        }
        RestoreDC(dc, save);
        DeleteObject(font);
    }
}
