use super::*;
use mouse::gestures;
pub(crate) mod shortcuts;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    System::Registry::*,
    UI::Controls::{Dialogs::*, *},
};
thread_local! {static DIALOG_FONT:std::cell::Cell<HFONT>=const{std::cell::Cell::new(null_mut())};}
// Page boundaries follow the control order in widget.rc, including static labels.
unsafe fn show_tab(h: HWND, tab: i32) {
    CheckRadioButton(h, 102, 109, tab);
    let mut page = 0;
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        page = match GetDlgCtrlID(c) {
            30 => 104,
            31 => 105,
            114 => 106,
            117 => 102,
            32 => 107,
            240 => 103,
            45 => 108,
            76 => -1,
            137 => 109,
            _ => page,
        };
        if page != 0 {
            ShowWindow(c, if tab == page { SW_SHOW } else { SW_HIDE });
        }
        c = GetWindow(c, GW_HWNDNEXT);
    }
    match tab {
        102 => search_mode(h),
        103 => shortcuts::refresh(h, false),
        105 => selection_mode(h),
        108 => shortcut_mode(h),
        _ => (),
    }
    SetFocus(GetDlgItem(h, tab));
    RedrawWindow(
        h,
        null(),
        null_mut(),
        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
    );
}
#[derive(Clone)]
pub struct Settings(pub Value);
impl Default for Settings {
    fn default() -> Self {
        let mut v = json!({
        "Cleanup":{"DoubleCtrl":false,"HotKeyEnabled":false,"HotKeyData":196685},
        "Performance":{"Capsule":false,"LabelColor":"color","ValueColor":"single","LabelRgb":"#46CFF4","ValueRgb":"#FFFFFF","Format":"compact","FontSize":11,"FontBold":true,"Font":"Microsoft YaHei UI","Opacity":100,"Offset":0,"Left":false},
        "Modules":{"ScreenshotEnabled":true,"MouseSelectionEnabled":true,"EyeCareEnabled":true,"MemoryCleanupEnabled":false},
        "Selection":{"HotKeyData":131078},
        "Screenshot":{"HotKeyEnabled":true,"HotKeyData":131264,"ShortcutDefaultsApplied":true,"ShortcutDefaultsVersion":2,"TopMost":true,"SaveDirectory":null,"ToolbarKey":"Space"},
        "EyeCare":{"WorkMinutes":20,"BreakSeconds":20,"ScreenScope":0,"Tips":"看看 20 英尺（约 6 米）外，放松眼睛。","BackgroundMediaPath":null}
        });
        for (key, _, _, default) in keys::ALL {
            v["LocalKeys"][key] = json!(default);
        }
        v["MouseGesture"] = gestures::defaults();
        for (key, _) in TOOLS {
            v[key] = json!({"Enabled":false});
        }
        for &(_, section, _, _) in &HOTKEYS[3..] {
            v[section]["HotKeyData"] = json!(0);
        }
        for (i, key, _) in DEFAULT_KEYS {
            v[TOOLS[i].0]["HotKeyData"] = key.into();
        }
        v["Picker"]["Format"] = json!(0);
        v["History"]["Limit"] = json!(50);
        v["History"]["Text"] = json!(true);
        v["History"]["Image"] = json!(true);
        v["Search"]["Root"] = json!("");
        v["Search"]["Cache"] = json!(false);
        v["Search"]["HotKeyVersion"] = json!(1);
        Self(v)
    }
}
pub const TOOLS: [(&str, &str); 8] = [
    ("Picker", "屏幕取色"),
    ("Annotate", "标注"),
    ("Pen", "屏幕画笔"),
    ("Ocr", "提取文字"),
    ("History", "剪贴板历史"),
    ("Scroll", "滚动长截图"),
    ("Live", "动态贴片"),
    ("Search", "快捷搜索"),
];
pub const PICK: usize = 0;
pub const EDIT: usize = 1;
pub const PEN: usize = 2;
pub const OCR: usize = 3;
pub const HISTORY: usize = 4;
pub const SCROLL: usize = 5;
pub const LIVE: usize = 6;
pub const SEARCH: usize = 7;
pub const CAPTURE_TOOLS: [usize; 5] = [EDIT, SCROLL, LIVE, OCR, PICK];
const TOOLBAR_KEYS: [(&str, u16); 3] = [
    ("Space", VK_SPACE),
    ("Ctrl", VK_CONTROL),
    ("Shift", VK_SHIFT),
];
pub const STANDALONE: [usize; 3] = [PEN, HISTORY, SEARCH];
const WIN_F: u32 = 0x80000 | VK_F as u32;
// Tool, default binding and the value to replace only in unversioned defaults.
const DEFAULT_KEYS: [(usize, u32, u32); 7] = [
    (EDIT, 0x20031, 0x60034),
    (SCROLL, 0x20032, 0x60032),
    (LIVE, 0x20033, 0x60033),
    (OCR, 0x20045, 0x60035),
    (PICK, 0x20051, 0x60036),
    (HISTORY, 0x3005a, 0x60056),
    (SEARCH, WIN_F, 0x60046),
];
// Dialog control, settings section, conflict label, WM_HOTKEY / tray command.
const HOTKEYS: [(i32, &str, &str, u32); 22] = [
    (11, "Screenshot", "普通截图", 5),
    (48, "Cleanup", "内存清理", 13),
    (98, "Selection", "鼠标选框", 98),
    (120, TOOLS[0].0, TOOLS[0].1, 40),
    (121, TOOLS[1].0, TOOLS[1].1, 41),
    (122, TOOLS[2].0, TOOLS[2].1, 42),
    (123, TOOLS[3].0, TOOLS[3].1, 43),
    (124, TOOLS[4].0, TOOLS[4].1, 44),
    (125, TOOLS[5].0, TOOLS[5].1, 45),
    (126, TOOLS[6].0, TOOLS[6].1, 46),
    (127, TOOLS[7].0, TOOLS[7].1, 47),
    (180, "EyeCare", "立即护眼", 6),
    (181, "PauseHistory", "暂停 / 恢复记录", 50),
    (182, "RestorePin", "恢复最近贴片", 52),
    (183, "ResetPass", "取消鼠标穿透", 53),
    (184, "Performance", "切换任务栏显示", 4),
    (185, "OpenSettings", "打开设置", 11),
    (186, "ToggleCapture", "切换截图工具", 1),
    (187, "ToggleSelection", "切换鼠标选框", 2),
    (188, "ToggleEyeCare", "切换护眼提醒", 3),
    (190, "EmptyBin", "清空回收站", 10),
    (191, "Quit", "退出 DeskQube", 12),
];

unsafe fn search_mode(h: HWND) {
    let custom = IsDlgButtonChecked(h, 215) != 0;
    let field = GetDlgItem(h, 127);
    ShowWindow(field, if custom { SW_SHOWNA } else { SW_HIDE });
    EnableWindow(field, (custom && IsDlgButtonChecked(h, 117) != 0) as i32);
}
unsafe fn enable_tools(h: HWND) {
    let checked = |id| IsDlgButtonChecked(h, id) != 0;
    let capture = checked(30);
    for i in CAPTURE_TOOLS {
        EnableWindow(GetDlgItem(h, 110 + i as i32), capture as i32);
        EnableWindow(GetDlgItem(h, 230 + i as i32), capture as i32);
    }
    for id in [10, 171] {
        EnableWindow(GetDlgItem(h, id), capture as i32);
    }
    EnableWindow(GetDlgItem(h, 11), (capture && checked(10)) as i32);
    EnableWindow(GetDlgItem(h, 131), (capture && checked(110)) as i32);
    for i in 0..TOOLS.len() {
        EnableWindow(
            GetDlgItem(h, 120 + i as i32),
            (checked(110 + i as i32) && (capture || STANDALONE.contains(&i))) as i32,
        );
    }
    for id in [133, 134, 135, 181] {
        EnableWindow(GetDlgItem(h, id), checked(114) as i32);
    }
    EnableWindow(GetDlgItem(h, 180), checked(32) as i32);
    EnableWindow(GetDlgItem(h, 183), (capture && checked(116)) as i32);
    for id in [214, 215] {
        EnableWindow(GetDlgItem(h, id), checked(117) as i32);
    }
    if IsDlgButtonChecked(h, 102) != 0 {
        search_mode(h);
    }
    EnableWindow(GetDlgItem(h, 128), checked(117) as i32);
    EnableWindow(GetDlgItem(h, 129), checked(117) as i32);
}
unsafe fn load_tool_controls(h: HWND, c: &Settings) {
    CheckDlgButton(h, 118, (c.0["MouseGesture"]["Enabled"] == true) as u32);
    for (i, (name, vk)) in TOOLBAR_KEYS.iter().enumerate() {
        SendDlgItemMessageW(h, 171, CB_ADDSTRING, 0, wide(name).as_ptr() as isize);
        if *vk == c.toolbar_key().1 {
            SendDlgItemMessageW(h, 171, CB_SETCURSEL, i, 0);
        }
    }
    for (i, (key, _)) in TOOLS.iter().enumerate() {
        CheckDlgButton(h, 110 + i as i32, (c.0[key]["Enabled"] == true) as u32);
    }
    for s in ["HEX", "RGB", "Unity Color"] {
        SendDlgItemMessageW(h, 131, CB_ADDSTRING, 0, wide(s).as_ptr() as isize);
    }
    SendDlgItemMessageW(
        h,
        131,
        CB_SETCURSEL,
        c.0["Picker"]["Format"].as_u64().unwrap_or(0) as usize,
        0,
    );
    SetDlgItemInt(h, 133, c.limit() as u32, 0);
    SetDlgItemTextW(h, 128, wide(c.search_root()).as_ptr());
    CheckRadioButton(h, 214, 215, if c.win_f() { 214 } else { 215 });
    CheckDlgButton(h, 129, c.search_cache() as u32);
    for (id, key) in [(134, "Text"), (135, "Image")] {
        CheckDlgButton(h, id, (c.0["History"][key] != false) as u32);
    }
    enable_tools(h);
}
unsafe fn save_tool_controls(h: HWND, c: &mut Settings) -> bool {
    c.0["MouseGesture"]["Enabled"] = json!(IsDlgButtonChecked(h, 118) != 0);
    let n = GetDlgItemInt(h, 133, null_mut(), 0);
    if !(1..=200).contains(&n)
        || (IsDlgButtonChecked(h, 114) != 0
            && IsDlgButtonChecked(h, 134) + IsDlgButtonChecked(h, 135) == 0)
    {
        show_tab(h, 106);
        warn("请设置 1–200 条历史，并选择记录类型。");
        return false;
    }
    for (i, (key, _)) in TOOLS.iter().enumerate() {
        c.0[key]["Enabled"] = json!(IsDlgButtonChecked(h, 110 + i as i32) != 0);
    }
    c.0["Picker"]["Format"] = json!(SendDlgItemMessageW(h, 131, CB_GETCURSEL, 0, 0));
    c.0["Search"]["Cache"] = json!(c.tool(SEARCH) && IsDlgButtonChecked(h, 129) != 0);
    c.0["Search"]["HotKeyData"] = json!(if IsDlgButtonChecked(h, 214) != 0 {
        WIN_F
    } else {
        read_hotkey(h, 127)
    });
    let Some(&(name, _)) =
        TOOLBAR_KEYS.get(SendDlgItemMessageW(h, 171, CB_GETCURSEL, 0, 0) as usize)
    else {
        return false;
    };
    c.0["Screenshot"]["ToolbarKey"] = json!(name);
    c.0["History"]["Limit"] = json!(n);
    for (id, key) in [(134, "Text"), (135, "Image")] {
        c.0["History"][key] = json!(IsDlgButtonChecked(h, id) != 0);
    }
    true
}

pub const MODULES: [&str; 4] = [
    "ScreenshotEnabled",
    "MouseSelectionEnabled",
    "EyeCareEnabled",
    "MemoryCleanupEnabled",
];
unsafe fn read_hotkey(h: HWND, id: i32) -> u32 {
    let key = SendDlgItemMessageW(h, id, HKM_GETHOTKEY, 0, 0) as u32;
    (key & 255) | ((key & 0x700) << 8)
}
fn modifiers(key: u32) -> u32 {
    if key == WIN_F {
        return MOD_WIN | MOD_NOREPEAT;
    }
    MOD_NOREPEAT | ((key >> 16) & 2) | ((key >> 14) & 4) | ((key >> 18) & 1)
}
pub unsafe fn release_keys(owner: HWND) {
    for (_, _, _, cmd) in HOTKEYS {
        UnregisterHotKey(owner, cmd as i32);
    }
}
impl Settings {
    pub fn win_f(&self) -> bool {
        self.0["Search"]["HotKeyData"] == WIN_F
    }
    pub fn search_root(&self) -> &str {
        self.0["Search"]["Root"].as_str().unwrap_or_default().trim()
    }
    pub fn search_cache(&self) -> bool {
        self.tool(SEARCH) && self.0["Search"]["Cache"] == true
    }
    pub fn topmost(&self) -> bool {
        self.0["Screenshot"]["TopMost"] == true
    }
    pub fn selection_key(&self) -> u32 {
        self.0["Selection"]["HotKeyData"]
            .as_u64()
            .unwrap_or_default() as u32
    }
    pub fn toolbar_key(&self) -> (&'static str, u16) {
        TOOLBAR_KEYS
            .into_iter()
            .find(|(name, _)| self.0["Screenshot"]["ToolbarKey"] == *name)
            .unwrap_or(TOOLBAR_KEYS[0])
    }
    fn control_key(&self, section: &str) -> u32 {
        let key = self.0[section]["HotKeyData"].as_u64().unwrap_or_default() as u32;
        (key & 255) | ((key >> 8) & 0x700)
    }
    pub unsafe fn shortcut_text(&self, section: &str) -> String {
        if section == "Search" && self.win_f() {
            return "Win+F".into();
        }
        if section == "Screenshot" && self.0[section]["HotKeyEnabled"] != true {
            return "已关闭".into();
        }
        panel::shortcut(self.control_key(section))
    }
    pub unsafe fn command_label(&self, cmd: u32, separator: &str) -> String {
        let Some(i) = HOTKEYS.iter().position(|v| v.3 == cmd) else {
            return String::new();
        };
        let (_, section, label, _) = HOTKEYS[i];
        if cmd == 13 && self.0["Cleanup"]["DoubleCtrl"] == true {
            return format!("{label}{separator}双击 Ctrl");
        }
        if self.active_key(i).unwrap_or_default() == 0 {
            return label.into();
        }
        format!("{label}{separator}{}", self.shortcut_text(section))
    }
    pub fn tool(&self, i: usize) -> bool {
        self.0[TOOLS[i].0]["Enabled"] == true && (self.enabled(0) || STANDALONE.contains(&i))
    }
    pub fn limit(&self) -> usize {
        self.0["History"]["Limit"]
            .as_u64()
            .unwrap_or(50)
            .clamp(1, 200) as usize
    }
    fn active_key(&self, i: usize) -> Option<u64> {
        let (_, name, _, cmd) = HOTKEYS[i];
        let s = &self.0[name];
        let active = match cmd {
            5 => self.enabled(0) && s["HotKeyEnabled"] == true,
            13 => s["HotKeyEnabled"] == true,
            98 => self.enabled(1) && !matches!(self.selection_key() & 255, 5 | 6),
            40..=47 => self.tool((cmd - 40) as usize),
            6 => self.enabled(2),
            50 => self.tool(HISTORY),
            53 => self.tool(LIVE),
            _ => true,
        };
        (active && (i < 3 || s["HotKeyData"] != 0))
            .then(|| s["HotKeyData"].as_u64().unwrap_or_default())
    }
    fn keys(&self) -> Result<[u32; HOTKEYS.len()], String> {
        let mut keys = [0; HOTKEYS.len()];
        for (i, (_, _, label, cmd)) in HOTKEYS.into_iter().enumerate() {
            let Some(key) = self.active_key(i) else {
                continue;
            };
            let vk = key & 255;
            if (key & !0x700ff != 0 && !(cmd == 47 && key == WIN_F as u64))
                || matches!(vk, 0..=6 | 16..=18 | 91 | 92 | 123 | 160..=165)
                || (i != 0 && key <= 255 && !(112..=135).contains(&vk))
            {
                return Err(format!(
                    "「{label}」请使用 Ctrl、Alt 或 Shift 组合键，或独立功能键。F12 由系统保留。"
                ));
            }
            if let Some(j) = keys[..i].iter().position(|&k| k == key as u32) {
                return Err(format!("「{label}」与「{}」的快捷键重复。", HOTKEYS[j].2));
            }
            keys[i] = key as u32;
        }
        Ok(keys)
    }
    pub fn check_local_keys(&self) -> Result<(), String> {
        let global = self.keys()?;
        keys::Bindings::new(self).check(&std::array::from_fn::<_, { HOTKEYS.len() }, _>(|i| {
            (global[i], HOTKEYS[i].2)
        }))
    }
    pub fn matches_hotkey(&self, cmd: usize, data: isize) -> bool {
        HOTKEYS
            .iter()
            .position(|k| k.3 as usize == cmd)
            .and_then(|i| self.active_key(i))
            .is_some_and(|key| {
                let key = key as u32;
                key != 0
                    && (data as u32 & !MOD_NOREPEAT)
                        == ((key & 255) << 16 | (modifiers(key) & !MOD_NOREPEAT))
            })
    }
    pub unsafe fn register_keys(&self, owner: HWND) -> Result<(), String> {
        let keys = self.keys()?;
        let mut result = Ok(());
        for ((_, _, label, cmd), key) in HOTKEYS.into_iter().zip(keys) {
            // Windows reserves Win+F. The shared keyboard hook handles that one chord.
            if key != 0
                && key != WIN_F
                && RegisterHotKey(owner, cmd as i32, modifiers(key), key & 255) == 0
            {
                result = Err(format!("「{label}」快捷键已被占用，请更换。"));
            }
        }
        result
    }

    pub fn theme(&self) -> &str {
        match self.0["Theme"].as_str() {
            Some(t @ ("light" | "dark")) => t,
            _ => "system",
        }
    }
    pub(super) fn path() -> io::Result<PathBuf> {
        Ok(PathBuf::from(
            std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("LOCALAPPDATA"))?,
        )
        .join("DeskQube")
        .join("settings.json"))
    }
    fn parse(s: &str) -> io::Result<Self> {
        Self::from_value(serde_json::from_str(s.trim_start_matches('\u{feff}'))?)
    }
    fn from_value(mut v: Value) -> io::Result<Self> {
        let err = || io::Error::other("配置格式错误");
        if !v.is_object() {
            return Err(err());
        }
        let search_unversioned = v["Search"]["HotKeyVersion"].is_null();
        let upgrade = v["Screenshot"]["ShortcutDefaultsApplied"] == true
            && v["Screenshot"]["ShortcutDefaultsVersion"].is_null();
        let mut defaults = Self::default();
        if v["Screenshot"]["ShortcutDefaultsApplied"].is_null() {
            let assigned = HOTKEYS.map(|(_, section, _, _)| v[section]["HotKeyData"].as_u64());
            for (i, key, _) in DEFAULT_KEYS {
                let name = TOOLS[i].0;
                if i != SEARCH && v[name]["HotKeyData"].as_u64() == Some(0) {
                    v[name]["HotKeyData"] = Value::Null;
                }
                if assigned.contains(&Some(key.into())) {
                    defaults.0[name]["HotKeyData"] = 0.into();
                }
            }
        }
        for (section, fields) in defaults.0.as_object().unwrap() {
            if v[section].is_null() {
                v[section] = json!({});
            }
            if !v[section].is_object() {
                return Err(err());
            }
            for (key, d) in fields.as_object().unwrap() {
                if v[section][key].is_null() {
                    v[section][key] = d.clone();
                }
                let a = &v[section][key];
                if (d.is_boolean() && !a.is_boolean())
                    || (d.is_string() && !a.is_string())
                    || (d.is_number() && !a.is_number())
                    || (d.is_null() && !a.is_null() && !a.is_string())
                {
                    return Err(err());
                }
            }
        }
        if upgrade && v["Screenshot"]["HotKeyData"] == 0x20031 {
            v["Screenshot"]["HotKeyData"] = defaults.0["Screenshot"]["HotKeyData"].clone();
        }
        for (i, key, prior) in DEFAULT_KEYS {
            let binding = &mut v[TOOLS[i].0]["HotKeyData"];
            let use_default = if i == SEARCH {
                search_unversioned
            } else {
                upgrade
            };
            if use_default && binding == prior {
                *binding = key.into();
            }
        }
        let cfg = Self(v);
        if !cfg.valid() {
            return Err(err());
        }
        Ok(cfg)
    }
    fn valid(&self) -> bool {
        if !gestures::valid(&self.0["MouseGesture"]) {
            return false;
        }
        if keys::ALL.iter().any(|&(name, _, cmd, _)| {
            !self.0["LocalKeys"][name]
                .as_u64()
                .and_then(|k| u32::try_from(k).ok())
                .is_some_and(|key| cmd.valid(key))
        }) {
            return false;
        }
        if !self.0["Picker"]["Format"].as_u64().is_some_and(|f| f <= 2)
            || !self.0["History"]["Limit"]
                .as_u64()
                .is_some_and(|n| (1..=200).contains(&n))
            || HOTKEYS[3..].iter().any(|&(_, name, _, _)| {
                !self.0[name]["HotKeyData"]
                    .as_u64()
                    .is_some_and(|k| k & !0x700ff == 0 || (name == "Search" && k == WIN_F as u64))
            })
        {
            return false;
        }
        let p = &self.0["Performance"];
        if GROUPS
            .iter()
            .any(|(_, key, choices)| !choices.iter().any(|v| p[*key] == *v))
            || ["LabelRgb", "ValueRgb"]
                .iter()
                .any(|key| rgb(&p[*key]).is_none())
            || !FONTS.iter().any(|f| p["Font"] == *f)
            || !matches!(p["FontSize"].as_u64(), Some(10 | 11 | 14))
            || !p["FontBold"].is_boolean()
            || !p["Left"].is_boolean()
            || !p["Opacity"]
                .as_u64()
                .is_some_and(|n| (10..=100).contains(&n) && n % 10 == 0)
            || !p["Offset"].as_u64().is_some_and(|n| n <= 1000)
        {
            return false;
        }
        self.0["Selection"]["HotKeyData"]
            .as_u64()
            .is_some_and(|k| k & !0x700ff == 0 && k & 255 >= 5)
            && self.0["Screenshot"]["HotKeyData"]
                .as_u64()
                .is_some_and(|k| k <= 0x7ffff)
            && self.0["EyeCare"]["ScreenScope"]
                .as_u64()
                .is_some_and(|n| n <= 1)
            && [self.seconds(true), self.seconds(false)]
                .iter()
                .all(|&n| (0.001..=2147483.).contains(&n))
    }
    pub fn load() -> io::Result<Self> {
        Self::load_at(&Self::path()?)
    }
    fn load_at(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(s) => Self::parse(&s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let root = path.parent().and_then(Path::parent).ok_or(e)?;
                let legacy = root.join("DeskBox").join("settings.json");
                let raw = match fs::read_to_string(legacy) {
                    Ok(s) => s,
                    Err(e)
                        if e.kind() == io::ErrorKind::NotFound
                            || e.kind() == io::ErrorKind::InvalidData =>
                    {
                        return Ok(Self::default())
                    }
                    Err(e) => return Err(e),
                };
                // Check the unmodified document before parse() fills missing fields.
                let Ok(value) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}'))
                else {
                    return Ok(Self::default());
                };
                if !MODULES
                    .iter()
                    .all(|key| value["Modules"][*key].is_boolean())
                    || !value["Screenshot"]["HotKeyData"].is_u64()
                    || !value["Cleanup"]["DoubleCtrl"].is_boolean()
                    || !value["Performance"]["Capsule"].is_boolean()
                {
                    return Ok(Self::default());
                }
                let config = Self::from_value(value)?;
                config.save_at(path)?;
                Ok(config)
            }
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> io::Result<()> {
        self.save_at(&Self::path()?)
    }
    fn save_at(&self, path: &Path) -> io::Result<()> {
        use io::Write;
        let bytes = serde_json::to_vec_pretty(&self.0)?;
        write_atomic(path, |file| file.write_all(&bytes))
    }
    pub fn enabled(&self, i: usize) -> bool {
        self.0["Modules"][MODULES[i]] == true
    }
    pub fn seconds(&self, work: bool) -> f64 {
        let eye = &self.0["EyeCare"];
        if work {
            eye["WorkMinutes"].as_f64().unwrap_or_default() * 60.
        } else {
            eye["BreakSeconds"].as_f64().unwrap_or_default()
        }
    }
    pub unsafe fn dialog(&mut self, h: HWND) -> bool {
        InitCommonControls();
        let result = DialogBoxParamW(
            GetModuleHandleW(null()),
            2 as _,
            h,
            Some(dialog),
            self as *mut _ as isize,
        );
        let font = DIALOG_FONT.replace(null_mut());
        if !font.is_null() {
            DeleteObject(font);
        }
        if result == -1 {
            warn("设置窗口创建失败")
        }
        result == 1
    }
}
const COLORS: &[&str] = &["single", "color", "custom"];
const GROUPS: [(i32, &str, &[&str]); 3] = [
    (80, "LabelColor", COLORS),
    (83, "ValueColor", COLORS),
    (86, "Format", &["standard", "compact", "smooth"]),
];
const FONTS: [&str; 4] = ["Microsoft YaHei UI", "Segoe UI", "Arial", "Consolas"];
pub fn rgb(v: &Value) -> Option<u32> {
    let s = v.as_str()?.strip_prefix('#')?;
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}
unsafe fn shortcut_mode(h: HWND) {
    let custom = IsDlgButtonChecked(h, 47) != 0;
    ShowWindow(GetDlgItem(h, 48), if custom { SW_SHOW } else { SW_HIDE });
    ShowWindow(GetDlgItem(h, 51), if custom { SW_HIDE } else { SW_SHOW });
}
unsafe fn selection_mode(h: HWND) {
    let mode = SendDlgItemMessageW(h, 94, CB_GETCURSEL, 0, 0);
    let keyboard = mode == 2;
    let enabled = IsDlgButtonChecked(h, 31) as i32;
    let hint = if enabled == 0 {
        ""
    } else if keyboard {
        "请避开应用内快捷键"
    } else if (95..=97).any(|id| IsDlgButtonChecked(h, id) != 0) {
        "先按修饰键，再按侧键"
    } else if mode == 0 {
        "单按将占用后退键"
    } else {
        "单按将占用前进键"
    };
    SetDlgItemTextW(h, 99, wide(hint).as_ptr());
    EnableWindow(GetDlgItem(h, 94), enabled);
    for id in 95..=98 {
        let c = GetDlgItem(h, id);
        EnableWindow(c, enabled);
        ShowWindow(
            c,
            if keyboard == (id == 98) {
                SW_SHOW
            } else {
                SW_HIDE
            },
        );
    }
}
unsafe fn appearance(h: HWND, open: bool) {
    for id in [33, 35, 36, 37, 38, 42, 45, 46, 47, 48, 49, 50, 51, 184, 204] {
        ShowWindow(GetDlgItem(h, id), if open { SW_HIDE } else { SW_SHOW });
    }
    for id in (60..=76).chain(79..=93) {
        ShowWindow(GetDlgItem(h, id), if open { SW_SHOW } else { SW_HIDE });
    }
    if !open {
        shortcut_mode(h);
    }
    SetFocus(GetDlgItem(h, if open { 76 } else { 50 }));
    InvalidateRect(h, null(), 1);
}
unsafe fn mode_hint(h: HWND) {
    let hint = if IsDlgButtonChecked(h, 36) != 0 {
        "隐藏后停止采样，仍可用快捷键或托盘清理"
    } else if IsDlgButtonChecked(h, 35) != 0 {
        "单击胶囊清理内存，停止监控采样"
    } else {
        "双击监控区清理内存"
    };
    SetDlgItemTextW(h, 38, wide(hint).as_ptr());
}
unsafe fn update_choices(h: HWND) {
    for (edit, id) in [(61, 82), (63, 85)] {
        EnableWindow(GetDlgItem(h, edit), IsDlgButtonChecked(h, id) as i32);
    }
    let hint = if IsDlgButtonChecked(h, 86) != 0 {
        "标准单位  ·  1.3 MB/s"
    } else if IsDlgButtonChecked(h, 88) != 0 {
        "最近 3 次采样的平均值  ·  1.3 MB/s"
    } else {
        "简写单位  ·  1.3M"
    };
    SetDlgItemTextW(h, 69, wide(hint).as_ptr());
}
unsafe fn load_choices(h: HWND, p: &Value) {
    for (id, key, choices) in GROUPS {
        let index = choices
            .iter()
            .position(|v| p[key] == *v)
            .unwrap_or_default();
        CheckRadioButton(h, id, id + 2, id + index as i32);
    }
    for (id, key) in [(61, "LabelRgb"), (63, "ValueRgb")] {
        SetDlgItemTextW(h, id, wide(p[key].as_str().unwrap_or_default()).as_ptr());
    }
    CheckRadioButton(
        h,
        89,
        91,
        match p["FontSize"].as_u64() {
            Some(10) => 89,
            Some(14) => 91,
            _ => 90,
        },
    );
    CheckRadioButton(h, 92, 93, if p["Left"] == true { 93 } else { 92 });
    CheckDlgButton(h, 66, (p["FontBold"] == true) as u32);
    SetDlgItemTextW(h, 74, wide(&p["Offset"].to_string()).as_ptr());
    SendDlgItemMessageW(
        h,
        71,
        CB_SETCURSEL,
        FONTS
            .iter()
            .position(|f| p["Font"] == *f)
            .unwrap_or_default(),
        0,
    );
    SendDlgItemMessageW(
        h,
        68,
        CB_SETCURSEL,
        (100 - p["Opacity"].as_u64().unwrap_or(100)) as usize / 10,
        0,
    );
    update_choices(h);
}
unsafe fn set_dialog_font(h: HWND) {
    let font = panel::font(h, 14, 400, false);
    if font.is_null() {
        return;
    }
    let old = DIALOG_FONT.replace(font);
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        SendMessageW(c, WM_SETFONT, font as _, 0);
        panel::decorate(c);
        c = GetWindow(c, GW_HWNDNEXT);
    }
    if !old.is_null() {
        DeleteObject(old);
    }
}
unsafe fn style(h: HWND, cfg: &Settings) {
    let dark = panel::dark(cfg.theme());
    panel::title(h, dark);
    for id in [
        10, 17, 66, 95, 96, 97, 134, 135, 68, 71, 94, 131, 171, 13, 14, 15, 16, 61, 63, 74, 128,
        129, 133,
    ] {
        SetWindowTheme(
            GetDlgItem(h, id),
            if dark {
                w!("DarkMode_Explorer")
            } else {
                w!("Explorer")
            },
            null(),
        );
    }
    RedrawWindow(
        h,
        null(),
        null_mut(),
        RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
    );
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_DESTROY {
        render::release();
    }
    let data = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Settings;
    if !data.is_null() {
        match msg {
            WM_ERASEBKGND => {
                panel::background(h, w as HDC, panel::dark((*data).theme()));
                return 1;
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                panel::draw(
                    item.hwndItem,
                    item.hDC,
                    &*data,
                    item.itemState & ODS_FOCUS != 0,
                );
                return 1;
            }
            WM_SETTINGCHANGE => style(h, &*data),
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                return panel::control_color(l as HWND, w as HDC, panel::dark((*data).theme()))
            }
            _ => (),
        }
    }
    if msg == WM_INITDIALOG {
        SendMessageW(h, WM_SETICON, ICON_SMALL as usize, app_icon() as isize);
        let owner = GetWindow(h, GW_OWNER);
        if !owner.is_null() {
            spin_if_enabled(owner);
        }
        SetWindowLongPtrW(h, GWLP_USERDATA, l as _);
        let data = l as *mut Settings;
        let v = &(*data).0;
        style(h, &*data);

        let mode = if !(*data).enabled(3) {
            36
        } else if v["Performance"]["Capsule"] == true {
            35
        } else {
            33
        };
        CheckDlgButton(h, mode, 1);
        CheckDlgButton(h, 34, startup() as u32);
        let cleanup = &v["Cleanup"];
        CheckDlgButton(
            h,
            if cleanup["HotKeyEnabled"] == true {
                47
            } else if cleanup["DoubleCtrl"] == true {
                37
            } else {
                46
            },
            1,
        );
        for i in 0..3 {
            CheckDlgButton(h, 30 + i, (*data).enabled(i as usize) as u32);
        }

        set_dialog_font(h);
        for label in ["侧键 4", "侧键 5", "键盘组合"] {
            SendDlgItemMessageW(h, 94, CB_ADDSTRING, 0, wide(label).as_ptr() as isize);
        }
        let key = (*data).selection_key();
        let mode = match key & 255 {
            5 => 0,
            6 => 1,
            _ => 2,
        };
        SendDlgItemMessageW(h, 94, CB_SETCURSEL, mode, 0);
        for (id, mask) in [(95, 0x20000), (96, 0x40000), (97, 0x10000)] {
            CheckDlgButton(h, id, (key & mask != 0) as u32);
        }
        selection_mode(h);
        let s = &v["Screenshot"];
        let e = &v["EyeCare"];
        for (i, b) in [
            (10, s["HotKeyEnabled"] == true),
            (12, s["TopMost"] == true),
            (17, e["ScreenScope"] == 1),
        ] {
            CheckDlgButton(h, i, b as u32);
        }
        for (id, section, _, _) in HOTKEYS {
            if (id == 98 && mode != 2) || (id == 127 && (*data).win_f()) {
                continue;
            }
            SendDlgItemMessageW(
                h,
                id,
                HKM_SETHOTKEY,
                (*data).control_key(section) as usize,
                0,
            );
        }
        for (i, t) in [
            (13, e["WorkMinutes"].to_string()),
            (14, e["BreakSeconds"].to_string()),
            (15, e["Tips"].as_str().unwrap_or_default().into()),
            (
                16,
                e["BackgroundMediaPath"].as_str().unwrap_or_default().into(),
            ),
        ] {
            SetDlgItemTextW(h, i, wide(&t).as_ptr());
        }
        for face in FONTS {
            SendDlgItemMessageW(h, 71, CB_ADDSTRING, 0, wide(face).as_ptr() as isize);
        }
        for n in (1..=10).rev() {
            SendDlgItemMessageW(
                h,
                68,
                CB_ADDSTRING,
                0,
                wide(&format!("{}%", n * 10)).as_ptr() as isize,
            );
        }
        load_choices(h, &v["Performance"]);
        load_tool_controls(h, &*data);
        CheckRadioButton(h, 240, 243, 240);
        SetDlgItemTextW(
            h,
            140,
            wide(&format!(
                "当前版本  v{}    ·    Windows {} 位",
                env!("CARGO_PKG_VERSION"),
                usize::BITS
            ))
            .as_ptr(),
        );
        show_tab(h, 104);
        mode_hint(h);
        if gestures::NEW_PATH.with_borrow(|p| p.is_some()) {
            show_tab(h, 105);
            PostMessageW(h, WM_COMMAND, 173, 0);
        }
        for id in [13, 14, 15, 16, 61, 63, 74, 128, 133] {
            SendDlgItemMessageW(h, id, EM_SETMARGINS, 3, 8 | (8 << 16));
        }
        return 0;
    }
    if msg != WM_COMMAND {
        return 0;
    }
    match (w & 65535) as i32 {
        20..=22 if !data.is_null() && w >> 16 == 0 => {
            (&mut *data).0["Theme"] = json!(panel::THEMES[w - 20]);
            style(h, &*data);
        }
        102..=109 if w >> 16 == 0 => show_tab(h, w as i32),
        240..=244 if w >> 16 == 0 => shortcuts::refresh(h, w == 244),
        172..=175 if !data.is_null() && w >> 16 == 0 => {
            let dark = panel::dark((*data).theme());
            let mut g = (&mut *data).0["MouseGesture"].take();
            g["Enabled"] = json!(IsDlgButtonChecked(h, 118) != 0);
            let g = gestures::editor::show(h, g, w - 172, dark);
            CheckDlgButton(h, 118, (g["Enabled"] == true) as u32);
            (&mut *data).0["MouseGesture"] = g;
        }
        230..=236 if w >> 16 == 0 => {
            SendDlgItemMessageW(h, w as i32 - 120, BM_CLICK, 0, 0);
        }
        143 | 144 if w >> 16 == 0 => update::action(h, w),
        10 | 30 | 32 | 110..=117 | 214 | 215 => enable_tools(h),
        46 | 47 | 37 => shortcut_mode(h),
        31 | 94..=97 => selection_mode(h),
        50 | 76 => appearance(h, w == 50),
        33 | 35 | 36 => mode_hint(h),
        79 => load_choices(h, &Settings::default().0["Performance"]),
        80..=88 => update_choices(h),
        IDCANCEL => {
            EndDialog(h, 0);
        }
        18 => {
            if let Some(path) = file(h, false) {
                SetDlgItemTextW(h, 16, wide(&path).as_ptr());
            }
        }
        IDOK => {
            if data.is_null() {
                return 0;
            }
            let mut cfg = (*data).clone();
            if !save_tool_controls(h, &mut cfg) {
                return 1;
            }
            let text = |id| {
                let mut buf = [0u16; 32768];
                let n = GetDlgItemTextW(h, id, buf.as_mut_ptr(), buf.len() as i32);
                String::from_utf16_lossy(&buf[..n as usize])
            };
            cfg.0["Search"]["Root"] = json!(text(128).trim().trim_matches('"'));
            if cfg.tool(SEARCH) && search::roots(cfg.search_root()).is_err() {
                show_tab(h, 102);
                warn("请填写本地固定磁盘上已有的文件夹完整路径，或留空搜索全部固定磁盘。");
                return 1;
            }
            let hotkey = |id| json!(read_hotkey(h, id));
            for (id, section, _, _) in HOTKEYS {
                if !matches!(id, 98 | 127) {
                    cfg.0[section]["HotKeyData"] = hotkey(id);
                }
            }
            let mode = SendDlgItemMessageW(h, 94, CB_GETCURSEL, 0, 0);
            if mode == 2 {
                let key = hotkey(98);
                if key.as_u64().unwrap_or_default() & 255 > 6 {
                    cfg.0["Selection"]["HotKeyData"] = key;
                } else if IsDlgButtonChecked(h, 31) != 0 {
                    warn("请在选框快捷键输入框中按下键盘组合键。");
                    return 1;
                }
            } else if matches!(mode, 0 | 1) {
                cfg.0["Selection"]["HotKeyData"] = json!(
                    (5 + mode as u32)
                        | (IsDlgButtonChecked(h, 95) << 17)
                        | (IsDlgButtonChecked(h, 96) << 18)
                        | (IsDlgButtonChecked(h, 97) << 16)
                );
            } else {
                return 1;
            }
            let s = &mut cfg.0["Screenshot"];
            s["HotKeyEnabled"] = json!(IsDlgButtonChecked(h, 10) != 0);
            s["TopMost"] = json!(IsDlgButtonChecked(h, 12) != 0);
            let e = &mut cfg.0["EyeCare"];
            e["WorkMinutes"] = json!(text(13).trim().parse::<f64>().ok());
            e["BreakSeconds"] = json!(text(14).trim().parse::<f64>().ok());
            e["Tips"] = json!(text(15));
            let path = text(16);
            e["BackgroundMediaPath"] = json!((!path.is_empty()).then_some(&path));
            e["ScreenScope"] = json!(IsDlgButtonChecked(h, 17));
            let perf = &mut cfg.0["Performance"];
            for (id, key, choices) in GROUPS {
                let i = (0..3)
                    .find(|i| IsDlgButtonChecked(h, id + i) != 0)
                    .unwrap_or_default();
                perf[key] = json!(choices[i as usize]);
            }
            for (id, key, mode) in [
                (61, "LabelRgb", "LabelColor"),
                (63, "ValueRgb", "ValueColor"),
            ] {
                let v = json!(text(id).trim());
                if perf[mode] == "custom" || rgb(&v).is_some() {
                    perf[key] = v;
                }
            }
            perf["Font"] =
                json!(FONTS.get(SendDlgItemMessageW(h, 71, CB_GETCURSEL, 0, 0) as usize));
            perf["FontBold"] = json!(IsDlgButtonChecked(h, 66) != 0);
            perf["FontSize"] = json!(if IsDlgButtonChecked(h, 89) != 0 {
                10
            } else if IsDlgButtonChecked(h, 91) != 0 {
                14
            } else {
                11
            });
            perf["Opacity"] = json!(100 - 10 * SendDlgItemMessageW(h, 68, CB_GETCURSEL, 0, 0));
            perf["Offset"] = json!(text(74).trim().parse::<u64>().ok());
            perf["Left"] = json!(IsDlgButtonChecked(h, 93) != 0);
            if !cfg.valid() {
                warn("请检查热键、工作和休息时长、偏移（0–1000）及颜色（#RRGGBB）。");
                return 1;
            }
            if !path.is_empty() && Image::load(&path).is_none() {
                show_tab(h, 107);
                warn("无法打开背景图片。");
                return 1;
            }
            cfg.0["Cleanup"]["DoubleCtrl"] = json!(IsDlgButtonChecked(h, 37) != 0);
            cfg.0["Performance"]["Capsule"] = json!(IsDlgButtonChecked(h, 35) != 0);
            cfg.0["Modules"][MODULES[3]] = json!(IsDlgButtonChecked(h, 36) == 0);
            for (i, k) in MODULES.iter().take(3).enumerate() {
                cfg.0["Modules"][k] = json!(IsDlgButtonChecked(h, 30 + i as i32) != 0);
            }
            cfg.0["Cleanup"]["HotKeyEnabled"] = json!(IsDlgButtonChecked(h, 47) != 0);
            if let Err(e) = cfg.check_local_keys() {
                warn(&e);
                return 1;
            }
            let owner = GetWindow(h, GW_OWNER);
            if let Err(e) = cfg.register_keys(owner) {
                release_keys(owner);
                warn(&e);
                return 1;
            }
            if let Err(e) = cfg.save() {
                release_keys(owner);
                warn(&format!("无法保存设置 {e}"));
                return 1;
            }
            if (IsDlgButtonChecked(h, 34) != 0) != startup() {
                toggle_startup();
            }
            *data = cfg;
            EndDialog(h, 1);
        }
        _ => return 0,
    }
    1
}

pub unsafe fn file(h: HWND, save: bool) -> Option<String> {
    choose_file(h, save, "图片\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0")
}
pub(crate) unsafe fn choose_file(h: HWND, save: bool, open_filter: &str) -> Option<String> {
    let mut buf = [0u16; 32768];
    let mut o: OPENFILENAMEW = zeroed();
    o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    o.hwndOwner = h;
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
    let filter = if save {
        o.Flags |= OFN_OVERWRITEPROMPT;
        o.lpstrDefExt = w!("png");
        wide("PNG\0*.png\0JPEG\0*.jpg;*.jpeg\0BMP\0*.bmp\0")
    } else {
        o.Flags |= OFN_FILEMUSTEXIST;
        wide(open_filter)
    };
    o.lpstrFilter = filter.as_ptr();
    let ok = if save {
        GetSaveFileNameW(&mut o)
    } else {
        GetOpenFileNameW(&mut o)
    };
    if ok == 0 {
        if CommDlgExtendedError() != 0 {
            warn("文件对话框打开失败")
        }
        return None;
    }
    Some(String::from_utf16_lossy(
        &buf[..buf.iter().position(|x| *x == 0)?],
    ))
}

#[test]
fn configured_pin_shortcuts_match_only_enabled_bindings() {
    let mut cfg = Settings::default();
    for (tool, key) in [(OCR, VK_E), (EDIT, VK_1)] {
        let section = TOOLS[tool].0;
        let cmd = 40 + tool;
        let original = ((key as isize) << 16) | MOD_CONTROL as isize;
        let changed = ((VK_K as isize) << 16) | (MOD_CONTROL | MOD_SHIFT) as isize;
        assert!(!cfg.matches_hotkey(cmd, original));
        cfg.0[section]["Enabled"] = json!(true);
        assert!(cfg.matches_hotkey(cmd, original));
        cfg.0[section]["HotKeyData"] = json!(0x3004b);
        assert!(cfg.matches_hotkey(cmd, changed));
        assert!(!cfg.matches_hotkey(cmd, original));
        assert!(!cfg.matches_hotkey(cmd, changed | MOD_ALT as isize));
        cfg.0[section]["HotKeyData"] = json!(0);
        assert!(!cfg.matches_hotkey(cmd, changed));
    }
}

#[test]
fn mouse_gesture_settings_round_trip() {
    let mut cfg = Settings::parse("{}").unwrap();
    let g = &mut cfg.0["MouseGesture"];
    assert_eq!(g["Enabled"], false);
    g["Enabled"] = json!(true);
    g["Gestures"][0]["Sign"] = json!("上划");
    g["MatchGlobal"][0]["Valid"] = json!(false);
    assert_eq!(Settings::parse(&cfg.0.to_string()).unwrap().0, cfg.0);
    for (field, invalid) in [
        ("Enabled", 1),
        ("StartDistance", 0),
        ("Timeout", 60000),
        ("Sensitive", 101),
    ] {
        let mut bad = cfg.clone();
        bad.0["MouseGesture"][field] = json!(invalid);
        assert!(Settings::parse(&bad.0.to_string()).is_err(), "{field}");
    }
}

#[test]
fn search_hotkey_round_trip() {
    let mut cfg = Settings::parse(r#"{"Screenshot":{"ShortcutDefaultsApplied":true}}"#).unwrap();
    let key = (VK_F as isize) << 16 | MOD_WIN as isize;
    assert!(!cfg.tool(SEARCH));
    assert!(!cfg.matches_hotkey(47, key));
    cfg.0["Search"]["Enabled"] = json!(true);
    cfg.0["Modules"]["ScreenshotEnabled"] = json!(false);
    let mut cfg = Settings::parse(&cfg.0.to_string()).unwrap();
    assert!(cfg.matches_hotkey(47, key));
    assert!(!cfg.matches_hotkey(47, key | MOD_SHIFT as isize));
    assert!(!cfg.matches_hotkey(47, key | MOD_CONTROL as isize));
    assert!(!cfg.matches_hotkey(53, key));
    assert!(cfg.keys().is_ok());
    assert_eq!(unsafe { cfg.shortcut_text("Search") }, "Win+F");
    cfg.0["Search"]["HotKeyData"] = json!(0x60046);
    cfg.0["OpenSettings"]["HotKeyData"] = json!(0x60046);
    assert!(cfg.keys().unwrap_err().contains("快捷搜索"));
}

#[test]
fn explicit_shortcuts_and_conflicts_survive_defaults() {
    let mut cfg = Settings::default();
    cfg.0["Annotate"]["HotKeyData"] = json!(0);
    cfg.0["OpenSettings"]["HotKeyData"] = json!(0x20031);
    assert_eq!(Settings::from_value(cfg.0.clone()).unwrap().0, cfg.0);
    let initial = json!({"OpenSettings":{"HotKeyData":0x20031},"Ocr":{"HotKeyData":0x3004b},"Search":{"HotKeyData":0}});
    let cfg = Settings::from_value(initial).unwrap();
    assert_eq!(cfg.0["Annotate"]["HotKeyData"], 0);
    assert_eq!(cfg.0["Ocr"]["HotKeyData"], 0x3004b);
    assert_eq!(cfg.0["Search"]["HotKeyData"], 0);
    assert_eq!(Settings::from_value(cfg.0.clone()).unwrap().0, cfg.0);
    let keys = json!({
        "Screenshot":{"ShortcutDefaultsApplied":true,"HotKeyData":0x20031},
        "Annotate":{"HotKeyData":0x60034},"Ocr":{"HotKeyData":0x3004b},
        "Live":{"HotKeyData":0},"Search":{"HotKeyData":0}
    });
    let cfg = Settings::from_value(keys).unwrap();
    assert_eq!(cfg.0["Screenshot"]["HotKeyData"], 0x200c0);
    assert_eq!(cfg.0["Annotate"]["HotKeyData"], 0x20031);
    assert_eq!(cfg.0["Live"]["HotKeyData"], 0);
    assert_eq!(cfg.0["Ocr"]["HotKeyData"], 0x3004b);
    assert_eq!(cfg.0["Search"]["HotKeyData"], 0);
    assert_eq!(Settings::from_value(cfg.0.clone()).unwrap().0, cfg.0);
    for invalid in [
        r#"{"Ocr":4}"#,
        r#"{"Live":{"HotKeyData":"0"}}"#,
        r#"{"Screenshot":{"HotKeyData":[]}}"#,
    ] {
        assert!(Settings::parse(invalid).is_err());
    }
}

#[test]
fn search_default_migrates_once() {
    for (original, expected) in [(0x60046, 0x80046), (0, 0), (0x2004a, 0x2004a)] {
        let old = json!({"Screenshot":{"ShortcutDefaultsApplied":true,"ShortcutDefaultsVersion":2},"Search":{"HotKeyData":original}});
        let mut cfg = Settings::parse(&old.to_string()).unwrap();
        assert_eq!(cfg.0["Search"]["HotKeyData"], expected);
        cfg.0["Search"]["HotKeyData"] = json!(0x60046);
        assert_eq!(
            Settings::parse(&cfg.0.to_string()).unwrap().0["Search"]["HotKeyData"],
            0x60046
        );
    }
    assert!(Settings::parse(r#"{"Search":{"HotKeyData":524357}}"#).is_err());
    assert!(Settings::parse(r#"{"Ocr":{"HotKeyData":524358}}"#).is_err());
}

#[test]
fn local_keys_follow_context_and_survive_settings_roundtrip() {
    use keys::{Bindings, Cmd, Scope};
    let mut cfg = Settings::parse("{}").unwrap();
    assert!(cfg.check_local_keys().is_ok());
    let keys = Bindings::new(&cfg);
    assert!(matches!(
        keys.find(Scope::Pin, 0x20043),
        Some(Cmd::Shot(Action::Copy))
    ));
    assert!(matches!(
        keys.find(Scope::Capture, 0x20043),
        Some(Cmd::Shot(Action::Copy))
    ));
    assert!(matches!(
        keys.find(Scope::Live, 0x20050),
        Some(Cmd::Live(1))
    ));
    assert!(matches!(
        keys.find(Scope::Search, 0x2000d),
        Some(Cmd::Search(14))
    ));
    assert_eq!(keys.find(Scope::Pin, 0x30043), None);
    cfg.0["LocalKeys"]["Copy"] = json!(0);
    cfg.0["LocalKeys"]["Rotate"] = json!(0x30043);
    let copy = Settings::parse(&cfg.0.to_string()).unwrap();
    let keys = Bindings::new(&copy);
    assert_eq!(keys.find(Scope::Pin, 0x20043), None);
    assert_eq!(keys.find(Scope::Capture, 0x20043), None);
    assert_eq!(keys.find(Scope::Result, 0x20043), None);
    assert_eq!(keys.find(Scope::Pin, 0x20052), None);
    assert_eq!(keys.find(Scope::Pin, 0x30043), Some(Cmd::Pin(35)));
    assert!(copy.check_local_keys().is_ok());
    cfg.0["LocalKeys"]["Cut"] = json!(0x30043);
    assert!(cfg.check_local_keys().unwrap_err().contains("剪切"));
    cfg.0["LocalKeys"]["Cut"] = json!(0x20045);
    cfg.0["Ocr"]["Enabled"] = json!(true);
    assert!(cfg.check_local_keys().unwrap_err().contains("提取文字"));
    cfg.0["Ocr"]["Enabled"] = json!(false);
    assert!(cfg.check_local_keys().is_ok());
    cfg.0["LocalKeys"]["SaveAs"] = json!(VK_1);
    assert!(cfg.check_local_keys().unwrap_err().contains("矩形"));
    for key in [0x80044, 0x20000, 0x100000043, VK_ESCAPE as u64] {
        assert!(Settings::parse(&json!({"LocalKeys":{"Rotate":key}}).to_string()).is_err());
    }
    assert!(Settings::parse(r#"{"LocalKeys":{"SearchFolder":65}}"#).is_err());
    for (field, _, cmd, default) in keys::ALL {
        assert!(cmd.valid(default), "{field}");
        assert_eq!(
            keys::ALL
                .iter()
                .filter(|row| row.0 == field || row.2 == cmd)
                .count(),
            1
        );
    }
    for (scope, key, action) in [
        (Scope::Scroll, 0x2005a, Action::Tool(10)),
        (Scope::Scroll, 0x20054, Action::Pin),
        (Scope::History, 0x20054, Action::Pin),
        (Scope::Result, 0x20043, Action::Copy),
        (Scope::Pin, 0x20053, Action::Save),
        (Scope::Capture, 0x20053, Action::Save),
    ] {
        assert_eq!(
            Bindings::default().find(scope, key),
            Some(Cmd::Shot(action))
        );
    }
}
#[test]
fn imports_only_our_legacy_settings_once() {
    let root = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("DeskQubeMigration-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let old = root.join("DeskBox").join("settings.json");
    let new = root.join("DeskQube").join("settings.json");
    fs::create_dir(old.parent().unwrap()).unwrap();
    for other in [
        r#"{"Modules":{"ScreenshotEnabled":false},"Theme":"light"}"#,
        "not JSON",
    ] {
        fs::write(&old, other).unwrap();
        assert_eq!(Settings::load_at(&new).unwrap().theme(), "system");
        assert!(!new.exists());
        assert_eq!(fs::read_to_string(&old).unwrap(), other);
    }
    let mut original = Settings::default().0;
    original.as_object_mut().unwrap().remove("Search");
    original["Theme"] = json!("dark");
    original["Ocr"]["HotKeyData"] = json!(0x3004b);
    original["LocalKeys"]["Rotate"] = json!(0);
    fs::write(&old, original.to_string()).unwrap();
    fs::create_dir(new.parent().unwrap()).unwrap();
    fs::hard_link(&old, new.with_extension("json.new")).unwrap();
    let imported = Settings::load_at(&new).unwrap();
    assert_eq!(imported.theme(), "dark");
    assert!(imported.win_f());
    assert!(!imported.tool(SEARCH));
    assert_eq!(imported.0["Ocr"]["HotKeyData"], 0x3004b);
    assert_eq!(imported.0["LocalKeys"]["Rotate"], 0);
    assert_eq!(fs::read_to_string(&old).unwrap(), original.to_string());
    assert!(!new.with_extension("json.new").exists());
    fs::write(&old, "{}").unwrap();
    assert_eq!(Settings::load_at(&new).unwrap().0, imported.0);
    fs::write(&new, "{").unwrap();
    assert!(Settings::load_at(&new).is_err());
    assert_eq!(fs::read_to_string(&new).unwrap(), "{");
    fs::remove_file(&new).unwrap();
    fs::remove_file(&old).unwrap();
    fs::remove_dir(new.parent().unwrap()).unwrap();
    fs::remove_dir(old.parent().unwrap()).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn legacy_autostart_requires_the_exact_command() {
    let current = Path::new(r"C:\Tools\桌面魔方\DeskBox-x64.exe");
    assert!(matches_legacy_startup(
        &wide(r#""C:\Tools\桌面魔方\DeskBox-x64.exe""#),
        current
    ));
    for other in [
        r#""C:\Other\DeskBox-x64.exe""#,
        r#""C:\Tools\桌面魔方\DeskBox-x64.exe" --other"#,
        r#"C:\Tools\桌面魔方\DeskBox-x64.exe"#,
        "",
    ] {
        assert!(!matches_legacy_startup(&wide(other), current));
    }
}

#[test]
fn deskqube_brand_and_config_location() {
    let path = Settings::path().unwrap();
    assert!(path.ends_with(r"DeskQube\settings.json"));
    assert_eq!(env!("CARGO_PKG_NAME"), "deskqube");
    assert_eq!(env!("CARGO_BIN_NAME"), "DeskQube");
    assert_eq!(HOTKEYS.last().unwrap().2, "退出 DeskQube");
}

#[test]
fn search_settings_page() {
    unsafe {
        InitCommonControls();
        let mut cfg = Settings::default();
        let h = CreateDialogParamW(
            GetModuleHandleW(null()),
            2 as _,
            null_mut(),
            Some(dialog),
            &mut cfg as *mut _ as isize,
        );
        assert!(!h.is_null());
        let mut title = [0; 64];
        let n = GetWindowTextW(h, title.as_mut_ptr(), title.len() as i32);
        assert_eq!(
            String::from_utf16_lossy(&title[..n as usize]),
            "DeskQube · 桌面魔方"
        );
        SendMessageW(
            h,
            WM_UPDATEUISTATE,
            UIS_SET as usize | ((UISF_HIDEFOCUS as usize) << 16),
            0,
        );
        for (id, _, label, _) in HOTKEYS {
            let label_id = match id {
                11 => 10,
                48 => 45,
                98 => 31,
                120..=127 => id - 10,
                180 => 201,
                181 => 200,
                182..=188 | 190..=191 => id + 20,
                _ => unreachable!(),
            };
            let mut buf = [0u16; 64];
            let n = GetDlgItemTextW(h, label_id, buf.as_mut_ptr(), 64);
            assert_eq!(
                String::from_utf16_lossy(&buf[..n as usize]),
                label,
                "control {id}"
            );
        }
        let key_size = |id| {
            let c = GetDlgItem(h, id);
            let mut r = zeroed();
            GetClientRect(c, &mut r);
            let bmp =
                Bitmap::from_pixels(r.right, &vec![0; (r.right * r.bottom) as usize]).unwrap();
            SendMessageW(c, WM_PRINTCLIENT, bmp.dc as usize, PRF_CLIENT as isize);
            let pixels = bmp.pixels().unwrap();
            let rows = pixels.chunks_exact(r.right as usize);
            let height = rows
                .clone()
                .filter(|row| row.iter().any(|&p| p != pixels[0]))
                .count();
            let width = (0..r.right as usize)
                .filter(|&x| rows.clone().any(|row| row[x] != pixels[0]))
                .count();
            let px = |n| (n * GetDpiForWindow(h) as usize + 48) / 96;
            assert!(
                (px(9)..=px(18)).contains(&height) && width > px(18),
                "{id}: {width}x{height}"
            );
            width
        };
        SendDlgItemMessageW(h, 102, BM_CLICK, 0, 0);
        let visible = |id| GetWindowLongW(GetDlgItem(h, id), GWL_STYLE) as u32 & WS_VISIBLE != 0;
        assert!(visible(117) && visible(214) && !visible(127) && visible(128) && !visible(30));
        let help = GetDlgItem(h, 159);
        assert_ne!(
            GetWindowSubclass(help, Some(panel::paint_control), panel::LABEL, &mut 0),
            0
        );
        assert_eq!(IsWindowEnabled(GetDlgItem(h, 128)), 0);
        SendDlgItemMessageW(h, 117, BM_CLICK, 0, 0);
        assert_eq!(IsDlgButtonChecked(h, 214), 1);
        let default_width = key_size(214);
        assert!(default_width * 96 <= 72 * GetDpiForWindow(h) as usize);
        assert_eq!(IsWindowEnabled(GetDlgItem(h, 127)), 0);
        SendDlgItemMessageW(h, 215, BM_CLICK, 0, 0);
        assert!(visible(127));
        assert_ne!(IsWindowEnabled(GetDlgItem(h, 127)), 0);
        SendDlgItemMessageW(h, 127, HKM_SETHOTKEY, 0x24a, 0);
        let short_width = key_size(127);
        SendDlgItemMessageW(h, 127, HKM_SETHOTKEY, 0x77a, 0);
        assert!(key_size(127) > short_width * 2);
        SendDlgItemMessageW(h, 127, HKM_SETHOTKEY, 0x24a, 0);
        render::preview(h, "settings-custom");
        assert!(save_tool_controls(h, &mut cfg));
        assert_eq!(cfg.0["Search"]["HotKeyData"], 0x2004a);
        SendDlgItemMessageW(h, 214, BM_CLICK, 0, 0);
        assert_ne!(IsWindowEnabled(GetDlgItem(h, 128)), 0);
        assert_eq!(IsDlgButtonChecked(h, 129), 0);
        SendDlgItemMessageW(h, 129, BM_CLICK, 0, 0);
        assert!(save_tool_controls(h, &mut cfg) && cfg.tool(SEARCH));
        assert!(cfg.search_cache());
        assert_eq!(cfg.0["Search"]["HotKeyData"], 0x80046);
        render::preview(h, "settings");
        for tab in 103..=109 {
            SendDlgItemMessageW(h, tab, BM_CLICK, 0, 0);
            assert_ne!(IsDlgButtonChecked(h, tab), 0);
            assert_eq!(visible(240) && visible(250), tab == 103);
            assert_eq!(visible(143) && visible(144), tab == 109);
            assert_eq!(visible(118) && visible(172) && visible(175), tab == 105);
            if tab == 105 {
                assert_eq!(IsDlgButtonChecked(h, 118), 0);
                SendDlgItemMessageW(h, 118, BM_CLICK, 0, 0);
                assert!(save_tool_controls(h, &mut cfg));
                assert_eq!(cfg.0["MouseGesture"]["Enabled"], true);
            }
            assert!(GetDlgItem(h, 145).is_null());
            if tab == 103 {
                let click = |id| SendDlgItemMessageW(h, id, BM_CLICK, 0, 0);
                let record = |key: u16| {
                    click(250);
                    assert_eq!(
                        SendDlgItemMessageW(h, 250, WM_GETDLGCODE, key as usize, 0),
                        DLGC_WANTALLKEYS as isize
                    );
                    let msg = MSG {
                        hwnd: GetDlgItem(h, 250),
                        message: WM_KEYDOWN,
                        wParam: key as usize,
                        ..zeroed()
                    };
                    assert_ne!(IsDialogMessageW(h, &msg), 0);
                };
                record(VK_F8);
                assert_eq!(cfg.0["LocalKeys"]["Copy"], VK_F8);
                assert_eq!(
                    keys::Bindings::new(&cfg).find(keys::Scope::Result, VK_F8 as u32),
                    Some(keys::Cmd::Shot(Action::Copy))
                );
                assert_eq!(
                    keys::Bindings::new(&cfg).find(keys::Scope::History, VK_F8 as u32),
                    Some(keys::Cmd::Shot(Action::Copy))
                );
                assert!(keys::command(keys::Scope::Pin, VK_F8).is_none());
                click(241);
                record(VK_F9);
                click(242);
                assert!(visible(260) && !visible(261));
                render::preview(h, "settings-draw");
                click(243);
                assert!(visible(254) && !visible(255));
                render::preview(h, "settings-search-keys");
                click(240);
                record(VK_ESCAPE);
                assert_eq!(cfg.0["LocalKeys"]["Copy"], VK_F8);
                record(VK_DELETE);
                assert_eq!(cfg.0["LocalKeys"]["Copy"], 0);
                click(244);
                assert_eq!(cfg.0["LocalKeys"]["Copy"], 0x20043);
                assert_eq!(cfg.0["LocalKeys"]["Cycle"], VK_F9);
                click(241);
                click(244);
                click(240);
                SetFocus(GetDlgItem(h, 103));
            }
            for id in [12, 182, 183, 190, 30, 116, 126] {
                assert_eq!(visible(id), tab == 104, "tab {tab}, id {id}");
            }
            if tab == 104 {
                assert!(key_size(121) * 96 <= 60 * GetDpiForWindow(h) as usize);
                assert!(key_size(111) * 96 <= 35 * GetDpiForWindow(h) as usize);
                key_size(171);
                let click = |id| SendDlgItemMessageW(h, id, BM_CLICK, 0, 0);
                let enabled = |id| IsWindowEnabled(GetDlgItem(h, id)) != 0;
                assert!(!enabled(183));
                for i in CAPTURE_TOOLS {
                    click(110 + i as i32);
                }
                assert!(enabled(183) && enabled(131));
                click(30);
                assert!(!enabled(183) && !enabled(126) && !enabled(131));
                assert!(enabled(12) && enabled(182) && enabled(190));
                click(12);
                assert_eq!(IsDlgButtonChecked(h, 12), 0);
                click(12);
                click(30);
                assert!(enabled(183) && enabled(126) && IsDlgButtonChecked(h, 12) != 0);
                assert!(save_tool_controls(h, &mut cfg) && cfg.tool(LIVE));
                SetFocus(GetDlgItem(h, 104));
            }
            render::preview(h, &format!("settings-{tab}"));
        }
        SendDlgItemMessageW(h, 21, BM_CLICK, 0, 0);
        SendDlgItemMessageW(h, 103, BM_CLICK, 0, 0);
        render::preview(h, "settings-keys-light");
        SendDlgItemMessageW(h, 104, BM_CLICK, 0, 0);
        render::preview(h, "settings-light");
        DestroyWindow(h);
        DeleteObject(DIALOG_FONT.replace(null_mut()));
    }
}

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const LEGACY: *const u16 = w!("DeskBox");

fn matches_legacy_startup(command: &[u16], exe: &Path) -> bool {
    exe.to_str()
        .is_some_and(|s| command == wide(&format!("\"{s}\"")))
}

unsafe fn legacy_startup() -> bool {
    // A shared registry value name alone does not identify this executable.
    let mut data = [0u16; 261];
    let mut bytes = size_of::<[u16; 261]>() as u32;
    RegGetValueW(
        HKEY_CURRENT_USER,
        RUN,
        LEGACY,
        RRF_RT_REG_SZ,
        null_mut(),
        data.as_mut_ptr().cast(),
        &mut bytes,
    ) == 0
        && std::env::current_exe()
            .is_ok_and(|exe| matches_legacy_startup(&data[..bytes as usize / 2], &exe))
}

unsafe fn current_startup() -> bool {
    RegGetValueW(
        HKEY_CURRENT_USER,
        RUN,
        NAME,
        RRF_RT_REG_SZ,
        null_mut(),
        null_mut(),
        null_mut(),
    ) == 0
}
pub unsafe fn startup() -> bool {
    current_startup() || legacy_startup()
}
pub unsafe fn toggle_startup() {
    let current = current_startup();
    let legacy = legacy_startup();
    let status = if current || legacy {
        if legacy && RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, LEGACY) != 0 {
            return warn("无法关闭开机自启");
        }
        if !current {
            return;
        }
        RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
    } else {
        let Ok(path) = std::env::current_exe() else {
            return warn("找不到程序路径");
        };
        let data = wide(&format!("\"{}\"", path.display()));
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if status != 0 {
        warn("无法修改开机自启设置")
    }
}
