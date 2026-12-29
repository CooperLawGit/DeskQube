use super::*;
use std::mem::size_of_val;
use std::{
    fs::{File, OpenOptions},
    hash::{DefaultHasher, Hasher},
    io::{self, BufReader, BufWriter, Read, Write},
    ops::{Deref, DerefMut},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr::null,
    rc::Rc,
    slice,
};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ,
    },
    System::Memory::*,
};

const MAGIC: &[u8; 16] = b"DeskQubeSearch\x02\0";
const CHUNK: usize = 1 << 20;

fn elevated() -> u8 {
    u8::from(unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0)
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

pub(super) struct Mapping {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    _file: File,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
        }
    }
}

// Only the two disjoint text regions are kept mapped. Copy-on-write tail space absorbs
// notifications without cloning an entire drive's filenames on the first append.
pub(super) enum Pool {
    Heap(Vec<u8>),
    View {
        map: Rc<Mapping>,
        offset: usize,
        len: usize,
        capacity: usize,
    },
}

impl Deref for Pool {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Heap(v) => v,
            Self::View {
                map, offset, len, ..
            } => unsafe { slice::from_raw_parts(map.view.Value.cast::<u8>().add(*offset), *len) },
        }
    }
}
impl DerefMut for Pool {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Heap(v) => v,
            Self::View {
                map, offset, len, ..
            } => unsafe {
                slice::from_raw_parts_mut(map.view.Value.cast::<u8>().add(*offset), *len)
            },
        }
    }
}

impl Pool {
    pub(super) fn new() -> Self {
        Self::Heap(vec![0])
    }
    pub(super) fn capacity(&self) -> usize {
        match self {
            Self::Heap(v) => v.capacity(),
            Self::View { capacity, .. } => *capacity,
        }
    }
    pub(super) fn trim(&mut self) {
        if let Self::Heap(v) = self {
            v.shrink_to(v.len() + v.len().div_ceil(128));
        }
    }
    pub(super) fn reserve(&mut self, extra: usize, live: bool) {
        if self.capacity() - self.len() >= extra {
            return;
        }
        if let Self::Heap(v) = self {
            space(v, extra, live);
        } else {
            let mut v =
                Vec::with_capacity(self.len() + extra.max((self.len() / 16).clamp(4096, 8 << 20)));
            v.extend_from_slice(self);
            *self = Self::Heap(v);
        }
    }
    pub(super) fn extend_from_slice(&mut self, bytes: &[u8]) {
        if let Self::Heap(v) = self {
            return v.extend_from_slice(bytes);
        }
        self.reserve(bytes.len(), true);
        match self {
            Self::Heap(v) => v.extend_from_slice(bytes),
            Self::View { len, .. } => {
                let start = *len;
                *len += bytes.len();
                self[start..].copy_from_slice(bytes);
            }
        }
    }
    pub(super) fn push(&mut self, value: u8) {
        self.extend_from_slice(&[value]);
    }
}

// Disk tables are little-endian integers only. No Rust enums, pointers or padding.
const _: () = assert!(size_of::<Node>() == 8 && size_of::<GramPage>() == BUCKETS * 8 + 136);
trait Plain: Copy {}
impl Plain for Node {}
impl Plain for GramPage {}
impl Plain for u32 {}
impl Plain for [u32; 2] {}
impl Plain for [u64; 2] {}
impl Plain for [u64; 4] {}
impl Plain for [u64; CASE_BLOCK / 64] {}

fn check_stop(stop: &mut impl FnMut() -> bool) -> io::Result<()> {
    if stop() {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

struct Encoder<W, F> {
    out: W,
    sum: DefaultHasher,
    stop: F,
}

impl<W: Write, F: FnMut() -> bool> Encoder<W, F> {
    fn bytes(&mut self, data: &[u8]) -> io::Result<()> {
        for chunk in data.chunks(CHUNK) {
            check_stop(&mut self.stop)?;
            self.sum.write(chunk);
            self.out.write_all(chunk)?;
        }
        Ok(())
    }

    fn table<T: Plain>(&mut self, data: &[T]) -> io::Result<()> {
        self.bytes(&(data.len() as u64).to_le_bytes())?;
        self.bytes(unsafe { slice::from_raw_parts(data.as_ptr().cast(), size_of_val(data)) })
    }

    fn pool(&mut self, data: &[u8]) -> io::Result<()> {
        self.bytes(&(data.len() as u64).to_le_bytes())?;
        self.bytes(data)?;
        self.bytes(&vec![0; spare(data.len())])
    }
}

fn spare(n: usize) -> usize {
    n.div_ceil(128).clamp(4096, 4 << 20)
}

struct Decoder<'a, F> {
    map: Rc<Mapping>,
    rest: &'a [u8],
    sum: DefaultHasher,
    stop: F,
}

impl<'a, F: FnMut() -> bool> Decoder<'a, F> {
    fn bytes(&mut self, len: usize) -> io::Result<&'a [u8]> {
        let (data, rest) = self.rest.split_at_checked(len).ok_or_else(invalid)?;
        self.rest = rest;
        for chunk in data.chunks(CHUNK) {
            check_stop(&mut self.stop)?;
            self.sum.write(chunk);
        }
        Ok(data)
    }

    fn len(&mut self) -> io::Result<usize> {
        u64::from_le_bytes(self.bytes(8)?.try_into().unwrap())
            .try_into()
            .map_err(|_| invalid())
    }

    fn table<T: Plain>(&mut self) -> io::Result<Vec<T>> {
        let n = self.len()?;
        let data = self.bytes(n.checked_mul(size_of::<T>()).ok_or_else(invalid)?)?;
        let mut values = Vec::<T>::new();
        values.try_reserve_exact(n).map_err(|_| invalid())?;
        // Unaligned disk bytes are copied into aligned storage before typed access.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), values.as_mut_ptr().cast(), data.len());
            values.set_len(n);
        }
        Ok(values)
    }

    fn pool(&mut self) -> io::Result<Pool> {
        let len = self.len()?;
        let data = self.bytes(len)?;
        self.bytes(spare(len))?;
        if data.first() != Some(&0) || data.last() != Some(&0) || std::str::from_utf8(data).is_err()
        {
            return Err(invalid());
        }
        Ok(Pool::View {
            map: self.map.clone(),
            offset: data.as_ptr() as usize - self.map.view.Value as usize,
            len,
            capacity: len + spare(len),
        })
    }
}

impl Index {
    pub fn save(&self, path: &Path, stop: impl FnMut() -> bool) -> io::Result<()> {
        crate::write_atomic(path, |file| {
            let mut w = Encoder {
                out: BufWriter::with_capacity(128 << 10, file),
                sum: DefaultHasher::new(),
                stop,
            };
            w.bytes(MAGIC)?;
            w.bytes(&[elevated()])?;
            w.bytes(self.root.as_bytes())?;
            w.bytes(&[0])?;
            w.table(&[self.checkpoint.stamp])?;
            w.table(&self.checkpoint.dirs)?;
            w.table(&self.nodes)?;
            w.table(&self.case_pages)?;
            w.table(&self.capitals)?;
            w.table(&self.grams)?;
            w.table(&self.aliases)?;
            w.table(&self.alias_grams)?;
            w.pool(&self.names)?;
            w.pool(&self.phonetic)?;
            w.out.write_all(&w.sum.finish().to_le_bytes())?;
            w.out.flush()
        })
    }

    pub fn load(
        path: &Path,
        root: &str,
        budget: usize,
        stop: impl Fn() -> bool,
    ) -> io::Result<Self> {
        use std::os::windows::fs::MetadataExt;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = file.metadata()?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() > budget.min(isize::MAX as usize) as u64
            || meta.len() < 16
        {
            return Err(invalid());
        }
        let mut magic = [0; 16];
        (&file).read_exact(&mut magic)?;
        if &magic != MAGIC {
            use std::io::Seek;
            (&file).rewind()?;
            return Self::read_snapshot(
                BufReader::with_capacity(128 << 10, file),
                root,
                budget,
                stop,
            );
        }
        // Deny external writes for the view's lifetime. Atomic replacement keeps old views valid.
        let view = unsafe {
            let section =
                CreateFileMappingW(file.as_raw_handle(), null(), PAGE_WRITECOPY, 0, 0, null());
            if section.is_null() {
                return Err(io::Error::last_os_error());
            }
            let view = MapViewOfFile(section, FILE_MAP_COPY, 0, 0, 0);
            CloseHandle(section);
            view
        };
        if view.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        let map = Rc::new(Mapping { view, _file: file });
        let rest =
            unsafe { slice::from_raw_parts(map.view.Value.cast::<u8>(), meta.len() as usize) };
        let mut d = Decoder {
            map,
            rest,
            stop,
            sum: DefaultHasher::new(),
        };
        if d.bytes(16)? != MAGIC
            || d.bytes(1)? != [elevated()]
            || d.bytes(root.len())? != root.as_bytes()
            || d.bytes(1)? != [0]
        {
            return Err(invalid());
        }
        let mut ix = Self::new(root);
        let stamp = d.table::<[u64; 4]>()?;
        if stamp.len() != 1 {
            return Err(invalid());
        }
        ix.checkpoint.stamp = stamp[0];
        ix.checkpoint.dirs = d.table()?;
        ix.nodes = d.table()?;
        ix.case_pages = d.table()?;
        ix.capitals = d.table()?;
        ix.grams = d.table()?;
        ix.aliases = d.table()?;
        ix.alias_grams = d.table()?;
        ix.names = d.pool()?;
        ix.phonetic = d.pool()?;
        if d.rest != d.sum.finish().to_le_bytes() || ix.bytes() > budget {
            return Err(invalid());
        }
        ix.validate(budget, d.stop)?;
        ix.live = true;
        Ok(ix)
    }

    fn validate(&mut self, budget: usize, mut stop: impl FnMut() -> bool) -> io::Result<()> {
        if !matches!(
            self.nodes.first(),
            Some(Node {
                start: 0,
                parent: DIR
            })
        ) || self.case_pages.len()
            != if self.nodes.len() == 1 {
                0
            } else {
                self.names.len().div_ceil(CASE_BLOCK)
            }
            || self
                .case_pages
                .iter()
                .any(|&p| p != u32::MAX && p as usize >= self.capitals.len())
            || self.grams.len()
                != if self.nodes.len() == 1 {
                    0
                } else {
                    self.names.len().div_ceil(BLOCK * 64)
                }
            || self.alias_grams.len()
                != if self.aliases.is_empty() {
                    0
                } else {
                    self.phonetic.len().div_ceil(BLOCK * 64)
                }
            || self.end_offset(1) != 1
        {
            return Err(invalid());
        }
        let mut depths = HashMap::from([(0, self.root.len())]);
        let (mut last_parent, mut parent_depth) = (0, self.root.len());
        for i in 1..self.nodes.len() {
            if i.is_multiple_of(4096) {
                check_stop(&mut stop)?;
                if self.bytes() > budget {
                    return Err(invalid());
                }
            }
            let id = i as u32;
            let n = self.nodes[i];
            let start = n.start as usize;
            let end = self.end_offset(id + 1);
            if start >= end
                || end - start <= 1
                || end > self.names.len()
                || end - start > 766
                || self.names[end - 1] != 0
            {
                return Err(invalid());
            }
            let name = &self.names[start..end - 1];
            if matches!(name, b"." | b"..")
                || name.iter().any(|b| matches!(b, 0 | b'\\' | b'/' | b':'))
            {
                return Err(invalid());
            }
            if n.parent == DEAD {
                self.removed += 1;
                continue;
            }
            let parent = n.parent();
            if parent != last_parent {
                parent_depth = *depths.get(&parent).ok_or_else(invalid)?;
                last_parent = parent;
            }
            let depth = parent_depth + (end - start);
            if depth > 3 * 32767 {
                return Err(invalid());
            }
            if self.folder(id) {
                depths.insert(id, depth);
            }
            self.link(parent, id);
        }
        if self.checkpoint.stamp != [0; 4] {
            for &[_, id] in &self.checkpoint.dirs {
                if id >= self.nodes.len() as u64 || depths.remove(&(id as u32)).is_none() {
                    return Err(invalid());
                }
            }
            if !depths.is_empty()
                || self
                    .checkpoint
                    .dirs
                    .windows(2)
                    .any(|p| p[0][0] != 0 && p[0][0] >= p[1][0])
            {
                return Err(invalid());
            }
        } else if !self.checkpoint.dirs.is_empty() {
            return Err(invalid());
        }
        let (mut prev, mut start) = (0, 1);
        for (i, &[off, id]) in self.aliases.iter().enumerate() {
            if i.is_multiple_of(4096) {
                check_stop(&mut stop)?;
            }
            let end = self
                .aliases
                .get(i + 1)
                .map_or(self.phonetic.len(), |a| a[0] as usize);
            let pair = self.phonetic.get(start..end).ok_or_else(invalid)?;
            if off as usize != start
                || id <= prev
                || id as usize >= self.nodes.len()
                || pair.last() != Some(&0)
                || memchr::memchr_iter(0, pair).count() != 2
            {
                return Err(invalid());
            }
            prev = id;
            start = end;
        }
        if start != self.phonetic.len() || self.bytes() > budget {
            return Err(invalid());
        }
        Ok(())
    }
}
