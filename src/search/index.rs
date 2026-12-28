use memchr::{memchr, memmem, memrchr};
use std::collections::{BinaryHeap, HashMap};
use std::ops::Range;
mod snapshot;

include!(concat!(env!("OUT_DIR"), "/syllables.rs"));

pub(super) fn syllable(c: char) -> Option<&'static str> {
    let page = c as usize / 64;
    let mask = *MASKS.get(page)?;
    let bit = 1u64 << (c as usize % 64);
    if mask & bit == 0 {
        return None;
    }
    let slot = OFFSETS[page] as usize + (mask & (bit - 1)).count_ones() as usize;
    Some(WORDS[IDS[slot] as usize])
}

pub const LIMIT: usize = 100;
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub rank: (u8, usize),
    pub path: String,
    pub folder: bool,
}
fn filters(text: &str) -> (Vec<&str>, Option<String>) {
    let mut terms = Vec::new();
    let mut ext = None;
    for t in text.split_whitespace() {
        if let Some(s) = t.strip_prefix("ext:").or_else(|| t.strip_prefix("*.")) {
            ext = Some(format!(".{}", s.trim_start_matches('.')));
        } else {
            terms.push(t);
        }
    }
    (terms, ext)
}

// DirectWrite uses UTF-16 indices. Only map pinyin back to characters for visible alias hits.
pub(super) fn highlights(name: &str, query: &str) -> Vec<Range<u32>> {
    let text = query
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (terms, ext) = filters(&text);
    let lower = name.to_ascii_lowercase();
    let mut ranges = Vec::new();
    let units = |s: &str| s.encode_utf16().count() as u32;
    if terms.iter().all(|t| lower.contains(t)) {
        for term in terms {
            for (i, m) in lower.match_indices(term) {
                let start = units(&lower[..i]);
                ranges.push(start..start + units(m));
            }
        }
    } else if !name.is_ascii() {
        for initials in [true, false] {
            let mut alias = String::new();
            let mut offsets = Vec::new();
            let mut pos = 0u32;
            for c in lower.chars() {
                if let Some(s) = syllable(c) {
                    alias.push_str(if initials { &s[..1] } else { s });
                } else {
                    alias.push(c);
                }
                let end = pos + c.len_utf16() as u32;
                offsets.resize(alias.len(), pos..end);
                pos = end;
            }
            if terms.iter().all(|t| alias.contains(t)) {
                for &term in &terms {
                    for (i, m) in alias.match_indices(term) {
                        ranges.push(offsets[i].start..offsets[i + m.len() - 1].end);
                    }
                }
                break;
            }
        }
    }
    if let Some(ext) = ext.filter(|s| lower.ends_with(s)) {
        ranges.push(units(&name[..name.len() - ext.len()])..units(name));
    }
    ranges
}
const DEAD: u32 = u32::MAX;
const DIR: u32 = 1 << 31;

// One bit per KiB of names, transposed so a lookup skips up to 64 KiB at once.
const BLOCK: usize = 1024;
const BUCKETS: usize = 512;
const OVERLAP: usize = 32;
const CASE_BLOCK: usize = 512;
#[inline(always)]
fn bucket(gram: &[u8]) -> usize {
    if gram[0] == 0 {
        if gram[2] == 0 {
            return 0;
        }
        return 1 + ((31 * gram[1] as usize + gram[2] as usize) % 63);
    }
    let v = u32::from_le_bytes([gram[0], gram[1], gram[2], 0]);
    64 + (((v.wrapping_mul(0x9e3779b1) >> 16) as usize * (BUCKETS - 64)) >> 16)
}

fn buckets(pattern: &[u8]) -> Vec<u16> {
    pattern
        .windows(3)
        .take(OVERLAP + 1)
        .map(|g| bucket(g) as u16)
        .collect()
}

struct Node {
    start: u32,
    parent: u32,
}

impl Node {
    fn parent(&self) -> u32 {
        self.parent & !DIR
    }
}

pub struct Index {
    pub root: String,
    nodes: Vec<Node>,
    // The breadth-first scan puts siblings together. Coalesce later batches as well.
    groups: Vec<(u32, Range<u32>)>,
    added: HashMap<u32, Vec<Range<u32>>>,
    extra_bytes: usize,
    grams: Vec<[u64; BUCKETS]>,
    names: Vec<u8>,
    case_pages: Vec<u32>,
    capitals: Vec<[u64; CASE_BLOCK / 64]>,
    phonetic: Vec<u8>,
    spelling: Vec<u8>,
    aliases: Vec<(u32, u32)>,
    last_folder: std::cell::RefCell<FolderRanges>,
    removed: usize,
    live: bool,
}

#[derive(Default)]
struct FolderRanges {
    scope: String,
    runs: Vec<Range<u32>>,
    nodes: usize,
    removed: usize,
}

// Grow quickly during the initial scan, then limit spare memory on live updates.
#[inline]
fn space<T>(v: &mut Vec<T>, n: usize, live: bool) {
    if v.capacity() - v.len() < n {
        let step = if live { v.len() / 16 } else { v.len() };
        v.reserve_exact(n.max(step.clamp(4096 / size_of::<T>(), (8 << 20) / size_of::<T>())));
    }
}

impl Index {
    pub fn new(root: &str) -> Self {
        Self {
            root: root.into(),
            nodes: vec![Node {
                start: 0,
                parent: DIR,
            }],
            groups: Vec::new(),
            added: HashMap::new(),
            extra_bytes: 0,
            grams: Vec::new(),
            names: vec![0],
            case_pages: Vec::new(),
            capitals: Vec::new(),
            phonetic: vec![0],
            spelling: Vec::new(),
            aliases: Vec::new(),
            last_folder: Default::default(),
            removed: 0,
            live: false,
        }
    }

    pub fn len(&self) -> usize {
        self.nodes.len() - 1 - self.removed
    }

    #[inline]
    pub fn bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<Node>()
            + self.groups.capacity() * size_of::<(u32, Range<u32>)>()
            + self.added.capacity() * size_of::<(u32, Vec<Range<u32>>)>()
            + self.extra_bytes
            + self.grams.capacity() * BUCKETS * 8
            + self.names.capacity()
            + self.case_pages.capacity() * 4
            + self.capitals.capacity() * (CASE_BLOCK / 8)
            + self.phonetic.capacity()
            + self.spelling.capacity()
            + self.aliases.capacity() * 8
    }

    pub fn trim(&mut self) {
        // Keep a little headroom so the first file change won't reallocate every array.
        fn trim<T>(v: &mut Vec<T>) {
            v.shrink_to(v.len() + v.len().div_ceil(128));
        }
        trim(&mut self.nodes);
        trim(&mut self.groups);
        trim(&mut self.grams);
        trim(&mut self.names);
        trim(&mut self.case_pages);
        trim(&mut self.capitals);
        trim(&mut self.aliases);
        trim(&mut self.phonetic);
        self.live = true;
    }

    pub fn needs_rebuild(&self) -> bool {
        self.removed > 4096 && self.removed > self.nodes.len() / 8
    }

    pub fn changed_since(&self, restored_count: usize) -> bool {
        self.removed != 0 || self.len() != restored_count
    }

    pub fn insert(&mut self, parent: u32, name: &str, folder: bool) -> u32 {
        let id = self.nodes.len() as u32;
        let start = self.names.len();
        space(&mut self.nodes, 1, self.live);
        self.nodes.push(Node {
            start: start as u32,
            parent: if folder { parent | DIR } else { parent },
        });
        match self.groups.last_mut() {
            Some((p, range)) if parent == *p && range.end == id => range.end += 1,
            Some((p, _)) if parent <= *p => {
                let runs = self.added.entry(parent).or_default();
                if let Some(run) = runs.last_mut().filter(|r| r.end == id) {
                    run.end += 1;
                } else {
                    let before = runs.capacity();
                    runs.push(id..id + 1);
                    self.extra_bytes += (runs.capacity() - before) * size_of::<Range<u32>>();
                }
            }
            _ => {
                space(&mut self.groups, 1, self.live);
                self.groups.push((parent, id..id + 1));
            }
        }
        space(&mut self.names, name.len() + 1, self.live);
        self.names.extend_from_slice(name.as_bytes());
        self.names.push(0);
        // Allocate case bits only for blocks with ASCII capitals.
        let pages = self.names.len().div_ceil(CASE_BLOCK);
        if pages > self.case_pages.len() {
            let extra = pages - self.case_pages.len();
            space(&mut self.case_pages, extra, self.live);
            self.case_pages.resize(pages, u32::MAX);
        }
        for (i, b) in self.names[start..].iter_mut().enumerate() {
            if b.is_ascii_uppercase() {
                let page = &mut self.case_pages[(start + i) / CASE_BLOCK];
                if *page == u32::MAX {
                    *page = self.capitals.len() as u32;
                    space(&mut self.capitals, 1, self.live);
                    self.capitals.push([0; CASE_BLOCK / 64]);
                }
                let bit = (start + i) % CASE_BLOCK;
                self.capitals[*page as usize][bit / 64] |= 1 << (bit % 64);
                *b = b.to_ascii_lowercase();
            }
        }
        let page = (self.names.len() - 1) / (64 * BLOCK);
        if self.grams.len() <= page {
            space(&mut self.grams, 1, self.live);
            self.grams.push([0; BUCKETS]);
        }
        // Include both separators so prefix, suffix and exact searches use the same filter.
        let mut pos = start - 1;
        let end = self.names.len() - 2;
        while pos < end {
            let block = pos / BLOCK;
            let next = end.min((block + 1) * BLOCK);
            let bit = 1 << (block % 64);
            let page = &mut self.grams[block / 64];
            for gram in self.names[pos..next + 2].windows(3) {
                page[bucket(gram)] |= bit;
            }
            let overlap = next.min(block * BLOCK + OVERLAP);
            if block != 0 && pos < overlap {
                let page = &mut self.grams[(block - 1) / 64];
                for gram in self.names[pos..overlap + 2].windows(3) {
                    page[bucket(gram)] |= 1 << ((block - 1) % 64);
                }
            }
            pos = next;
        }
        if !name.is_ascii() {
            self.add_alias(id, start, name);
        }
        id
    }

    fn add_alias(&mut self, id: u32, start: usize, name: &str) {
        // Reuse the lowercase UTF-8 bytes between Chinese characters for both aliases.
        let lower = &self.names[start..start + name.len()];
        let offset = self.phonetic.len();
        let full = &mut self.spelling;
        full.clear();
        let mut from = 0;
        for (i, ch) in name.char_indices() {
            if ch.is_ascii() {
                continue;
            }
            let Some(py) = syllable(ch) else { continue };
            if from == 0 {
                space(&mut self.phonetic, name.len() * 3 + 2, self.live);
                full.reserve(name.len() * 2);
            }
            self.phonetic.extend_from_slice(&lower[from..i]);
            self.phonetic.push(py.as_bytes()[0]);
            full.extend_from_slice(&lower[from..i]);
            full.extend_from_slice(py.as_bytes());
            from = i + ch.len_utf8();
        }
        if from != 0 {
            space(&mut self.aliases, 1, self.live);
            self.aliases.push((offset as u32, id));
            self.phonetic.extend_from_slice(&lower[from..]);
            self.phonetic.push(0);
            self.phonetic.extend_from_slice(full);
            self.phonetic.extend_from_slice(&lower[from..]);
            self.phonetic.push(0);
        }
    }

    #[inline(always)]
    fn name(&self, id: u32) -> &[u8] {
        let start = self.nodes[id as usize].start as usize;
        &self.names[start..self.end_offset(id + 1) - 1]
    }

    #[inline(always)]
    fn end_offset(&self, next: u32) -> usize {
        self.nodes
            .get(next as usize)
            .map_or(self.names.len(), |n| n.start as usize)
    }

    pub fn path(&self, mut id: u32) -> String {
        if id == 0 {
            return self.root.clone();
        }
        // Size once and fill from the leaf. No parent stack or reallocations per hit.
        let root = self.root.trim_end_matches('\\').as_bytes();
        let mut len = root.len();
        let mut node = id;
        while node != 0 {
            len += self.end_offset(node + 1) - self.nodes[node as usize].start as usize;
            node = self.nodes[node as usize].parent();
        }
        let mut buf = vec![0; len];
        buf[..root.len()].copy_from_slice(root);
        while id != 0 {
            let name = self.name(id);
            let start = len - name.len();
            buf[start..len].copy_from_slice(name);
            self.restore_case(id, &mut buf[start..len]);
            len = start - 1;
            buf[len] = b'\\';
            id = self.nodes[id as usize].parent();
        }
        String::from_utf8(buf).unwrap()
    }

    #[inline(always)]
    fn capitals_at(&self, offset: usize) -> u64 {
        let page = self.case_pages[offset / CASE_BLOCK];
        if page == u32::MAX {
            return 0;
        }
        self.capitals[page as usize][(offset % CASE_BLOCK) / 64] >> (offset % 64)
    }

    fn restore_case(&self, id: u32, buf: &mut [u8]) {
        let start = self.nodes[id as usize].start as usize;
        let mut i = 0;
        while i < buf.len() {
            let mut mask = self.capitals_at(start + i);
            while mask != 0 {
                let pos = i + mask.trailing_zeros() as usize;
                if pos >= buf.len() {
                    return;
                }
                buf[pos].make_ascii_uppercase();
                mask &= mask - 1;
            }
            i += 64 - (start + i) % 64;
        }
    }

    // A large folder only needs four bytes per child during cache reconciliation.
    pub fn directory(&self, parent: u32) -> Vec<u32> {
        let mut ids = self.children(parent).collect::<Vec<_>>();
        ids.sort_unstable_by_key(|&id| self.name(id));
        ids
    }

    pub fn take_cached(&self, ids: &mut [u32], name: &str) -> Option<u32> {
        if ids.is_empty() {
            return None;
        }
        let mut lower = [0u8; 3 * 255];
        let key = lower.get_mut(..name.len())?;
        key.copy_from_slice(name.as_bytes());
        key.make_ascii_lowercase();
        let first = ids.partition_point(|&id| self.name(id & !DIR) < key);
        for slot in &mut ids[first..] {
            let id = *slot & !DIR;
            if self.name(id) != key {
                break;
            }
            if *slot == id && self.same_case(id, name) {
                *slot |= DIR;
                return Some(id);
            }
        }
        None
    }

    fn same_case(&self, id: u32, name: &str) -> bool {
        let start = self.nodes[id as usize].start as usize;
        name.bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_uppercase() == (self.capitals_at(start + i) & 1 != 0))
    }

    pub fn unchanged_file(&self, id: u32, name: &str) -> bool {
        !self.folder(id)
            && self.name(id).eq_ignore_ascii_case(name.as_bytes())
            && self.same_case(id, name)
    }

    pub fn remove_missing(&mut self, ids: Vec<u32>) {
        for id in ids {
            if id & DIR == 0 {
                self.remove(id);
            }
        }
    }

    pub fn folders(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.nodes.len() as u32).filter(|&id| self.active(id) && self.folder(id))
    }

    pub fn parent(&self, id: u32) -> u32 {
        self.nodes[id as usize].parent()
    }

    pub fn active(&self, id: u32) -> bool {
        self.nodes[id as usize].parent != DEAD
    }

    fn child_ranges(&self, parent: u32) -> impl Iterator<Item = Range<u32>> + '_ {
        self.groups
            .binary_search_by_key(&parent, |g| g.0)
            .ok()
            .map(|i| self.groups[i].1.clone())
            .into_iter()
            .chain(self.added.get(&parent).into_iter().flatten().cloned())
    }

    fn children(&self, parent: u32) -> impl Iterator<Item = u32> + '_ {
        self.child_ranges(parent)
            .flatten()
            .filter(|&id| self.active(id))
    }

    pub fn child(&self, parent: u32, name: &str) -> Option<u32> {
        let mut fallback = None;
        let mut matches = |id| {
            if !self.active(id) {
                return false;
            }
            fallback = Some(id);
            self.same_case(id, name)
        };
        let mut key = format!("\0{name}\0");
        key.make_ascii_lowercase();
        let lower = &key.as_bytes()[1..=name.len()];
        let mut finder = None;
        for range in self.child_ranges(parent) {
            if range.len() < 512 {
                for id in range {
                    if self.name(id) == lower && matches(id) {
                        return Some(id);
                    }
                }
                continue;
            }
            // Reuse the search filter for large directories without a second filename index.
            let (finder, hashes) =
                finder.get_or_insert_with(|| (memmem::Finder::new(&key), buckets(key.as_bytes())));
            let mut pos = self.nodes[range.start as usize].start as usize - 1;
            let end = self.end_offset(range.end);
            while pos < end {
                let span = self.candidates(pos, end, hashes);
                let Some(delta) =
                    finder.find(&self.names[span.start..end.min(span.end + name.len() + 1)])
                else {
                    pos = span.end;
                    continue;
                };
                let start = span.start + delta + 1;
                let id = self.nodes.partition_point(|n| (n.start as usize) < start) as u32;
                if matches(id) {
                    return Some(id);
                }
                pos = start + name.len();
            }
        }
        fallback
    }

    pub fn folder(&self, id: u32) -> bool {
        self.nodes[id as usize].parent & DIR != 0
    }

    pub fn remove(&mut self, id: u32) {
        let mut stack = Vec::new();
        let mut n = id;
        loop {
            if self.folder(n) {
                stack.extend(self.children(n));
            }
            self.nodes[n as usize].parent = DEAD;
            self.removed += 1;
            let Some(next) = stack.pop() else {
                break;
            };
            n = next;
        }
    }

    fn ranges(&self, scope: &str, cancelled: &impl Fn() -> bool) -> Option<Vec<Range<u32>>> {
        if scope.is_empty() {
            return Some(std::iter::once(1..self.nodes.len() as u32).collect());
        }
        // Keep the drive in the key. C:\Team is exact, while Team also matches ArtTeam.
        let mut cache = self.last_folder.borrow_mut();
        let unchanged = cache.nodes == self.nodes.len() && cache.removed == self.removed;
        if unchanged && cache.scope == scope {
            return Some(cache.runs.clone());
        }
        let runs = self.resolve_ranges(scope, cancelled)?;
        if runs.len() <= 4096 {
            *cache = FolderRanges {
                scope: scope.into(),
                runs: runs.clone(),
                nodes: self.nodes.len(),
                removed: self.removed,
            };
        }
        Some(runs)
    }

    fn folder_ranges(
        &self,
        relative: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Option<Vec<Range<u32>>> {
        let mut id = 0;
        for part in relative.split('\\').filter(|s| !s.is_empty()) {
            if cancelled() {
                return None;
            }
            let Some(child) = self.child(id, part).filter(|&n| self.folder(n)) else {
                return Some(vec![]);
            };
            id = child;
        }
        if id == 0 {
            return Some(std::iter::once(1..self.nodes.len() as u32).collect());
        }
        let mut runs: Vec<_> = self.child_ranges(id).collect();
        let mut pos = 0;
        while pos < runs.len() {
            if cancelled() {
                return None;
            }
            let range = runs[pos].clone();
            pos += 1;
            let start = self.groups.partition_point(|(p, _)| *p < range.start);
            for (i, (parent, children)) in self.groups[start..].iter().enumerate() {
                if *parent >= range.end {
                    break;
                }
                if i.is_multiple_of(1024) && cancelled() {
                    return None;
                }
                if self.active(*parent) {
                    runs.push(children.clone());
                }
            }
            // Changes after the breadth-first scan can append disjoint runs to old parents.
            if self.added.len() < range.len() {
                for (i, (&parent, children)) in self.added.iter().enumerate() {
                    if i.is_multiple_of(1024) && cancelled() {
                        return None;
                    }
                    if range.contains(&parent) && self.active(parent) {
                        runs.extend_from_slice(children);
                    }
                }
            } else {
                for (i, parent) in range.enumerate() {
                    if i.is_multiple_of(1024) && cancelled() {
                        return None;
                    }
                    if let Some(children) = self.added.get(&parent).filter(|_| self.active(parent))
                    {
                        runs.extend_from_slice(children);
                    }
                }
            }
        }
        runs.sort_unstable_by_key(|r| r.start);
        runs.dedup_by(|next, prev| {
            if prev.end == next.start {
                prev.end = next.end;
                true
            } else {
                false
            }
        });
        Some(runs)
    }

    fn resolve_ranges(
        &self,
        scope: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Option<Vec<Range<u32>>> {
        if scope.as_bytes().get(1) == Some(&b':') {
            let root = self.root.trim_end_matches('\\');
            if let Some(rest) = relative_path(root, scope) {
                return self.folder_ranges(rest, cancelled);
            }
            if relative_path(scope, root).is_none() {
                return Some(vec![]);
            }
            return Some(std::iter::once(1..self.nodes.len() as u32).collect());
        }
        let scope = scope.to_ascii_lowercase();
        let scope = scope.as_str();
        let root = self.root.trim_end_matches('\\').to_ascii_lowercase();
        if root.ends_with(scope) || root.starts_with(&format!("{scope}\\")) {
            return Some(std::iter::once(1..self.nodes.len() as u32).collect());
        }
        let last = scope.rsplit('\\').next().unwrap().as_bytes();
        let matches = |mut id: u32| {
            if !self.active(id) {
                return false;
            }
            while id != 0 {
                if self.name(id).ends_with(last)
                    && (last.len() == scope.len()
                        || self.path(id).to_ascii_lowercase().ends_with(scope))
                {
                    return true;
                }
                id = self.nodes[id as usize].parent();
            }
            false
        };
        let mut ranges = Vec::new();
        for (parent, range) in &self.groups {
            if cancelled() {
                return None;
            }
            if matches(*parent) {
                ranges.push(range.clone());
            }
        }
        for (parent, runs) in &self.added {
            if cancelled() {
                return None;
            }
            if matches(*parent) {
                ranges.extend_from_slice(runs);
            }
        }
        if !self.added.is_empty() {
            ranges.sort_unstable_by_key(|r| r.start);
        }
        Some(ranges)
    }

    fn candidates(&self, pos: usize, end: usize, buckets: &[u16]) -> Range<usize> {
        let mut block = pos / BLOCK;
        let mut bit = block % 64;
        while block * BLOCK < end {
            let page = &self.grams[block / 64];
            let mut bits = u64::MAX;
            for &hash in buckets {
                bits &= page[hash as usize];
                if bits == 0 {
                    break;
                }
            }
            let live = bits >> bit;
            if live != 0 {
                let skip = live.trailing_zeros() as usize;
                let start = block + skip;
                if start * BLOCK >= end {
                    return end..end;
                }
                let count = (live >> skip).trailing_ones() as usize;
                return (start * BLOCK).max(pos)..((start + count) * BLOCK).min(end);
            }
            block += 64 - bit;
            bit = 0;
        }
        end..end
    }

    pub fn search(&self, input: &str, cancelled: impl Fn() -> bool) -> Option<Vec<Hit>> {
        if cancelled() || input.contains('\0') {
            return None;
        }
        let input = input.trim();
        let normalized = input.contains('/').then(|| input.replace('/', "\\"));
        let query = normalized.as_deref().unwrap_or(input);
        let (scope, text) = query.rsplit_once('\\').unwrap_or(("", query));
        let text = text.to_ascii_lowercase();
        let (terms, ext) = filters(&text);
        let mut terms = terms.into_iter().map(str::as_bytes).collect::<Vec<_>>();
        let ext = ext.as_deref().map(str::as_bytes);
        if terms.is_empty() && ext.is_none() && scope.is_empty() {
            return Some(Vec::new());
        }
        let ranges = self.ranges(scope, &cancelled)?;
        if ranges.is_empty() {
            return Some(Vec::new());
        }
        let mut best = BinaryHeap::with_capacity(LIMIT + 1);
        for phonetic in [false, true] {
            let data = if phonetic {
                if self.aliases.is_empty()
                    || (best.len() == LIMIT && matches!(best.peek(), Some((0 | 1, _, _))))
                    || !terms
                        .iter()
                        .any(|t| t.len() >= 2 && t.iter().any(u8::is_ascii_alphabetic))
                {
                    break;
                }
                &self.phonetic
            } else {
                &self.names
            };
            // A rare word is a better anchor than a common prefix like "asset_".
            let sample = &data[..data.len().min(128 << 10)];
            let cost = |t: &[u8]| {
                (
                    memmem::find_iter(sample, t).take(64).count(),
                    std::cmp::Reverse(t.len()),
                )
            };
            if terms.len() > 1 {
                terms.sort_by_cached_key(|t| cost(t));
            }
            let needle = terms.first().copied().unwrap_or_default();
            let by_ext =
                !phonetic && ext.is_some_and(|ext| needle.is_empty() || cost(ext) < cost(needle));
            let rest = terms
                .iter()
                .skip(usize::from(!by_ext))
                .map(memmem::Finder::new)
                .collect::<Vec<_>>();
            let mut pattern = if by_ext {
                let mut p = ext.unwrap().to_vec();
                p.push(0);
                p
            } else {
                needle.to_vec()
            };
            let mut tier = if pattern.is_empty() {
                pattern.push(0);
                1
            } else {
                2
            };
            let prepare = |pattern: &[u8]| {
                let hashes = if phonetic {
                    Vec::new()
                } else {
                    buckets(pattern)
                };
                (memmem::Finder::new(pattern).into_owned(), hashes)
            };
            let (mut finder, mut hashes) = prepare(&pattern);
            let penalty = if phonetic { 2 } else { 0 };
            let offset = |id: u32| {
                if phonetic {
                    self.aliases
                        .get(self.aliases.partition_point(|a| a.1 < id))
                        .map(|a| a.0 as usize)
                } else {
                    self.nodes.get(id as usize).map(|n| n.start as usize)
                }
                .unwrap_or(data.len())
                    - 1
            };
            'ranges: for range in &ranges {
                let mut pos = offset(range.start);
                let limit = offset(range.end);
                while pos < limit {
                    if cancelled() {
                        return None;
                    }
                    let mut end = (pos + (2 << 20)).min(limit);
                    if !hashes.is_empty() {
                        let span = self.candidates(pos, end, &hashes);
                        pos = span.start;
                        end = span.end;
                        if pos == end {
                            continue;
                        }
                    }
                    let Some(delta) =
                        finder.find(&data[pos..(end + pattern.len() - 1).min(limit + 1)])
                    else {
                        pos = end;
                        continue;
                    };
                    let at = pos + delta;
                    let start = if tier == 2 {
                        memrchr(0, &data[..at]).unwrap() + 1
                    } else {
                        at + 1
                    };
                    let stop = start + memchr(0, &data[start..]).unwrap();
                    pos = stop;
                    let word = &data[start..stop];
                    if !rest.iter().all(|t| t.find(word).is_some()) {
                        continue;
                    }
                    let id = if phonetic {
                        self.aliases[self.aliases.partition_point(|a| a.0 <= start as u32) - 1].1
                    } else {
                        self.nodes.partition_point(|n| n.start < start as u32) as u32
                    };
                    if !self.active(id)
                        || ext.is_some_and(|x| self.folder(id) || !self.name(id).ends_with(x))
                    {
                        continue;
                    }
                    if phonetic && best.iter().any(|&(_, _, n)| n == id) {
                        continue;
                    }
                    let rank = if word == needle {
                        0
                    } else if word.starts_with(needle) {
                        1
                    } else {
                        2
                    };
                    best.push((rank + penalty, self.name(id).len(), id));
                    if best.len() > LIMIT {
                        best.pop();
                    }
                    if best.len() == LIMIT {
                        let worst = best.peek().unwrap().0;
                        if worst <= penalty || needle.is_empty() {
                            break 'ranges;
                        }
                        // A full page only needs stronger matches. A suffix filter stays anchored.
                        if by_ext {
                            if needle.len() == 1 {
                                break 'ranges;
                            }
                            continue;
                        }
                        if worst - penalty <= tier {
                            tier = worst - penalty - 1;
                            pattern = vec![0];
                            pattern.extend_from_slice(needle);
                            if tier == 0 {
                                pattern.push(0);
                            }
                            (finder, hashes) = prepare(&pattern);
                        }
                    }
                }
            }
        }
        Some(
            best.into_sorted_vec()
                .into_iter()
                .map(|(rank, len, id)| Hit {
                    rank: (rank, len),
                    path: self.path(id),
                    folder: self.folder(id),
                })
                .collect(),
        )
    }
}

pub(super) fn relative_path<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    let root = root.trim_end_matches('\\');
    if !path.get(..root.len())?.eq_ignore_ascii_case(root) {
        return None;
    }
    let rest = &path[root.len()..];
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('\\')
    }
}
