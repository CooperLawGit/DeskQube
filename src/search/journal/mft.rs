use super::*;
use crate::search::index::Index;
use std::collections::{HashMap, VecDeque};

// QUERY_FILE_LAYOUT can enumerate all names of a record, including hard links.
// Only attempt it for a whole drive, never widen a user-selected directory scope.
#[derive(Default)]
struct Tree {
    heads: HashMap<u64, u32>,
    links: Vec<Link>,
    names: String,
}

struct Link {
    directory: u64,
    start: u32,
    next: u32,
}

fn dword(r: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        r.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn reference(r: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        r.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

impl Tree {
    fn bytes(&self) -> usize {
        self.names.capacity()
            + self.links.capacity() * size_of::<Link>()
            + self.heads.capacity() * 24
    }

    fn page(&mut self, buf: &[u8], budget: usize) -> Option<()> {
        let count = dword(buf, 0)?;
        let first = dword(buf, 4)? as usize;
        if count == 0 || first < 16 {
            return None;
        }
        let mut row = buf.get(first..)?;
        for i in 0..count {
            if dword(row, 0)? != 1 {
                return None;
            }
            let next = dword(row, 4)? as usize;
            if (i + 1 == count) != (next == 0) {
                return None;
            }
            let size = if next == 0 { row.len() } else { next };
            if size < 40 {
                return None;
            }
            let (entry, tail) = row.split_at_checked(size)?;
            row = tail;
            let id = reference(entry, 16)?;
            let attrs = dword(entry, 12)?;
            let mut offset = dword(entry, 24)? as usize;
            if offset == 0 {
                continue;
            }
            if offset < 40 {
                return None;
            }
            let mut name = entry.get(offset..)?;
            loop {
                offset = dword(name, 0)? as usize;
                let flags = dword(name, 4)?;
                let parent = reference(name, 8)?;
                let len = dword(name, 16)? as usize;
                if len == 0
                    || len > 510
                    || !len.is_multiple_of(2)
                    || (offset != 0 && offset < 24 + len)
                {
                    return None;
                }
                let raw = name.get(24..24 + len)?;
                if id & 0x0000_ffff_ffff_ffff >= 16
                    && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0
                    && (flags & FILE_LAYOUT_NAME_ENTRY_DOS == 0
                        || flags & FILE_LAYOUT_NAME_ENTRY_PRIMARY != 0)
                {
                    let text = decode(raw)?;
                    if matches!(text.as_str(), "." | "..") || text.contains(['\\', '/', ':', '\0'])
                    {
                        return None;
                    }
                    let slot = self.links.len().try_into().ok()?;
                    let next = self.heads.insert(parent, slot).unwrap_or(u32::MAX);
                    self.links.push(Link {
                        directory: if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                            id
                        } else {
                            0
                        },
                        start: self.names.len().try_into().ok()?,
                        next,
                    });
                    self.names.push_str(&text);
                    if self.bytes() > budget {
                        return None;
                    }
                }
                if offset == 0 {
                    break;
                }
                name = name.get(offset..)?;
            }
        }
        Some(())
    }

    fn build(
        mut self,
        root: &str,
        root_key: u64,
        budget: usize,
        allowed: impl Fn(u64, &str) -> bool,
        stop: impl Fn() -> bool,
    ) -> Option<(Index, usize)> {
        let mut ix = Index::new(root);
        let mut queue = VecDeque::from([(root_key, 0)]);
        let mut skipped = 0;
        let used = self.bytes();
        while let Some((key, parent)) = queue.pop_front() {
            if stop() {
                return None;
            }
            if parent != 0 && !allowed(key, &ix.path(parent)) {
                ix.checkpoint.dirs.push([0, u64::from(parent)]);
                skipped += 1;
                continue;
            }
            ix.checkpoint.dirs.push([key, u64::from(parent)]);
            let Some(mut link) = self.heads.remove(&key) else {
                continue;
            };
            while link != u32::MAX {
                if ix.len().is_multiple_of(4096) && (stop() || ix.bytes() + used > budget) {
                    return None;
                }
                let i = link as usize;
                let e = &self.links[i];
                let end = self
                    .links
                    .get(i + 1)
                    .map_or(self.names.len(), |l| l.start as usize);
                let id = ix.insert(parent, &self.names[e.start as usize..end], e.directory != 0);
                if e.directory != 0 {
                    queue.push_back((e.directory, id));
                }
                link = e.next;
            }
        }
        (ix.len() > 0 && ix.bytes() <= budget).then_some((ix, skipped))
    }
}

impl Volume {
    pub(super) fn raw(root: &str) -> io::Result<Self> {
        OpenOptions::new()
            .read(true)
            .open(format!(r"\\.\{}", &root[..2]))
            .map(Self)
    }

    pub(in crate::search) fn bootstrap(
        root: &str,
        budget: usize,
        stop: impl Fn() -> bool,
    ) -> Option<(Index, usize)> {
        if root.len() != 3 || !root.ends_with('\\') {
            return None;
        }
        let volume = Self::raw(root).ok()?;
        let (serial, key) = identity(root)?;
        let mut input: QUERY_FILE_LAYOUT_INPUT = unsafe { std::mem::zeroed() };
        input.Flags = QUERY_FILE_LAYOUT_INCLUDE_NAMES | QUERY_FILE_LAYOUT_RESTART;
        let mut tree = Tree::default();
        let mut buf = vec![0; 1 << 20];
        loop {
            if stop() {
                return None;
            }
            match volume.ioctl(FSCTL_QUERY_FILE_LAYOUT, &input, &mut buf) {
                Ok(n) => tree.page(buf.get(..n)?, budget / 2)?,
                Err(e) if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) => break,
                Err(_) => return None,
            }
            input.Flags = QUERY_FILE_LAYOUT_INCLUDE_NAMES;
        }
        tree.build(
            root,
            key,
            budget,
            |id, path| identity(path) == Some((serial, id)),
            stop,
        )
    }
}

#[test]
fn layout_links_out_of_order_and_permissions() {
    let mut page = vec![0u8; 16];
    let add = |page: &mut Vec<u8>, id: u64, attrs: u32, names: &[(u64, &str, u32)]| {
        let start = page.len();
        page.resize(start + 40, 0);
        page[start] = 1;
        page[start + 12..start + 16].copy_from_slice(&attrs.to_le_bytes());
        page[start + 16..start + 24].copy_from_slice(&id.to_le_bytes());
        page[start + 24] = 40;
        for (i, &(parent, name, flags)) in names.iter().enumerate() {
            let offset = page.len();
            let name = name
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>();
            let len = (24 + name.len()).next_multiple_of(8);
            page.resize(offset + len, 0);
            if i + 1 < names.len() {
                page[offset] = len as u8;
            }
            page[offset + 4..offset + 8].copy_from_slice(&flags.to_le_bytes());
            page[offset + 8..offset + 16].copy_from_slice(&parent.to_le_bytes());
            page[offset + 16] = name.len() as u8;
            page[offset + 24..offset + 24 + name.len()].copy_from_slice(&name);
        }
        page[0] += 1;
        page[4] = 16;
        page[start + 4] = (page.len() - start) as u8;
        start
    };
    add(
        &mut page,
        80,
        0,
        &[
            (30, "英雄.lua", 1),
            (5, "Link.lua", 1),
            (5, "SHORT~1.LUA", 2),
        ],
    );
    add(&mut page, 30, FILE_ATTRIBUTE_DIRECTORY, &[(5, "Folder", 1)]);
    add(&mut page, 50, FILE_ATTRIBUTE_DIRECTORY, &[(5, "Hidden", 1)]);
    add(&mut page, 51, 0, &[(50, "secret.lua", 1)]);
    let last = add(
        &mut page,
        70,
        FILE_ATTRIBUTE_REPARSE_POINT,
        &[(5, "junction", 1)],
    );
    page[last + 4] = 0;
    for n in 0..page.len() - 2 {
        assert!(Tree::default().page(&page[..n], 1 << 20).is_none(), "{n}");
    }
    let mut tree = Tree::default();
    tree.page(&page, 1 << 20).unwrap();
    let (ix, skipped) = tree
        .build(r"D:\", 5, 1 << 20, |id, _| id != 50, || false)
        .unwrap();
    assert_eq!((ix.len(), skipped), (4, 1));
    assert_eq!(
        ix.search("yx", || false).unwrap()[0].path,
        r"D:\Folder\英雄.lua"
    );
    assert_eq!(ix.search("ext:lua", || false).unwrap().len(), 2);
    assert!(ix.search("secret", || false).unwrap().is_empty());
    assert!(ix.search("junction", || false).unwrap().is_empty());
    assert!(Tree::default().page(&page, 16).is_none());
    page[20] = 8;
    assert!(Tree::default().page(&page, 1 << 20).is_none());
}
