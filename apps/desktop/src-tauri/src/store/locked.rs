//! 받은 원본에는 암호가 있었는데 지금 파일에는 없는 HWP·HWPX. 0.3.2까지의 저장은 암호를
//! 말없이 뺐다. 화면(src/relock-banner.ts)이 다시 걸기를 권할지 여기서 정한다.

use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::time::UNIX_EPOCH;

use super::{Store, StoreResult};

/// "이 문서에는 권하지 않는다"를 적는 파일. 내용은 그때의 원본 이름이라, 암호 원본이 새로
/// 들어오면 다시 권한다.
const ANSWERED: &str = "relock-answered";
/// HWPX 안의 XML을 이만큼만 읽는다.
const MAX_XML: u64 = 4 * 1024 * 1024;

/// 여는 암호가 걸린 HWP·HWPX인지. 배포용 문서와 읽지 못하는 것은 아니다.
fn is_locked(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"HWP Document File V3.00") {
        // HWP3: 서명 30바이트 뒤 문서 정보의 암호 칸.
        return bytes.get(126..128).is_some_and(|flag| flag != [0, 0]);
    }
    if bytes.starts_with(b"PK") {
        let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
        let mut text = |name: &str| {
            let mut out = String::new();
            let entry = zip.by_name(name).ok()?;
            entry.take(MAX_XML).read_to_string(&mut out).ok()?;
            Some(out)
        };
        return text("META-INF/manifest.xml").is_some_and(|m| m.contains("encryption-data"))
            && !text("Contents/content.hpf").is_some_and(|c| c.contains("distribution=\"1\""));
    }
    let Ok(mut compound) = cfb::CompoundFile::open(Cursor::new(bytes)) else { return false };
    let Ok(mut stream) = compound.open_stream("/FileHeader") else { return false };
    let mut header = [0u8; 40];
    stream.read_exact(&mut header).is_ok() && header.starts_with(b"HWP Document File") && header[36] & 0x02 != 0
}

impl Store {
    /// 0.3.3부터는 암호를 말없이 빼지 않는다. 그 판을 처음 띄운 때는 옛 첫 쪽 그림을 지우고
    /// 남긴 표시(home.rs)의 시각이다. 표시가 없으면 모두 그 전으로 본다.
    fn keeps_locks_since(&self) -> u64 {
        fs::metadata(self.root.join("home").join("thumbs-cleared"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(u64::MAX, |d| d.as_millis() as u64)
    }

    fn newest_original(&self, path: &str) -> Option<(String, u64)> {
        self.original_files(path).into_iter().map(|(file, at, _)| (file, at)).max_by_key(|(_, at)| *at)
    }

    /// 열린 문서에 다시 암호 걸기를 권할지. 0.3.3 뒤에 처음 덮어쓴 문서의 평문은 사람이
    /// '암호 없이'를 고른 것이라 권하지 않는다.
    pub fn relock_offer(&self, id: &str) -> StoreResult<bool> {
        let record = self.doc_record(id)?;
        if !matches!(record.kind.as_str(), "hwp" | "hwpx") {
            return Ok(false);
        }
        let Some((original, kept_at)) = self.newest_original(&record.path) else { return Ok(false) };
        let dir = self.originals_dir(&record.path);
        if kept_at >= self.keeps_locks_since()
            || fs::read_to_string(dir.join(ANSWERED)).is_ok_and(|answered| answered == original)
        {
            return Ok(false);
        }
        let locked = |path: &std::path::Path| {
            let mut bytes = Vec::new();
            File::open(path).and_then(|mut f| f.read_to_end(&mut bytes)).ok().map(|_| is_locked(&bytes))
        };
        Ok(locked(&dir.join(original)) == Some(true)
            && locked(std::path::Path::new(&record.path)) == Some(false))
    }

    /// 걸었거나 닫았다. 원본이 없는 문서에는 적을 것이 없다.
    pub fn relock_dismiss(&self, id: &str) -> StoreResult<()> {
        let path = self.doc_record(id)?.path;
        if let Some((original, _)) = self.newest_original(&path) {
            let _ = fs::write(self.originals_dir(&path).join(ANSWERED), original);
        }
        Ok(())
    }

    /// 다른 이름으로 저장해 원본을 옮길 때 답도 옮긴다.
    pub(super) fn carry_relock_answer(&self, from: &str, to: &str) -> std::io::Result<()> {
        match fs::read(self.originals_dir(from).join(ANSWERED)) {
            Ok(answer) => fs::write(self.originals_dir(to).join(ANSWERED), answer),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const LOCKED_HWP: &[u8] = include_bytes!("../../fixtures/locked.hwp");
    const LOCKED_HWPX: &[u8] = include_bytes!("../../fixtures/locked.hwpx");
    const PLAIN_HWPX: &[u8] = include_bytes!("../../../public/templates/blank.hwpx");

    fn plain_hwp() -> Vec<u8> {
        let mut compound = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        let mut header = [0u8; 256];
        header[..17].copy_from_slice(b"HWP Document File");
        header[36] = 1; // 압축만
        compound.create_stream("/FileHeader").unwrap().write_all(&header).unwrap();
        compound.flush().unwrap();
        compound.into_inner().into_inner()
    }

    struct Work(PathBuf);
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn work() -> Work {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("dw-relock-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&dir).unwrap();
        Work(fs::canonicalize(&dir).unwrap())
    }

    /// 0.3.3을 처음 띄운 때를 표시한다.
    fn upgraded(root: &Path, at: std::time::SystemTime) {
        fs::create_dir_all(root.join("home")).unwrap();
        File::create(root.join("home/thumbs-cleared")).unwrap().set_modified(at).unwrap();
    }

    fn later() -> std::time::SystemTime {
        std::time::SystemTime::now() + std::time::Duration::from_secs(3600)
    }

    /// 받은 암호 문서를 평문으로 덮어 저장한 저장소.
    fn stripped(work: &Work, name: &str, original: &[u8], saved: &[u8]) -> (Store, String, PathBuf) {
        let doc = work.0.join(name);
        fs::write(&doc, original).unwrap();
        let store = Store::new(work.0.join("app"));
        let id = store.open_path(doc.to_str().unwrap()).unwrap().id;
        store.save(&id, saved, "save").unwrap();
        (store, id, doc)
    }

    #[test]
    fn a_received_password_is_seen_in_hwp_and_hwpx() {
        assert!(is_locked(LOCKED_HWP));
        assert!(is_locked(LOCKED_HWPX));
        assert!(!is_locked(&plain_hwp()));
        assert!(!is_locked(PLAIN_HWPX));
        assert!(!is_locked(b"not a document"));
    }

    #[test]
    fn offered_for_a_password_dropped_before_the_upgrade() {
        let plain = plain_hwp();
        for (name, original, saved) in [("a.hwp", LOCKED_HWP, &plain[..]), ("a.hwpx", LOCKED_HWPX, PLAIN_HWPX)] {
            let work = work();
            let (store, id, _) = stripped(&work, name, original, saved);
            upgraded(store.root(), later());
            assert!(store.relock_offer(&id).unwrap(), "{name}");
        }
    }

    #[test]
    fn not_offered_when_the_person_chose_no_password_after_the_upgrade() {
        let work = work();
        upgraded(&work.0.join("app"), UNIX_EPOCH);
        let (store, id, _) = stripped(&work, "a.hwpx", LOCKED_HWPX, PLAIN_HWPX);
        assert!(!store.relock_offer(&id).unwrap());
    }

    #[test]
    fn not_offered_while_the_file_is_locked_or_the_original_was_not() {
        let w = work();
        let (store, id, _) = stripped(&w, "a.hwpx", LOCKED_HWPX, LOCKED_HWPX);
        assert!(!store.relock_offer(&id).unwrap());
        let w = work();
        let (store, id, _) = stripped(&w, "b.hwpx", PLAIN_HWPX, PLAIN_HWPX);
        assert!(!store.relock_offer(&id).unwrap());
    }

    #[test]
    fn a_dismissal_is_remembered_across_restarts_and_save_as() {
        let work = work();
        let (store, id, doc) = stripped(&work, "a.hwpx", LOCKED_HWPX, PLAIN_HWPX);
        store.relock_dismiss(&id).unwrap();
        assert!(!store.relock_offer(&id).unwrap());

        let again = Store::new(work.0.join("app"));
        let id = again.open_path(doc.to_str().unwrap()).unwrap().id;
        assert!(!again.relock_offer(&id).unwrap());

        let copy = work.0.join("b.hwpx");
        again.save_as(&id, copy.to_str().unwrap(), PLAIN_HWPX, "save").unwrap();
        assert!(!again.relock_offer(&id).unwrap());
    }
}
