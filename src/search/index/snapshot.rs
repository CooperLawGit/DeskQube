use super::Index;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hasher},
    io::{self, BufWriter, Read, Write},
    path::Path,
};

// Store only live names in breadth-first order. Rebuild offsets and filters locally.
// Each directory ends with a zero length. Bit 15 marks a directory.
const VERSION: &[u8] = b"DeskQubeSearch\x01";

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl Index {
    pub fn save(&self, path: &Path, stop: impl FnMut() -> bool) -> io::Result<()> {
        crate::write_atomic(path, |file| {
            let mut out = BufWriter::with_capacity(128 * 1024, file);
            self.write_snapshot(&mut out, stop)?;
            out.flush()
        })
    }

    pub fn write_snapshot(
        &self,
        mut out: impl Write,
        mut stop: impl FnMut() -> bool,
    ) -> io::Result<()> {
        let mut sum = DefaultHasher::new();
        out.write_all(VERSION)?;
        out.write_all(self.root.as_bytes())?;
        out.write_all(&[0])?;
        let mut todo = VecDeque::from([0]);
        let mut bytes = Vec::new();
        while let Some(dir) = todo.pop_front() {
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            for id in self.children(dir) {
                if id.is_multiple_of(4096) && stop() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                bytes.clear();
                bytes.extend_from_slice(self.name(id));
                self.restore_case(id, &mut bytes);
                let mut tag = bytes.len() as u16;
                if self.folder(id) {
                    tag |= 0x8000;
                    todo.push_back(id);
                }
                sum.write_u16(tag);
                sum.write(&bytes);
                out.write_all(&tag.to_le_bytes())?;
                out.write_all(&bytes)?;
            }
            sum.write_u16(0);
            out.write_all(&[0, 0])?;
        }
        out.write_all(&sum.finish().to_le_bytes())
    }

    pub fn read_snapshot(
        mut input: impl Read,
        root: &str,
        budget: usize,
        stop: impl Fn() -> bool,
    ) -> io::Result<Self> {
        let mut header = vec![0; VERSION.len() + root.len() + 1];
        input.read_exact(&mut header)?;
        if !header.starts_with(VERSION)
            || &header[VERSION.len()..header.len() - 1] != root.as_bytes()
            || header.last() != Some(&0)
        {
            return Err(invalid());
        }
        let mut sum = DefaultHasher::new();
        let mut ix = Index::new(root);
        let mut todo = VecDeque::from([(0, root.len())]);
        let mut buf = [0; 3 * 255];
        while let Some((parent, depth)) = todo.pop_front() {
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            loop {
                if ix.len().is_multiple_of(4096) && stop() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let mut raw = [0; 2];
                input.read_exact(&mut raw)?;
                let tag = u16::from_le_bytes(raw);
                sum.write_u16(tag);
                if tag == 0 {
                    break;
                }
                let len = (tag & 0x7fff) as usize;
                if len == 0
                    || len > buf.len()
                    || depth + len + 1 > 3 * 32767
                    || ix.bytes() >= budget
                {
                    return Err(invalid());
                }
                input.read_exact(&mut buf[..len])?;
                sum.write(&buf[..len]);
                let name = std::str::from_utf8(&buf[..len]).map_err(|_| invalid())?;
                if matches!(name, "." | "..")
                    || name.bytes().any(|b| matches!(b, b'\\' | b'/' | b':' | 0))
                {
                    return Err(invalid());
                }
                let folder = tag & 0x8000 != 0;
                let id = ix.insert(parent, name, folder);
                if folder {
                    todo.push_back((id, depth + len + 1));
                }
            }
        }
        let mut check = [0; 8];
        input.read_exact(&mut check)?;
        if check != sum.finish().to_le_bytes() || input.read(&mut [0])? != 0 {
            return Err(invalid());
        }
        Ok(ix)
    }
}
