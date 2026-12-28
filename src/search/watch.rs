use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::ERROR_NOTIFY_ENUM_DIR,
    Storage::FileSystem::*,
    System::{Threading::CreateEventW, IO::*},
};

pub fn event() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

// Only the worker owns the directory handle. Both buffers stay pinned until completion.
pub struct Watch {
    dir: File,
    op: Box<OVERLAPPED>,
    buf: Box<[u32]>,
    pending: bool,
}

impl Watch {
    pub fn new(root: &str) -> io::Result<Self> {
        let dir = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(root)?;
        let mut w = Self {
            dir,
            op: Box::new(unsafe { std::mem::zeroed() }),
            buf: vec![0; 16384].into_boxed_slice(),
            pending: false,
        };
        w.arm()?;
        Ok(w)
    }

    pub fn handle(&self) -> *mut std::ffi::c_void {
        self.dir.as_raw_handle()
    }

    fn arm(&mut self) -> io::Result<()> {
        *self.op = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            ReadDirectoryChangesW(
                self.handle(),
                self.buf.as_mut_ptr().cast(),
                (self.buf.len() * 4) as u32,
                1,
                FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_FILE_NAME,
                null_mut(),
                &mut *self.op,
                None,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            self.pending = true;
            Ok(())
        }
    }

    // Empty completion means the OS notification queue overflowed. Rebuild that drive.
    pub fn read(&mut self) -> io::Result<Vec<String>> {
        let mut n = 0;
        self.pending = false;
        if unsafe { GetOverlappedResult(self.handle(), &*self.op, &mut n, 1) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                return Err(error);
            }
            n = 0;
        }
        let mut paths = Vec::new();
        let mut bytes = n as usize;
        let mut offset = 0;
        while bytes >= 12 {
            let next = self.buf[offset] as usize;
            let len = self.buf[offset + 2] as usize;
            if len == 0
                || !len.is_multiple_of(2)
                || len > bytes - 12
                || (next != 0 && (next < 12 + len || next > bytes || !next.is_multiple_of(4)))
            {
                paths.clear();
                break;
            }
            // FILE_NOTIFY_INFORMATION stores a counted UTF-16 relative name after three DWORDs.
            let name = unsafe {
                std::slice::from_raw_parts(self.buf.as_ptr().add(offset + 3).cast::<u16>(), len / 2)
            };
            if let Ok(path) = String::from_utf16(name) {
                paths.push(path);
            }
            if next == 0 {
                break;
            }
            offset += next / 4;
            bytes -= next;
        }
        self.arm()?;
        Ok(paths)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if !self.pending {
            return;
        }
        unsafe {
            CancelIoEx(self.handle(), &*self.op);
            GetOverlappedResult(self.handle(), &*self.op, &mut 0, 1);
        }
    }
}
