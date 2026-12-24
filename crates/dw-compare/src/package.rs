//! ZIP packages (OOXML, HWPX) with limits, and the content digests behind "identical".

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::io::{Cursor, Read};

use crate::{Error, ErrorCode};

const MAX_ENTRIES: usize = 20_000;
const MAX_ENTRY: u64 = 256 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;

pub struct Package {
    pub parts: BTreeMap<String, Vec<u8>>,
}

pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
}

pub fn is_cfb(data: &[u8]) -> bool {
    data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

impl Package {
    pub fn open(data: &[u8]) -> Result<Self, Error> {
        let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(Error::broken)?;
        if archive.len() > MAX_ENTRIES {
            return Err(Error::new(ErrorCode::TooLarge, "too many entries"));
        }
        let mut parts = BTreeMap::new();
        let mut total = 0u64;
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(Error::broken)?;
            let name = file
                .name()
                .map_err(Error::broken)?
                .trim_start_matches('/')
                .to_string();
            let mut bytes = Vec::new();
            file.take(MAX_ENTRY + 1)
                .read_to_end(&mut bytes)
                .map_err(Error::broken)?;
            total += bytes.len() as u64;
            if bytes.len() as u64 > MAX_ENTRY || total > MAX_TOTAL {
                return Err(Error::new(ErrorCode::TooLarge, "unpacked size"));
            }
            parts.insert(name, bytes);
        }
        Ok(Self { parts })
    }

    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        self.parts.get(name).map(Vec::as_slice)
    }

    /// Every part but document properties and previews, which change on any save.
    pub fn same_content(&self, other: &Self) -> bool {
        let content = |p: &Self| -> Vec<(String, u64, usize)> {
            p.parts
                .iter()
                .filter(|(name, _)| !name.starts_with("docProps/") && !name.starts_with("Preview/"))
                .map(|(name, bytes)| (name.clone(), digest(bytes), bytes.len()))
                .collect()
        };
        content(self) == content(other)
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// The streams of an HWP 5 file, without previews and summary information.
pub fn cfb_streams(data: &[u8]) -> Option<Vec<(String, u64, usize)>> {
    let mut file = cfb::CompoundFile::open(Cursor::new(data)).ok()?;
    let paths: Vec<_> = file
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .filter(|p| {
            let name = p.to_string_lossy();
            !["PrvText", "PrvImage", "HwpSummaryInformation"]
                .iter()
                .any(|skip| name.ends_with(skip))
        })
        .collect();
    let mut out = Vec::new();
    let mut total = 0u64;
    for path in paths {
        let mut bytes = Vec::new();
        file.open_stream(&path)
            .ok()?
            .take(MAX_ENTRY)
            .read_to_end(&mut bytes)
            .ok()?;
        total += bytes.len() as u64;
        if total > MAX_TOTAL {
            return None;
        }
        out.push((
            path.to_string_lossy().into_owned(),
            digest(&bytes),
            bytes.len(),
        ));
    }
    out.sort();
    Some(out)
}
