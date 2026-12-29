use super::view::{button, diagram, label_text, with_font};
use super::*;

const ACTIONS: &[(&str, &str, &str)] = &[
    ("SendKeys", "发送快捷键", "Ctrl+C"),
    ("Window", "窗口操作", ""),
    ("Execute", "启动程序", ""),
    ("Internal", "DeskQube 功能", ""),
    ("Screenshot", "截图", ""),
    ("SetClipboard", "写入剪贴板", ""),
    ("SendClick", "鼠标点击", ""),
    ("Delay", "等待", "200"),
];

fn choices(action: &str) -> &'static [(&'static str, &'static str)] {
    match action {
        "Window" => &[
            ("Maximize", "最大化"),
            ("Minimize", "最小化"),
            ("Restore", "还原"),
            ("Center", "居中"),
            ("Top", "切换置顶"),
            ("Close", "关闭窗口"),
        ],
        "Internal" => &[
            ("Settings", "打开设置"),
            ("Search", TOOLS[SEARCH].1),
            ("ClipboardMenu", TOOLS[HISTORY].1),
            ("Pen", TOOLS[PEN].1),
        ],
        "Screenshot" => &[
            ("Stick", "静态贴片"),
            ("Edit", TOOLS[EDIT].1),
            ("OCR", TOOLS[OCR].1),
            ("PiP", TOOLS[LIVE].1),
            ("Picker", TOOLS[PICK].1),
            ("Scroll", TOOLS[SCROLL].1),
        ],
        "SendClick" => &[("left", "左键"), ("right", "右键"), ("middle", "中键")],
        _ => &[],
    }
}

pub(super) fn step_labels(step: &Value) -> (&str, &str) {
    let name = step[0].as_str().unwrap();
    let arg = step[1].as_str().unwrap();
    let title = ACTIONS.iter().find(|v| v.0 == name).map_or(name, |v| v.1);
    let label = choices(name)
        .iter()
        .find(|v| v.0 == arg)
        .map_or(arg, |v| v.1);
    (title, label)
}

pub(super) fn app_names(raw: &str) -> Result<Vec<String>, &'static str> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for item in raw
        .split(['\n', '\r', ',', ';', '，', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let path = item.trim_matches('"');
        let file = path.rsplit(['\\', '/']).next().unwrap_or_default().trim();
        let name = if !file.contains('.') && !path.contains(['\\', '/']) {
            format!("{file}.exe")
        } else {
            file.to_owned()
        };
        if !valid_exe(&name) {
            return Err("请填写有效的 .exe 文件名或完整路径，每行一个软件。");
        }
        if seen.insert(name.to_lowercase()) {
            names.push(name);
        }
    }
    if names.is_empty() {
        return Err("请先选择或填写软件。");
    }
    Ok(names)
}

pub(super) unsafe fn add_exe(h: HWND, path: &str) {
    let raw = format!("{}\r\n{path}", text(h, 78));
    match app_names(&raw) {
        Ok(names) => {
            if text(h, 72).is_empty() {
                set(h, 72, &names[0][..names[0].len() - 4]);
            }
            set(h, 78, &names.join("\r\n"));
        }
        Err(e) => warn(e),
    }
}

unsafe fn running_apps(h: HWND) {
    unsafe extern "system" fn collect(window: HWND, l: isize) -> BOOL {
        if IsWindowVisible(window) != 0
            && GetWindow(window, GW_OWNER).is_null()
            && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
            && GetWindowTextLengthW(window) > 0
        {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            let pids = &mut *(l as *mut std::collections::HashMap<u32, HWND>);
            if pid != std::process::id() {
                pids.insert(pid, window);
            }
        }
        1
    }
    let mut windows = std::collections::HashMap::<u32, HWND>::new();
    EnumWindows(Some(collect), &mut windows as *mut _ as isize);
    let mut names: Vec<_> = windows
        .into_values()
        .filter_map(|w| actions::executable(w))
        .filter(|s| valid_exe(s))
        .collect();
    names.sort_by_cached_key(|s| s.to_lowercase());
    names.dedup_by(|a, b| same_exe(a, b));
    combo(
        h,
        84,
        std::iter::once("选择运行中的软件…").chain(names.iter().map(String::as_str)),
        0,
    );
}

pub(super) struct Form {
    pub kind: usize,
    pub new_shape: bool,
    pub entry: Value,
    pub shapes: Vec<Value>,
    pub dark: bool,
    pub settings: StrokeSettings,
    pub drawing: Option<Stroke>,
    pub pending: Option<usize>,
}

impl Form {
    pub(super) unsafe fn open(&mut self, h: HWND) -> isize {
        let data = RefCell::new(&mut *self);
        let id = data.borrow().kind;
        let ret = DialogBoxParamW(
            GetModuleHandleW(null()),
            id as _,
            h,
            Some(form_proc),
            &data as *const _ as isize,
        );
        if ret == -1 {
            warn("无法打开编辑窗口。")
        }
        ret
    }
    unsafe fn init(&self, h: HWND) {
        let v = &self.entry;
        setup(h, self.dark);
        set(
            h,
            72,
            v[if self.kind == 12 { "Sign" } else { "Name" }]
                .as_str()
                .unwrap_or_default(),
        );
        match self.kind {
            10 => {
                ShowWindow(GetDlgItem(h, 78), SW_HIDE);
                SendDlgItemMessageW(h, 78, EM_SETLIMITTEXT, 1024 * 1024, 0);
                SendDlgItemMessageW(h, 72, EM_SETCUEBANNER, 1, w!("留空使用动作名称") as isize);
                combo(
                    h,
                    70,
                    self.shapes.iter().map(|s| s["Sign"].as_str().unwrap()),
                    self.shapes
                        .iter()
                        .position(|s| s["Path"] == v["Path"])
                        .unwrap_or(0),
                );
                combo(h, 73, ACTIONS.iter().map(|v| v.1), 0);
                SendDlgItemMessageW(h, 80, LB_SETITEMHEIGHT, 0, panel::scale(h, 34) as isize);
                CheckDlgButton(h, 77, (v["Valid"] == true) as u32);
                self.steps(h, 1);
            }
            11 => {
                if v["Name"] != "" {
                    SetWindowTextW(h, w!("管理软件"));
                }
                combo(h, 84, ["选择运行中的软件…"].into_iter(), 0);
                SendDlgItemMessageW(
                    h,
                    72,
                    EM_SETCUEBANNER,
                    1,
                    w!("留空使用第一个软件的名称") as isize,
                );
                set(
                    h,
                    78,
                    &v["Match"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\r\n"),
                );
                CheckDlgButton(h, 77, (v["IgnoreGlobal"] == true) as u32);
            }
            _ => {
                if self.new_shape {
                    ShowWindow(GetDlgItem(h, 79), SW_HIDE);
                    SetWindowSubclass(GetDlgItem(h, 71), Some(record), 1, 0);
                } else {
                    set(h, 82, "修改名称会保留通用动作和特定动作的绑定。");
                }
            }
        }
    }
    unsafe fn steps(&self, h: HWND, selected: usize) {
        let rows = self.entry["Actions"].as_array().unwrap();
        SendDlgItemMessageW(h, 80, WM_SETREDRAW, 0, 0);
        SendDlgItemMessageW(h, 80, LB_RESETCONTENT, 0, 0);
        SendDlgItemMessageW(h, 80, LB_ADDSTRING, 0, w!("  ＋  追加新步骤") as isize);
        for (i, step) in rows.iter().enumerate() {
            let (name, arg) = step_labels(step);
            let label = format!("{}. {name}  {arg}", i + 1);
            SendDlgItemMessageW(h, 80, LB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
        }
        let selected = selected.min(rows.len());
        SendDlgItemMessageW(h, 80, LB_SETCURSEL, selected, 0);
        SendDlgItemMessageW(h, 80, WM_SETREDRAW, 1, 0);
        InvalidateRect(GetDlgItem(h, 80), null(), 0);
        self.select_step(h, rows.get(selected.wrapping_sub(1)));
    }
    unsafe fn select_step(&self, h: HWND, row: Option<&Value>) {
        EnableWindow(GetDlgItem(h, 81), row.is_some() as i32);
        set(h, 75, if row.is_some() { "替换" } else { "添加" });
        if let Some(row) = row {
            if let Some(i) = ACTIONS.iter().position(|v| row[0] == v.0) {
                SendDlgItemMessageW(h, 73, CB_SETCURSEL, i, 0);
            }
        }
        self.parameter(h, row.and_then(|v| v[1].as_str()));
    }
    unsafe fn apply_step(&mut self, h: HWND, i: usize, delete: bool) -> bool {
        let rows = self.entry["Actions"].as_array_mut().unwrap();
        if i > rows.len() || delete && i == 0 {
            return false;
        }
        if delete {
            rows.remove(i - 1);
        } else {
            let Some(&(name, _, _)) = ACTIONS.get(selection(h, 73)) else {
                return false;
            };
            let options = choices(name);
            let arg = if options.is_empty() {
                text(h, 74)
            } else if let Some(&(key, _)) = options.get(selection(h, 86)) {
                key.to_owned()
            } else {
                return false;
            };
            let mut step = json!([name, arg]);
            if i > 0
                && step[0] == "Execute"
                && rows[i - 1][0] == "Execute"
                && rows[i - 1][2].is_string()
            {
                step.as_array_mut().unwrap().push(rows[i - 1][2].clone());
            }
            if i == 0 && rows.len() == 32 {
                warn("每个动作最多可以包含 32 个步骤。");
                return false;
            }
            if actions::parse(&json!([step])).is_none() {
                warn("请按示例填写动作参数。");
                return false;
            }
            if i == 0 {
                rows.push(step);
            } else {
                rows[i - 1] = step;
            }
        }
        self.pending = None;
        true
    }
    unsafe fn save_pending(&mut self, h: HWND) -> bool {
        let Some(i) = self.pending else { return true };
        self.apply_step(h, i, false)
    }
    unsafe fn parameter(&self, h: HWND, value: Option<&str>) {
        let Some(&(name, _, example)) = ACTIONS.get(selection(h, 73)) else {
            return;
        };
        let options = choices(name);
        let edit = options.is_empty();
        let program = name == "Execute";
        for (id, visible) in [(74, edit), (86, !edit), (87, program)] {
            ShowWindow(GetDlgItem(h, id), if visible { SW_SHOWNA } else { SW_HIDE });
        }
        if edit {
            let r = bounds(h, 162, 165, if program { 108 } else { 162 }, 19);
            MoveWindow(
                GetDlgItem(h, 74),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                1,
            );
            set(h, 74, value.unwrap_or(example));
        } else {
            let i = options.iter().position(|v| Some(v.0) == value).unwrap_or(0);
            combo(h, 86, options.iter().map(|v| v.1), i);
        }
        set(
            h,
            76,
            match name {
                "Window" => "操作画手势时的前台窗口。",
                "Execute" => "选择程序或填写 .exe 路径。可在 JSON 中添加第三个字符串作为启动参数。",
                "Internal" | "Screenshot" => "请先在 DeskQube 设置中启用对应功能。",
                "Delay" => "等待 1–10000 毫秒，切换前台窗口后停止执行。",
                "SendClick" => "在松开手势的位置单击一次。",
                "SetClipboard" => "将指定文字复制到剪贴板。",
                _ => "输入组合键，如 Ctrl+Shift+T、Alt+Left 或 F5。点击「确定」会保存当前修改。",
            },
        );
    }
    unsafe fn command(&mut self, h: HWND, id: i32, code: u32) {
        match id {
            IDCANCEL => {
                EndDialog(h, 0);
            }
            79 if self.kind == 12 => {
                EndDialog(h, 79);
            }
            70 if code == CBN_SELCHANGE => {
                InvalidateRect(GetDlgItem(h, 71), null(), 0);
            }
            84 if code == CBN_DROPDOWN => running_apps(h),
            84 if code == CBN_SELENDOK && selection(h, 84) > 0 => {
                let mut name = [0u16; 192];
                let index = selection(h, 84);
                // Only program names from the bounded picker are stored in this list.
                let len = SendDlgItemMessageW(h, 84, CB_GETLBTEXTLEN, index, 0);
                if len > 0 && len < name.len() as isize {
                    SendDlgItemMessageW(h, 84, CB_GETLBTEXT, index, name.as_mut_ptr() as isize);
                    add_exe(h, &String::from_utf16_lossy(&name[..len as usize]));
                }
            }
            85 | 87 => {
                if let Some(path) = choose_file(h, false, "应用程序 (*.exe)\0*.exe\0") {
                    if id == 87 {
                        set(h, 74, &path);
                        self.pending = Some(selection(h, 80));
                    } else if let Some(name) = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| valid_exe(s))
                    {
                        add_exe(h, name);
                    } else {
                        warn("请选择有效的 .exe 程序。")
                    }
                }
            }
            73 | 86 if code == CBN_SELCHANGE => {
                if id == 73 {
                    self.parameter(h, None);
                }
                self.pending = Some(selection(h, 80));
            }
            74 if code == EN_CHANGE => self.pending = Some(selection(h, 80)),
            80 if code == LBN_SELCHANGE => {
                let index = selection(h, 80);
                if let Some(prev) = self.pending {
                    if !self.save_pending(h) {
                        SendDlgItemMessageW(h, 80, LB_SETCURSEL, prev, 0);
                        return;
                    }
                    self.steps(h, index);
                } else {
                    self.select_step(h, self.entry["Actions"].get(index.wrapping_sub(1)));
                }
            }
            83 => {
                let raw = IsDlgButtonChecked(h, 83) != 0;
                if raw {
                    if !self.save_pending(h) {
                        CheckDlgButton(h, 83, 0);
                        return;
                    }
                    set(h, 78, &self.entry["Actions"].to_string());
                } else {
                    let rows = serde_json::from_str::<Value>(&text(h, 78)).unwrap_or_default();
                    if rows != json!([]) && actions::parse(&rows).is_none() {
                        CheckDlgButton(h, 83, 1);
                        return warn("请检查 JSON 中的动作名称和参数。");
                    }
                    self.entry["Actions"] = rows;
                    self.steps(h, 1);
                }
                for id in [73, 74, 75, 81, 86, 87] {
                    EnableWindow(
                        GetDlgItem(h, id),
                        (!raw && (id != 81 || selection(h, 80) > 0)) as i32,
                    );
                }
                ShowWindow(GetDlgItem(h, 78), if raw { SW_SHOWNA } else { SW_HIDE });
                ShowWindow(GetDlgItem(h, 80), if raw { SW_HIDE } else { SW_SHOWNA });
            }
            75 | 81 => {
                let i = selection(h, 80);
                if self.apply_step(h, i, id == 81) {
                    self.steps(h, if id == 81 { 1 } else { i });
                }
            }
            IDOK => {
                let mut name = json!(text(h, 72));
                if name != "" && !named(&name) {
                    return warn("名称过长或包含无效字符。");
                }
                let enabled = IsDlgButtonChecked(h, 77) != 0;
                match self.kind {
                    10 => {
                        if IsDlgButtonChecked(h, 83) == 0 {
                            if !self.save_pending(h) {
                                return;
                            }
                        } else {
                            let Ok(v) = serde_json::from_str::<Value>(&text(h, 78)) else {
                                return warn("动作列表不是有效的 JSON。");
                            };
                            if actions::parse(&v).is_none() {
                                return warn("请检查 JSON 中的动作名称和参数。");
                            }
                            self.entry["Actions"] = v;
                        }
                        let Some(shape) = self.shapes.get(selection(h, 70)) else {
                            return warn("请选择一个手势。");
                        };
                        let v = &self.entry["Actions"];
                        if v.as_array().is_none_or(Vec::is_empty) {
                            return warn("请添加至少一个有效动作，检查动作名和参数。");
                        }
                        if name == "" {
                            name = json!(action_label(v));
                            if !named(&name) {
                                name = shape["Sign"].clone();
                            }
                        }
                        self.entry["Name"] = name;
                        self.entry["Path"] = shape["Path"].clone();
                        self.entry["Valid"] = enabled.into();
                    }
                    11 => {
                        let matches = match app_names(&text(h, 78)) {
                            Ok(names) => names,
                            Err(e) => return warn(e),
                        };
                        if name == "" {
                            name = json!(&matches[0][..matches[0].len() - 4]);
                        }
                        self.entry["Name"] = name;
                        self.entry["Match"] = json!(matches);
                        self.entry["IgnoreGlobal"] = enabled.into();
                    }
                    _ => {
                        if name == "" {
                            return warn("请填写手势名称。");
                        }
                        if self.entry["Path"] == "" {
                            return warn("请在预览区按住左键绘制手势。");
                        }
                        self.entry["Sign"] = name;
                    }
                }
                EndDialog(h, 1);
            }
            _ => (),
        }
    }
    unsafe fn draw(&self, h: HWND, item: &DRAWITEMSTRUCT) {
        let p = panel::palette(self.dark);
        let dc = item.hDC;
        let state = SaveDC(dc);
        let r = item.rcItem;
        SetBkMode(dc, TRANSPARENT as i32);
        if item.CtlID == 80 && item.itemID != u32::MAX {
            let i = item.itemID as usize;
            let selected = item.itemState & ODS_SELECTED != 0;
            let pad = panel::scale(h, 14);
            with_font(h, dc, 14, false, false, || {
                render::batch(
                    dc,
                    r,
                    Some(if selected { p.tint } else { p.surface }),
                    || {
                        if i == 0 {
                            label_text(
                                dc,
                                RECT { left: pad, ..r },
                                "＋  追加新步骤",
                                p.blue,
                                DT_LEFT,
                            );
                        } else if let Some(step) = self.entry["Actions"].get(i - 1) {
                            let (name, arg) = step_labels(step);
                            label_text(
                                dc,
                                RECT { left: pad, ..r },
                                &format!("{i:02}"),
                                p.muted,
                                DT_LEFT,
                            );
                            label_text(
                                dc,
                                RECT {
                                    left: pad * 4,
                                    right: pad * 13,
                                    ..r
                                },
                                name,
                                p.text,
                                DT_LEFT,
                            );
                            label_text(
                                dc,
                                RECT {
                                    left: pad * 14,
                                    right: r.right - pad,
                                    ..r
                                },
                                arg,
                                p.blue,
                                DT_LEFT,
                            );
                        }
                    },
                );
            });
        } else if item.CtlID == 71 {
            panel::block(dc, r, p.surface, p.line, 9);
            if let Some(s) = &self.drawing {
                s.paint(dc, 0, 0);
            } else {
                let shape = if self.kind == 10 {
                    self.shapes.get(selection(h, 70))
                } else {
                    Some(&self.entry)
                };
                if let Some(path) = shape
                    .and_then(|s| s["Path"].as_str())
                    .filter(|s| !s.is_empty())
                {
                    diagram(dc, r, path, 0xff8e36);
                } else {
                    label_text(dc, r, "按住左键绘制", p.muted, DT_CENTER);
                }
            }
        } else {
            button(item, &p);
        }
        RestoreDC(dc, state);
    }
}
pub(super) unsafe extern "system" fn form_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m == WM_INITDIALOG {
        SetWindowLongPtrW(h, GWLP_USERDATA, l as _);
    }
    let Some(data) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const RefCell<&mut Form>).as_ref()
    else {
        return 0;
    };
    match m {
        WM_INITDIALOG => data.borrow().init(h),
        WM_COMMAND => {
            if let Ok(mut form) = data.try_borrow_mut() {
                form.command(h, (w & 65535) as i32, (w >> 16) as u32);
            }
        }
        WM_DRAWITEM => {
            if let Ok(form) = data.try_borrow() {
                form.draw(h, &*(l as *const DRAWITEMSTRUCT));
            }
        }
        _ => {
            let Ok(form) = data.try_borrow() else {
                return 0;
            };
            return background(h, m, w, form.dark, None).unwrap_or(0);
        }
    }
    1
}

unsafe extern "system" fn record(
    c: HWND,
    m: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    if m == WM_NCDESTROY {
        RemoveWindowSubclass(c, Some(record), id);
    }
    if matches!(
        m,
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED
    ) {
        let data = &*(GetWindowLongPtrW(GetParent(c), GWLP_USERDATA) as *const RefCell<&mut Form>);
        let p = (l as i16 as i32, (l >> 16) as i16 as i32);
        let now = GetTickCount();
        if let Ok(mut form) = data.try_borrow_mut() {
            if m == WM_LBUTTONDOWN {
                SetCapture(c);
                let settings = StrokeSettings {
                    show_trace: true,
                    arrow: true,
                    ..form.settings
                };
                form.drawing = Some(settings.start(p, now, c));
            } else if m == WM_CAPTURECHANGED {
                form.drawing = None;
            } else if let Some(s) = &mut form.drawing {
                s.update(p, now);
                if m == WM_LBUTTONUP {
                    if s.moved {
                        form.entry["Path"] = s.path().unwrap_or_default().into();
                    }
                    form.drawing = None;
                    ReleaseCapture();
                }
            } else {
                return 0;
            }
        }
        InvalidateRect(c, null(), 0);
        return 0;
    }
    DefSubclassProc(c, m, w, l)
}
