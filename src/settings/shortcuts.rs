use super::*;

unsafe fn rows(h: HWND) -> impl Iterator<Item = (&'static str, &'static str, keys::Cmd, u32)> {
    let page = (240..=243)
        .find(|&id| IsDlgButtonChecked(h, id) != 0)
        .unwrap_or(240);
    keys::ALL.into_iter().filter(move |v| v.2.page() == page)
}

pub(super) unsafe fn refresh(h: HWND, reset: bool) {
    let data = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Settings;
    let mut rows = rows(h);
    for id in 250..=261 {
        let c = GetDlgItem(h, id);
        let Some((field, label, _, default)) = rows.next() else {
            ShowWindow(c, SW_HIDE);
            continue;
        };
        if reset {
            (&mut *data).0["LocalKeys"][field] = json!(default);
        }
        let key = (&*data).0["LocalKeys"][field].as_u64().unwrap_or_default() as u32;
        CheckDlgButton(h, id, 0);
        SetWindowTextW(c, wide(&format!("{label}\t{}", keys::text(key))).as_ptr());
        ShowWindow(c, SW_SHOWNA);
    }
    let hint = if IsDlgButtonChecked(h, 240) != 0 {
        "复制、另存为、贴到屏幕在各窗口共用。提取文字和标注请在「截图与贴片」设置。"
    } else if IsDlgButtonChecked(h, 242) != 0 {
        "标注和屏幕画笔共用绘图快捷键。撤销也用于滚动长截图。"
    } else if IsDlgButtonChecked(h, 243) != 0 {
        "为保留文字输入，请使用 Ctrl、Alt 组合键或功能键。"
    } else {
        "切换模式和放大镜分别支持单按 Tab 和 Alt。方向键用于微调选区。"
    };
    SetDlgItemTextW(h, 246, wide(hint).as_ptr());
}

pub(crate) unsafe fn record(c: HWND, msg: u32, w: usize, l: isize) -> Option<isize> {
    if SendMessageW(c, BM_GETCHECK, 0, 0) == 0 {
        return None;
    }
    match msg {
        WM_GETDLGCODE => return Some(DLGC_WANTALLKEYS as isize),
        WM_KILLFOCUS => {
            SendMessageW(c, BM_SETCHECK, 0, 0);
            return None;
        }
        WM_CHAR | WM_SYSCHAR => return Some(0),
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_KEYUP => (),
        _ => return None,
    }
    let h = GetParent(c);
    let (field, label, cmd, _) = rows(h).nth((GetDlgCtrlID(c) - 250) as usize)?;
    let vk = w as u16;
    let up = matches!(msg, WM_SYSKEYUP | WM_KEYUP);
    let key = if up && vk == VK_MENU && cmd == keys::Cmd::Lens {
        VK_MENU as u32
    } else if up || l & (1 << 30) != 0 || matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU) {
        return Some(0);
    } else if vk == VK_ESCAPE {
        SendMessageW(c, BM_SETCHECK, 0, 0);
        return Some(0);
    } else if matches!(vk, VK_DELETE | VK_BACK) {
        0
    } else {
        let key = keys::chord(vk);
        if key == 0 || !cmd.valid(key) {
            SendMessageW(c, BM_SETCHECK, 0, 0);
            warn("此按键已保留或不适用于该操作。请使用 Ctrl、Alt 组合键或功能键。");
            return Some(0);
        }
        key
    };
    let data = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Settings;
    (&mut *data).0["LocalKeys"][field] = json!(key);
    SendMessageW(c, BM_SETCHECK, 0, 0);
    SetWindowTextW(c, wide(&format!("{label}\t{}", keys::text(key))).as_ptr());
    Some(0)
}
