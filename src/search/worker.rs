use super::{index::*, journal, watch, READY};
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
    Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    },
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

mod listing;
use listing::{listing, Listing};

struct Reader {
    send: mpsc::Sender<String>,
    receive: mpsc::Receiver<Listing>,
    thread: thread::JoinHandle<()>,
}

impl Reader {
    fn start(track: bool) -> io::Result<Self> {
        let (send, paths) = mpsc::channel::<String>();
        let (files, receive) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("search-read".into())
            .spawn(move || {
                for path in paths {
                    if files.send(listing(&path, track)).is_err() {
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
    incremental: bool,
    snapshot_dirty: bool,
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
            incremental: false,
            snapshot_dirty: false,
            readers: Vec::new(),
        }
    }

    fn restore(&mut self, path: &Path, volume: Option<&journal::Volume>, stop: impl Fn() -> bool) {
        let saved = Index::load(path, &self.ix.root, self.budget, &stop)
            .ok()
            .filter(|ix| !ix.needs_rebuild());
        let head = volume.and_then(|v| v.head(&self.ix.root));
        let delta = saved.as_ref().and_then(|ix| {
            let (stamp, first) = head?;
            volume?.changes(&ix.checkpoint, stamp, first, &stop)
        });
        if let Some(mut ix) = saved {
            self.restored = true;
            if let Some(mut delta) = delta {
                self.incremental = true;
                self.snapshot_dirty = !delta.remove.is_empty();
                for id in delta.remove {
                    if ix.active(id) {
                        delta.dirty.insert(ix.parent(id));
                        ix.remove(id);
                    }
                }
                self.pending = delta
                    .dirty
                    .into_iter()
                    .filter(|&id| ix.active(id))
                    .collect();
                ix.checkpoint
                    .dirs
                    .retain(|d| d[0] != 0 && self.pending.binary_search(&(d[1] as u32)).is_err());
            } else {
                self.pending = ix.folders().collect();
                self.snapshot_dirty = head.is_some() || ix.checkpoint.stamp != [0; 4];
                ix.checkpoint = Default::default();
            }
            self.ix = ix;
        }
        if let Some((stamp, _)) = head {
            self.ix.checkpoint.stamp = stamp;
        }
    }

    fn remember_directory(&mut self, id: u32, identity: Option<(u64, u64)>) {
        let stamp = self.ix.checkpoint.stamp;
        if stamp == [0; 4] {
            return;
        }
        if let Some((serial, key)) = identity {
            if stamp[0] == serial {
                self.ix.checkpoint.dirs.push([key, u64::from(id)]);
                return;
            }
        }
        self.ix.checkpoint = Default::default();
    }

    fn finish_checkpoint(&mut self) {
        let mut saved = std::mem::take(&mut self.ix.checkpoint);
        if saved.stamp == [0; 4] || self.limited {
            return;
        }
        saved.dirs.retain(|entry| self.ix.active(entry[1] as u32));
        saved.dirs.sort_unstable();
        saved.dirs.dedup();
        if saved.dirs.len() == self.ix.folders().count()
            && !saved
                .dirs
                .windows(2)
                .any(|p| p[0][0] != 0 && p[0][0] == p[1][0])
        {
            self.ix.checkpoint = saved;
        }
    }

    fn stop_readers(&mut self) {
        for reader in self.readers.drain(..) {
            drop(reader.send);
            drop(reader.receive);
            let _ = reader.thread.join();
        }
    }

    fn add(&mut self, parent: u32, name: &str, attrs: u32) {
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return;
        }
        if self.ix.bytes() >= self.budget {
            self.limited = true;
            self.pending.clear();
            return;
        }
        let folder = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
        let id = self.ix.insert(parent, name, folder);
        if folder {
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
        let Ok((entries, identity)) = entries else {
            self.ix.remove_missing(previous);
            if self.ix.checkpoint.stamp != [0; 4] {
                self.ix.checkpoint.dirs.push([0, u64::from(id)]);
            }
            self.skipped += 1;
            return;
        };
        self.remember_directory(id, identity);
        let mut replaced = Vec::new();
        for (i, item) in entries.enumerate() {
            if self.limited || (i.is_multiple_of(512) && poll(self)) {
                break;
            }
            let Ok((name, attrs)) = item else {
                self.ix.checkpoint = Default::default();
                self.skipped += 1;
                continue;
            };
            if let Some(old) = self.ix.take_cached(&mut previous, &name) {
                if self.ix.folder(old) == (attrs & FILE_ATTRIBUTE_DIRECTORY != 0)
                    && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0
                {
                    continue;
                }
                // Removal scrubs the name, so defer it until binary searches have finished.
                replaced.push(old);
            }
            self.add(id, &name, attrs);
        }
        self.ix.remove_missing(previous);
        for old in replaced {
            self.ix.remove(old);
        }
    }

    fn batch(&mut self, generation: usize, shared: &Shared, mut poll: impl FnMut(&Self) -> bool) {
        // At most 16 outstanding reads. Only the index worker consumes them, in BFS order.
        let track = self.ix.checkpoint.stamp != [0; 4];
        if self.pending.len() >= 12 && self.readers.is_empty() {
            self.readers = (0..2).filter_map(|_| Reader::start(track).ok()).collect();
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
                let entries = prefetched.unwrap_or_else(|| listing(&self.ix.path(id), track));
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
            if !self.incremental && self.pending.front().is_some_and(|&n| parent >= n) {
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
                    Ok(meta) => self.add(parent, name, meta.file_attributes()),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(_) => self.skipped += 1,
                }
            }
        }
    }
}

#[test]
fn native_listing_matches_standard_entries_across_batches() {
    let dir = std::env::current_exe().unwrap().with_extension("list-test");
    fs::create_dir(&dir).unwrap();
    let sub = dir.join("子目录");
    fs::create_dir(&sub).unwrap();
    let names = (0..140)
        .map(|n| dir.join(format!("😊英雄_{n:03}_{}.txt", "x".repeat(120))))
        .collect::<Vec<_>>();
    for f in &names {
        fs::File::create_new(f).unwrap();
    }
    let read = |track| {
        let (items, key) = listing(dir.to_str().unwrap(), track).unwrap();
        let mut rows = items.map(|e| e.unwrap()).collect::<Vec<_>>();
        rows.sort_unstable();
        (key, rows)
    };
    let (key, items) = read(true);
    let (_, standard) = read(false);
    let expected = journal::identity(dir.to_str().unwrap());
    for f in names {
        fs::remove_file(f).unwrap();
    }
    fs::remove_dir(sub).unwrap();
    fs::remove_dir(dir).unwrap();
    assert_eq!(items.len(), 141);
    assert_eq!(items, standard);
    assert_eq!(key, expected);
}

#[test]
#[ignore = "requires an NTFS volume with a readable change journal"]
fn journal_resume_without_rescanning_untouched_directories() {
    let base = std::env::current_exe()
        .unwrap()
        .with_extension("resume-test");
    let dir = base.join("data");
    let file = base.join("state.idx");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&dir).unwrap();
    let root = dir.to_str().unwrap();
    let volume = journal::Volume::open(root).unwrap();
    let load = || {
        let mut scan = Scan::new(root, 64 << 20);
        scan.restore(&file, Some(&volume), || false);
        scan
    };
    let finish = |mut scan: Scan| {
        while !scan.pending.is_empty() {
            scan.batch(0, &Shared::default(), |_| false);
        }
        scan.finish_checkpoint();
        scan.ix.save(&file, || false).unwrap();
    };
    let a = dir.join("a");
    let b = dir.join("b");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    fs::write(a.join("before.txt"), "").unwrap();
    finish(load());
    let verify = {
        let initial = load();
        let idle = initial.incremental && initial.pending.is_empty();
        drop(initial);
        fs::rename(a.join("before.txt"), a.join("英雄.lua")).unwrap();
        let again = load();
        let targeted = again.incremental
            && again.pending.len() == 1
            && again.ix.path(again.pending[0]) == a.to_str().unwrap();
        finish(again);
        let final_scan = load();
        (
            idle,
            targeted,
            final_scan.ix.search("yx", || false).unwrap().len(),
            final_scan.ix.search("before", || false).unwrap().len(),
        )
    };
    fs::remove_file(a.join("英雄.lua")).unwrap();
    fs::remove_file(file).unwrap();
    for path in [a, b, dir, base] {
        fs::remove_dir(path).unwrap();
    }
    assert_eq!(verify, (true, true, 1, 0));
}

#[test]
fn duplicate_notifications_keep_file_node() {
    let root = std::env::current_dir().unwrap().join("src");
    let mut scan = Scan::new(root.to_str().unwrap(), usize::MAX);
    scan.pending.clear();
    scan.change("main.rs");
    let id = scan.ix.child(0, "main.rs").unwrap();
    let revision = scan.ix.revision();
    for _ in 0..50 {
        scan.change("main.rs");
    }
    assert_eq!(scan.ix.child(0, "main.rs"), Some(id));
    assert_eq!(scan.ix.len(), 1);
    assert_eq!(scan.ix.revision(), revision);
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
    let volume = (cache.is_some() || root.len() == 3)
        .then(|| journal::Volume::open(root))
        .flatten();
    if let Some(file) = cache {
        scan.restore(file, volume.as_ref(), stopping);
    }
    let mut cache_error = false;
    if !scan.restored && volume.is_some() && watch.is_some() {
        if let Some((mut ix, skipped)) = journal::Volume::bootstrap(root, budget, stopping) {
            ix.checkpoint.stamp = scan.ix.checkpoint.stamp;
            scan.ix = ix;
            scan.skipped = skipped;
            scan.pending.clear();
            scan.finish_checkpoint();
            scan.ix.trim();
            if let Some(path) = cache {
                cache_error = scan.ix.save(path, stopping).is_err();
            }
        }
    }
    let mut revision = scan.ix.revision();
    let mut initial = !scan.pending.is_empty();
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
                        if let Some(path) = cache {
                            scan.restore(path, volume.as_ref(), stopping);
                        }
                        revision = scan.ix.revision();
                        initial = !scan.pending.is_empty();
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
                            if let Some((stamp, _)) = volume
                                .as_ref()
                                .filter(|_| cache.is_some())
                                .and_then(|v| v.head(root))
                            {
                                scan.ix.checkpoint.stamp = stamp;
                            }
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
                    scan.finish_checkpoint();
                    scan.ix.trim();
                    let dirty =
                        !scan.restored || scan.snapshot_dirty || scan.ix.revision() != revision;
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
