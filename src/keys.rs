use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Pin,
    Live,
    Capture,
    Search,
    Result,
    History,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Pin(u32),
    Live(u32),
    Shot(Action),
    Pointer(i32, i32),
    Lens,
    Cycle,
    Search(i32),
    History(i32),
}
use Cmd::*;

impl Cmd {
    fn applies(self, scope: Scope) -> bool {
        match scope {
            Scope::Pin => matches!(self, Pin(_) | Shot(Action::Copy | Action::Save)),
            Scope::Live => matches!(self, Live(_)),
            Scope::Capture => matches!(self, Shot(_) | Cycle | Lens | Pointer(..)),
            Scope::Search => matches!(self, Search(_)),
            Scope::Result => self == Shot(Action::Copy),
            Scope::History => matches!(self, History(_) | Shot(Action::Copy | Action::Pin)),
            Scope::Scroll => matches!(self, Shot(Action::Tool(10) | Action::Pin)),
        }
    }
    pub fn title(self) -> &'static str {
        ALL.iter().find(|v| v.2 == self).map_or("", |v| v.1)
    }
    pub fn pin(id: u32) -> Self {
        match id {
            31 => Shot(Action::Copy),
            33 => Shot(Action::Save),
            _ => Pin(id),
        }
    }
    pub fn page(self) -> i32 {
        match self {
            Shot(Action::Tool(_)) => 242,
            Search(_) | History(_) => 243,
            Cycle | Lens | Pointer(..) => 241,
            _ => 240,
        }
    }
    pub fn valid(self, key: u32) -> bool {
        if key == 0 || (self == Lens && key == VK_MENU as u32) {
            return true;
        }
        let vk = (key & 255) as u16;
        let mods = key & !255;
        if mods & !0x70000 != 0
            || !matches!(vk, VK_0..=VK_9 | VK_A..=VK_Z | VK_NUMPAD0..=VK_DIVIDE
                | VK_F1..=VK_F24 | VK_OEM_1..=VK_OEM_3 | VK_OEM_4..=VK_OEM_8 | VK_TAB | VK_RETURN)
            || vk == VK_F12
            || (vk == VK_F4 && mods & 0x40000 != 0)
            || (vk == VK_TAB && (self != Cycle || mods != 0))
            || (vk == VK_RETURN && mods == 0)
        {
            return false;
        }
        if self.applies(Scope::Search) || self.applies(Scope::History) {
            // Text and IME input must keep working in both edit controls.
            return ((VK_F1..=VK_F24).contains(&vk) || mods & 0x60000 != 0)
                && !matches!(key, 0x20041 | 0x20056 | 0x20058 | 0x20059 | 0x2005a)
                && (key != 0x20043 || self == Shot(Action::Copy));
        }
        true
    }
}

// Stable JSON field, settings label, window command and HotKeyData.
pub const ALL: [(&str, &str, Cmd, u32); 32] = [
    ("Copy", "复制", Shot(Action::Copy), 0x20043),
    ("Cut", "剪切", Pin(32), 0x20058),
    ("SaveAs", "另存为", Shot(Action::Save), 0x20053),
    ("Pin", "贴到屏幕", Shot(Action::Pin), 0x20054),
    ("ResetZoom", "还原缩放", Pin(34), 0x20030),
    ("Rotate", "旋转 90°", Pin(35), 0x20052),
    ("FlipH", "水平翻转", Pin(36), 0x20048),
    ("FlipV", "垂直翻转", Pin(37), 0x2004a),
    ("LiveVideo", "增强捕获", Live(3), 0x20047),
    ("LivePass", "鼠标穿透", Live(1), 0x20050),
    ("Cycle", "切换模式", Cycle, VK_TAB as u32),
    ("Lens", "放大镜", Lens, VK_MENU as u32),
    ("Up", "指针上移", Pointer(0, -1), VK_W as u32),
    ("Left", "指针左移", Pointer(-1, 0), VK_A as u32),
    ("Down", "指针下移", Pointer(0, 1), VK_S as u32),
    ("Right", "指针右移", Pointer(1, 0), VK_D as u32),
    ("Rectangle", "矩形", Shot(Action::Tool(2)), VK_1 as u32),
    ("Ellipse", "椭圆", Shot(Action::Tool(3)), VK_2 as u32),
    ("Arrow", "箭头", Shot(Action::Tool(4)), VK_3 as u32),
    ("Line", "直线", Shot(Action::Tool(14)), VK_4 as u32),
    ("Pen", "画笔", Shot(Action::Tool(1)), VK_5 as u32),
    ("Mosaic", "隐私马赛克", Shot(Action::Tool(6)), VK_6 as u32),
    ("Text", "文字", Shot(Action::Tool(5)), VK_7 as u32),
    ("Number", "编号", Shot(Action::Tool(7)), VK_8 as u32),
    ("Color", "切换颜色", Shot(Action::Tool(8)), VK_C as u32),
    ("Width", "切换粗细", Shot(Action::Tool(9)), VK_B as u32),
    ("Undo", "撤销", Shot(Action::Tool(10)), 0x2005a),
    ("SearchFolder", "打开所在目录", Search(14), 0x2000d),
    ("SearchPath", "复制路径", Search(13), 0x30043),
    ("HistoryFocus", "搜索剪贴板", History(10), 0x40046),
    ("HistoryFix", "固定 / 取消固定", History(12), 0x40050),
    ("HistoryClear", "清空剪贴板历史", History(13), 0x40044),
];

pub unsafe fn chord(vk: u16) -> u32 {
    if matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU)
        || GetKeyState(VK_LWIN as i32) < 0
        || GetKeyState(VK_RWIN as i32) < 0
    {
        return 0;
    }
    vk as u32
        | (((GetKeyState(VK_SHIFT as i32) < 0) as u32) << 16)
        | (((GetKeyState(VK_CONTROL as i32) < 0) as u32) << 17)
        | (((GetKeyState(VK_MENU as i32) < 0) as u32) << 18)
}
pub unsafe fn text(key: u32) -> String {
    if key == VK_MENU as u32 {
        return "Alt".into();
    }
    panel::shortcut((key & 255) | ((key >> 8) & 0x700))
}

pub struct Bindings([u32; ALL.len()]);
impl Default for Bindings {
    fn default() -> Self {
        Self(ALL.map(|v| v.3))
    }
}
impl Bindings {
    pub fn new(cfg: &Settings) -> Self {
        let values = &cfg.0["LocalKeys"];
        Self(ALL.map(|(name, _, _, default)| values[name].as_u64().map_or(default, |k| k as u32)))
    }
    pub fn find(&self, scope: Scope, key: u32) -> Option<Cmd> {
        if key == 0 {
            return None;
        }
        self.0
            .iter()
            .enumerate()
            .find_map(|(i, &k)| (k == key && ALL[i].2.applies(scope)).then_some(ALL[i].2))
    }
    pub unsafe fn name(&self, cmd: Cmd) -> String {
        match ALL.iter().position(|v| v.2 == cmd).map(|i| self.0[i]) {
            Some(key) if key != 0 => text(key),
            _ => String::new(),
        }
    }
    pub unsafe fn label(&self, cmd: Cmd, sep: &str) -> String {
        let label = cmd.title();
        let key = self.name(cmd);
        if key.is_empty() {
            label.into()
        } else {
            format!("{label}{sep}{key}")
        }
    }
    pub fn check(&self, global: &[(u32, &str)]) -> Result<(), String> {
        for (i, &key) in self.0.iter().enumerate() {
            if key == 0 {
                continue;
            }
            let (_, label, cmd, _) = ALL[i];
            let other = global.iter().find(|v| v.0 == key).map(|v| v.1).or_else(|| {
                (0..i)
                    .find(|&j| {
                        self.0[j] == key
                            && [
                                Scope::Pin,
                                Scope::Live,
                                Scope::Capture,
                                Scope::Search,
                                Scope::History,
                                Scope::Scroll,
                                Scope::Result,
                            ]
                            .into_iter()
                            .any(|s| cmd.applies(s) && ALL[j].2.applies(s))
                    })
                    .map(|j| ALL[j].1)
            });
            if let Some(other) = other {
                let group = ["通用与贴片", "截图", "标注与画笔", "搜索与剪贴板"]
                    [(cmd.page() - 240) as usize];
                return Err(format!(
                    "「{group}」中的「{label}」与「{other}」快捷键重复，请修改或清除其中一个。"
                ));
            }
        }
        Ok(())
    }
}

thread_local! { static LOCAL: RefCell<Bindings> = RefCell::new(Bindings::default()); }

pub fn apply(cfg: &Settings) {
    LOCAL.replace(Bindings::new(cfg));
}
pub unsafe fn command(scope: Scope, vk: u16) -> Option<Cmd> {
    let key = chord(vk);
    LOCAL.with_borrow(|keys| keys.find(scope, key))
}
pub unsafe fn menu(cmd: Cmd) -> String {
    LOCAL.with_borrow(|keys| keys.label(cmd, "\t"))
}
