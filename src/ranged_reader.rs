//! A `Read + Seek` window over a byte range of a file.
//!
//! Lets `zip` / our pak reader read data nested inside the APK (the OBB, and a
//! `.pak` stored inside the OBB) in place, without copying multi-GB blobs to a
//! temp file. Valid only when the nested data is *stored* (uncompressed) so its
//! bytes are contiguous in the underlying file.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

pub struct RangedReader {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl RangedReader {
    pub fn new(mut file: File, start: u64, len: u64) -> io::Result<Self> {
        // Reject a window that doesn't actually fit in the file, so an over-claimed nested size
        // (from an untrusted OBB/pak header) fails fast here with a clear message instead of being
        // discovered indirectly by a short read deeper in. Also keeps `seek(End)` honest.
        let file_len = file.metadata()?.len();
        if start > file_len || start.checked_add(len).is_none_or(|end| end > file_len) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("ranged window [{start}, {start}+{len}) exceeds file size {file_len}"),
            ));
        }
        file.seek(SeekFrom::Start(start))?;
        Ok(Self {
            file,
            start,
            len,
            pos: 0,
        })
    }
}

impl Read for RangedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let remaining = self.len - self.pos;
        let to_read = remaining.min(buf.len() as u64) as usize;
        let n = self.file.read(&mut buf[..to_read])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for RangedReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i64 = match pos {
            SeekFrom::Start(o) => o as i64,
            SeekFrom::End(o) => self.len as i64 + o,
            SeekFrom::Current(o) => self.pos as i64 + o,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start of range",
            ));
        }
        self.pos = target as u64;
        self.file.seek(SeekFrom::Start(self.start + self.pos))?;
        Ok(self.pos)
    }
}
