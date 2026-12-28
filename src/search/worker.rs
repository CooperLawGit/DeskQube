use super::{index::*, watch, READY};
use std::{
    collections::VecDeque,
    fs, io,
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_REPARSE_POINT},
    System::Threading::{SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE},
    UI::WindowsAndMessaging::PostMessageW,
};

pub fn drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|d| unsafe { GetDriveTypeW(crate::wide(d).as_ptr()) == 3 })
        .collect()
}

#[derive(Default)]
pub struct Report {
    pub hits: Vec<Hit>,
    pub entries: usize,
    pub bytes: usize,
    pub scanning: bool,
    pub limited: bool,
    pub offline: bool,
    pub restored: bool,
    pub cache_error: bool,
    pub skipped: usize,
    pub generation: usize,
}

#[derive(Default)]
pub struct Shared {
    generation: AtomicUsize,
    query: Mutex<Option<(Option<usize>, String)>>,
    pub reports: Mutex<Vec<Report>>,
}

pub struct Engine {
    pub shared: Arc<Shared>,
    roots: Vec<String>,
    workers: Vec<(Arc<OwnedHandle>, thread::JoinHandle<()>)>,
}
pub struct Scope {
    pub path: String,
    pub slot: usize,
}

impl Engine {
    pub fn start(window: usize, roots: Vec<String>, cache: Option<PathBuf>) -> io::Result<Self> {
        if roots.is_empty() {
            return Err(io::Error::other("没有可用的本地磁盘"));
        }
        let mut engine = Self {
            shared: Arc::default(),
            roots: roots.clone(),
            workers: Vec::new(),
        };
        let budget = if usize::BITS == 32 {
            (1024 << 20) / roots.len()
        } else {
            u32::MAX as usize - (16 << 20)
        };
        for (i, root) in roots.into_iter().enumerate() {
            let path = cache
                .as_ref()
                .map(|dir| dir.join(format!("DeskQube-{}.idx", root[..1].to_ascii_uppercase())));
            let wake = Arc::new(watch::event()?);
            let signal = wake.clone();
            let state = engine.shared.clone();
            state.reports.lock().unwrap().push(Report::default());
            let worker = thread::Builder::new()
                .name(format!("search-{i}"))
                .spawn(move || run(&state, window, i, &signal, &root, budget, path.as_deref()))?;
            engine.workers.push((wake, worker));
        }
        Ok(engine)
    }

    pub fn scope(&self, path: String) -> Option<Scope> {
        let slot = self
            .roots
            .iter()
            .position(|root| relative_path(root, &path).is_some())?;
        Some(Scope { path, slot })
    }

    pub fn request(&self, text: Option<String>) -> usize {
        self.request_in(text, None)
    }

    pub fn request_in(&self, text: Option<String>, scope: Option<&Scope>) -> usize {
        let slot = scope.map(|s| s.slot);
        let text = text.map(|q| match scope {
            Some(s) if !q.trim().is_empty() => {
                format!("{}\\{}", s.path.trim_end_matches('\\'), q.trim())
            }
            _ => q,
        });
        let mut query = self.shared.query.lock().unwrap();
        *query = text.map(|t| (slot, t));
        let id = self.shared.generation.fetch_add(1, Ordering::Release) + 1;
        drop(query);
        if let Some(i) = slot {
            unsafe {
                SetEvent(self.workers[i].0.as_raw_handle());
            }
        } else {
            self.wake();
        }
        id
    }

    fn wake(&self) {
        for (event, _) in &self.workers {
            unsafe {
                SetEvent(event.as_raw_handle());
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.generation.store(usize::MAX, Ordering::Release);
        self.wake();
        for (_, worker) in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

type Listing = io::Result<std::iter::Peekable<fs::ReadDir>>;

struct Reader {
    send: mpsc::Sender<String>,
    receive: mpsc::Receiver<Listing>,
    thread: thread::JoinHandle<()>,
}

impl Reader {
    fn start() -> io::Result<Self> {
        let (send, paths) = mpsc::channel::<String>();
        let (files, receive) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("search-read".into())
            .spawn(move || {
                for path in paths {
                    let listing = fs::read_dir(path).map(|dir| {
                        let mut it = dir.peekable();
                        it.peek();
                        it
                    });
                    if files.send(listing).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            receive,
            thread,
        })
    }
}

struct Scan {
    ix: Index,
    pending: VecDeque<u32>,
    skipped: usize,
    limited: bool,
    budget: usize,
    restored: bool,
    readers: Vec<Reader>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop_readers();
    }
}

impl Scan {
    fn new(root: &str, budget: usize) -> Self {
        Self {
            ix: Index::new(root),
            pending: VecDeque::from([0]),
            skipped: 0,
            limited: false,
            budget,
            restored: false,
            readers: Vec::new(),
        }
    }

    fn stop_readers(&mut self) {
        for reader in self.readers.drain(..) {
            drop(reader.send);
            drop(reader.receive);
            let _ = reader.thread.join();
        }
    }

    fn add(&mut self, parent: u32, name: &str, meta: fs::Metadata) {
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return;
        }
        if self.ix.bytes() >= self.budget {
            self.limited = true;
            self.pending.clear();
            return;
        }
        let id = self.ix.insert(parent, name, meta.is_dir());
        if meta.is_dir() {
            self.pending.push_back(id);
        }
    }

    fn scan(&mut self, id: u32, entries: Listing, poll: &mut impl FnMut(&Self) -> bool) {
        if !self.ix.active(id) {
            return;
        }
        let mut previous = if self.restored {
            self.ix.directory(id)
        } else {
            Default::default()
        };
        let Ok(entries) = entries else {
            self.ix.remove_missing(previous);
            self.skipped += 1;
            return;
        };
        for (i, item) in entries.enumerate() {
            if self.limited || (i.is_multiple_of(512) && poll(self)) {
                break;
            }
            let Ok(entry) = item else {
                self.skipped += 1;
                continue;
            };
            let name = entry.file_name();
            if let (Some(name), Ok(meta)) = (name.to_str(), entry.metadata()) {
                if let Some(old) = self.ix.take_cached(&mut previous, name) {
                    if self.ix.folder(old) == meta.is_dir()
                        && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                    {
                        continue;
                    }
                    self.ix.remove(old);
                }
                self.add(id, name, meta);
            } else {
                self.skipped += 1;
            }
        }
        self.ix.remove_missing(previous);
    }

    fn batch(&mut self, generation: usize, shared: &Shared, mut poll: impl FnMut(&Self) -> bool) {
        // At most 16 outstanding reads. Only the index worker consumes them, in BFS order.
        if self.pending.len() >= 12 && self.readers.is_empty() {
            self.readers = (0..2).filter_map(|_| Reader::start().ok()).collect();
        }
        let mut sources = [None; 24];
        let size = self.pending.len().min(sources.len());
        for (i, &id) in self.pending.iter().take(size).enumerate() {
            let reader = i % (self.readers.len() + 1);
            if self.ix.active(id)
                // Check the parent before prefetching a directory from a saved snapshot.
                && (!self.restored || self.ix.parent(id)<self.pending[0])
                && reader < self.readers.len()
                && self.readers[reader].send.send(self.ix.path(id)).is_ok()
            {
                sources[i] = Some(reader);
            }
        }
        for source in &sources[..size] {
            let prefetched = source.and_then(|i| self.readers[i].receive.recv().ok());
            if self.limited || shared.generation.load(Ordering::Relaxed) != generation {
                continue;
            }
            let id = self.pending.pop_front().unwrap();
            if self.ix.active(id) {
                let entries = prefetched
                    .unwrap_or_else(|| fs::read_dir(self.ix.path(id)).map(Iterator::peekable));
                self.scan(id, entries, &mut poll);
            }
        }
    }
    fn change(&mut self, relative: &str) {
        let mut parent = 0;
        let mut parts = relative.split('\\').peekable();
        while let Some(name) = parts.next() {
            if name.is_empty() || matches!(name, "." | "..") || name.contains(':') {
                return;
            }
            // An unvisited directory will be enumerated from its current contents.
            if self.pending.front().is_some_and(|&n| parent >= n) {
                return;
            }
            let child = self.ix.child(parent, name);
            if parts.peek().is_some() {
                let Some(id) = child.filter(|&id| self.ix.folder(id)) else {
                    return;
                };
                parent = id;
            } else {
                let metadata = fs::symlink_metadata(Path::new(&self.ix.root).join(relative));
                if let Some(id) = child {
                    // A replaced directory can have a different subtree even if its name matches.
                    if metadata.as_ref().is_ok_and(|m| {
                        m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                    }) && self.ix.unchanged_file(id, name)
                    {
                        return;
                    }
                    self.ix.remove(id);
                }
                match metadata {
                    Ok(meta) => self.add(parent, name, meta),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(_) => self.skipped += 1,
                }
            }
        }
    }
}

#[test]
fn duplicate_notifications_keep_file_node() {
    let root = std::env::current_dir().unwrap().join("src");
    let mut scan = Scan::new(root.to_str().unwrap(), usize::MAX);
    scan.pending.clear();
    scan.change("main.rs");
    let id = scan.ix.child(0, "main.rs").unwrap();
    for _ in 0..50 {
        scan.change("main.rs");
    }
    assert_eq!(scan.ix.child(0, "main.rs"), Some(id));
    assert_eq!(scan.ix.len(), 1);
    assert!(!scan.ix.changed_since(1));
}

fn run(
    shared: &Shared,
    window: usize,
    slot: usize,
    signal: &OwnedHandle,
    root: &str,
    budget: usize,
    cache: Option<&Path>,
) {
    let mut watch = watch::Watch::new(root).ok();
    let mut scan = Scan::new(root, budget);
    let stopping = || shared.generation.load(Ordering::Relaxed) == usize::MAX;
    if let Some(file) = cache.and_then(|p| fs::File::open(p).ok()) {
        if let Ok(ix) = Index::read_snapshot(
            io::BufReader::with_capacity(128 * 1024, file),
            root,
            budget,
            stopping,
        ) {
            scan.pending = ix.folders().collect();
            scan.ix = ix;
            scan.restored = true;
        }
    }
    let mut cache_error = false;
    let restored_count = scan.ix.len();
    let mut initial = true;
    let mut generation = 0;
    let mut changed = true;
    let mut last = Instant::now();
    let publish = |scan: &Scan, generation, scanning, offline, cache_error| {
        let Some(q) = shared
            .query
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(target, _)| target.is_none_or(|i| i == slot))
            .map(|(_, q)| q.clone())
        else {
            return;
        };
        let cancelled = || shared.generation.load(Ordering::Acquire) != generation;
        let Some(mut hits) = scan.ix.search(&q, cancelled) else {
            return;
        };
        if scanning && scan.restored {
            hits.retain(|hit| {
                !cancelled()
                    && fs::symlink_metadata(&hit.path)
                        .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
            });
        }
        if cancelled() {
            return;
        }
        shared.reports.lock().unwrap()[slot] = Report {
            generation,
            hits,
            entries: scan.ix.len(),
            bytes: scan.ix.bytes(),
            scanning,
            skipped: scan.skipped,
            limited: scan.limited,
            offline,
            restored: scan.restored,
            cache_error,
        };
        if window != 0 {
            unsafe {
                PostMessageW(window as HWND, READY, generation, 0);
            }
        }
    };
    loop {
        let current = shared.generation.load(Ordering::Acquire);
        if current == usize::MAX {
            return;
        }
        let scanning = !scan.pending.is_empty();
        let refresh = if scanning {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(100)
        };
        if current != generation || (changed && last.elapsed() >= refresh) {
            generation = current;
            publish(&scan, generation, scanning, watch.is_none(), cache_error);
            changed = false;
            last = Instant::now();
        }

        // Coalesce bursts of file changes, but let a keystroke wake the worker immediately.
        let timeout = if scanning {
            0
        } else if changed {
            refresh.saturating_sub(last.elapsed()).as_millis() as u32 + 1
        } else {
            INFINITE
        };
        let wake = signal.as_raw_handle();
        // Serve new input during a notification burst, a large directory read or a cache save.
        let batch_generation = generation;
        let mut poll = |scan: &Scan, scanning, offline| {
            let now = shared.generation.load(Ordering::Acquire);
            if now == usize::MAX {
                return true;
            }
            if now != generation {
                generation = now;
                publish(scan, generation, scanning, offline, cache_error);
            }
            false
        };
        if let Some(w) = watch.as_mut() {
            let wait =
                unsafe { WaitForMultipleObjects(2, [wake, w.handle()].as_ptr(), 0, timeout) };
            if wait == WAIT_OBJECT_0 {
                continue;
            }
            if wait == WAIT_OBJECT_0 + 1 {
                match w.read() {
                    Ok(paths) if paths.is_empty() => {
                        scan = Scan::new(root, budget);
                        initial = true;
                    }
                    Ok(paths) => {
                        for path in paths {
                            if poll(&scan, !scan.pending.is_empty(), false) {
                                return;
                            }
                            scan.change(&path);
                        }
                        if scan.ix.needs_rebuild() {
                            scan = Scan::new(root, budget);
                            initial = true;
                        }
                    }
                    Err(_) => watch = None,
                }
                changed = true;
            } else if wait == WAIT_FAILED {
                watch = None;
                changed = true;
            }
        } else if !scanning {
            unsafe {
                WaitForSingleObject(wake, timeout);
            }
            continue;
        }
        if !scan.pending.is_empty() {
            let mut poll_scan = |scan: &Scan| poll(scan, true, watch.is_none());
            scan.batch(batch_generation, shared, &mut poll_scan);
            if scan.pending.is_empty() {
                scan.stop_readers();
                scan.pending.shrink_to_fit();
                if initial {
                    scan.ix.trim();
                    let dirty = !scan.restored || scan.ix.changed_since(restored_count);
                    if let Some(path) = cache.filter(|_| dirty && !scan.limited && !stopping()) {
                        cache_error = scan.ix.save(path, || poll_scan(&scan)).is_err();
                    }
                    initial = false;
                }
                last = Instant::now() - Duration::from_millis(300);
            }
            changed = true;
        }
    }
}
