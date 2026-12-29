use super::*;
pub(crate) mod gestures;
use gestures::Stroke;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
#[derive(Default)]
struct Gesture {
    key: u32,
    gestures: bool,
    stroke: Option<Stroke>,
    done: Option<Stroke>,
    tip: Option<gestures::Tip>,
    drawing: bool,
    last_event: u32,
    start: Point,
    end: Point,
    fade: Option<Instant>,
    frame: HWND,
    owner: HWND,
    hook: HHOOK,
    dirty: bool,
    color: u32,
}
thread_local! {static GESTURE:RefCell<Gesture>=RefCell::default();}
fn distance(a: Point, b: Point) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}
impl Gesture {
    fn refresh(&mut self) {
        if !self.dirty {
            self.dirty = true;
            unsafe { PostMessageW(self.owner, REFRESH, 0, 0) };
        }
    }
    fn finish(&mut self, p: Point) {
        self.drawing = false;
        self.end = p;
        self.fade = Some(Instant::now());
        self.refresh();
    }
    fn side(&self) -> bool {
        matches!(self.key & 255, 5 | 6)
    }
    fn needs_hook(&self) -> bool {
        self.side() || self.gestures
    }
    unsafe fn begin(&mut self, p: Point, time: u32) -> bool {
        let down = |v: u16| GetAsyncKeyState(v as i32) < 0;
        let mods = down(VK_SHIFT) as u32
            | ((down(VK_CONTROL) as u32) << 1)
            | ((down(VK_MENU) as u32) << 2);
        if mods != self.key >> 16
            || [VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .into_iter()
                .any(down)
            || SetTimer(self.owner, 3, 16, Some(tick)) == 0
        {
            return false;
        }
        memory::cancel_tap();
        self.tip = None;
        self.drawing = true;
        self.last_event = time;
        self.start = p;
        self.end = p;
        self.color = next_color(self.color);
        self.fade = None;
        self.refresh();
        true
    }
    unsafe fn right_button(&mut self, m: u32, p: Point, time: u32) -> bool {
        if m == WM_RBUTTONDOWN {
            self.stroke = None;
            if self.drawing || !gestures::unmodified() {
                return false;
            }
            let target = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(target, &mut pid);
            if pid == 0
                || pid == std::process::id()
                || GetAncestor(WindowFromPoint(POINT { x: p.0, y: p.1 }), GA_ROOT) != target
            {
                return false;
            }
            self.stroke = APP.with(|app| {
                let app = app.try_borrow().ok()?;
                let app = app.as_ref().filter(|a| a.can_draw())?;
                if SetTimer(self.owner, 3, 16, Some(tick)) == 0 {
                    return None;
                }
                Some(Stroke::new(p, time, target, &app.cfg.0["MouseGesture"]))
            });
            if self.stroke.is_some() {
                self.tip = None;
                self.fade = None;
                self.start = p;
                self.end = p;
                self.dirty = true;
                return true;
            }
        } else if let Some(s) = &mut self.stroke {
            match m {
                WM_RBUTTONUP => {
                    let mut s = self.stroke.take().unwrap();
                    s.update(p, time);
                    self.dirty = false;
                    self.refresh();
                    if s.target == GetForegroundWindow()
                        && gestures::unmodified()
                        && APP.with(|a| {
                            a.try_borrow()
                                .is_ok_and(|a| a.as_ref().is_some_and(App::can_draw))
                        })
                    {
                        if s.click() {
                            gestures::click("right");
                        } else if !s.cancelled
                            && PostMessageW(self.owner, gestures::DONE, 0, 0) != 0
                        {
                            self.done = Some(s);
                        }
                    }
                    return true;
                }
                WM_MOUSEMOVE => s.update(p, time),
                WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL => s.cancelled = true,
                _ => (),
            }
            self.dirty = true;
        }
        false
    }
    unsafe fn event(&mut self, m: u32, side: u16, p: Point, time: u32) -> bool {
        if m == WM_MOUSEMOVE {
            if self.drawing && self.end != p {
                self.end = p;
                self.last_event = time;
                self.refresh();
            }
            return false;
        }
        if !matches!(m, WM_XBUTTONDOWN | WM_XBUTTONUP)
            || !self.side()
            || side as u32 + 4 != self.key & 255
        {
            return false;
        }
        if m == WM_XBUTTONUP {
            let active = self.drawing;
            if active {
                self.finish(p);
            }
            return active;
        }
        if self.drawing {
            self.finish(p);
        }
        self.stroke.is_none()
            && APP.with(|app| {
                app.try_borrow().is_ok_and(|s| {
                    s.as_ref()
                        .is_none_or(|a| a.overlay.is_none() && a.eye.h.is_null())
                })
            })
            && self.begin(p, time)
    }
    unsafe fn tick(&mut self) {
        if let Some(s) = &mut self.stroke {
            if s.expired(GetTickCount()) {
                s.cancelled |= s.moved;
                self.dirty = true;
                KillTimer(self.owner, 3);
            }
        }
        if self.drawing && !self.side() {
            let p = cursor();
            if self.end != p {
                self.end = p;
                self.dirty = true;
            }
            if GetAsyncKeyState((self.key & 255) as i32) >= 0
                || [VK_SHIFT, VK_CONTROL, VK_MENU]
                    .iter()
                    .enumerate()
                    .any(|(i, &vk)| {
                        self.key & (1 << (16 + i)) != 0 && GetAsyncKeyState(vk as i32) >= 0
                    })
            {
                self.finish(self.end);
            }
        } else if self.drawing && GetTickCount().wrapping_sub(self.last_event) > 30000 {
            self.finish(self.end);
        }
        let age = self.fade.map_or(0, |t| t.elapsed().as_millis());
        if age >= 1050 {
            self.tip = None;
            self.fade = None;
            self.dirty = false;
            if !self.frame.is_null() {
                ShowWindow(self.frame, SW_HIDE);
            }
        }
        if self.dirty {
            self.dirty = false;
            let a = self.start;
            let b = self.end;
            let area = if let Some(s) = &self.stroke {
                s.bounds()
            } else if let Some(tip) = &self.tip {
                Some(tip.area)
            } else {
                (distance(a, b) >= 6).then(|| {
                    Area(
                        a.0.min(b.0),
                        a.1.min(b.1),
                        (a.0 - b.0).abs().max(4),
                        (a.1 - b.1).abs().max(4),
                    )
                })
            };
            if let Some(Area(x, y, w, h)) = area {
                if self.frame.is_null() {
                    let Some(h) = popup(
                        Area(0, 0, 1, 1),
                        true,
                        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                    ) else {
                        return;
                    };
                    self.frame = h;
                }
                SetWindowPos(
                    self.frame,
                    HWND_TOPMOST,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SetLayeredWindowAttributes(self.frame, 0, 255, LWA_COLORKEY | LWA_ALPHA);
                InvalidateRect(self.frame, null(), 0);
            } else if !self.frame.is_null() {
                ShowWindow(self.frame, SW_HIDE);
            }
        }
        if self.fade.is_some() && !self.frame.is_null() {
            SetLayeredWindowAttributes(
                self.frame,
                0,
                (255 * (1050 - age) / 1050) as u8,
                LWA_COLORKEY | LWA_ALPHA,
            );
        }
        if !self.drawing && self.fade.is_none() && self.stroke.is_none() {
            KillTimer(self.owner, 3);
        }
    }
}
pub const REFRESH: u32 = WM_APP + 3;
pub unsafe fn refresh() {
    GESTURE.with(|g| {
        if let Ok(mut g) = g.try_borrow_mut() {
            let redraw = g.dirty;
            g.tick();
            let frame = g.frame;
            drop(g);
            // WM_PAINT must be able to borrow the gesture during a burst of moves.
            if redraw && !frame.is_null() {
                UpdateWindow(frame);
            }
        }
    });
}
unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    refresh()
}
unsafe extern "system" fn hook(n: i32, w: usize, l: isize) -> isize {
    if n == HC_ACTION as i32 {
        let data = &*(l as *const MSLLHOOKSTRUCT);
        // Mouse utilities can forward XBUTTON events with LLMHF_INJECTED.
        if data.flags & LLMHF_LOWER_IL_INJECTED == 0 {
            let consume = GESTURE.with(|g| {
                if let Ok(mut g) = g.try_borrow_mut() {
                    let p = (data.pt.x, data.pt.y);
                    if g.gestures
                        && data.flags & LLMHF_INJECTED == 0
                        && g.right_button(w as u32, p, data.time)
                    {
                        return true;
                    }
                    return g.event(w as u32, (data.mouseData >> 16) as u16, p, data.time);
                }
                false
            });
            if consume {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), n, w, l)
}
pub unsafe fn paint(h: HWND, dc: HDC) -> bool {
    GESTURE.with(|g| {
        let Ok(g) = g.try_borrow() else { return false };
        if g.frame != h {
            return false;
        }
        let Area(x, y, w, h) = rect(h);
        PatBlt(dc, 0, 0, w, h, BLACKNESS);
        if let Some(s) = &g.stroke {
            s.paint(dc, x, y);
        } else if let Some(tip) = &g.tip {
            tip.paint(g.frame, dc, w, h);
        } else {
            for d in 0..3 {
                outline(dc, Area(d, d, w - 2 * d, h - 2 * d), g.color);
            }
        }
        true
    })
}
pub unsafe fn keyboard() {
    GESTURE.with_borrow_mut(|g| {
        if g.key != 0 && !g.side() && !g.drawing && g.stroke.is_none() {
            g.begin(cursor(), GetTickCount());
        }
    });
}
pub unsafe fn enable(owner: HWND, key: u32, gestures: bool) -> bool {
    gestures::cancel(owner);
    GESTURE.with_borrow_mut(|g| {
        if g.key == key && g.gestures == gestures && (!g.needs_hook() || !g.hook.is_null()) {
            return true;
        }
        if !g.hook.is_null() {
            UnhookWindowsHookEx(g.hook);
        }
        KillTimer(owner, 3);
        if !g.frame.is_null() {
            DestroyWindow(g.frame);
        }
        *g = Gesture {
            owner,
            key,
            gestures,
            ..Gesture::default()
        };
        if g.needs_hook() {
            g.hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), GetModuleHandleW(null()), 0);
            return !g.hook.is_null();
        }
        true
    })
}
#[test]
#[ignore = "briefly install and release the shared mouse hook"]
fn shared_mouse_hook_is_released() {
    unsafe {
        assert!(register_class());
        let h = popup(Area(0, 0, 1, 1), false, 0).unwrap();
        let hook = || GESTURE.with_borrow(|g| g.hook);
        assert!(enable(h, 0, true));
        let first = hook();
        assert!(!first.is_null());
        assert!(enable(h, 0, true));
        assert_eq!(hook(), first);
        assert!(enable(h, 0x20006, true));
        assert!(GESTURE.with_borrow(|g| g.side() && g.gestures && !g.hook.is_null()));
        assert!(enable(h, 0x20006, false));
        assert!(!hook().is_null());
        assert!(enable(h, 0x20041, false));
        assert!(hook().is_null());
        assert!(enable(h, 0, false));
        DestroyWindow(h);
    }
}

const PALETTE: [u32; 5] = [0xffd200, 0x7848ff, 0x00c4ff, 0x87e14b, 0xff6496];
fn next_color(previous: u32) -> u32 {
    use std::hash::{BuildHasher, RandomState};
    let seed = RandomState::new().hash_one(previous) as usize;
    let i = seed % if previous == 0 { 5 } else { 4 };
    if PALETTE[i] == previous {
        PALETTE[4]
    } else {
        PALETTE[i]
    }
}
