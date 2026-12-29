use super::*;
use windows_sys::Win32::UI::Controls::{Dialogs::*, *};

const TITLES: [&str; 4] = ["手势设置", "手势列表", "通用动作", "特定动作"];
mod form;
#[cfg(test)]
mod tests;
mod view;
use form::Form;
use view::{background, setup};
const TBM_GETPOS: u32 = WM_USER;
const HELP: [&str; 4] = [
    "",
    "圆点是起点，箭头是终点。点击卡片改名，点击 × 删除。",
    "通用动作在所有软件中生效。双击一行即可修改。",
    "专用动作优先。双击标有「通用」的动作，可单独为当前软件设置。",
];
struct Editor {
    value: Value,
    original: Value,
    rows: Vec<Row>,
    selected: Option<usize>,
    page: usize,
    group: usize,
    offset: usize,
    dark: bool,
}
struct Row {
    index: usize,
    inherited: bool,
    shape: usize,
    action: String,
}

fn action_label(list: &Value) -> String {
    list.as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let (_, arg) = form::step_labels(step);
            match step[0].as_str().unwrap() {
                "SendKeys" => arg.to_owned(),
                "Delay" => format!("等待 {arg} ms"),
                "SetClipboard" => "写入剪贴板".into(),
                "Execute" => format!("打开 {}", arg.rsplit('\\').next().unwrap_or(arg)),
                "Window" => format!("窗口 · {arg}"),
                "Internal" => format!("DeskQube · {arg}"),
                "Screenshot" => format!("截图 · {arg}"),
                _ => format!("点击 · {arg}"),
            }
        })
        .collect::<Vec<_>>()
        .join("  →  ")
}

pub(crate) unsafe fn show(owner: HWND, g: Value, page: usize, dark: bool) -> Value {
    let state = RefCell::new(Editor {
        original: g.clone(),
        value: g,
        rows: Vec::new(),
        selected: None,
        page,
        group: 0,
        offset: 0,
        dark,
    });
    match DialogBoxParamW(
        GetModuleHandleW(null()),
        9 as _,
        owner,
        Some(dialog),
        &state as *const _ as isize,
    ) {
        1 => state.into_inner().value,
        n => {
            if n == -1 {
                warn("无法打开手势设置。")
            }
            state.into_inner().original
        }
    }
}

unsafe fn text(h: HWND, id: i32) -> String {
    let c = GetDlgItem(h, id);
    let mut buf = vec![0u16; GetWindowTextLengthW(c) as usize + 1];
    let len = GetWindowTextW(c, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..len as usize])
        .trim()
        .to_owned()
}
unsafe fn set(h: HWND, id: i32, s: &str) {
    SetDlgItemTextW(h, id, wide(s).as_ptr());
}
unsafe fn combo(h: HWND, id: i32, items: impl Iterator<Item = impl AsRef<str>>, selected: usize) {
    SendDlgItemMessageW(h, id, CB_RESETCONTENT, 0, 0);
    for s in items {
        SendDlgItemMessageW(h, id, CB_ADDSTRING, 0, wide(s.as_ref()).as_ptr() as isize);
    }
    SendDlgItemMessageW(h, id, CB_SETCURSEL, selected, 0);
}
unsafe fn selection(h: HWND, id: i32) -> usize {
    SendDlgItemMessageW(
        h,
        id,
        if matches!(id, 50 | 80) {
            LB_GETCURSEL
        } else {
            CB_GETCURSEL
        },
        0,
        0,
    ) as usize
}
unsafe fn confirm(h: HWND, s: &str) -> bool {
    MessageBoxW(
        h,
        wide(s).as_ptr(),
        w!("鼠标手势"),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
    ) == IDYES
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

impl Editor {
    fn row(&self, index: usize) -> Option<&Value> {
        let row = self.rows.get(index)?;
        if row.inherited {
            Some(&self.value["MatchGlobal"][row.index])
        } else {
            self.rules().get(row.index)
        }
    }
    fn collect_rows(&self) -> Vec<Row> {
        let own = self.rules();
        let inherit =
            self.page == 3 && self.value["MatchCustom"][self.group]["IgnoreGlobal"] == false;
        let shapes: std::collections::HashMap<_, _> = self
            .shapes()
            .iter()
            .enumerate()
            .map(|(i, v)| (v["Path"].as_str().unwrap(), i))
            .collect();
        let mut rows: Vec<Row> = Vec::with_capacity(shapes.len());
        let mut occupied = std::collections::HashMap::<&str, usize>::new();
        for (inherited, rules) in [
            (false, own),
            (
                true,
                self.value["MatchGlobal"].as_array().unwrap().as_slice(),
            ),
        ] {
            if inherited && !inherit {
                break;
            }
            for (index, rule) in rules.iter().enumerate() {
                let path = rule["Path"].as_str().unwrap();
                if inherited {
                    if rule["Valid"] != true {
                        continue;
                    }
                    if let Some(&i) = occupied.get(path) {
                        if own[i]["Valid"] == false {
                            rows[i].action =
                                format!("沿用通用动作 · {}", action_label(&rule["Actions"]));
                        }
                        continue;
                    }
                } else {
                    occupied.insert(path, index);
                }
                rows.push(Row {
                    index,
                    inherited,
                    shape: shapes[path],
                    action: action_label(&rule["Actions"]),
                });
            }
        }
        rows
    }
    unsafe fn row_buttons(&self, h: HWND) {
        let i = selection(h, 50);
        let inherited = self.rows.get(i).is_some_and(|r| r.inherited);
        let local = self.row(i).is_some() && !inherited;
        EnableWindow(GetDlgItem(h, 52), (local || inherited) as i32);
        for id in [53, 54] {
            EnableWindow(GetDlgItem(h, id), local as i32);
        }
        set(
            h,
            52,
            if inherited {
                "设为专用"
            } else {
                "修改动作"
            },
        );
        set(
            h,
            54,
            if self.row(i).is_some_and(|r| r["Valid"] == false) {
                "启用"
            } else {
                "停用"
            },
        );
    }
    fn shapes(&self) -> &Vec<Value> {
        self.value["Gestures"].as_array().unwrap()
    }
    fn groups(&self) -> &Vec<Value> {
        self.value["MatchCustom"].as_array().unwrap()
    }
    fn rules(&self) -> &[Value] {
        let rows = if self.page == 2 {
            &self.value["MatchGlobal"]
        } else {
            &self.value["MatchCustom"][self.group]["List"]
        };
        rows.as_array().map(Vec::as_slice).unwrap_or_default()
    }
    fn rules_mut(&mut self) -> &mut Vec<Value> {
        let rows = if self.page == 2 {
            &mut self.value["MatchGlobal"]
        } else {
            &mut self.value["MatchCustom"][self.group]["List"]
        };
        rows.as_array_mut().unwrap()
    }

    unsafe fn load_style(&self, h: HWND) {
        for (i, f) in FLAGS.iter().enumerate() {
            CheckDlgButton(h, 20 + i as i32, (self.value[*f] == true) as u32);
        }
        for (i, &(f, min, max)) in NUMBERS.iter().enumerate() {
            let n = self.value[f].as_u64().unwrap();
            SendDlgItemMessageW(
                h,
                90 + i as i32,
                TBM_SETRANGE,
                0,
                (min | (max << 16)) as isize,
            );
            SendDlgItemMessageW(h, 90 + i as i32, TBM_SETPOS, 1, n as isize);
            SetDlgItemInt(h, 30 + i as i32, n as u32, 0);
        }
        for (id, f) in [(40, "DrawColor"), (41, "FailColor")] {
            set(h, id, self.value[f].as_str().unwrap());
        }
        EnableWindow(GetDlgItem(h, 22), IsDlgButtonChecked(h, 21) as i32);
    }
    unsafe fn read_style(&mut self, h: HWND) -> bool {
        for (i, f) in FLAGS.iter().enumerate() {
            self.value[*f] = (IsDlgButtonChecked(h, 20 + i as i32) != 0).into();
        }
        for (i, &(f, min, max)) in NUMBERS.iter().enumerate() {
            let id = 30 + i as i32;
            let Ok(n) = text(h, id).parse::<u64>() else {
                warn("请填写有效的手势参数。");
                SetFocus(GetDlgItem(h, id));
                return false;
            };
            if !(min..=max).contains(&n) {
                warn(&format!(
                    "{}的范围是 {min}–{max}。",
                    [
                        "轨迹宽度",
                        "文字大小",
                        "文字位置",
                        "停顿超时",
                        "触发距离",
                        "灵敏度"
                    ][i]
                ));
                SetFocus(GetDlgItem(h, id));
                return false;
            }
            self.value[f] = n.into();
        }
        for (id, f) in [(40, "DrawColor"), (41, "FailColor")] {
            let v = json!(text(h, id));
            if rgb(&v).is_none() {
                warn("请使用 #RRGGBB 格式填写颜色。");
                SetFocus(GetDlgItem(h, id));
                return false;
            }
            self.value[f] = v;
        }
        true
    }

    unsafe fn refresh(&mut self, h: HWND) {
        let page = self.page;
        let empty = page == 3 && self.groups().is_empty();
        set(h, 14, TITLES[page]);
        set(
            h,
            8,
            if empty {
                "选择软件后，可以为它设置与其他程序不同的手势。"
            } else {
                HELP[page]
            },
        );
        let mut c = GetWindow(h, GW_CHILD);
        while !c.is_null() {
            let show = match GetDlgCtrlID(c) {
                8 => page != 0,
                20..=48 | 90..=95 => page == 0,
                7 | 17..=19 => page == 1,
                50..=54 => page >= 2 && !empty,
                55 => page == 2,
                61 => page == 3,
                56 | 60 | 62..=66 => page == 3 && !empty,
                67 => empty,
                100..=119 => {
                    page == 1
                        && self.offset + ((GetDlgCtrlID(c) - 100) as usize) < self.shapes().len()
                }
                _ => true,
            };
            if show != (GetWindowLongW(c, GWL_STYLE) as u32 & WS_VISIBLE != 0) {
                ShowWindow(c, if show { SW_SHOWNA } else { SW_HIDE });
            }
            c = GetWindow(c, GW_HWNDNEXT);
        }
        if page == 0 {
            self.load_style(h);
        }
        if page == 1 {
            let len = self.shapes().len();
            for (i, v) in self.shapes().iter().skip(self.offset).take(20).enumerate() {
                set(h, 100 + i as i32, v["Sign"].as_str().unwrap());
            }
            EnableWindow(GetDlgItem(h, 17), (self.offset != 0) as i32);
            EnableWindow(GetDlgItem(h, 18), (self.offset + 20 < len) as i32);
            set(
                h,
                7,
                &format!(
                    "第 {} / {} 页     共 {len} 个手势",
                    self.offset / 20 + 1,
                    len.div_ceil(20).max(1)
                ),
            );
        }
        if page == 3 {
            let r = if empty {
                bounds(h, 334, 216, 112, 23)
            } else {
                bounds(h, 548, 67, 80, 20)
            };
            MoveWindow(
                GetDlgItem(h, 61),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                0,
            );
            let groups = self.groups();
            combo(
                h,
                60,
                groups.iter().map(|g| g["Name"].as_str().unwrap()),
                self.group,
            );
            let group = groups.get(self.group);
            for id in [62, 63, 64, 65] {
                EnableWindow(GetDlgItem(h, id), group.is_some() as i32);
            }
            CheckDlgButton(
                h,
                65,
                group.is_some_and(|g| g["IgnoreGlobal"] == true) as u32,
            );
            let apps = group
                .map(|g| {
                    g["Match"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("、")
                })
                .unwrap_or_default();
            set(
                h,
                66,
                if apps.is_empty() {
                    "新建或修改分组，填写要匹配的程序文件名。"
                } else {
                    &apps
                },
            );
        }
        if empty {
            self.rows.clear();
        }
        if page >= 2 && !empty {
            self.rows = self.collect_rows();
            let (top, count) = if page == 2 { (81, 9) } else { (137, 7) };
            let r = bounds(h, 141, top, 498, 288 - top);
            let height = (r.bottom - r.top) / count;
            SendDlgItemMessageW(h, 50, WM_SETREDRAW, 0, 0);
            SendDlgItemMessageW(h, 50, LB_SETITEMHEIGHT, 0, height as isize);
            MoveWindow(
                GetDlgItem(h, 50),
                r.left,
                r.top,
                r.right - r.left,
                height * count,
                0,
            );
            let old = self.selected.take().unwrap_or_else(|| selection(h, 50));
            SendDlgItemMessageW(h, 50, LB_RESETCONTENT, 0, 0);
            for i in 0..self.rows.len() {
                let row = self.row(i).unwrap();
                SendDlgItemMessageW(
                    h,
                    50,
                    LB_ADDSTRING,
                    0,
                    wide(row["Name"].as_str().unwrap()).as_ptr() as isize,
                );
            }
            let len = self.rows.len();
            let selected = if old == usize::MAX {
                0
            } else {
                old.min(len.saturating_sub(1))
            };
            SendDlgItemMessageW(h, 50, LB_SETCURSEL, selected, 0);
            SendDlgItemMessageW(h, 50, WM_SETREDRAW, 1, 0);
            self.row_buttons(h);
            EnableWindow(
                GetDlgItem(h, 51),
                (self.shapes().len() > self.rules().len()) as i32,
            );
        }
        RedrawWindow(
            h,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }

    unsafe fn modify(&mut self, h: HWND, kind: usize, index: Option<usize>, initial: Value) {
        let mut form = Form {
            kind,
            new_shape: kind == 12 && index.is_none(),
            pending: None,
            shapes: if kind == 10 {
                let used: HashSet<_> = self
                    .rules()
                    .iter()
                    .filter_map(|r| r["Path"].as_str())
                    .collect();
                self.shapes()
                    .iter()
                    .filter(|s| {
                        s["Path"] == initial["Path"] || !used.contains(s["Path"].as_str().unwrap())
                    })
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            },
            entry: initial,
            dark: self.dark,
            settings: StrokeSettings::new(&self.value),
            drawing: None,
        };
        loop {
            let result = form.open(h);
            if result == 79 {
                if let Some(i) = index {
                    self.delete_shape(h, i);
                }
                return;
            }
            if result != 1 {
                return;
            }
            match self.store_entry(kind, index, &mut form.entry) {
                Ok(i) => {
                    if kind == 11 {
                        self.group = i;
                        self.selected = Some(0);
                    }
                    if kind == 12 {
                        self.offset = i / 20 * 20;
                    }
                    if kind == 10 {
                        self.selected = Some(i);
                    }
                    return;
                }
                Err(e) => warn(&e),
            }
        }
    }
    fn store_entry(
        &mut self,
        kind: usize,
        index: Option<usize>,
        entry: &mut Value,
    ) -> Result<usize, String> {
        let rows = match kind {
            10 => self.rules_mut(),
            11 => self.value["MatchCustom"].as_array_mut().unwrap(),
            _ => self.value["Gestures"].as_array_mut().unwrap(),
        };
        if kind == 11 {
            let apps = entry["Match"].as_array().unwrap();
            for (i, group) in rows.iter().enumerate().filter(|(i, _)| Some(*i) != index) {
                for exe in apps.iter().filter_map(Value::as_str) {
                    if matches_app(group, exe) {
                        if index.is_none() && apps.len() == 1 && entry["List"] == json!([]) {
                            return Ok(i);
                        }
                        return Err(format!(
                            "{exe} 已属于「{}」，请移除重复的软件。",
                            group["Name"].as_str().unwrap()
                        ));
                    }
                }
            }
            if index.is_none() && rows.len() >= 128 {
                return Err("最多可添加 128 个软件组。".into());
            }
        }
        if kind == 12 {
            if index.is_none() && rows.len() >= 512 {
                return Err("最多可添加 512 个手势。".into());
            }
            if rows.iter().enumerate().any(|(i, s)| {
                Some(i) != index && (s["Sign"] == entry["Sign"] || s["Path"] == entry["Path"])
            }) {
                return Err("手势名称或形状已经存在，请修改后重试。".into());
            }
        }
        if let Some(i) = index {
            rows[i] = entry.take();
            Ok(i)
        } else {
            rows.push(entry.take());
            Ok(rows.len() - 1)
        }
    }
    unsafe fn delete_shape(&mut self, h: HWND, i: usize) {
        if confirm(h, "确定删除这个手势及其在通用动作和各程序分组中的绑定？")
        {
            remove_shape(&mut self.value, i);
            self.offset = self
                .offset
                .min(self.shapes().len().saturating_sub(1) / 20 * 20);
        }
    }

    unsafe fn command(&mut self, h: HWND, id: i32, code: u32) {
        let row = selection(h, 50);
        match id {
            IDCANCEL => {
                EndDialog(h, 0);
                return;
            }
            IDOK => {
                if self.page == 0 && !self.read_style(h) {
                    return;
                }
                if valid(&self.value) {
                    EndDialog(h, 1);
                } else {
                    warn("无法保存，请检查手势、动作和软件分组是否有效。");
                }
                return;
            }
            10..=13 => {
                if self.page == 0 && !self.read_style(h) {
                    return;
                }
                self.page = (id - 10) as usize;
                self.selected = Some(0);
            }
            15 | 16 => {
                if !confirm(
                    h,
                    if id == 15 {
                        "恢复所有默认手势、通用动作和设置，并移除自定义分组？"
                    } else {
                        "放弃本次手势编辑并恢复打开此窗口时的配置？"
                    },
                ) {
                    return;
                }
                self.value = if id == 15 {
                    defaults()
                } else {
                    self.original.clone()
                };
                self.group = 0;
                self.offset = 0;
            }
            17 | 18 => {
                if id == 17 {
                    self.offset = self.offset.saturating_sub(20)
                } else if self.offset + 20 < self.shapes().len() {
                    self.offset += 20
                }
            }
            19 => {
                let path = NEW_PATH.take().unwrap_or_default();
                self.modify(h, 12, None, json!({"Sign":"","Path":path}));
            }
            20 => {
                InvalidateRect(h, null(), 1);
                return;
            }
            30..=35 if code == EN_CHANGE => {
                let (_, min, max) = NUMBERS[(id - 30) as usize];
                if let Ok(n) = text(h, id).parse::<u64>() {
                    SendDlgItemMessageW(h, id + 60, TBM_SETPOS, 1, n.clamp(min, max) as isize);
                }
                return;
            }
            40 | 41 if code == EN_CHANGE => {
                InvalidateRect(GetDlgItem(h, id + 2), null(), 0);
                return;
            }
            21 => {
                EnableWindow(GetDlgItem(h, 22), IsDlgButtonChecked(h, 21) as i32);
                return;
            }
            42 | 43 => {
                let mut custom = [0u32; 16];
                let mut pick: CHOOSECOLORW = zeroed();
                pick.lStructSize = size_of::<CHOOSECOLORW>() as u32;
                pick.hwndOwner = h;
                pick.rgbResult = rgb(&json!(text(h, id - 2)))
                    .unwrap_or_default()
                    .swap_bytes()
                    >> 8;
                pick.lpCustColors = custom.as_mut_ptr();
                pick.Flags = CC_RGBINIT | CC_FULLOPEN;
                if ChooseColorW(&mut pick) != 0 {
                    set(
                        h,
                        id - 2,
                        &format!("#{:06X}", pick.rgbResult.swap_bytes() >> 8),
                    );
                    InvalidateRect(GetDlgItem(h, id), null(), 0);
                }
                return;
            }
            100..=119 => {
                let i = self.offset + (id - 100) as usize;
                let Some(shape) = self.shapes().get(i) else {
                    return;
                };
                let Area(x, y, w, _) = rect(GetDlgItem(h, id));
                let (a, b) = cursor();
                let unit = GetDpiForWindow(h) as i32;
                if a >= x + w - 30 * unit / 96
                    && a < x + w
                    && b >= y
                    && b < y + 27 * unit / 96
                    && GetKeyState(VK_SPACE as i32) >= 0
                {
                    self.delete_shape(h, i);
                } else {
                    self.modify(h, 12, Some(i), shape.clone());
                }
            }
            60 if code == CBN_SELENDOK && selection(h, 60) < self.groups().len() => {
                self.group = selection(h, 60);
                self.selected = Some(0);
            }
            61 => self.modify(
                h,
                11,
                None,
                json!({"Name":"","Match":[],"IgnoreGlobal":false,"List":[]}),
            ),
            62..=65 if self.group < self.groups().len() => match id {
                62 => self.modify(h, 11, Some(self.group), self.groups()[self.group].clone()),
                63 => {
                    let mut group = self.groups()[self.group].clone();
                    group["Name"] = json!(format!("{} 副本", group["Name"].as_str().unwrap()));
                    group["Match"] = json!([]);
                    self.modify(h, 11, None, group);
                }
                64 => {
                    if confirm(h, "确定删除此程序分组和组内所有动作？") {
                        self.value["MatchCustom"]
                            .as_array_mut()
                            .unwrap()
                            .remove(self.group);
                        self.group = self.group.min(self.groups().len().saturating_sub(1));
                    }
                }
                _ => {
                    self.value["MatchCustom"][self.group]["IgnoreGlobal"] =
                        json!(IsDlgButtonChecked(h, 65) != 0)
                }
            },
            51 if self.page == 2 || self.page == 3 && self.group < self.groups().len() => {
                self.modify(
                    h,
                    10,
                    None,
                    json!({"Name":"","Path":"","Valid":true,"Actions":[]}),
                );
            }
            50 if code == LBN_SELCHANGE => {
                self.row_buttons(h);
                return;
            }
            50 if code != LBN_DBLCLK => return,
            50 | 52 if self.rows.get(row).is_some_and(|r| r.inherited) => {
                self.modify(h, 10, None, self.row(row).unwrap().clone());
            }
            50 | 52..=54 if row < self.rules().len() => match id {
                53 => {
                    if confirm(h, "确定删除此动作？") {
                        self.rules_mut().remove(row);
                    }
                }
                54 => {
                    self.rules_mut()[row]["Valid"] = json!(self.rules()[row]["Valid"] != true);
                }
                _ => self.modify(h, 10, Some(row), self.rules()[row].clone()),
            },
            _ => return,
        }
        self.refresh(h);
    }
}

unsafe extern "system" fn dialog(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m == WM_INITDIALOG {
        SetWindowLongPtrW(h, GWLP_USERDATA, l as _);
    }
    let Some(state) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const RefCell<Editor>).as_ref()
    else {
        return 0;
    };
    match m {
        WM_INITDIALOG => {
            let mut editor = state.borrow_mut();
            setup(h, editor.dark);
            editor.refresh(h);
            if NEW_PATH.with_borrow(|v| v.is_some()) {
                PostMessageW(h, WM_COMMAND, 19, 0);
            }
        }
        WM_COMMAND => {
            if let Ok(mut editor) = state.try_borrow_mut() {
                editor.command(h, (w & 65535) as i32, (w >> 16) as u32);
            }
        }
        WM_HSCROLL if l != 0 => {
            let id = GetDlgCtrlID(l as HWND);
            if (90..=95).contains(&id) {
                let value = SendMessageW(l as HWND, TBM_GETPOS, 0, 0) as u32;
                if GetDlgItemInt(h, id - 60, null_mut(), 0) != value {
                    SetDlgItemInt(h, id - 60, value, 0);
                }
            }
        }
        WM_DRAWITEM => {
            if let Ok(editor) = state.try_borrow() {
                editor.draw(h, &*(l as *const DRAWITEMSTRUCT));
            }
        }
        _ => {
            let Ok(editor) = state.try_borrow() else {
                return 0;
            };
            return background(h, m, w, editor.dark, Some(editor.page)).unwrap_or(0);
        }
    }
    1
}
