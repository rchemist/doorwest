//! agy 프로필의 로그인 사본. 프로필마다 앱이 만든 `--gemini-dir`을 두고, agy가 파일로 로그인을 두는
//! 호스트에서는 사용자의 agy 로그인 파일을 그 폴더 앱 자료 폴더로 복사해 둔다(링크가 아니다: agy가
//! 갱신할 때 제자리에서 다시 써서, 링크면 사용자의 `~/.gemini`에 되써 로그아웃·계정 전환이 되돌려진다).
//! 파일 내용은 읽어 온전한 JSON인지만 확인하고 기록·로그에 싣지 않는다.
// 출처: stablyai/orca src/main/antigravity/agy-login-copy.ts, native-credential-slot.ts (MIT) —
// 로그인 슬롯(legacy·unified)과 사본 규칙을 Rust로 옮겼다. 키링 전환 대기·길 잃은 로그인 회수
// (native-file-credential-switch-wait.ts, agy-stranded-login.ts)는 옮기지 않았다.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const LEGACY_TOKEN: &str = "antigravity-oauth-token";
pub const UNIFIED_TOKEN: &str = "antigravity-oauth-token-unified";
pub const UNIFIED_SESSION: &str = "antigravity-oauth-token-unified-session";
/// 키링을 쓰는 호스트에서 `~/.gemini`에 두는 플래그 이름.
const DESKTOP_UNIFIED_SESSION: &str = "antigravity-unified-session";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Legacy,
    Unified,
}

impl Slot {
    fn file(self) -> &'static str {
        match self {
            Self::Legacy => LEGACY_TOKEN,
            Self::Unified => UNIFIED_TOKEN,
        }
    }
}

/// 사본의 결과. `Pending`이면 시작을 막는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copied {
    Done,
    /// 사용자 쪽에 온전한 로그인이 없어 사본을 만들지 못했다(키링 호스트 포함).
    Absent,
    Pending,
}

fn is_artifact(name: &str) -> bool {
    let base = match name.split_once('.') {
        Some((base, rest)) if rest.ends_with(".tmp") && !rest.is_empty() => base,
        _ => name,
    };
    [LEGACY_TOKEN, UNIFIED_TOKEN, UNIFIED_SESSION].contains(&base)
}

fn forced(value: Option<&String>) -> bool {
    value.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// agy가 키링 대신 파일에 로그인을 두는 호스트인가(원격·WSL·지정·키링 없는 Linux).
fn keyring_bypassed(env: &HashMap<String, String>) -> bool {
    forced(env.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"))
        || [
            "SSH_TTY",
            "SSH_CLIENT",
            "SSH_CONNECTION",
            "WSL_DISTRO_NAME",
            "WSL_INTEROP",
        ]
        .iter()
        .any(|k| env.get(*k).is_some_and(|v| !v.is_empty()))
        || (cfg!(target_os = "linux")
            && !["DISPLAY", "WAYLAND_DISPLAY"]
                .iter()
                .any(|k| env.get(*k).is_some_and(|v| !v.trim().is_empty())))
}

fn unified_enabled(env: &HashMap<String, String>) -> bool {
    let raw = env.get("AGY_UNIFIED_LOGIN").map_or("", |v| v.trim());
    ["", "1", "true", "on"].contains(&raw.to_ascii_lowercase().as_str())
}

/// agy가 읽는 슬롯. 플래그를 못 읽으면 `None`.
fn active_slot(user_home: &Path, bypassed: bool, env: &HashMap<String, String>) -> Option<Slot> {
    if !unified_enabled(env) {
        return Some(Slot::Legacy);
    }
    let flag = if bypassed {
        user_home
            .join(".gemini")
            .join("antigravity-cli")
            .join(UNIFIED_SESSION)
    } else {
        user_home.join(".gemini").join(DESKTOP_UNIFIED_SESSION)
    };
    match fs::metadata(flag) {
        Ok(_) => Some(Slot::Unified),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound) => Some(Slot::Legacy),
        Err(e) if e.raw_os_error() == Some(20) => Some(Slot::Legacy), // ENOTDIR
        Err(_) => None,
    }
}

/// 온전한 로그인만 돌려준다: 다시 쓰는 도중(잘림)인 파일은 좋은 사본을 덮지 못한다.
fn whole(login: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(login).is_ok()
}

/// 임시 파일에 쓴 뒤 이름을 바꿔 넣는다: 읽는 agy가 반쪽 파일을 보지 않고, 링크는 따라가지 않고 바꾼다.
fn write_aside(file: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut open = fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let result = open
        .open(&temp)
        .and_then(|mut f| f.write_all(bytes))
        .and_then(|()| fs::rename(&temp, file));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remove_any(path: &Path) {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => drop(fs::remove_dir_all(path)),
        Ok(_) => drop(fs::remove_file(path)),
        Err(_) => {}
    }
}

/// `folder`가 `slot`을 읽도록 맞춘다: 플래그는 unified 슬롯에만, 다른 슬롯의 로그인은 남기지 않는다.
fn settle(folder: &Path, slot: Option<Slot>, flag: bool) -> io::Result<()> {
    let flag_path = folder.join(UNIFIED_SESSION);
    if flag {
        if flag_path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            remove_any(&flag_path);
        }
        if !flag_path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            write_aside(&flag_path, b"")?;
        }
    } else {
        remove_any(&flag_path);
    }
    for other in [Slot::Legacy, Slot::Unified] {
        if Some(other) != slot {
            remove_any(&folder.join(other.file()));
        }
    }
    Ok(())
}

/// 사용자의 agy 로그인 파일을 `folder`(프로필의 앱 자료 폴더)로 복사한다. 내용은 읽어 비교만 하고
/// 어디에도 적지 않는다.
pub fn copy_login(folder: &Path, user_home: &Path, env: &HashMap<String, String>) -> Copied {
    match try_copy(folder, user_home, env) {
        Ok(copied) => copied,
        Err(e) => {
            crate::log_dw(&format!("agy login not copied: {}", e.kind()));
            Copied::Pending
        }
    }
}

fn try_copy(folder: &Path, user_home: &Path, env: &HashMap<String, String>) -> io::Result<Copied> {
    fs::create_dir_all(folder)?;
    // 비정상 종료가 남긴 임시 파일에도 로그인이 있다.
    for entry in fs::read_dir(folder)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".tmp") && is_artifact(&name) {
            remove_any(&entry.path());
        }
    }
    let bypassed = keyring_bypassed(env);
    let Some(slot) = active_slot(user_home, bypassed, env) else {
        return Ok(Copied::Pending);
    };
    let name = slot.file();
    let file = folder.join(name);
    let source = user_home.join(".gemini").join("antigravity-cli").join(name);
    let need_flag = slot == Slot::Unified && bypassed;
    let own: Vec<&str> = if need_flag {
        vec![name, UNIFIED_SESSION]
    } else {
        vec![name]
    };
    let stale = fs::read_dir(folder)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .any(|n| is_artifact(&n) && !own.contains(&n.as_str()));
    let existing = file.symlink_metadata().ok();
    let login = match fs::read(&source) {
        Ok(b) if whole(&b) => b,
        // 쓰는 도중이거나 읽을 수 없다. 낡은 사본이 남아 있으면 막는다.
        Ok(_) => {
            return Ok(if stale {
                Copied::Pending
            } else {
                Copied::Absent
            });
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // 사용자 쪽에 로그인이 없다(키링 호스트). 앞 사본을 남기지 않는다.
            settle(folder, None, false)?;
            return Ok(if stale || existing.is_some() {
                Copied::Pending
            } else {
                Copied::Absent
            });
        }
        Err(e) => return Err(e),
    };
    if existing.as_ref().is_some_and(|m| m.is_file()) && fs::read(&file)? == login {
        #[cfg(unix)]
        fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    } else {
        write_aside(&file, &login)?;
    }
    settle(folder, Some(slot), need_flag)?;
    Ok(Copied::Done)
}

/// 사용자 계정의 agy 로그인 폴더 안: `<gemini-dir>/antigravity-cli`.
pub fn app_data(gemini_dir: &Path) -> PathBuf {
    gemini_dir.join("antigravity-cli")
}

// 권한 비트와 심볼릭 링크를 본다.
#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("dw-agylogin-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn file_store() -> HashMap<String, String> {
        HashMap::from([("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "1".into())])
    }

    fn user_login(user: &Path, name: &str, body: &str) {
        let dir = user.join(".gemini/antigravity-cli");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn legacy_login_is_copied_privately_and_not_linked() {
        let t = Temp::new("legacy");
        let (user, own) = (t.0.join("user"), app_data(&t.0.join("profile")));
        user_login(&user, LEGACY_TOKEN, r#"{"t":1}"#);
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Done);
        let copy = own.join(LEGACY_TOKEN);
        assert!(copy.symlink_metadata().unwrap().is_file());
        assert_eq!(fs::read(&copy).unwrap(), br#"{"t":1}"#);
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // 사용자가 다른 계정으로 로그인하면 다음 시작에서 따라간다. 사본을 고쳐도 사용자 파일은 그대로다.
        user_login(&user, LEGACY_TOKEN, r#"{"t":2}"#);
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Done);
        assert_eq!(fs::read(&copy).unwrap(), br#"{"t":2}"#);
        fs::write(&copy, "x").unwrap();
        assert_eq!(
            fs::read(user.join(".gemini/antigravity-cli").join(LEGACY_TOKEN)).unwrap(),
            br#"{"t":2}"#
        );
    }

    #[test]
    fn unified_slot_follows_the_session_flag_and_drops_the_other_slot() {
        let t = Temp::new("unified");
        let (user, own) = (t.0.join("user"), app_data(&t.0.join("profile")));
        user_login(&user, LEGACY_TOKEN, r#"{"a":1}"#);
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Done);
        assert!(own.join(LEGACY_TOKEN).exists());
        user_login(&user, UNIFIED_TOKEN, r#"{"u":1}"#);
        user_login(&user, UNIFIED_SESSION, "");
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Done);
        assert!(own.join(UNIFIED_TOKEN).exists());
        assert!(own.join(UNIFIED_SESSION).exists());
        assert!(!own.join(LEGACY_TOKEN).exists());
        // 끄면 legacy를 따른다.
        let mut env = file_store();
        env.insert("AGY_UNIFIED_LOGIN".into(), "off".into());
        assert_eq!(copy_login(&own, &user, &env), Copied::Done);
        assert!(own.join(LEGACY_TOKEN).exists());
        assert!(!own.join(UNIFIED_TOKEN).exists() && !own.join(UNIFIED_SESSION).exists());
    }

    #[test]
    fn half_written_login_never_replaces_a_good_copy_and_signed_out_clears_it() {
        let t = Temp::new("whole");
        let (user, own) = (t.0.join("user"), app_data(&t.0.join("profile")));
        user_login(&user, LEGACY_TOKEN, r#"{"a":1}"#);
        copy_login(&own, &user, &file_store());
        user_login(&user, LEGACY_TOKEN, r#"{"a":"#);
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Absent);
        assert_eq!(fs::read(own.join(LEGACY_TOKEN)).unwrap(), br#"{"a":1}"#);
        // 사용자가 로그아웃하면 사본도 지운다(앞 계정이 남지 않게 시작을 막는다).
        fs::remove_file(user.join(".gemini/antigravity-cli").join(LEGACY_TOKEN)).unwrap();
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Pending);
        assert!(!own.join(LEGACY_TOKEN).exists());
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Absent);
    }

    #[test]
    fn crash_temps_are_swept_and_a_linked_copy_is_replaced() {
        let t = Temp::new("temps");
        let (user, own) = (t.0.join("user"), app_data(&t.0.join("profile")));
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("antigravity-oauth-token.123-x.tmp"), "{}").unwrap();
        let elsewhere = t.0.join("elsewhere");
        fs::write(&elsewhere, r#"{"z":0}"#).unwrap();
        std::os::unix::fs::symlink(&elsewhere, own.join(LEGACY_TOKEN)).unwrap();
        user_login(&user, LEGACY_TOKEN, r#"{"a":1}"#);
        assert_eq!(copy_login(&own, &user, &file_store()), Copied::Done);
        assert!(!own.join("antigravity-oauth-token.123-x.tmp").exists());
        assert!(own.join(LEGACY_TOKEN).symlink_metadata().unwrap().is_file());
        assert_eq!(fs::read(&elsewhere).unwrap(), br#"{"z":0}"#);
    }
}
