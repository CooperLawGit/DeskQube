use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::*,
    UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
};

const WIDTH: i32 = 680;
const HEADER: i32 = 64;
const ROW: i32 = 52;
const FOOT: i32 = 46;
pub(super) const MAX_ROWS: i32 = 7;
pub(super) const TRANSITION: usize = 61;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    pub start: Instant,
    pub from_y: i32,
    pub to_y: i32,
    pub from_h: i32,
    pub to_h: i32,
}

impl Motion {
    pub fn at(self, now: Instant) -> (i32, i32, bool) {
        let t = (now.duration_since(self.start).as_secs_f32() / 0.12).min(1.);
        let ease = |a: i32, b: i32| b + ((a - b) as f32 * (1. - t).powi(3)).round() as i32;
        (
            ease(self.from_y, self.to_y),
            ease(self.from_h, self.to_h),
            t >= 1.,
        )
    }
}

unsafe fn backdrop(h: HWND) -> bool {
    let mut hc: HIGHCONTRASTW = zeroed();
    hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    let mut enabled = 0;
    let allow = DwmIsCompositionEnabled(&mut enabled) >= 0
        && enabled != 0
        && SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&mut hc as *mut HIGHCONTRASTW).cast(),
            0,
        ) != 0
        && hc.dwFlags & HCF_HIGHCONTRASTON == 0
        && !panel::preference_is_zero(w!("EnableTransparency"));
    let set = |kind: i32| {
        DwmSetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&kind as *const i32).cast(),
            4,
        ) >= 0
    };
    let frame = |n| {
        DwmExtendFrameIntoClientArea(
            h,
            &MARGINS {
                cxLeftWidth: n,
                cxRightWidth: n,
                cyTopHeight: n,
                cyBottomHeight: n,
            },
        ) >= 0
    };
    if allow && set(DWMSBT_TRANSIENTWINDOW) && frame(-1) {
        SetWindowRgn(h, null_mut(), 1);
        return true;
    }
    set(DWMSBT_NONE);
    frame(0);
    false
}

// The compositor expects premultiplied BGRA. GDI leaves the alpha byte undefined.
unsafe fn surface(dc: HDC, rect: RECT, glass: bool, background: u32, paint: impl FnOnce(HDC)) {
    if !glass {
        return paint(dc);
    }
    let mut buffer = null_mut();
    let params = BP_PAINTPARAMS {
        cbSize: size_of::<BP_PAINTPARAMS>() as u32,
        dwFlags: BPPF_NOCLIP,
        prcExclude: null(),
        pBlendFunction: null(),
    };
    let handle = BeginBufferedPaint(dc, &rect, BPBF_TOPDOWNDIB, &params, &mut buffer);
    if handle == 0 {
        return paint(dc);
    }
    let mut pixels = null_mut();
    let mut stride = 0;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    paint(buffer);
    if GetBufferedPaintBits(handle, &mut pixels, &mut stride) >= 0
        && stride >= width
        && width > 0
        && height > 0
        && !pixels.is_null()
    {
        GdiFlush();
        let key = background.swap_bytes() >> 8;
        let tint = 0x99000000
            | ((((key & 0xff00ff) * 153) >> 8) & 0xff00ff)
            | ((((key & 0xff00) * 153) >> 8) & 0xff00);
        for y in 0..height {
            let row = std::slice::from_raw_parts_mut(
                pixels.cast::<u32>().add(y as usize * stride as usize),
                width as usize,
            );
            for pixel in row {
                *pixel = if *pixel & 0xffffff == key {
                    tint
                } else {
                    *pixel | 0xff000000
                };
            }
        }
    } else {
        BufferedPaintSetAlpha(handle, null(), 255);
    }
    EndBufferedPaint(handle, 1);
}

#[test]
fn glass_blends_only_the_background_and_respects_clipping() {
    unsafe {
        let bmp = Bitmap::from_pixels(128, &[0xff223344; 128 * 48]).unwrap();
        let saved = SaveDC(bmp.dc);
        let r = area(8, 10, 90, 32);
        IntersectClipRect(bmp.dc, 18, 22, 90, 35);
        surface(bmp.dc, r, true, 0x302010, |dc| {
            render::batch(dc, r, Some(0x302010), || {
                panel::block(dc, area(40, 18, 20, 16), 0x00ff00, 0x00ff00, 4);
            });
        });
        RestoreDC(bmp.dc, saved);
        let data = bmp.pixels().unwrap();
        assert_eq!(data[25 * 128 + 50], 0xff00ff00);
        assert_eq!(data[25 * 128 + 32] >> 24, 153);
        assert_eq!(data[16 * 128 + 32], 0xff223344);
    }
}

pub(super) struct View {
    pub system: bool,
    pub warning: Cell<bool>,
    dark: bool,
    glass: bool,
    dpi: i32,
    input: HFONT,
    name: HFONT,
    small: HFONT,
    icon: HFONT,
    symbol: HFONT,
}

impl Drop for View {
    fn drop(&mut self) {
        for font in [self.input, self.name, self.small, self.icon, self.symbol] {
            unsafe {
                DeleteObject(font);
            }
        }
    }
}

fn area(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

unsafe fn work_area(monitor: HMONITOR) -> RECT {
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) != 0 {
        info.rcWork
    } else {
        area(
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
        )
    }
}

unsafe fn label(dc: HDC, font: HFONT, color: u32, rect: RECT, s: &str, align: u32) {
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    render::text(
        dc,
        s,
        rect,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
    );
    SelectObject(dc, old);
}

impl View {
    pub(super) fn mode(&self) -> &'static str {
        if self.system {
            "system"
        } else if self.dark {
            "dark"
        } else {
            "light"
        }
    }
    pub(super) unsafe fn new(h: HWND) -> Self {
        Self {
            system: true,
            warning: Cell::new(false),
            dark: panel::dark("system"),
            glass: false,
            dpi: GetDpiForWindow(h) as i32,
            input: panel::font(h, 21, 400, false),
            name: panel::font(h, 16, 500, false),
            small: panel::font(h, 13, 400, false),
            icon: panel::font(h, 21, 400, true),
            symbol: panel::font(h, 15, 400, true),
        }
    }

    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
    fn color(&self, light: u32, dark: u32) -> u32 {
        if self.dark {
            dark
        } else {
            light
        }
    }
    fn bg(&self) -> u32 {
        self.color(0xfefcfb, 0x1c1b19)
    }
    fn text(&self) -> u32 {
        self.color(0x31251b, 0xf8f6f4)
    }
    fn dim(&self) -> u32 {
        self.color(0x766352, 0xb7afa7)
    }
    fn accent(&self) -> u32 {
        self.color(0xc46308, 0xffba65)
    }
    fn tint(&self) -> u32 {
        self.color(0xfbeede, 0x38322d)
    }
    fn line(&self) -> u32 {
        self.color(0xf0e7df, 0x393633)
    }

    pub(super) unsafe fn control_color(&self, dc: HDC, id: i32) -> isize {
        SetBkColor(dc, self.bg());
        SetTextColor(dc, if id == 12 { self.dim() } else { self.text() });
        SetDCBrushColor(dc, self.bg());
        GetStockObject(DC_BRUSH) as isize
    }
}

// Windows uses fixed grey cue text even on dark backgrounds. Leave IME and editing to the control.
pub(super) unsafe extern "system" fn input(
    c: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(c, Some(input), 1);
        return DefSubclassProc(c, msg, w, l);
    }
    let state = GetWindowLongPtrW(GetParent(c), GWLP_USERDATA) as *const State;
    if let Some(state) = state.as_ref() {
        match msg {
            WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION => {
                state.composing.set(msg == WM_IME_STARTCOMPOSITION);
                InvalidateRect(c, null(), 1);
            }
            WM_PAINT | WM_PRINTCLIENT
                if (!state.composing.get() && GetWindowTextLengthW(c) == 0)
                    || (msg == WM_PAINT && state.view.borrow().glass) =>
            {
                let mut ps = zeroed();
                let dc = if msg == WM_PAINT {
                    BeginPaint(c, &mut ps)
                } else {
                    w as HDC
                };
                let mut r = zeroed();
                GetClientRect(c, &mut r);
                let v = state.view.borrow();
                surface(dc, r, v.glass && msg == WM_PAINT, v.bg(), |dc| {
                    SetDCBrushColor(dc, v.bg());
                    FillRect(dc, &r, GetStockObject(DC_BRUSH));
                    if state.composing.get() || GetWindowTextLengthW(c) > 0 {
                        DefSubclassProc(c, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize);
                    } else {
                        r.left += v.px(2);
                        label(dc, v.input, v.dim(), r, "搜索文件或文件夹", DT_END_ELLIPSIS);
                    }
                });
                if msg == WM_PAINT {
                    EndPaint(c, &ps);
                }
                return 0;
            }
            _ => (),
        }
    }
    DefSubclassProc(c, msg, w, l)
}

impl State {
    pub(super) unsafe fn stop_motion(&self, h: HWND) {
        if self.motion.take().is_some() {
            KillTimer(h, TRANSITION);
        }
    }

    unsafe fn move_frame(&self, h: HWND, x: i32, y: i32, width: i32, height: i32) {
        SetWindowPos(
            h,
            null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        self.update_region(h, width, height);
    }

    unsafe fn update_region(&self, h: HWND, width: i32, height: i32) {
        let v = self.view.borrow();
        if !v.glass {
            let radius = v.px(26);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, radius, radius);
            if !region.is_null() && SetWindowRgn(h, region, 1) == 0 {
                DeleteObject(region);
            }
        }
    }

    pub(super) unsafe fn step(&self, h: HWND, finish: bool) {
        if let Some(m) = self.motion.get() {
            let (y, height, done) = if finish {
                (m.to_y, m.to_h, true)
            } else {
                m.at(Instant::now())
            };
            let Area(x, top, width, old) = rect(h);
            if done {
                self.stop_motion(h);
            }
            if y != top || height != old {
                self.move_frame(h, x, y, width, height);
                if old != height {
                    InvalidateRect(h, null(), 0);
                }
            }
        }
    }

    unsafe fn animate(&self, h: HWND, motion: Motion) -> bool {
        if animations_enabled() && SetTimer(h, TRANSITION, 15, None) != 0 {
            self.motion.set(Some(motion));
            return true;
        }
        self.stop_motion(h);
        false
    }

    pub(super) unsafe fn enter(&self, h: HWND) {
        let Area(x, y, w, height) = rect(h);
        let from_y = y + self.view.borrow().px(12);
        if self.animate(
            h,
            Motion {
                start: Instant::now(),
                from_y,
                to_y: y,
                from_h: height,
                to_h: height,
            },
        ) {
            self.move_frame(h, x, from_y, w, height);
        }
    }
    pub(super) unsafe fn setup(&self, h: HWND) {
        let old = if self.view.borrow().dpi != GetDpiForWindow(h) as i32 {
            let mut v = View::new(h);
            v.dark = self.view.borrow().dark;
            v.system = self.view.borrow().system;
            v.glass = self.view.borrow().glass;
            v.warning.set(self.view.borrow().warning.get());
            Some(self.view.replace(v))
        } else {
            None
        };
        let v = self.view.borrow();
        for (id, font) in [(10, v.input), (11, v.name), (12, v.small)] {
            SendDlgItemMessageW(h, id, WM_SETFONT, font as usize, 0);
        }
        drop(old);
        SendDlgItemMessageW(h, 10, EM_SETMARGINS, 3, 0);
        SendDlgItemMessageW(h, 11, LB_SETITEMHEIGHT, 0, v.px(ROW) as isize);
        drop(v);
        self.layout(h);
    }

    pub(super) unsafe fn set_theme(&self, h: HWND, mode: &str) {
        let dark = panel::dark(mode);
        panel::title(h, dark);
        let glass = backdrop(h);
        let restore = self.view.borrow().glass && !glass;
        {
            let mut v = self.view.borrow_mut();
            v.dark = dark;
            v.glass = glass;
            v.system = mode == "system";
        }
        if restore {
            let Area(_, _, width, height) = rect(h);
            self.update_region(h, width, height);
        }
        let theme = if dark {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        SetWindowTheme(GetDlgItem(h, 11), theme, null());
        SetWindowTheme(GetDlgItem(h, 10), theme, null());
        RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }

    pub(super) unsafe fn place(&self, h: HWND) {
        let mut pt = zeroed();
        GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let work = work_area(monitor);
        let mid = (work.left + work.right) / 2;
        let top = work.top + (work.bottom - work.top) / 5;
        if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != monitor {
            SetWindowPos(
                h,
                null_mut(),
                mid,
                top,
                0,
                0,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
            );
        }
        self.layout(h);
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        let x = mid - (r.right - r.left) / 2;
        let y = top.min(work.bottom - (r.bottom - r.top));
        SetWindowPos(
            h,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
        );
    }

    pub(super) unsafe fn layout(&self, h: HWND) {
        let dpi = self.view.borrow().dpi;
        let p = |n: i32| (n * dpi + 48) / 96;
        let count = self.rows.borrow().len() as i32;
        let has = count > 0;
        let query = GetWindowTextLengthW(GetDlgItem(h, 10)) > 0;
        let history = !query && !self.recent.borrow().is_empty();
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        let work = work_area(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST));
        let width = p(WIDTH).min((work.right - work.left - p(24)).max(1));
        let room = ((work.bottom - work.top - p(HEADER + FOOT + 36)) / p(ROW)).clamp(1, MAX_ROWS);
        let list_height = count.min(room) * p(ROW);
        let footer = p(HEADER)
            + if has {
                list_height + p(16)
            } else if query || history {
                p(ROW)
            } else {
                0
            };
        let height = footer + p(FOOT);
        let y = self
            .motion
            .get()
            .map_or(r.top, |m| m.to_y)
            .clamp(work.top, (work.bottom - height).max(work.top));
        let x = r.left.clamp(work.left, (work.right - width).max(work.left));
        let old = r.bottom - r.top;
        let targeting = self
            .motion
            .get()
            .is_some_and(|m| m.to_h == height && m.to_y == y);
        if r.right - r.left != width
            || r.left != x
            || (!targeting && (old != height || r.top != y || self.motion.get().is_some()))
        {
            let tween = Motion {
                start: Instant::now(),
                from_y: r.top,
                to_y: y,
                from_h: old,
                to_h: height,
            };
            if r.right - r.left != width
                || r.left != x
                || IsWindowVisible(h) == 0
                || !self.animate(h, tween)
            {
                self.stop_motion(h);
                self.move_frame(h, x, y, width, height);
            }
        }
        let place = |id, x, y, w: i32, height| {
            MoveWindow(GetDlgItem(h, id), x, y, w.max(1), height, 0);
        };
        let right = width - p(18);
        place(IDCANCEL, right - p(40), p(20), p(40), p(24));
        place(
            10,
            p(57),
            p(17),
            width - p(if has { 212 } else { 131 }),
            p(30),
        );
        place(11, p(8), p(HEADER + 8), width - p(16), list_height);
        let recent_len = self.recent.borrow().len();
        let mut left = p(50);
        for id in RECENT {
            let i = (id - RECENT.start) as usize;
            let show = history && i < recent_len;
            if show {
                let w = ((width - p(76) - left) / (recent_len - i) as i32 - p(6)).min(p(170));
                let caption = wide(&self.recent.borrow()[i]);
                SetDlgItemTextW(h, id, caption.as_ptr());
                place(id, left, p(HEADER + 11), w, p(30));
                left += w + p(6);
            }
            ShowWindow(GetDlgItem(h, id), if show { SW_SHOWNA } else { SW_HIDE });
        }
        place(CLEAR, width - p(72), p(HEADER + 11), p(56), p(30));
        ShowWindow(
            GetDlgItem(h, CLEAR),
            if history { SW_SHOWNA } else { SW_HIDE },
        );
        let scoped = self.scope.borrow().is_some();
        let available = width - p(if has { 351 } else { 270 });
        place(12, p(32), footer + p(6), available, p(FOOT - 12));
        place(SCOPE, p(32), footer + p(8), available, p(30));
        ShowWindow(
            GetDlgItem(h, SCOPE),
            if scoped { SW_SHOWNA } else { SW_HIDE },
        );
        ShowWindow(GetDlgItem(h, 12), if scoped { SW_HIDE } else { SW_SHOWNA });
        let y = footer + p(8);
        place(13, right - p(292), y, p(92), p(30));
        place(14, right - p(198), y, p(116), p(30));
        place(IDOK, right - p(74), y, p(74), p(30));
        for id in [11, 13, 14, IDOK] {
            ShowWindow(GetDlgItem(h, id), if has { SW_SHOWNA } else { SW_HIDE });
        }
        RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }

    pub(super) unsafe fn paint(&self, h: HWND, msg: u32, w: usize) {
        let mut ps = zeroed();
        let dc = if msg == WM_PAINT {
            BeginPaint(h, &mut ps)
        } else {
            w as HDC
        };
        let mut rc = zeroed();
        GetClientRect(h, &mut rc);
        let v = self.view.borrow();
        let p = |n| v.px(n);
        let width = rc.right;
        let foot = self.motion.get().map_or(rc.bottom, |m| m.to_h) - p(FOOT);
        let count = self.rows.borrow().len();
        surface(dc, rc, v.glass && msg == WM_PAINT, v.bg(), |dc| {
            render::batch(dc, rc, Some(v.bg()), || {
                panel::block(dc, rc, v.bg(), v.color(0xdbccbe, 0x54504d), p(26));
                label(
                    dc,
                    v.icon,
                    v.accent(),
                    area(p(18), 0, p(30), p(HEADER)),
                    "\u{e721}",
                    DT_CENTER,
                );
                let line = |y| {
                    panel::block(dc, area(p(16), y, width - p(32), 1), v.line(), v.line(), 0);
                };
                line(p(HEADER));
                if foot > p(HEADER) {
                    line(foot);
                }
                let dot = if v.warning.get() {
                    v.color(0x1365ba, 0x5dafff)
                } else if self.pending.get() {
                    v.accent()
                } else {
                    v.color(0x608b16, 0x96d570)
                };
                panel::block(dc, area(p(18), foot + p(20), p(7), p(7)), dot, dot, p(7));
                if count == 0 {
                    if foot > p(HEADER) && GetWindowTextLengthW(GetDlgItem(h, 10)) == 0 {
                        label(
                            dc,
                            v.symbol,
                            v.dim(),
                            area(p(17), p(HEADER), p(25), p(ROW)),
                            "\u{e81c}",
                            DT_CENTER,
                        );
                    } else if foot > p(HEADER) {
                        let hint = if self.pending.get() {
                            "正在搜索…"
                        } else {
                            "没有匹配的文件或文件夹"
                        };
                        label(
                            dc,
                            v.name,
                            v.dim(),
                            area(0, p(HEADER), width, foot - p(HEADER)),
                            hint,
                            DT_CENTER,
                        );
                    }
                    label(
                        dc,
                        v.small,
                        v.dim(),
                        area(width - p(246), foot, p(224), p(FOOT)),
                        "支持中文、全拼和拼音首字母",
                        DT_RIGHT,
                    );
                } else {
                    let total = if count == index::LIMIT {
                        format!("前 {count} 项")
                    } else {
                        format!("{count} 项")
                    };
                    label(
                        dc,
                        v.small,
                        v.dim(),
                        area(width - p(149), 0, p(75), p(HEADER)),
                        &total,
                        DT_RIGHT,
                    );
                }
            });
        });
        if msg == WM_PAINT {
            EndPaint(h, &ps);
        }
    }

    pub(super) unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        let v = self.view.borrow();
        let dc = item.hDC;
        let r = item.rcItem;
        let selected = item.itemState & ODS_SELECTED != 0;
        let p = |n| v.px(n);
        surface(
            dc,
            r,
            v.glass && IsWindowVisible(item.hwndItem) != 0,
            v.bg(),
            |dc| {
                render::batch(dc, r, Some(v.bg()), || {
                    if item.CtlID == 12 {
                        let mut buf = [0; 256];
                        let len = GetWindowTextW(item.hwndItem, buf.as_mut_ptr(), 256);
                        label(
                            dc,
                            v.small,
                            v.dim(),
                            r,
                            &String::from_utf16_lossy(&buf[..len as usize]),
                            DT_END_ELLIPSIS,
                        );
                        return;
                    }
                    if item.CtlID == 11 {
                        let rows = self.rows.borrow();
                        let Some(hit) = rows.get(item.itemID as usize) else {
                            return;
                        };
                        let (dir, name) = hit.path.rsplit_once('\\').unwrap_or(("", &hit.path));
                        let dir = if dir.ends_with(':') {
                            &hit.path[..dir.len() + 1]
                        } else {
                            dir
                        };
                        if selected {
                            let bg = RECT {
                                top: r.top + p(2),
                                bottom: r.bottom - p(2),
                                ..r
                            };
                            panel::block(dc, bg, v.tint(), v.tint(), p(18));
                            panel::block(
                                dc,
                                area(p(4), r.top + p(16), p(3), p(20)),
                                v.accent(),
                                v.accent(),
                                p(3),
                            );
                        }
                        let (glyph, color) = v.file_icon(name, hit.folder);
                        label(
                            dc,
                            v.icon,
                            color,
                            area(p(15), r.top, p(30), p(ROW)),
                            glyph,
                            DT_CENTER,
                        );
                        let right = r.right - p(16);
                        let left = p(57);
                        let query = Self::query(GetParent(item.hwndItem));
                        let ranges = index::highlights(name, &query);
                        let old = SelectObject(dc, v.name);
                        SetTextColor(dc, v.text());
                        let title = wide(name);
                        render::highlighted(
                            dc,
                            &title[..title.len() - 1],
                            area(left, r.top + p(5), right - left, p(22)),
                            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                            &ranges,
                            v.accent(),
                        );
                        SelectObject(dc, old);
                        label(
                            dc,
                            v.small,
                            v.dim(),
                            area(left, r.top + p(27), right - left, p(19)),
                            dir,
                            DT_PATH_ELLIPSIS,
                        );
                        return;
                    }
                    let id = item.CtlID as i32;
                    let focus = item.itemState & ODS_FOCUS != 0;
                    if id == SCOPE {
                        let scope = self.scope.borrow();
                        let Some(scope) = scope.as_ref() else { return };
                        panel::block(
                            dc,
                            r,
                            v.tint(),
                            if focus || selected {
                                v.accent()
                            } else {
                                v.tint()
                            },
                            p(14),
                        );
                        label(
                            dc,
                            v.symbol,
                            v.accent(),
                            area(p(6), 0, p(24), r.bottom),
                            "\u{ed25}",
                            DT_CENTER,
                        );
                        label(
                            dc,
                            v.small,
                            v.text(),
                            area(p(35), 0, r.right - p(66), r.bottom),
                            &scope.path,
                            DT_PATH_ELLIPSIS,
                        );
                        label(
                            dc,
                            v.symbol,
                            v.dim(),
                            area(r.right - p(29), 0, p(24), r.bottom),
                            "\u{e711}",
                            DT_CENTER,
                        );
                        return;
                    }
                    if RECENT.contains(&id) || id == CLEAR {
                        let terms = self.recent.borrow();
                        let text = if id == CLEAR {
                            "清空"
                        } else {
                            let Some(query) = terms.get((id - RECENT.start) as usize) else {
                                return;
                            };
                            query
                        };
                        let bg = if selected || focus {
                            v.tint()
                        } else if id == CLEAR {
                            v.bg()
                        } else {
                            v.color(0xf6f1eb, 0x2e2b28)
                        };
                        panel::block(dc, r, bg, if focus { v.accent() } else { bg }, p(18));
                        let mut bounds = r;
                        InflateRect(&mut bounds, -p(7), 0);
                        label(
                            dc,
                            v.small,
                            if id == CLEAR { v.accent() } else { v.text() },
                            bounds,
                            text,
                            DT_CENTER | DT_END_ELLIPSIS,
                        );
                        return;
                    }
                    let bg = if selected {
                        v.tint()
                    } else if id == IDOK {
                        v.accent()
                    } else if id == IDCANCEL || focus {
                        v.line()
                    } else {
                        v.bg()
                    };
                    let fg = if selected {
                        v.accent()
                    } else if id == IDOK {
                        v.bg()
                    } else if id == IDCANCEL {
                        v.dim()
                    } else {
                        v.text()
                    };
                    let mut face = r;
                    if id == IDCANCEL {
                        InflateRect(&mut face, -p(5), -p(4));
                    }
                    panel::block(
                        dc,
                        face,
                        bg,
                        if focus { v.accent() } else { bg },
                        p(if id == IDCANCEL { 7 } else { 12 }),
                    );
                    let (glyph, text) = match id {
                        13 => ("\u{e8c8}", keys::Cmd::Search(13).title()),
                        14 => ("\u{ed25}", keys::Cmd::Search(14).title()),
                        IDOK => ("\u{e751}", "打开"),
                        _ => ("", "Esc"),
                    };
                    let mut title = r;
                    if !glyph.is_empty() {
                        label(
                            dc,
                            v.symbol,
                            fg,
                            RECT {
                                left: p(8),
                                right: p(27),
                                ..r
                            },
                            glyph,
                            DT_CENTER,
                        );
                        title.left += p(23);
                    }
                    label(dc, v.small, fg, title, text, DT_CENTER);
                });
            },
        );
    }
}

impl View {
    // Use the indexed type and built-in glyphs. No shell extension or disk access while painting.
    fn file_icon(&self, name: &str, folder: bool) -> (&'static str, u32) {
        if folder {
            return ("\u{ed25}", self.color(0x0086ce, 0x51caff));
        }
        let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        match ext.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => {
                ("\u{eb9f}", self.color(0xc65086, 0xffa9cf))
            }
            "csv" | "xls" | "xlsx" => ("\u{e80a}", self.color(0x548113, 0xa8d477)),
            "rs" | "js" | "lua" | "cs" | "json" | "py" | "xml" | "html" | "toml" => {
                ("\u{e943}", self.color(0x927400, 0xd8d364))
            }
            "pdf" => ("\u{ea90}", self.color(0x3648c9, 0x878dff)),
            "mp4" | "mkv" | "avi" | "mov" => ("\u{e714}", self.accent()),
            "exe" | "lnk" => ("\u{e71d}", self.accent()),
            _ => ("\u{e7c3}", self.accent()),
        }
    }
}
