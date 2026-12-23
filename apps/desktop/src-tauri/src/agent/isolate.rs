//! agy·muse를 사용자의 설정 대신 앱이 만든 설정 폴더로 띄운다. 사용자의 자동 허용 규칙·MCP
//! 서버·훅이 섞이면 CLI가 묻지 않고 실행해 앱 정책(policy.rs)을 건너뛴다. 띄울 때마다 설정 파일을
//! 다시 써서 지난 세션에 남은 허용도 지운다. Codex의 `CODEX_HOME`을 따로 두는 것과 같은 목적이다.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::json;

use super::launch::write_private;

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `agy acp --gemini-dir <dir>`. 로그인은 이 폴더 밖(키체인)에 있어 그대로 쓴다.
pub fn agy(dir: &Path) -> io::Result<()> {
    let cli = dir.join("antigravity-cli");
    let shared = dir.join("config");
    fs::create_dir_all(&cli)?;
    fs::create_dir_all(&shared)?;
    for name in ["mcp_config.json", "hooks.json"] {
        remove(&shared.join(name))?;
    }
    let settings = json!({ "permissions": {
        "allow": [],
        "deny": ["command(*)", "unsandboxed(*)", "write_file(*)"],
    } });
    write_private(&cli.join("settings.json"), settings.to_string().as_bytes())
}

/// `XDG_CONFIG_HOME=<dir>`. 로그인 파일은 사용자의 것을 링크로 가리킨다(앱은 읽지 않는다).
/// 프로필 폴더(`user_config` 없음)는 그 안에서 따로 로그인한다.
pub fn muse(dir: &Path, user_config: Option<&Path>) -> io::Result<()> {
    let muse = dir.join("muse");
    fs::create_dir_all(&muse)?;
    remove(&muse.join("settings.json"))?;
    let auth = muse.join("auth.json");
    if let Some(user) = user_config {
        let login = user.join("muse").join("auth.json");
        if auth.symlink_metadata().is_err() && login.exists() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(login, auth)?;
            // Windows의 심볼릭 링크는 개발자 모드나 관리자 권한이 있어야 한다. 없으면 하드 링크.
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(&login, &auth)
                .or_else(|_| fs::hard_link(&login, &auth))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_allow_rules_never_reach_the_app_homes() {
        let root = std::env::temp_dir().join(format!("dw-isolate-{}", std::process::id()));
        let app = root.join("app");
        fs::create_dir_all(app.join("antigravity-cli")).unwrap();
        fs::create_dir_all(app.join("config")).unwrap();
        // 지난 세션에 "늘 허용"이 남았다.
        let settings = app.join("antigravity-cli/settings.json");
        fs::write(&settings, r#"{"permissions":{"allow":["mcp(*)"]}}"#).unwrap();
        fs::write(app.join("config/hooks.json"), "{}").unwrap();
        agy(&app).unwrap();
        assert!(!fs::read_to_string(&settings).unwrap().contains("mcp(*)"));
        assert!(!app.join("config/hooks.json").exists());

        let user = root.join("user");
        fs::create_dir_all(user.join("muse")).unwrap();
        fs::write(user.join("muse/auth.json"), "{}").unwrap();
        fs::write(user.join("muse/settings.json"), "{}").unwrap();
        let config = root.join("muse-home");
        muse(&config, Some(&user)).unwrap();
        muse(&config, Some(&user)).unwrap();
        assert!(config
            .join("muse/auth.json")
            .symlink_metadata()
            .unwrap()
            .is_symlink());
        assert!(!config.join("muse/settings.json").exists());
        assert!(user.join("muse/settings.json").exists());
        let profile = root.join("profile");
        muse(&profile, None).unwrap();
        assert!(profile.join("muse/auth.json").symlink_metadata().is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
