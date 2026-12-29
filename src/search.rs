mod explorer;
mod index;
mod journal;
mod view;
mod watch;
mod worker;
use super::*;
use std::{cell::Cell, io, path::Path};
use windows_sys::Win32::UI::Controls::*;

const READY: u32 = WM_APP + 77;
const RECENT: std::ops::Range<i32> = 20..26;
const CLEAR: i32 = 26;
const SCOPE: i32 = 27;

fn cache_dir() -> io::Result<std::path::PathBuf> {
    Ok(Settings::path()?.with_file_name("SearchCache"))
}

pub fn clear_cache() -> io::Result<()> {
    remove_snapshots(&cache_dir()?)
}

fn remove_snapshots(dir: &Path) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    match dir.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(m) if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
            return Err(io::Error::other("搜索缓存目录不是普通文件夹"))
        }
        _ => (),
    }
    for letter in 'A'..='Z' {
        for ext in ["idx", "idx.new"] {
            let file = dir.join(format!("DeskQube-{letter}.{ext}"));
            if let Err(e) = std::fs::remove_file(file) {
                if e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

pub fn roots(folder: &str) -> io::Result<Vec<String>> {
    let drives = worker::drives();
    if folder.is_empty() {
        return Ok(drives);
    }
    let folder = folder.replace('/', "\\");
    if !drives
        .iter()
        .any(|d| folder.get(..3).is_some_and(|f| f.eq_ignore_ascii_case(d)))
        || !Path::new(&folder).is_dir()
    {
        return Err(io::Error::other(
            "搜索范围不可用，请在设置中选择本地文件夹。",
        ));
    }
    Ok(vec![std::path::absolute(folder)?
        .to_string_lossy()
        .into_owned()])
}

pub struct Search {
    pub h: HWND,
    state: Box<State>,
    buffered: bool,
}
struct State {
    engine: worker::Engine,
    generation: Cell<usize>,
    rows: RefCell<Vec<index::Hit>>,
    pending: Cell<bool>,
    composing: Cell<bool>,
    recent: RefCell<Vec<String>>,
    lookup: RefCell<Option<explorer::Lookup>>,
    scope: RefCell<Option<worker::Scope>>,
    motion: Cell<Option<view::Motion>>,
    view: RefCell<view::View>,
}

impl Search {
    pub unsafe fn new(owner: HWND, folder: &str, cache: bool) -> io::Result<Self> {
        let roots = roots(folder)?;
        let cache = cache.then(cache_dir).transpose()?;
        InitCommonControls();
        let h = CreateDialogParamW(GetModuleHandleW(null()), 7 as _, owner, Some(dialog), 0);
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let engine = match worker::Engine::start(h as usize, roots, cache) {
            Ok(e) => e,
            Err(e) => {
                DestroyWindow(h);
                return Err(e);
            }
        };
        let state = Box::new(State {
            engine,
            generation: Cell::new(0),
            rows: RefCell::default(),
            pending: Cell::new(false),
            composing: Cell::new(false),
            recent: RefCell::default(),
            lookup: RefCell::default(),
            scope: RefCell::default(),
            motion: Cell::new(None),
            view: RefCell::new(view::View::new(h)),
        });
        SetWindowLongPtrW(h, GWLP_USERDATA, &*state as *const _ as _);
        SetWindowSubclass(GetDlgItem(h, 10), Some(view::input), 1, 0);
        state.setup(h);
        Ok(Self {
            h,
            state,
            buffered: BufferedPaintInit() >= 0,
        })
    }

    pub unsafe fn toggle(&self, theme: &str, target: HWND) {
        if IsWindowVisible(self.h) != 0 {
            self.state.hide(self.h);
            return;
        }
        if let Some(lookup) = explorer::start(target) {
            if SetTimer(self.h, explorer::LOOKUP_TIMER, 15, None) != 0 {
                self.state.lookup.replace(Some(lookup));
            }
        }
        self.state.set_theme(self.h, theme);
        self.state.place(self.h);
        self.state.request(self.h);
        self.state.enter(self.h);
        ShowWindow(self.h, SW_SHOW);
        SetForegroundWindow(self.h);
        SetFocus(GetDlgItem(self.h, 10));
    }

    pub unsafe fn update_theme(&self, theme: &str) {
        if IsWindowVisible(self.h) != 0 {
            self.state.set_theme(self.h, theme);
        }
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            self.state.stop_motion(self.h);
            self.state.cancel_lookup(self.h);
            SetWindowLongPtrW(self.h, GWLP_USERDATA, 0);
            DestroyWindow(self.h);
            if self.buffered {
                BufferedPaintUnInit();
            }
            render::release();
        }
    }
}

unsafe fn selected(h: HWND) -> isize {
    SendDlgItemMessageW(h, 11, LB_GETCURSEL, 0, 0)
}
unsafe fn select_row(h: HWND, row: usize) {
    SendDlgItemMessageW(h, 11, LB_SETCURSEL, row, 0);
}

impl State {
    unsafe fn query(h: HWND) -> String {
        let mut buf = [0; 512];
        let n = GetDlgItemTextW(h, 10, buf.as_mut_ptr(), 512);
        String::from_utf16_lossy(&buf[..n as usize])
    }

    unsafe fn history_action(&self, h: HWND, id: i32) {
        let edit = GetDlgItem(h, 10);
        SetFocus(edit);
        if id == CLEAR {
            self.recent.borrow_mut().clear();
            for i in RECENT {
                SetDlgItemTextW(h, i, w!(""));
            }
            self.layout(h);
        } else {
            let Some(query) = self
                .recent
                .borrow()
                .get((id - RECENT.start) as usize)
                .cloned()
            else {
                return;
            };
            let before = self.generation.get();
            SetWindowTextW(edit, wide(&query).as_ptr());
            SendMessageW(edit, EM_SETSEL, 0, -1);
            if self.generation.get() == before {
                self.request(h);
            }
        }
    }

    unsafe fn cancel_lookup(&self, h: HWND) {
        if self.lookup.take().is_some() {
            KillTimer(h, explorer::LOOKUP_TIMER);
        }
    }
    unsafe fn poll_folder(&self, h: HWND) {
        let Some(lookup) = self.lookup.take() else {
            return;
        };
        let path = if lookup.start.elapsed() >= Duration::from_millis(800) {
            None
        } else if lookup.job.is_finished() {
            lookup.job.join().ok().flatten()
        } else {
            self.lookup.replace(Some(lookup));
            return;
        };
        KillTimer(h, explorer::LOOKUP_TIMER);
        self.set_scope(h, path);
    }
    unsafe fn set_scope(&self, h: HWND, path: Option<String>) {
        let scope = path.and_then(|path| self.engine.scope(path));
        let caption = scope
            .as_ref()
            .map_or_else(String::new, |s| format!("{}，取消当前目录限制", s.path));
        self.scope.replace(scope);
        SetDlgItemTextW(h, SCOPE, wide(&caption).as_ptr());
        self.request(h);
        if GetWindowTextLengthW(GetDlgItem(h, 10)) != 0 {
            self.layout(h);
        }
    }
    unsafe fn hide(&self, h: HWND) {
        self.stop_motion(h);
        self.cancel_lookup(h);
        self.scope.take();
        SetDlgItemTextW(h, SCOPE, w!(""));
        let query = Self::query(h);
        let query = query.trim();
        if !self.composing.get() && !query.is_empty() {
            let mut terms = self.recent.borrow_mut();
            terms.retain(|term| !term.eq_ignore_ascii_case(query));
            terms.insert(0, query.into());
            terms.truncate(RECENT.len());
        }
        ShowWindow(h, SW_HIDE);
        self.composing.set(false);
        SetDlgItemTextW(h, 10, w!(""));
        self.generation.set(self.engine.request(None));
        self.pending.set(false);
        self.rows.borrow_mut().clear();
        SendDlgItemMessageW(h, 11, LB_RESETCONTENT, 0, 0);
        self.layout(h);
        render::release();
    }
    unsafe fn request(&self, h: HWND) {
        let query = Self::query(h);
        let empty = query.is_empty();
        let resolving = self.lookup.borrow().is_some();
        if !resolving {
            self.generation.set(
                self.engine
                    .request_in(Some(query), self.scope.borrow().as_ref()),
            );
        }
        // Keep the card steady between keystrokes, but never act on stale results.
        self.pending.set(true);
        if empty {
            self.rows.borrow_mut().clear();
            SendDlgItemMessageW(h, 11, LB_RESETCONTENT, 0, 0);
            self.layout(h);
        } else if GetWindowLongW(GetDlgItem(h, RECENT.start), GWL_STYLE) as u32 & WS_VISIBLE != 0 {
            self.layout(h);
        }
        SetDlgItemTextW(
            h,
            12,
            if resolving {
                w!("正在获取当前文件夹…")
            } else {
                w!("正在搜索…")
            },
        );
    }
    unsafe fn refresh(&self, h: HWND) {
        let mut hits = Vec::new();
        let (mut count, mut bytes, mut skipped) = (0, 0, 0);
        let (mut scanning, mut limited, mut offline, mut waiting) = (false, false, false, false);
        let (mut verifying, mut cache_error) = (false, false);
        let slot = self.scope.borrow().as_ref().map(|s| s.slot);
        for (i, r) in self
            .engine
            .shared
            .reports
            .lock()
            .unwrap()
            .iter()
            .enumerate()
        {
            if slot.is_some_and(|slot| slot != i) {
                continue;
            }
            if r.generation != self.generation.get() {
                waiting = true;
                continue;
            }
            hits.extend_from_slice(&r.hits);
            count += r.entries;
            bytes += r.bytes;
            skipped += r.skipped;
            scanning |= r.scanning;
            verifying |= r.scanning && r.restored;
            cache_error |= r.cache_error;
            limited |= r.limited;
            offline |= r.offline;
        }
        hits.sort_unstable();
        hits.truncate(index::LIMIT);
        if waiting && hits.is_empty() {
            return;
        }
        let phase = if waiting {
            "搜索中"
        } else if verifying {
            "校验缓存中"
        } else if scanning {
            "索引中"
        } else {
            "已索引"
        };
        let mut status = String::new();
        if limited {
            status += "达到内存上限，请缩小范围  ·  ";
        }
        if offline {
            status += "部分目录无法监听  ·  ";
        }
        if cache_error {
            status += "缓存保存失败  ·  ";
        }
        status += &format!("{phase} {count} 项");
        if skipped > 0 {
            status += &format!("  ·  跳过 {skipped} 项");
        }
        status += &format!("   ·   {:.1} MiB", bytes as f64 / 1048576.);
        self.view
            .borrow()
            .warning
            .set(limited || offline || cache_error || skipped > 0);
        SetDlgItemTextW(h, 12, wide(&status).as_ptr());
        let new_query = self.pending.replace(false);
        if *self.rows.borrow() == hits {
            if new_query && hits.is_empty() {
                self.layout(h);
            } else if new_query {
                select_row(h, 0);
                InvalidateRect(GetDlgItem(h, 11), null(), 0);
            }
            InvalidateRect(h, null(), 0);
            return;
        }
        let selected = self
            .rows
            .borrow()
            .get(selected(h) as usize)
            .filter(|_| !new_query)
            .and_then(|p| hits.iter().position(|s| s.path == p.path))
            .unwrap_or(0);
        let resize = self.rows.borrow().len().min(view::MAX_ROWS as usize)
            != hits.len().min(view::MAX_ROWS as usize);
        let list = GetDlgItem(h, 11);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for (i, hit) in hits.iter().enumerate() {
            if SendMessageW(list, LB_ADDSTRING, 0, wide(&hit.path).as_ptr() as isize) != i as isize
            {
                SendMessageW(list, LB_RESETCONTENT, 0, 0);
                SendMessageW(list, WM_SETREDRAW, 1, 0);
                self.rows.borrow_mut().clear();
                self.layout(h);
                self.view.borrow().warning.set(true);
                SetDlgItemTextW(h, 12, w!("无法显示搜索结果，请重试"));
                return;
            }
        }
        *self.rows.borrow_mut() = hits;
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        if resize {
            self.layout(h);
        } else {
            InvalidateRect(h, null(), 0);
        }
        if !self.rows.borrow().is_empty() {
            select_row(h, selected);
        }
        InvalidateRect(list, null(), 1);
    }
    unsafe fn action(&self, h: HWND, cmd: i32) {
        if self.pending.get() {
            return;
        }
        let Some(path) = self
            .rows
            .borrow()
            .get(selected(h) as usize)
            .map(|hit| hit.path.clone())
        else {
            return;
        };
        if cmd == 13 {
            if !bitmap::text(h, &path) {
                return warn("复制路径失败。");
            }
        } else {
            let target = if cmd == 14 {
                Path::new(&path)
                    .parent()
                    .and_then(Path::to_str)
                    .unwrap_or(&path)
            } else {
                &path
            };
            if ShellExecuteW(
                h,
                w!("open"),
                wide(target).as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize
                <= 32
            {
                return warn("无法打开搜索结果，请检查文件是否存在及访问权限。");
            }
        }
        self.hide(h);
    }
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowTextW(h, w!("快捷搜索 · DeskQube"));
        SetDialogDpiChangeBehavior(h, DDC_DISABLE_ALL, DDC_DISABLE_ALL);
        SendDlgItemMessageW(h, 10, EM_SETLIMITTEXT, 511, 0);
        SendDlgItemMessageW(h, 10, EM_SETCUEBANNER, 1, w!("搜索文件或文件夹") as isize);
        return 1;
    }
    let Some(state) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return 0;
    };
    match msg {
        READY
            if w == state.generation.get()
                && state.lookup.borrow().is_none()
                && IsWindowVisible(h) != 0 =>
        {
            state.refresh(h)
        }
        WM_CLOSE => state.hide(h),
        WM_ERASEBKGND => return 1,
        WM_PAINT | WM_PRINTCLIENT => state.paint(h, msg, w),
        WM_DRAWITEM if l != 0 => state.draw(&*(l as *const DRAWITEMSTRUCT)),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return state
                .view
                .borrow()
                .control_color(w as HDC, GetDlgCtrlID(l as HWND));
        }
        WM_TIMER if w == view::TRANSITION => state.step(h, false),
        WM_TIMER if w == explorer::LOOKUP_TIMER => state.poll_folder(h),
        WM_ENTERSIZEMOVE => state.step(h, true),
        WM_DPICHANGED => {
            state.stop_motion(h);
            state.setup(h);
        }
        WM_SETTINGCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            state.stop_motion(h);
            let mode = state.view.borrow().mode();
            state.set_theme(h, mode);
            state.layout(h);
        }
        WM_DISPLAYCHANGE => state.layout(h),
        WM_LBUTTONDOWN => {
            ReleaseCapture();
            SendMessageW(
                h,
                WM_NCLBUTTONDOWN,
                HTCAPTION as usize,
                GetMessagePos() as isize,
            );
        }
        WM_COMMAND => match (w & 65535) as i32 {
            10 if w >> 16 == EN_CHANGE as usize && IsWindowVisible(h) != 0 => state.request(h),
            11 if w >> 16 == LBN_DBLCLK as usize => state.action(h, IDOK),
            SCOPE if w >> 16 == BN_CLICKED as usize => {
                SetFocus(GetDlgItem(h, 10));
                state.set_scope(h, None);
            }
            id if (RECENT.contains(&id) || id == CLEAR) && w >> 16 == BN_CLICKED as usize => {
                state.history_action(h, id)
            }
            IDCANCEL => state.hide(h),
            id @ (IDOK | 13 | 14) => state.action(h, id),
            _ => return 0,
        },
        _ => return 0,
    }
    1
}
pub unsafe fn translate(h: HWND, m: &MSG) -> bool {
    if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let key = m.wParam as u16;
        let input = m.hwnd == GetDlgItem(h, 10);
        if input
            && (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State)
                .as_ref()
                .is_some_and(|s| s.composing.get())
        {
            return false;
        }
        if let Some(keys::Cmd::Search(id)) = keys::command(keys::Scope::Search, key) {
            if m.lParam & (1 << 30) == 0 {
                SendMessageW(h, WM_COMMAND, id as usize, 0);
            }
            return true;
        }
        if m.message == WM_SYSKEYDOWN {
            return IsDialogMessageW(h, m) != 0;
        }
        let command = match key {
            VK_ESCAPE => IDCANCEL,
            VK_RETURN if keys::chord(key) != VK_RETURN as u32 => return true,
            VK_RETURN if input || m.hwnd == GetDlgItem(h, 11) => IDOK,
            VK_RETURN => GetDlgCtrlID(m.hwnd),
            VK_UP | VK_DOWN if input => {
                let count = SendDlgItemMessageW(h, 11, LB_GETCOUNT, 0, 0);
                if count == 0 && IsWindowVisible(GetDlgItem(h, RECENT.start)) != 0 {
                    SetFocus(GetDlgItem(h, RECENT.start));
                }
                if count > 0 {
                    let delta = if key == VK_UP { -1 } else { 1 };
                    select_row(h, (selected(h) + delta).clamp(0, count - 1) as usize);
                }
                return true;
            }
            _ => return IsDialogMessageW(h, m) != 0,
        };
        if matches!(command, IDOK | IDCANCEL | 13 | 14 | CLEAR | SCOPE) || RECENT.contains(&command)
        {
            SendMessageW(h, WM_COMMAND, command as usize, 0);
            return true;
        }
    }
    IsDialogMessageW(h, m) != 0
}
#[cfg(test)]
mod tests;
