use super::*;
use serde_json::{json, Value};
use std::collections::HashSet;

mod actions;
pub(crate) mod editor;
#[cfg(test)]
mod tests;

const DEFAULTS: &[(&str, &str, &str, &str)] = &[
    ("U", "UP", "向上翻页", "PageUp"),
    ("D", "DOWN", "向下翻页", "PageDown"),
    ("L", "LEFT", "后退", "Alt+Left"),
    ("R", "RIGHT", "前进", "Alt+Right"),
    ("Q", r"\ UP", "", ""),
    ("C", r"\ DOWN", "", ""),
    ("E", "/ UP", "", ""),
    ("Z", "/ DOWN", "", ""),
    ("UD", "UP-DOWN", "刷新", "F5"),
    ("DU", "DOWN-UP", "新建标签", "Ctrl+T"),
    ("LR", "LEFT-RIGHT", "到末尾", "End"),
    ("RL", "RIGHT-LEFT", "到开头", "Home"),
    ("UL", "UP-LEFT", "上一标签", "Ctrl+Shift+Tab"),
    ("UR", "UP-RIGHT", "下一标签", "Ctrl+Tab"),
    ("DL", "DOWN-LEFT", "恢复标签", "Ctrl+Shift+T"),
    ("DR", "DOWN-RIGHT", "关闭标签", "Ctrl+W"),
    ("LU", "LEFT-UP", "", ""),
    ("LD", "LEFT-DOWN", "", ""),
    ("RU", "RIGHT-UP", "", ""),
    ("RD", "RIGHT-DOWN", "", ""),
    ("RZR", "Z", "", ""),
    ("UCU", "N", "", ""),
    ("CE", "V", "", ""),
    ("UCED", "M", "", ""),
];

pub(crate) fn defaults() -> Value {
    let shapes: Vec<_> = DEFAULTS
        .iter()
        .map(|(path, sign, _, _)| json!({"Sign":sign,"Path":path}))
        .collect();
    let rules: Vec<_> = DEFAULTS
        .iter()
        .filter(|v| !v.3.is_empty())
        .map(|(path, _, name, key)| {
            json!({
                "Valid":true,"Path":path,"Name":name,"Actions":[["SendKeys",key]]
            })
        })
        .collect();
    json!({"Enabled":false,"DrawTrace":true,"TraceArrow":true,"DrawResult":true,"AddMode":false,
        "DrawColor":"#E47542","FailColor":"#CAD0D3","RandColor":false,"TraceWidth":3,
        "FontSize":26,"Offset":150,"Timeout":1000,"StartDistance":10,"Sensitive":50,"RestoreEvent":false,
        "Gestures":shapes,"MatchGlobal":rules,"MatchCustom":[]})
}

const NUMBERS: [(&str, u64, u64); 6] = [
    ("TraceWidth", 1, 10),
    ("FontSize", 8, 72),
    ("Offset", 0, 500),
    ("Timeout", 500, 3000),
    ("StartDistance", 1, 50),
    ("Sensitive", 0, 100),
];
const FLAGS: [&str; 7] = [
    "Enabled",
    "DrawTrace",
    "TraceArrow",
    "DrawResult",
    "AddMode",
    "RandColor",
    "RestoreEvent",
];

fn named(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
}

fn valid_exe(name: &str) -> bool {
    name.len() > 4
        && name.len() <= 160
        && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".exe")
        && !name[..name.len() - 4].trim().is_empty()
        && !name.contains([
            '\\', '/', ':', '*', '?', '"', '<', '>', '|', ';', ',', '，', '；',
        ])
        && !name.chars().any(char::is_control)
}

pub(crate) fn valid(g: &Value) -> bool {
    let (Some(shapes), Some(groups)) = (g["Gestures"].as_array(), g["MatchCustom"].as_array())
    else {
        return false;
    };
    if shapes.len() > 512
        || groups.len() > 128
        || FLAGS.iter().any(|&f| !g[f].is_boolean())
        || NUMBERS
            .iter()
            .any(|&(field, min, max)| !g[field].as_u64().is_some_and(|n| (min..=max).contains(&n)))
        || ["DrawColor", "FailColor"]
            .iter()
            .any(|&f| rgb(&g[f]).is_none())
    {
        return false;
    }
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    for shape in shapes {
        let Some(path) = shape["Path"].as_str() else {
            return false;
        };
        if !named(&shape["Sign"])
            || !names.insert(shape["Sign"].as_str())
            || !paths.insert(path)
            || path.is_empty()
            || path.len() > 32
            || !path.chars().all(|c| vector(c) != (0, 0))
            || path.as_bytes().windows(2).any(|v| v[0] == v[1])
        {
            return false;
        }
    }
    let rules = |list: &Value| {
        let mut used = HashSet::new();
        list.as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                let path = row["Path"].as_str().unwrap_or_default();
                paths.contains(path)
                    && used.insert(path)
                    && named(&row["Name"])
                    && row["Valid"].is_boolean()
                    && actions::parse(&row["Actions"]).is_some()
            })
        })
    };
    let mut apps = HashSet::new();
    rules(&g["MatchGlobal"])
        && groups.iter().all(|group| {
            named(&group["Name"])
                && group["IgnoreGlobal"].is_boolean()
                && rules(&group["List"])
                && group["Match"].as_array().is_some_and(|items| {
                    items.iter().all(|item| {
                        let exe = item.as_str().unwrap_or_default();
                        valid_exe(exe) && apps.insert(exe.to_lowercase())
                    })
                })
        })
}

fn remove_shape(g: &mut Value, index: usize) {
    let shape = g["Gestures"].as_array_mut().unwrap().remove(index);
    let keep = |v: &Value| v["Path"] != shape["Path"];
    g["MatchGlobal"].as_array_mut().unwrap().retain(keep);
    for group in g["MatchCustom"].as_array_mut().unwrap() {
        group["List"].as_array_mut().unwrap().retain(keep);
    }
}

fn same_exe(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || ((!a.is_ascii() || !b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}

fn matches_app(group: &Value, exe: &str) -> bool {
    group["Match"].as_array().is_some_and(|apps| {
        apps.iter()
            .any(|v| v.as_str().is_some_and(|s| same_exe(s, exe)))
    })
}

fn lookup<'a>(g: &'a Value, exe: &str, path: &str) -> Option<&'a Value> {
    let rule = |list: &'a Value| {
        list.as_array()?
            .iter()
            .find(|r| r["Valid"] == true && r["Path"] == path)
    };
    for group in g["MatchCustom"].as_array()? {
        if matches_app(group, exe) {
            let found = rule(&group["List"]);
            if found.is_some() || group["IgnoreGlobal"] == true {
                return found;
            }
            break;
        }
    }
    rule(&g["MatchGlobal"])
}

// The diagonal directions use the four corners of the WASD keyboard layout.
const DIRECTIONS: [(char, Point); 8] = [
    ('U', (0, -1)),
    ('E', (1, -1)),
    ('R', (1, 0)),
    ('C', (1, 1)),
    ('D', (0, 1)),
    ('Z', (-1, 1)),
    ('L', (-1, 0)),
    ('Q', (-1, -1)),
];
fn vector(dir: char) -> Point {
    DIRECTIONS
        .iter()
        .find(|d| d.0 == dir)
        .map_or((0, 0), |d| d.1)
}

pub(super) struct Stroke {
    pub target: HWND,
    step: i32,
    turn: i32,
    timeout: u32,
    anchor: Point,
    last: Point,
    time: u32,
    sign: String,
    pub moved: bool,
    pub cancelled: bool,
    trace: Option<Vec<Point>>,
    extent: (Point, Point),
    width: i32,
    color: u32,
    arrow: bool,
}

impl Stroke {
    pub fn new(p: Point, time: u32, target: HWND, g: &Value) -> Self {
        let step = g["StartDistance"].as_i64().unwrap() as i32;
        let sensitivity = g["Sensitive"].as_i64().unwrap() as i32;
        Self {
            target,
            step,
            turn: (step * (150 - sensitivity) / 100).max(1),
            timeout: g["Timeout"].as_u64().unwrap() as u32,
            anchor: p,
            last: p,
            time,
            sign: String::new(),
            moved: false,
            cancelled: false,
            trace: (g["DrawTrace"] == true).then(Vec::new),
            extent: (p, p),
            width: g["TraceWidth"].as_i64().unwrap() as i32,
            color: if g["RandColor"] == true {
                next_color(0)
            } else {
                color(&g["DrawColor"])
            },
            arrow: g["TraceArrow"] == true,
        }
    }
    pub fn expired(&self, now: u32) -> bool {
        now.wrapping_sub(self.time) >= self.timeout
    }

    pub fn update(&mut self, p: Point, time: u32) {
        if self.cancelled {
            return;
        }
        let (dx, dy) = (p.0 - self.anchor.0, p.1 - self.anchor.1);
        let (x, y) = (dx.abs(), dy.abs());
        let crossed = x.max(y) >= if self.moved { self.turn } else { self.step };
        if self.expired(time) {
            self.cancelled = self.moved || crossed;
            return;
        }
        if p == self.last {
            return;
        }
        self.last = p;
        self.time = time;
        if let Some(points) = &mut self.trace {
            if points.is_empty() {
                points.push(self.anchor)
            }
            if points.len() < 1024 && distance(p, *points.last().unwrap()) >= 3 {
                points.push(p);
                let ((l, t), (r, b)) = &mut self.extent;
                *l = (*l).min(p.0);
                *t = (*t).min(p.1);
                *r = (*r).max(p.0);
                *b = (*b).max(p.1);
            }
        }
        let dir = (
            if x * 5 < y * 2 { 0 } else { dx.signum() },
            if y * 5 < x * 2 { 0 } else { dy.signum() },
        );
        let Some(&(ch, _)) = DIRECTIONS.iter().find(|v| v.1 == dir) else {
            return;
        };
        // Keep the extreme point for short reversals between samples.
        if self.sign.ends_with(ch) {
            self.anchor = p;
        } else if crossed {
            self.moved = true;
            self.anchor = p;
            if self.sign.len() >= 32 {
                self.cancelled = true
            } else {
                self.sign.push(ch)
            }
        }
    }
    pub fn click(&self) -> bool {
        !self.cancelled && !self.moved
    }
    fn path(&self) -> Option<&str> {
        (self.moved && !self.cancelled).then_some(&self.sign)
    }
    pub fn bounds(&self) -> Option<Area> {
        self.path()?;
        self.trace.as_ref()?;
        let ((l, t), (r, b)) = self.extent;
        let (x, y) = self.last;
        let (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        Some(Area(l - 24, t - 24, r - l + 48, b - t + 48))
    }
    pub unsafe fn paint(&self, dc: HDC, x: i32, y: i32) {
        let Some(points) = &self.trace else { return };
        draw_path(
            dc,
            points
                .iter()
                .copied()
                .chain([self.last])
                .map(|(a, b)| (a - x, b - y)),
            self.width,
            self.color,
            self.arrow,
        );
    }
}

unsafe fn draw_path(
    dc: HDC,
    points: impl Iterator<Item = Point>,
    width: i32,
    color: u32,
    arrow: bool,
) {
    let pen = CreatePen(PS_SOLID, width, color.max(1));
    let old = SelectObject(dc, pen);
    let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
    SetDCBrushColor(dc, color.max(1));
    let mut path = Vec::with_capacity(points.size_hint().0);
    let mut last = None;
    let mut from = (0, 0);
    for p in points {
        if last == Some(p) {
            continue;
        }
        if let Some(prev) = last {
            if distance(from, prev) >= 6 {
                from = prev;
            }
        } else {
            from = p;
            SelectObject(dc, GetStockObject(NULL_PEN));
            Ellipse(
                dc,
                p.0 - width,
                p.1 - width,
                p.0 + width + 1,
                p.1 + width + 1,
            );
            SelectObject(dc, pen);
        }
        path.push(POINT { x: p.0, y: p.1 });
        last = Some(p);
    }
    if path.len() >= 2 {
        Polyline(dc, path.as_ptr(), path.len() as i32);
    }
    if let Some((x, y)) = last.filter(|_| arrow) {
        let a = ((y - from.1) as f32).atan2((x - from.0) as f32);
        let len = (width * 2 + 3) as f32;
        let wing = |angle: f32| POINT {
            x: x - (len * angle.cos()).round() as i32,
            y: y - (len * angle.sin()).round() as i32,
        };
        SelectObject(dc, GetStockObject(NULL_PEN));
        Polygon(
            dc,
            [POINT { x, y }, wing(a - 0.5), wing(a + 0.5)].as_ptr(),
            3,
        );
    }
    SelectObject(dc, brush);
    SelectObject(dc, old);
    DeleteObject(pen);
}

pub(super) unsafe fn unmodified() -> bool {
    [
        VK_SHIFT,
        VK_CONTROL,
        VK_MENU,
        VK_LWIN,
        VK_RWIN,
        VK_LBUTTON,
        VK_MBUTTON,
        VK_XBUTTON1,
        VK_XBUTTON2,
    ]
    .into_iter()
    .all(|vk| GetAsyncKeyState(vk as i32) >= 0)
}
pub(super) use actions::{cancel, click};
pub(crate) const DONE: u32 = WM_APP + 22;
thread_local! {pub(crate) static NEW_PATH:RefCell<Option<String>>=const{RefCell::new(None)};}

fn color(value: &Value) -> u32 {
    rgb(value).unwrap().swap_bytes() >> 8
}

pub(super) struct Tip {
    pub area: Area,
    text: String,
    size: i32,
    color: u32,
}
impl Tip {
    unsafe fn new(target: HWND, text: String, color: u32, g: &Value) -> Option<Self> {
        let size = g["FontSize"].as_i64()? as i32;
        let offset = g["Offset"].as_i64()? as i32;
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST),
            &mut info,
        ) == 0
        {
            return None;
        }
        let r = info.rcMonitor;
        let w = (size * (text.chars().count() as i32 + 3)).min(r.right - r.left);
        let h = size * 2;
        let area = Area(
            (r.left + r.right - w) / 2,
            (r.bottom - h - offset).max(r.top),
            w,
            h,
        );
        Some(Self {
            area,
            text,
            size,
            color,
        })
    }
    pub unsafe fn paint(&self, h: HWND, dc: HDC, w: i32, height: i32) {
        let font = panel::font(h, self.size, 600, false);
        let old = SelectObject(dc, font);
        let r = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: height,
        };
        panel::block(dc, r, 0x312720, self.color, 14);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, self.color.max(1));
        render::text(
            dc,
            &self.text,
            r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

pub(crate) unsafe fn dispatch(owner: HWND) {
    let Some(stroke) = GESTURE.with(|g| g.try_borrow_mut().ok()?.done.take()) else {
        return;
    };
    let target = stroke.target;
    if target != GetForegroundWindow() || !unmodified() {
        return;
    }
    cancel(owner);
    let Some(path) = stroke.path() else { return };
    let result = APP.with(|a| {
        let app = a.try_borrow().ok()?;
        let app = app.as_ref().filter(|a| a.can_draw() && a.owner == owner)?;
        let g = &app.cfg.0["MouseGesture"];
        let exe = if g["MatchCustom"].as_array()?.is_empty() {
            String::new()
        } else {
            actions::executable(target)?
        };
        let rule = lookup(g, &exe, path);
        let known = g["Gestures"].as_array()?.iter().any(|v| v["Path"] == path);
        let add = !known && g["AddMode"] == true;
        let tip = if !add && g["DrawResult"] == true {
            let (text, ink) = match rule {
                Some(r) => (r["Name"].as_str()?, stroke.color),
                None => (
                    if known {
                        "未绑定动作"
                    } else {
                        "未识别手势"
                    },
                    color(&g["FailColor"]),
                ),
            };
            Tip::new(target, text.into(), ink, g)
        } else {
            None
        };
        Some((
            rule.and_then(|r| actions::parse(&r["Actions"])),
            add,
            g["RestoreEvent"] == true,
            tip,
        ))
    });
    let Some((steps, add, restore, tip)) = result else {
        return;
    };
    if add {
        if PostMessageW(owner, OPEN, 0, 0) != 0 {
            NEW_PATH.set(Some(path.into()));
        }
        return;
    }
    if let Some(tip) = tip {
        GESTURE.with_borrow_mut(|g| {
            if g.stroke.is_none() && !g.drawing && SetTimer(owner, 3, 16, Some(tick)) != 0 {
                g.tip = Some(tip);
                g.fade = Some(Instant::now());
                g.refresh();
            }
        });
    }
    if let Some(steps) = steps {
        actions::run(owner, target, steps.into_iter());
    } else if restore {
        click("right");
    }
}
