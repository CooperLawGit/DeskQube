use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::null_mut,
};
mod mft;
use windows_sys::Win32::{
    Foundation::ERROR_HANDLE_EOF,
    Storage::FileSystem::*,
    System::{Ioctl::*, IO::DeviceIoControl},
};

pub(super) struct Volume(File);

#[derive(Default)]
pub(super) struct Checkpoint {
    // Volume serial, root file ID, journal ID, first USN not covered by the snapshot.
    pub stamp: [u64; 4],
    // Sorted [full file ID, node ID]. Zero file IDs are directories to retry.
    pub dirs: Vec<[u64; 2]>,
}

struct Record<'a> {
    id: u64,
    parent: u64,
    reason: u32,
    attrs: u32,
    raw: &'a [u8],
}

pub(super) fn decode(raw: &[u8]) -> Option<String> {
    let mut words = [0u16; 255];
    let name = words.get_mut(..raw.len() / 2)?;
    for (slot, b) in name.iter_mut().zip(raw.as_chunks::<2>().0) {
        *slot = u16::from_le_bytes(*b);
    }
    String::from_utf16(name).ok()
}

// Both enumeration and journal reads return packed, variable-length USN_RECORD_V2s.
fn parse(bytes: &[u8]) -> Option<(Record<'_>, &[u8])> {
    let len = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let r = bytes.get(..len)?;
    if len < 60 || !len.is_multiple_of(8) || r[4..6] != [2, 0] {
        return None;
    }
    let size = u16::from_le_bytes([r[56], r[57]]) as usize;
    let off = u16::from_le_bytes([r[58], r[59]]) as usize;
    if off < 60 || (off | size) & 1 != 0 {
        return None;
    }
    Some((
        Record {
            id: u64::from_le_bytes(r[8..16].try_into().ok()?),
            parent: u64::from_le_bytes(r[16..24].try_into().ok()?),
            reason: u32::from_le_bytes(r[40..44].try_into().ok()?),
            attrs: u32::from_le_bytes(r[52..56].try_into().ok()?),
            raw: r.get(off..off + size)?,
        },
        &bytes[len..],
    ))
}

impl Volume {
    pub(super) fn open(root: &str) -> Option<Self> {
        let drive = root.get(..2)?;
        if root.as_bytes().get(2) != Some(&b'\\') {
            return None;
        }
        if !matches!(drive.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':']) {
            return None;
        }
        let mut fs = [0; 16];
        if unsafe {
            GetVolumeInformationW(
                crate::wide(&root[..3]).as_ptr(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        } == 0
            || !fs.starts_with(&[78, 84, 70, 83, 0])
        {
            return None;
        }
        OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(&root[..3])
            .ok()
            .map(Self)
    }

    fn ioctl<T>(&self, code: u32, arg: &T, out: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        let ok = unsafe {
            DeviceIoControl(
                self.0.as_raw_handle(),
                code,
                std::ptr::from_ref(arg).cast(),
                size_of::<T>() as u32,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut n,
                null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    fn query(&self) -> io::Result<USN_JOURNAL_DATA_V0> {
        let mut data = [0u8; 128];
        let n = self.ioctl(FSCTL_QUERY_USN_JOURNAL, &(), &mut data)?;
        if n < size_of::<USN_JOURNAL_DATA_V0>() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(unsafe { data.as_ptr().cast::<USN_JOURNAL_DATA_V0>().read_unaligned() })
    }

    fn read(&self, id: u64, start: i64, buf: &mut [u8]) -> io::Result<usize> {
        let input = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: start,
            ReasonMask: USN_REASON_FILE_CREATE
                | USN_REASON_FILE_DELETE
                | USN_REASON_RENAME_OLD_NAME
                | USN_REASON_RENAME_NEW_NAME
                | USN_REASON_REPARSE_POINT_CHANGE
                | USN_REASON_SECURITY_CHANGE
                | USN_REASON_HARD_LINK_CHANGE,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: id,
            MinMajorVersion: 2,
            MaxMajorVersion: 2,
        };
        self.ioctl(FSCTL_READ_USN_JOURNAL, &input, buf)
            .or_else(|_| self.ioctl(FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, &input, buf))
    }
}

// Use the full file reference, including its sequence number. A reused MFT slot is a new file.
pub(super) fn identity(path: &str) -> Option<(u64, u64)> {
    directory(path).ok().map(|(_, key)| key)
}

pub(super) fn directory(path: &str) -> io::Result<(File, (u64, u64))> {
    let file = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let key = directory_key(&file)?;
    Ok((file, key))
}

fn directory_key(file: &File) -> io::Result<(u64, u64)> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
        != FILE_ATTRIBUTE_DIRECTORY
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let id = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), id))
}

impl Checkpoint {
    fn lookup(&self, key: u64) -> Option<u32> {
        if key == 0 {
            return None;
        }
        let i = self.dirs.binary_search_by_key(&key, |d| d[0]).ok()?;
        self.dirs[i][1].try_into().ok()
    }

    fn covers(&self, head: [u64; 4], first: u64) -> bool {
        self.stamp[..3] == head[..3]
            && (first..=head[3]).contains(&self.stamp[3])
            && self.lookup(head[1]) == Some(0)
    }
}

#[derive(Default)]
pub(super) struct Changes {
    pub dirty: BTreeSet<u32>,
    pub remove: BTreeSet<u32>,
}

impl Changes {
    fn add(&mut self, saved: &Checkpoint, record: &Record<'_>) -> Option<()> {
        // The journal names only one hard link, which can be outside the selected tree.
        if record.reason & USN_REASON_HARD_LINK_CHANGE != 0 || record.raw.len() > 510 {
            return None;
        }
        if record.attrs & FILE_ATTRIBUTE_DIRECTORY == 0
            && record.reason & USN_REASON_SECURITY_CHANGE != 0
            && record.reason & !(USN_REASON_SECURITY_CHANGE | USN_REASON_CLOSE) == 0
        {
            return Some(());
        }
        if let Some(parent) = saved.lookup(record.parent) {
            self.dirty.insert(parent);
        }
        if let Some(id) = saved.lookup(record.id) {
            if id == 0 {
                return None;
            }
            self.remove.insert(id);
        }
        Some(())
    }
}

impl Volume {
    pub(super) fn head(&self, root: &str) -> Option<([u64; 4], u64)> {
        let (serial, id) = identity(root)?;
        // An ancestor can be a mount point even when the selected directory is not.
        if directory_key(&self.0).ok()?.0 != serial {
            return None;
        }
        let data = self.query().ok()?;
        Some((
            [serial, id, data.UsnJournalID, data.NextUsn.try_into().ok()?],
            data.FirstUsn.max(data.LowestValidUsn).try_into().ok()?,
        ))
    }

    pub(super) fn changes(
        &self,
        saved: &Checkpoint,
        head: [u64; 4],
        first: u64,
        stop: impl Fn() -> bool,
    ) -> Option<Changes> {
        if !saved.covers(head, first) {
            return None;
        }
        let mut start = saved.stamp[3];
        let mut delta = Changes::default();
        // Retry previously inaccessible folders even if their ACL change was not visible.
        for &[_, id] in saved.dirs.iter().take_while(|d| d[0] == 0) {
            delta.dirty.insert(id.try_into().ok()?);
        }
        let mut buf = vec![0; 256 << 10];
        while start < head[3] {
            if stop() {
                return None;
            }
            let len = self.read(head[2], start.try_into().ok()?, &mut buf).ok()?;
            let mut page = buf.get(8..len)?;
            let next = u64::from_le_bytes(buf[..8].try_into().ok()?);
            if next <= start || next > i64::MAX as u64 {
                return None;
            }
            start = next;
            while !page.is_empty() {
                let (record, tail) = parse(page)?;
                delta.add(saved, &record)?;
                page = tail;
            }
        }
        let info = self.query().ok()?;
        if info.UsnJournalID != head[2] || info.FirstUsn as u64 > saved.stamp[3] {
            return None;
        }
        Some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_fail_closed_on_unknown_or_truncated_input() {
        let mut data = [0u8; 72];
        data[..4].copy_from_slice(&72u32.to_le_bytes());
        data[4] = 2;
        data[8] = 12;
        data[16] = 5;
        data[56] = 6;
        data[58] = 60;
        data[60] = b'a';
        data[62] = b'b';
        data[64] = b'c';
        let (record, tail) = parse(&data).unwrap();
        assert_eq!((record.id, record.parent, tail.len()), (12, 5, 0));
        assert_eq!(decode(record.raw).unwrap(), "abc");
        for n in 0..data.len() {
            assert!(parse(&data[..n]).is_none());
        }
        for (at, val) in [(0, 0), (0, 65), (4, 3), (56, 7), (58, 59), (58, 68)] {
            let mut bad = data;
            bad[at] = val;
            assert!(parse(&bad).is_none());
        }
    }

    #[test]
    fn journal_plan_rejects_gaps_and_only_lists_necessary_folders() {
        let saved = Checkpoint {
            stamp: [3, 5, 7, 200],
            dirs: vec![[0, 3], [5, 0], [10, 1], [11, 2]],
        };
        assert_eq!(saved.lookup(0), None);
        assert!(saved.covers([3, 5, 7, 300], 200));
        for stamp in [
            [1, 5, 7, 300],
            [3, 4, 7, 300],
            [3, 5, 8, 300],
            [3, 5, 7, 199],
        ] {
            assert!(!saved.covers(stamp, 150));
        }
        assert!(!saved.covers([3, 5, 7, 300], 201));
        let mut changes = Changes::default();
        let mut record = Record {
            id: 42,
            parent: 10,
            reason: USN_REASON_FILE_CREATE,
            attrs: 0,
            raw: &[],
        };
        changes.add(&saved, &record).unwrap();
        changes.add(&saved, &record).unwrap();
        record.parent = 50;
        changes.add(&saved, &record).unwrap();
        assert_eq!(changes.dirty.len(), 1);
        assert!(changes.dirty.contains(&1));
        record.id = 11;
        record.parent = 5;
        record.reason = USN_REASON_RENAME_OLD_NAME;
        changes.add(&saved, &record).unwrap();
        assert!(changes.remove.contains(&2));
        assert!(changes.dirty.contains(&0));
        record.reason = USN_REASON_HARD_LINK_CHANGE;
        assert!(changes.add(&saved, &record).is_none());
    }

    #[test]
    #[ignore = "read-only check of local journal visibility for a controlled directory"]
    fn local_journal_detects_file_and_folder_changes() {
        let path = std::env::current_exe()
            .unwrap()
            .with_extension("journal-test");
        std::fs::create_dir(&path).unwrap();
        let dir = path.to_str().unwrap();
        let volume = Volume::open(dir).unwrap();
        let (stamp, _) = volume.head(dir).unwrap();
        let saved = Checkpoint {
            stamp,
            dirs: vec![[stamp[1], 0]],
        };
        let sub = path.join("测试目录");
        std::fs::create_dir(&sub).unwrap();
        std::fs::remove_dir(&sub).unwrap();
        let (head, first) = volume.head(dir).unwrap();
        let delta = volume.changes(&saved, head, first, || false);
        std::fs::remove_dir(path).unwrap();
        assert!(delta.unwrap().dirty.contains(&0));
    }

    #[test]
    #[ignore = "requires a readable NTFS journal and another local volume"]
    fn another_volume_cannot_validate_the_cache() {
        let root = std::env::current_dir().unwrap();
        let root = root.to_str().unwrap();
        let v = Volume::open(root).unwrap();
        let serial = identity(root).unwrap().0;
        let other = crate::search::worker::drives()
            .into_iter()
            .find(|d| identity(d).is_some_and(|info| info.0 != serial))
            .unwrap();
        assert!(v.head(&other).is_none());
    }

    #[test]
    #[ignore = "read-only capability check on the checkout volume"]
    fn volume_capabilities() {
        let root = std::env::current_dir().unwrap();
        let root = root.to_str().unwrap();
        let volume = Volume::open(root).unwrap();
        let info = volume.query().unwrap();
        assert!(info.NextUsn >= info.FirstUsn);
        let mut buf = vec![0u8; 1 << 20];
        let mut input: QUERY_FILE_LAYOUT_INPUT = unsafe { std::mem::zeroed() };
        input.Flags = QUERY_FILE_LAYOUT_INCLUDE_NAMES | QUERY_FILE_LAYOUT_RESTART;
        let layout =
            Volume::raw(root).and_then(|v| v.ioctl(FSCTL_QUERY_FILE_LAYOUT, &input, &mut buf));
        println!(
            "NTFS journal=true, read={:?}, MFT={:?}",
            volume.read(info.UsnJournalID, info.NextUsn, &mut buf),
            layout
        );
    }
}
