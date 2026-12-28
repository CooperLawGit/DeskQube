use super::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
};
use windows::{
    core::{Interface, VARIANT},
    Win32::{
        System::Com::*,
        UI::Shell::{
            IFolderView, IPersistFolder2, IShellBrowser, IShellWindows, IWebBrowserApp,
            SHGetPathFromIDListEx, SID_STopLevelBrowser, ShellWindows, GPFIDL_DEFAULT,
        },
    },
};

pub const LOOKUP_TIMER: usize = 62;

pub struct Lookup {
    pub job: thread::JoinHandle<Option<String>>,
    pub start: Instant,
}

unsafe fn is_explorer(h: HWND) -> bool {
    if h.is_null() {
        return false;
    }
    let mut class = [0u16; 32];
    let n = GetClassNameW(h, class.as_mut_ptr(), class.len() as i32);
    ["CabinetWClass", "ExploreWClass"]
        .iter()
        .any(|c| class[..n as usize].iter().copied().eq(c.encode_utf16()))
}

// Shell calls can block on Explorer. Never run them on the input thread or on each keystroke.
pub unsafe fn start(target: HWND) -> Option<Lookup> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if !is_explorer(target) || BUSY.swap(true, Ordering::AcqRel) {
        return None;
    }
    let window = target as usize;
    let start = Instant::now();
    match thread::Builder::new()
        .name("search-folder".into())
        .spawn(move || {
            let path = folder(window as HWND);
            BUSY.store(false, Ordering::Release);
            path
        }) {
        Ok(job) => Some(Lookup { job, start }),
        Err(_) => {
            BUSY.store(false, Ordering::Release);
            None
        }
    }
}

unsafe fn folder(target: HWND) -> Option<String> {
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
    let found = active_folder(target);
    CoUninitialize();
    found
}

unsafe fn active_folder(target: HWND) -> Option<String> {
    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
    for i in 0..windows.Count().ok()? {
        let Ok(item) = windows.Item(&VARIANT::from(i)) else {
            continue;
        };
        let Ok(web) = item.cast::<IWebBrowserApp>() else {
            continue;
        };
        if !web.HWND().is_ok_and(|h| h.0 as HWND == target) {
            continue;
        }
        let Ok(provider) = item.cast::<IServiceProvider>() else {
            continue;
        };
        let Ok(browser) = provider.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else {
            continue;
        };
        let Ok(view) = browser.QueryActiveShellView() else {
            continue;
        };
        // Windows 11 tabs share the top-level HWND. Only the selected folder view is visible.
        let Ok(h) = view.GetWindow() else { continue };
        if IsWindowVisible(h.0) == 0 || GetAncestor(h.0, GA_ROOT) != target {
            continue;
        }
        let folder: IPersistFolder2 = view.cast::<IFolderView>().ok()?.GetFolder().ok()?;
        let pidl = folder.GetCurFolder().ok()?;
        let mut path = vec![0; 32768];
        let success = SHGetPathFromIDListEx(pidl, &mut path, GPFIDL_DEFAULT).as_bool();
        CoTaskMemFree(Some(pidl.cast()));
        if !success {
            return None;
        }
        let n = path.iter().position(|&c| c == 0)?;
        return String::from_utf16(&path[..n]).ok();
    }
    None
}

#[test]
#[ignore = "opt-in: test against a dedicated Explorer window displaying src/search"]
fn real_explorer_folder() {
    let Ok(target) = std::env::var("DESKQUBE_EXPLORER_TEST") else {
        return;
    };
    let target = target.parse::<usize>().unwrap() as HWND;
    let root = std::env::current_dir().unwrap().join("src");
    let expected = root.join("search");
    unsafe {
        let search = Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let state = &search.state;
        let h = search.h;
        let start_time = Instant::now();
        state.lookup.replace(Some(start(target).unwrap()));
        SetDlgItemTextW(h, 10, w!("ext:rs"));
        state.request(h);
        assert_eq!(state.generation.get(), 0);
        while state.lookup.borrow().is_some() {
            state.poll_folder(h);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            state
                .scope
                .borrow()
                .as_ref()
                .is_some_and(|s| Path::new(&s.path) == expected),
            "Explorer path mismatch"
        );
        println!("Explorer folder resolved in {:?}", start_time.elapsed());
        loop {
            state.refresh(h);
            if !state.pending.get() && !state.engine.shared.reports.lock().unwrap()[0].scanning {
                break;
            }
            assert!(start_time.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!state.rows.borrow().is_empty());
        assert!(state
            .rows
            .borrow()
            .iter()
            .all(|hit| Path::new(&hit.path).starts_with(&expected)));
    }
}

#[test]
fn ignores_non_explorer_windows() {
    unsafe {
        assert!(start(null_mut()).is_none());
        assert!(start(GetDesktopWindow()).is_none());
    }
}
