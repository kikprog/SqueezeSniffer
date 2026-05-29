//! Minimal, read-only Unreal Engine `.pak` index reader.
//!
//! We only need each entry's path + compressed/uncompressed size, so this reads
//! the footer and index without any decompression, AES, or Oodle. The binary
//! layout (footer trial-by-version, primary index -> full directory index ->
//! encoded-entries blob, and the encoded/full entry decode) is ported from
//! trumank/repak (MIT/Apache-2.0). Encrypted indexes are not supported.

use aes::cipher::{BlockDecrypt, KeyInit};
use anyhow::{bail, Context, Result};
use std::io::{self, Cursor, Read, Seek, SeekFrom};

const MAGIC: u32 = 0x5A6F12E1;

/// Returned by [`read_index`] when the pak index is AES-encrypted but no key was supplied, so a
/// caller can prompt for the key instead of treating it as a generic, unrecoverable failure.
#[derive(Debug)]
pub struct EncryptedNeedsKey;
impl std::fmt::Display for EncryptedNeedsKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pak index is encrypted; an AES key is required")
    }
}
impl std::error::Error for EncryptedNeedsKey {}

/// Returned (as error context) when a key *was* supplied for an encrypted index but decryption +
/// parse failed — i.e. the key was almost certainly wrong. Lets callers re-prompt and distinguish
/// this from a genuinely corrupt/unsupported (unencrypted) pak. NOTE: we do not verify the index
/// hash (the footer SHA-1's plaintext-vs-ciphertext semantics need a real encrypted sample to pin
/// down), so a wrong key whose garbage happens to parse is not caught here — only parse failures are.
#[derive(Debug)]
pub struct WrongKey;
impl std::fmt::Display for WrongKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // We can't be certain it's the key vs. an unsupported layout without hash verification, so
        // the message names both possibilities rather than confidently blaming the key.
        f.write_str("could not parse the decrypted index (wrong AES key or unsupported encrypted layout)")
    }
}
impl std::error::Error for WrongKey {}

/// Decrypt an AES-256-ECB region in place (UE encrypts only the index/TOC, 16-byte aligned).
fn decrypt_blocks(cipher: &aes::Aes256, buf: &mut [u8]) {
    for chunk in buf.chunks_exact_mut(16) {
        cipher.decrypt_block(aes::Block::from_mut_slice(chunk));
    }
}

/// Parse an AES-256 key given as hex (optionally `0x`-prefixed, 64 hex chars, whitespace-tolerant)
/// or base64 (UE's `.ini` `EncryptionKey` form). Returns the 32 raw bytes, or None if it isn't a
/// valid 32-byte key.
pub fn parse_aes_key(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    let hex_clean: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    if hex_clean.len() == 64 && hex_clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex_clean[i * 2..i * 2 + 2], 16).ok()?;
        }
        return Some(out);
    }
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).ok()?.try_into().ok()
}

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
    /// V8A only: the per-entry compression-method index is a `u8` (every other version uses `u32`).
    compression_index_u8: bool,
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
                // V8A is the V8 footer variant with 4 compression-method names; it uses a u8
                // compression index. V8B (5 names) and everything else use u32.
                compression_index_u8: major == 8 && names == 4,
            });
        }
        last = format!("magic={:#x} file_major={} (tried {})", magic, file_major, major);
    }
    bail!("not a valid pak (no matching footer). last attempt: {last}")
}

/// Full (non-encoded) index entry -> (uncompressed, compressed).
fn read_full_entry<R: Read>(r: &mut R, major: u32, comp_u8: bool) -> Result<(u64, u64)> {
    let _offset = r.u64le()?;
    let compressed = r.u64le()?;
    let uncompressed = r.u64le()?;
    // Compression-method slot: u8 on V8A, u32 everywhere else.
    let comp = if comp_u8 { r.u8v()? as u32 } else { r.u32le()? };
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

pub fn read_index<R: Read + Seek>(r: &mut R, key: Option<&[u8; 32]>) -> Result<PakIndex> {
    let footer = read_footer(r)?;
    // The index (and full directory index) may be AES-256-ECB encrypted. We only ever decrypt the
    // small index, never asset data. Without a key, return a typed error so the UI can prompt.
    let cipher = if footer.encrypted {
        match key {
            Some(k) => Some(aes::Aes256::new_from_slice(k).expect("AES-256 key is 32 bytes")),
            None => return Err(EncryptedNeedsKey.into()),
        }
    } else {
        None
    };
    match read_index_inner(r, &footer, cipher.as_ref()) {
        Ok(index) => Ok(index),
        // Failing to parse an index we *did* decrypt almost always means the key was wrong (garbage
        // plaintext). Tag it WrongKey so the UI re-prompts and the CLI doesn't conflate it with an
        // unencrypted-but-corrupt pak. (Unencrypted failures pass through unchanged.)
        Err(e) if footer.encrypted && key.is_some() => Err(e.context(WrongKey)),
        Err(e) => Err(e),
    }
}

fn read_index_inner<R: Read + Seek>(r: &mut R, footer: &Footer, cipher: Option<&aes::Aes256>) -> Result<PakIndex> {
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
    if let Some(c) = cipher {
        decrypt_blocks(c, &mut idx_buf);
    }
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
            if let Some(c) = cipher {
                decrypt_blocks(c, &mut fdi_buf);
            }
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
            non_enc.push(read_full_entry(&mut idx, major, footer.compression_index_u8)?);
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
            let (uncompressed, compressed) = read_full_entry(&mut idx, major, footer.compression_index_u8)?;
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

#[cfg(test)]
mod tests {
    use super::parse_aes_key;
    use base64::Engine;

    #[test]
    fn aes_key_hex_and_base64() {
        let key: [u8; 32] = std::array::from_fn(|i| i as u8);
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(parse_aes_key(&hex), Some(key)); // 64 hex chars
        assert_eq!(parse_aes_key(&format!("0x{hex}")), Some(key)); // 0x prefix
        assert_eq!(parse_aes_key(&format!("  {hex}  ")), Some(key)); // trimmed
        let b64 = base64::engine::general_purpose::STANDARD.encode(key);
        assert_eq!(parse_aes_key(&b64), Some(key)); // UE .ini base64 form
        assert_eq!(parse_aes_key("deadbeef"), None); // too short
        assert_eq!(parse_aes_key("not a key"), None); // garbage
    }

    #[test]
    fn aes_ecb_decrypt_inverts_encrypt() {
        use aes::cipher::{BlockEncrypt, KeyInit};
        let key: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(7));
        let cipher = aes::Aes256::new_from_slice(&key).unwrap();
        let plain: Vec<u8> = (0..48u8).collect(); // 3 AES blocks
        let mut buf = plain.clone();
        for chunk in buf.chunks_exact_mut(16) {
            cipher.encrypt_block(aes::Block::from_mut_slice(chunk));
        }
        assert_ne!(buf, plain); // actually encrypted
        super::decrypt_blocks(&cipher, &mut buf);
        assert_eq!(buf, plain); // decrypt_blocks round-trips it
    }
}
