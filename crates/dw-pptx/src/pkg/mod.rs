//! ZIP package layer: central-directory reader and a writer that copies untouched entries
//! byte for byte (local header, compressed data and any data descriptor).
//!
//! Only what OOXML packages need: stored and deflate entries, no ZIP64, no encryption.

use std::collections::BTreeMap;

use crate::error::{Error, Result};

/// Local file header signature of a ZIP archive: `PK\x03\x04`.
const ZIP_LOCAL: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];
/// End-of-central-directory signature (an empty ZIP starts with it): `PK\x05\x06`.
const ZIP_EOCD: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];

const SIG_LOCAL: u32 = 0x0403_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;
/// Largest decompressed entry we accept (guards against zip bombs on a phone).
const MAX_ENTRY: usize = 256 * 1024 * 1024;

/// True when `bytes` starts like a ZIP container (every OOXML file does).
pub fn looks_like_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(&ZIP_LOCAL) || bytes.starts_with(&ZIP_EOCD)
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub crc: u32,
    pub csize: u32,
    pub usize: u32,
    /// Offset of the local header.
    pub local_off: u32,
    /// Offset of the entry's central-directory record.
    cd_off: usize,
    cd_len: usize,
    /// Start of the compressed data.
    data_off: usize,
}

pub struct Zip {
    data: Vec<u8>,
    entries: Vec<Entry>,
    /// Start of the central directory.
    cd_start: usize,
    /// Offset of the EOCD record (comment included to the end).
    eocd_off: usize,
    index: BTreeMap<String, usize>,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16> {
    d.get(o..o + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| Error::new("zip: truncated"))
}
fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    d.get(o..o + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| Error::new("zip: truncated"))
}

impl Zip {
    pub fn parse(data: Vec<u8>) -> Result<Zip> {
        if !looks_like_zip(&data) {
            return Err(Error::new("zip: not a ZIP container"));
        }
        if data.len() < 22 {
            return Err(Error::new("zip: truncated"));
        }
        let min = data.len().saturating_sub(22 + 65535);
        let eocd_off = (min..=data.len() - 22)
            .rev()
            .find(|&o| u32_at(&data, o).ok() == Some(SIG_EOCD))
            .ok_or_else(|| Error::new("zip: end of central directory not found"))?;
        let total = u16_at(&data, eocd_off + 10)? as usize;
        let cd_size = u32_at(&data, eocd_off + 12)?;
        let cd_start = u32_at(&data, eocd_off + 16)?;
        if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_start == 0xFFFF_FFFF {
            return Err(Error::new("zip: ZIP64 is not supported"));
        }
        let cd_start = cd_start as usize;
        let mut entries = Vec::with_capacity(total);
        let mut o = cd_start;
        for _ in 0..total {
            if u32_at(&data, o)? != SIG_CENTRAL {
                return Err(Error::new("zip: bad central directory record"));
            }
            let flags = u16_at(&data, o + 8)?;
            let method = u16_at(&data, o + 10)?;
            let crc = u32_at(&data, o + 16)?;
            let csize = u32_at(&data, o + 20)?;
            let usize_ = u32_at(&data, o + 24)?;
            let nlen = u16_at(&data, o + 28)? as usize;
            let elen = u16_at(&data, o + 30)? as usize;
            let clen = u16_at(&data, o + 32)? as usize;
            let local_off = u32_at(&data, o + 42)?;
            let name_bytes = data
                .get(o + 46..o + 46 + nlen)
                .ok_or_else(|| Error::new("zip: truncated name"))?;
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let lo = local_off as usize;
            if u32_at(&data, lo)? != SIG_LOCAL {
                return Err(Error::new(format!("zip: bad local header for {name}")));
            }
            let ln = u16_at(&data, lo + 26)? as usize;
            let le = u16_at(&data, lo + 28)? as usize;
            let data_off = lo + 30 + ln + le;
            if data_off + csize as usize > data.len() {
                return Err(Error::new(format!("zip: entry {name} runs past the end")));
            }
            let cd_len = 46 + nlen + elen + clen;
            entries.push(Entry {
                name,
                method,
                flags,
                crc,
                csize,
                usize: usize_,
                local_off,
                cd_off: o,
                cd_len,
                data_off,
            });
            o += cd_len;
        }
        let mut index = BTreeMap::new();
        for (i, e) in entries.iter().enumerate() {
            index.entry(e.name.clone()).or_insert(i);
        }
        Ok(Zip {
            data,
            entries,
            cd_start,
            eocd_off,
            index,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.data
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// Compressed bytes of `name` exactly as stored in the package.
    pub fn raw(&self, name: &str) -> Option<&[u8]> {
        let &i = self.index.get(name)?;
        let e = &self.entries[i];
        Some(&self.data[e.data_off..e.data_off + e.csize as usize])
    }

    /// Decompressed bytes of `name`.
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let &i = self
            .index
            .get(name)
            .ok_or_else(|| Error::new(format!("zip: no entry {name}")))?;
        let e = &self.entries[i];
        let raw = &self.data[e.data_off..e.data_off + e.csize as usize];
        match e.method {
            0 => Ok(raw.to_vec()),
            8 => {
                if e.usize as usize > MAX_ENTRY {
                    return Err(Error::new(format!("zip: entry {name} is too large")));
                }
                miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MAX_ENTRY)
                    .map_err(|_| Error::new(format!("zip: cannot inflate {name}")))
            }
            m => Err(Error::new(format!(
                "zip: unsupported method {m} for {name}"
            ))),
        }
    }

    /// Package bytes with some entries replaced. With nothing replaced the original bytes come back unchanged.
    /// Untouched entries keep their local header and compressed bytes; central-directory records are
    /// copied with only the offsets (and, for replaced entries, crc/sizes/method/flags) patched.
    pub fn write(&self, replaced: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
        if replaced.is_empty() {
            return Ok(self.data.clone());
        }
        for n in replaced.keys() {
            if !self.index.contains_key(n) {
                return Err(Error::new(format!("zip: cannot replace missing entry {n}")));
            }
        }
        // Entries in file order; each owns [local_off, next local_off or cd_start).
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by_key(|&i| self.entries[i].local_off);
        let first = order
            .first()
            .map(|&i| self.entries[i].local_off as usize)
            .unwrap_or(self.cd_start);
        let mut out: Vec<u8> = Vec::with_capacity(self.data.len());
        out.extend_from_slice(&self.data[..first]);
        let mut new_off = vec![0u32; self.entries.len()];
        let mut patch: BTreeMap<usize, (u32, u32, u32, u16, u16)> = BTreeMap::new();
        for (k, &i) in order.iter().enumerate() {
            let e = &self.entries[i];
            let start = e.local_off as usize;
            let end = order
                .get(k + 1)
                .map(|&j| self.entries[j].local_off as usize)
                .unwrap_or(self.cd_start);
            new_off[i] = out.len() as u32;
            match replaced.get(&e.name) {
                None => out.extend_from_slice(&self.data[start..end]),
                Some(body) => {
                    let (method, comp) = if e.method == 0 {
                        (0u16, body.clone())
                    } else {
                        (8u16, miniz_oxide::deflate::compress_to_vec(body, 6))
                    };
                    let crc = crc32(body);
                    let flags = e.flags & !0x0008;
                    patch.insert(
                        i,
                        (crc, comp.len() as u32, body.len() as u32, method, flags),
                    );
                    let lo = start;
                    out.extend_from_slice(&SIG_LOCAL.to_le_bytes());
                    out.extend_from_slice(&self.data[lo + 4..lo + 6]); // version needed
                    out.extend_from_slice(&flags.to_le_bytes());
                    out.extend_from_slice(&method.to_le_bytes());
                    out.extend_from_slice(&self.data[lo + 10..lo + 14]); // time, date
                    out.extend_from_slice(&crc.to_le_bytes());
                    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
                    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
                    let nlen = u16_at(&self.data, lo + 26)? as usize;
                    out.extend_from_slice(&(nlen as u16).to_le_bytes());
                    out.extend_from_slice(&0u16.to_le_bytes()); // no extra field
                    out.extend_from_slice(&self.data[lo + 30..lo + 30 + nlen]);
                    out.extend_from_slice(&comp);
                }
            }
        }
        let new_cd = out.len();
        for (i, e) in self.entries.iter().enumerate() {
            let mut rec = self.data[e.cd_off..e.cd_off + e.cd_len].to_vec();
            if let Some(&(crc, cs, us, method, flags)) = patch.get(&i) {
                rec[8..10].copy_from_slice(&flags.to_le_bytes());
                rec[10..12].copy_from_slice(&method.to_le_bytes());
                rec[16..20].copy_from_slice(&crc.to_le_bytes());
                rec[20..24].copy_from_slice(&cs.to_le_bytes());
                rec[24..28].copy_from_slice(&us.to_le_bytes());
            }
            rec[42..46].copy_from_slice(&new_off[i].to_le_bytes());
            out.extend_from_slice(&rec);
        }
        let new_cd_size = out.len() - new_cd;
        // Anything between the central directory and the EOCD (digital signature) stays as it was.
        let cd_end_old = self
            .entries
            .iter()
            .map(|e| e.cd_off + e.cd_len)
            .max()
            .unwrap_or(self.cd_start);
        out.extend_from_slice(&self.data[cd_end_old..self.eocd_off]);
        let eocd_new = out.len();
        out.extend_from_slice(&self.data[self.eocd_off..]);
        out[eocd_new + 12..eocd_new + 16].copy_from_slice(&(new_cd_size as u32).to_le_bytes());
        out[eocd_new + 16..eocd_new + 20].copy_from_slice(&(new_cd as u32).to_le_bytes());
        Ok(out)
    }
}

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// Minimal ZIP builder for tests: `(name, bytes, deflate?)`.
pub fn build_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cds: Vec<Vec<u8>> = Vec::new();
    for (name, body, deflate) in files {
        let off = out.len() as u32;
        let (method, comp) = if *deflate {
            (8u16, miniz_oxide::deflate::compress_to_vec(body, 6))
        } else {
            (0u16, body.to_vec())
        };
        let crc = crc32(body);
        let mut lh = Vec::new();
        lh.extend_from_slice(&SIG_LOCAL.to_le_bytes());
        lh.extend_from_slice(&20u16.to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes());
        lh.extend_from_slice(&method.to_le_bytes());
        lh.extend_from_slice(&[0, 0, 0x21, 0]);
        lh.extend_from_slice(&crc.to_le_bytes());
        lh.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(body.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(name.len() as u16).to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes());
        lh.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&lh);
        out.extend_from_slice(&comp);
        let mut cd = Vec::new();
        cd.extend_from_slice(&SIG_CENTRAL.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&[0, 0, 0x21, 0]);
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(body.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&[0; 12]);
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
        cds.push(cd);
    }
    let cd_start = out.len() as u32;
    let mut cd_size = 0u32;
    for c in &cds {
        out.extend_from_slice(c);
        cd_size += c.len() as u32;
    }
    out.extend_from_slice(&SIG_EOCD.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(cds.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cds.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_zip_magic() {
        assert!(looks_like_zip(&[0x50, 0x4b, 0x03, 0x04, 1, 2]));
        assert!(looks_like_zip(&[0x50, 0x4b, 0x05, 0x06]));
        assert!(!looks_like_zip(b"%PDF-1.7"));
        assert!(!looks_like_zip(&[]));
    }

    #[test]
    fn crc_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn replace_keeps_other_entries_byte_identical() {
        let big = vec![b'a'; 5000];
        let z = build_zip(&[
            ("a.xml", b"<a/>", true),
            ("b.bin", &big, true),
            ("c.txt", b"hello", false),
        ]);
        let zip = Zip::parse(z.clone()).unwrap();
        assert_eq!(zip.write(&BTreeMap::new()).unwrap(), z);
        let mut rep = BTreeMap::new();
        rep.insert("b.bin".to_string(), b"short".to_vec());
        let out = Zip::parse(zip.write(&rep).unwrap()).unwrap();
        assert_eq!(out.read("b.bin").unwrap(), b"short");
        assert_eq!(out.read("a.xml").unwrap(), b"<a/>");
        assert_eq!(out.read("c.txt").unwrap(), b"hello");
        for n in ["a.xml", "c.txt"] {
            assert_eq!(zip.raw(n), out.raw(n));
        }
        assert!(zip
            .write(&BTreeMap::from([("nope".to_string(), vec![])]))
            .is_err());
    }
}
