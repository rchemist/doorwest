//! 첨부 파일. 사용자가 고른 파일을 세션 폴더 `attachments/`에 복사한다 — CLI의 파일 도구는
//! `--restricted`라 작업 폴더 밖을 읽지 못한다.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

pub const DIR: &str = "attachments";
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// 복사본 이름: 원래 이름을 두되 표시·경로를 깨는 글자만 바꾼다.
fn clean(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | '/' | '\\') { '_' } else { c })
        .collect()
}

/// 첨부할 수 있는 파일의 (이름, 크기). 아니면 `not-found`·`too-large`.
pub fn inspect(path: &Path) -> Result<(String, u64), &'static str> {
    let meta = fs::metadata(path).map_err(|_| "not-found")?;
    let name = path.file_name().ok_or("not-found")?.to_string_lossy().into_owned();
    // 파일이 아닌 것(폴더·FIFO)은 열다가 멈출 수 있다.
    if !meta.is_file() {
        return Err("not-found");
    }
    if meta.len() > MAX_BYTES {
        return Err("too-large");
    }
    Ok((name, meta.len()))
}

/// 세션 폴더로 복사하고 작업 폴더 기준 경로(`attachments/<이름>`)를 돌려준다.
pub fn copy_into(session_dir: &Path, source: &Path) -> Result<String, &'static str> {
    let (name, _) = inspect(source)?;
    let name = clean(&name);
    let dir = session_dir.join(DIR);
    fs::create_dir_all(&dir).map_err(|_| "failed")?;
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name.as_str(), ""),
    };
    for n in 1..1000 {
        let candidate = if n == 1 { name.clone() } else { format!("{stem} ({n}){ext}") };
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let target = dir.join(&candidate);
        let mut out = match options.open(&target) {
            Ok(out) => out,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("failed"),
        };
        // 확인한 뒤 커졌을 수 있으므로 복사하면서 다시 잰다.
        let copied = File::open(source)
            .and_then(|file| io::copy(&mut file.take(MAX_BYTES + 1), &mut out));
        return match copied {
            Ok(size) if size <= MAX_BYTES => Ok(format!("{DIR}/{candidate}")),
            result => {
                let _ = fs::remove_file(&target);
                Err(if result.is_ok() { "too-large" } else { "failed" })
            }
        };
    }
    Err("failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_the_name_and_never_overwrite() {
        // Windows 파일 이름에는 `<>`가 들 수 없다.
        let (given, kept) = if cfg!(windows) {
            ("a_b_.pdf", "attachments/a_b_.pdf")
        } else {
            ("a<b>.pdf", "attachments/a_b_.pdf")
        };
        let root = std::env::temp_dir().join(format!("dw-attach-{}", std::process::id()));
        let session = root.join("session");
        fs::create_dir_all(&session).unwrap();
        let source = root.join(given);
        fs::write(&source, b"one").unwrap();
        assert_eq!(copy_into(&session, &source).unwrap(), kept);
        fs::write(&source, b"two").unwrap();
        assert_eq!(copy_into(&session, &source).unwrap(), "attachments/a_b_ (2).pdf");
        assert_eq!(fs::read(session.join("attachments/a_b_.pdf")).unwrap(), b"one");

        let big = root.join("big.pdf");
        File::create(&big).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(copy_into(&session, &big), Err("too-large"));
        assert_eq!(copy_into(&session, &root), Err("not-found"));
        assert!(!session.join("attachments/big.pdf").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
