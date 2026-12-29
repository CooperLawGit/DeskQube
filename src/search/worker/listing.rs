use super::*;
use windows_sys::Win32::Storage::FileSystem::{
    FileFullDirectoryInfo, GetFileInformationByHandleEx, FILE_FULL_DIR_INFO,
};

type Entry = io::Result<(String, u32)>;
pub(super) type Listing = io::Result<(Box<dyn Iterator<Item = Entry> + Send>, Option<(u64, u64)>)>;

// With the journal enabled, use one handle for both identity and enumeration.
pub(super) fn listing(path: &str, track: bool) -> Listing {
    if track {
        match journal::directory(path) {
            Ok((dir, key)) => {
                let mut native = Entries {
                    dir,
                    buf: vec![0; 32 << 10],
                    offset: None,
                    done: false,
                };
                match native.fill() {
                    Ok(()) => return Ok((Box::new(native), Some(key))),
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
                    Err(_) => (),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Err(e),
            Err(_) => (),
        }
    }
    let mut entries = fs::read_dir(path)?.peekable();
    entries.peek();
    let key = if track { journal::identity(path) } else { None };
    Ok((
        Box::new(entries.map(|entry| {
            let e = entry?;
            let name = e
                .file_name()
                .into_string()
                .map_err(|_| io::ErrorKind::InvalidData)?;
            Ok((name, e.metadata()?.file_attributes()))
        })),
        key,
    ))
}

struct Entries {
    dir: fs::File,
    buf: Vec<u8>,
    offset: Option<usize>,
    done: bool,
}

impl Entries {
    fn fill(&mut self) -> io::Result<()> {
        self.done = true;
        let ok = unsafe {
            GetFileInformationByHandleEx(
                self.dir.as_raw_handle(),
                FileFullDirectoryInfo,
                self.buf.as_mut_ptr().cast(),
                self.buf.len() as u32,
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
                return Err(e);
            }
        } else {
            self.offset = Some(0);
            self.done = false;
        }
        Ok(())
    }

    fn entry(&mut self, offset: usize) -> Option<Entry> {
        const NAME: usize = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);
        let row = self.buf.get(offset..)?;
        let word = |i: usize| Some(u32::from_le_bytes(row.get(i..i + 4)?.try_into().ok()?));
        let next = word(0)? as usize;
        let attrs = word(std::mem::offset_of!(FILE_FULL_DIR_INFO, FileAttributes))?;
        let size = word(std::mem::offset_of!(FILE_FULL_DIR_INFO, FileNameLength))? as usize;
        if size == 0 || size > 510 || !size.is_multiple_of(2) {
            return None;
        }
        if next != 0 {
            if next < NAME + size || next >= row.len() {
                return None;
            }
            self.offset = Some(offset + next);
        }
        Some(
            journal::decode(row.get(NAME..NAME + size)?)
                .map(|name| (name, attrs))
                .ok_or_else(|| io::ErrorKind::InvalidData.into()),
        )
    }
}

impl Iterator for Entries {
    type Item = Entry;
    fn next(&mut self) -> Option<Entry> {
        while !self.done {
            if let Some(offset) = self.offset.take() {
                match self.entry(offset) {
                    Some(Ok((name, _))) if matches!(name.as_str(), "." | "..") => continue,
                    Some(row) => return Some(row),
                    None => {
                        self.done = true;
                        return Some(Err(io::ErrorKind::InvalidData.into()));
                    }
                }
            } else if let Err(e) = self.fill() {
                return Some(Err(e));
            }
        }
        None
    }
}
