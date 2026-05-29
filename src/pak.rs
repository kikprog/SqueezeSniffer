//! Minimal, read-only Unreal Engine `.pak` index reader.
//!
//! We only need each entry's path + compressed/uncompressed size, so this reads
//! the footer and index without any decompression, AES, or Oodle. The binary
//! layout (footer trial-by-version, primary index -> full directory index ->
//! encoded-entries blob, and the encoded/full entry decode) is ported from
//! trumank/repak (MIT/Apache-2.0). Encrypted indexes are not supported.

use anyhow::{bail, Context, Result};
use std::io::{self, Cursor, Read, Seek, SeekFrom};

const MAGIC: u32 = 0x5A6F12E1;

#[derive(Clone)]
pub struct PakEntry {
    pub path: String,
    pub compressed: u64,
    pub uncompressed: u64,
}

pub struct PakIndex {
    pub version_major: u32,
    pub mount_point: String,
    pub entries: Vec<PakEntry>,
}

/// Little-endian primitive reads + Unreal FString.
trait Rd: Read {
    fn u8v(&mut self) -> io::Result<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn u32le(&mut self) -> io::Result<u32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn i32le(&mut self) -> io::Result<i32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(i32::from_le_bytes(b))
    }
    fn u64le(&mut self) -> io::Result<u64> {
        let mut b = [0u8; 8];
        self.read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn skip(&mut self, n: usize) -> io::Result<()> {
        let mut rem = n;
        let mut buf = [0u8; 512];
        while rem > 0 {
            let k = rem.min(buf.len());
            self.read_exact(&mut buf[..k])?;
            rem -= k;
        }
        Ok(())
    }
    /// Unreal FString: i32 length. Negative => UTF-16 (abs len), positive => UTF-8/ASCII.
    fn fstring(&mut self) -> io::Result<String> {
        let len = self.i32le()?;
        const MAX: i32 = 4 * 1024 * 1024; // 4 MiB — far beyond any real mount point / path
        if !(-MAX..=MAX).contains(&len) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "FString length out of range"));
        }
        if len < 0 {
            let n = (-len) as usize;
            let mut chars = Vec::with_capacity(n);
            for _ in 0..n {
                let mut b = [0u8; 2];
                self.read_exact(&mut b)?;
                chars.push(u16::from_le_bytes(b));
            }
            let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
            Ok(String::from_utf16_lossy(&chars[..end]))
        } else {
            let n = len as usize;
            let mut bytes = vec![0u8; n];
            self.read_exact(&mut bytes)?;
            let end = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
            Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
        }
    }
}
impl<R: Read> Rd for R {}

struct Footer {
    version_major: u32,
    index_offset: u64,
    index_size: u64,
    encrypted: bool,
}

/// Footer byte size for a (major, #compression-names, frozen) candidate.
fn footer_size(major: u32, names: i64, frozen: bool) -> i64 {
    let mut s: i64 = 4 + 4 + 8 + 8 + 20; // magic + version + index_offset + index_size + hash
    if major >= 7 {
        s += 16; // encryption key guid
    }
    if major >= 4 {
        s += 1; // encrypted index bool
    }
    if frozen {
        s += 1; // frozen index bool (only major == 9)
    }
    s += 32 * names; // compression method names
    s
}

fn read_footer<R: Read + Seek>(r: &mut R) -> Result<Footer> {
    // (major, name_count, frozen) newest -> oldest.
    let candidates: &[(u32, i64, bool)] = &[
        (11, 5, false),
        (10, 5, false),
        (9, 5, true),
        (8, 5, false), // V8B
        (8, 4, false), // V8A
        (7, 0, false),
        (6, 0, false),
        (5, 0, false),
        (4, 0, false),
        (3, 0, false),
    ];
    let mut last = String::new();
    for &(major, names, frozen) in candidates {
        let size = footer_size(major, names, frozen);
        if r.seek(SeekFrom::End(-size)).is_err() {
            continue;
        }
        let mut buf = vec![0u8; size as usize];
        if r.read_exact(&mut buf).is_err() {
            continue;
        }
        let mut c = Cursor::new(buf);
        if major >= 7 {
            let _ = c.skip(16);
        }
        let encrypted = if major >= 4 {
            c.u8v().unwrap_or(0) != 0
        } else {
            false
        };
        let magic = match c.u32le() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let file_major = match c.u32le() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let index_offset = match c.u64le() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let index_size = match c.u64le() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if magic == MAGIC && file_major == major {
            return Ok(Footer {
                version_major: major,
                index_offset,
                index_size,
                encrypted,
            });
        }
        last = format!("magic={:#x} file_major={} (tried {})", magic, file_major, major);
    }
    bail!("not a valid pak (no matching footer). last attempt: {last}")
}

/// Full (non-encoded) index entry -> (uncompressed, compressed).
fn read_full_entry<R: Read>(r: &mut R, major: u32) -> Result<(u64, u64)> {
    let _offset = r.u64le()?;
    let compressed = r.u64le()?;
    let uncompressed = r.u64le()?;
    let comp = r.u32le()?; // compression slot (U32 for all versions except the rare V8A)
    if major == 1 {
        let _timestamp = r.u64le()?;
    }
    r.skip(20)?; // hash
    if major >= 3 {
        if comp != 0 {
            let block_count = r.u32le()?;
            // u64 math so the multiply can't overflow usize on a 32-bit target (skip is still
            // bounded by EOF on the underlying stream).
            r.skip((block_count as u64).saturating_mul(16) as usize)?; // each block = u64 start + u64 end
        }
        let _flags = r.u8v()?;
        let _compression_block_size = r.u32le()?;
    }
    Ok((uncompressed, compressed))
}

fn var_int<R: Read>(bits: u32, bit: u32, r: &mut R) -> io::Result<u64> {
    if bits & (1 << bit) != 0 {
        Ok(r.u32le()? as u64)
    } else {
        r.u64le()
    }
}

/// Encoded (bit-packed) index entry -> (uncompressed, compressed).
fn read_encoded_entry<R: Read>(r: &mut R) -> Result<(u64, u64)> {
    let bits = r.u32le()?;
    let compression = (bits >> 23) & 0x3f; // 0 == none
    let block_size_field = bits & 0x3f;
    if block_size_field == 0x3f {
        let _ = r.u32le()?; // explicit block size
    }
    let _offset = var_int(bits, 31, r)?;
    let uncompressed = var_int(bits, 30, r)?;
    let compressed = if compression == 0 {
        uncompressed
    } else {
        var_int(bits, 29, r)?
    };
    Ok((uncompressed, compressed))
}

pub fn read_index<R: Read + Seek>(r: &mut R) -> Result<PakIndex> {
    let footer = read_footer(r)?;
    if footer.encrypted {
        bail!("encrypted pak index is not supported");
    }
    let major = footer.version_major;

    // Sizes/offsets below come from the (untrusted) pak; bound every allocation against the
    // actual stream length so a corrupt header can't trigger a huge/OOM allocation.
    let stream_len = r.seek(SeekFrom::End(0))?;
    let in_bounds = |offset: u64, size: u64| offset.checked_add(size).is_some_and(|end| end <= stream_len);
    if !in_bounds(footer.index_offset, footer.index_size) {
        bail!("pak index range out of bounds (offset {} size {} > {stream_len})", footer.index_offset, footer.index_size);
    }
    r.seek(SeekFrom::Start(footer.index_offset))?;
    let mut idx_buf = vec![0u8; footer.index_size as usize];
    r.read_exact(&mut idx_buf).context("read primary index")?;
    let mut idx = Cursor::new(idx_buf);

    let mount_point = idx.fstring()?;
    let entry_count = idx.u32le()?;

    let mut entries = Vec::new();

    if major >= 10 {
        let _path_hash_seed = idx.u64le()?;

        // path hash index header (body lives elsewhere; not needed)
        if idx.u32le()? != 0 {
            let _phi_offset = idx.u64le()?;
            let _phi_size = idx.u64le()?;
            idx.skip(20)?; // hash
        }

        // full directory index
        let mut fdi_entries: Vec<(String, String, i32)> = Vec::new();
        if idx.u32le()? != 0 {
            let fdi_offset = idx.u64le()?;
            let fdi_size = idx.u64le()?;
            idx.skip(20)?; // hash
            if !in_bounds(fdi_offset, fdi_size) {
                bail!("full directory index out of bounds (offset {fdi_offset} size {fdi_size} > {stream_len})");
            }
            r.seek(SeekFrom::Start(fdi_offset))?;
            let mut fdi_buf = vec![0u8; fdi_size as usize];
            r.read_exact(&mut fdi_buf)
                .context("read full directory index")?;
            let mut fdi = Cursor::new(fdi_buf);
            let dir_count = fdi.u32le()?;
            for _ in 0..dir_count {
                let dir = fdi.fstring()?;
                let file_count = fdi.u32le()?;
                for _ in 0..file_count {
                    let file = fdi.fstring()?;
                    let enc_off = fdi.i32le()?;
                    fdi_entries.push((dir.clone(), file, enc_off));
                }
            }
        } else {
            bail!("pak has no full directory index (unsupported layout)");
        }

        let enc_size = idx.u32le()? as usize;
        if enc_size as u64 > footer.index_size {
            bail!("encoded-entries blob ({enc_size}) larger than the index ({})", footer.index_size);
        }
        let mut enc_buf = vec![0u8; enc_size];
        idx.read_exact(&mut enc_buf)?;

        let non_enc_count = idx.u32le()? as usize;
        // A non-encoded entry is at least 48 bytes (offset+compressed+uncompressed+slot+hash), so a
        // count larger than index_size/48 cannot fit — reject it before allocating, so a 4-byte
        // field can't request a multi-GB Vec (the eager `with_capacity` reservation would otherwise
        // abort the process). This is the same stream-length bound the other allocations already use.
        if (non_enc_count as u64).saturating_mul(48) > footer.index_size {
            bail!("non-encoded entry count {non_enc_count} exceeds index size {}", footer.index_size);
        }
        let mut non_enc: Vec<(u64, u64)> = Vec::with_capacity(non_enc_count);
        for _ in 0..non_enc_count {
            non_enc.push(read_full_entry(&mut idx, major)?);
        }

        let mut enc = Cursor::new(enc_buf);
        for (dir, file, enc_off) in fdi_entries {
            if enc_off == i32::MIN {
                continue; // deleted/pruned sentinel
            }
            let (uncompressed, compressed) = if enc_off >= 0 {
                enc.set_position(enc_off as u64);
                read_encoded_entry(&mut enc)?
            } else {
                let i = (-enc_off) as usize - 1;
                *non_enc.get(i).context("non-encoded entry index out of range")?
            };
            let dir_clean = dir.strip_prefix('/').unwrap_or(&dir);
            let path = format!("{dir_clean}{file}");
            entries.push(PakEntry {
                path,
                compressed,
                uncompressed,
            });
        }
    } else {
        for _ in 0..entry_count {
            let path = idx.fstring()?;
            let (uncompressed, compressed) = read_full_entry(&mut idx, major)?;
            entries.push(PakEntry {
                path,
                compressed,
                uncompressed,
            });
        }
    }

    Ok(PakIndex {
        version_major: major,
        mount_point,
        entries,
    })
}
