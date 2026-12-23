//! 폴더 신뢰. Claude Code는 처음 연 폴더에서 "이 폴더를 믿습니까"를 묻는다(기본 답은 종료).
//! 터미널 창의 세션 폴더는 앱이 만든 것이라, 사용자가 원할 때만 `.claude.json`에 신뢰를 적어 둔다.
//!
//! Claude Code는 신뢰를 `<설정 폴더>/.claude.json`(`CLAUDE_CONFIG_DIR`이 없으면 `~/.claude.json`)의
//! `projects["<절대 경로>"].hasTrustDialogAccepted = true`로 두고, 상위 폴더 하나가 믿어지면
//! 그 아래는 묻지 않는다. 그래서 세션 폴더 전체의 위(`.../agent/sessions`) 한 항목이면 된다.
//! 파일이 아직 없으면(Claude Code를 한 번도 안 돌림) 만들지 않는다. JSON이 아니면 건드리지 않는다.
//! Codex·agy는 터미널 창에서 띄우지 않는다(Codex는 앱 서버 방식이라 이 물음이 없다).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

const FILE: &str = ".claude.json";
const KEY: &str = "hasTrustDialogAccepted";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Claude Code 설정 파일이 아직 없다.
    NoConfig,
    Trusted,
    NotTrusted,
    /// 설정 파일을 읽을 수 없거나 JSON이 아니다. 바꾸지 않는다.
    Unreadable,
}

/// 설정 파일 후보: 기본(`CLAUDE_CONFIG_DIR` 또는 홈)과 Claude 프로필마다의 설정 폴더. 있는 것만 쓴다.
pub fn config_files(home: &Path, env_dir: Option<&Path>, profile_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = vec![env_dir.unwrap_or(home).join(FILE)];
    for dir in profile_dirs {
        let file = dir.join(FILE);
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files.retain(|f| f.is_file());
    files
}

/// `projects`의 열쇠. Claude Code는 Windows에서도 `C:/…`처럼 `/`로 적는다.
fn project_key(folder: &Path) -> String {
    let text = folder.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

fn read(file: &Path) -> Result<Map<String, Value>, ()> {
    let bytes = fs::read(file).map_err(drop)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(()),
    }
}

fn trusted_in(config: &Map<String, Value>, folder: &Path, home: &Path) -> bool {
    let Some(projects) = config.get("projects").and_then(Value::as_object) else {
        return false;
    };
    // 홈 폴더의 신뢰는 Claude Code가 한 세션만 쓰고 적지 않으므로 올라가다 홈에서 멈춘다.
    folder
        .ancestors()
        .take_while(|p| *p != home && p.parent().is_some())
        .any(|p| {
            let trusted = |key: &str| {
                projects
                    .get(key)
                    .and_then(|v| v.get(KEY))
                    .and_then(Value::as_bool)
                    == Some(true)
            };
            trusted(&project_key(p)) || trusted(p.to_string_lossy().as_ref())
        })
}

pub fn status(files: &[PathBuf], folder: &Path, home: &Path) -> State {
    if files.is_empty() {
        return State::NoConfig;
    }
    let mut all = true;
    for file in files {
        match read(file) {
            Err(()) => return State::Unreadable,
            Ok(config) => all &= trusted_in(&config, folder, home),
        }
    }
    if all {
        State::Trusted
    } else {
        State::NotTrusted
    }
}

/// 한 파일에 `folder`의 신뢰를 적는다. 다른 내용은 그대로(키 순서 포함)다.
fn write_one(file: &Path, folder: &Path) -> Result<(), &'static str> {
    let bytes = fs::read(file).map_err(|_| "io")?;
    let Ok(Value::Object(mut config)) = serde_json::from_slice::<Value>(&bytes) else {
        return Err("unreadable");
    };
    let projects = config
        .entry("projects")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(projects) = projects else {
        return Err("unreadable");
    };
    let entry = projects
        .entry(project_key(folder))
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(entry) = entry else {
        return Err("unreadable");
    };
    if entry.get(KEY) == Some(&Value::Bool(true)) {
        return Ok(());
    }
    entry.insert(KEY.into(), Value::Bool(true));

    let mut out = serde_json::to_string_pretty(&config).map_err(|_| "io")?;
    if bytes.ends_with(b"\n") {
        out.push('\n');
    }
    replace(file, out.as_bytes()).map_err(|_| "io")
}

/// 같은 폴더의 임시 파일에 쓰고 이름을 바꾼다. 권한은 원래 파일의 것을 잇는다.
fn replace(file: &Path, body: &[u8]) -> std::io::Result<()> {
    let permissions = fs::metadata(file)?.permissions();
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    let temp = file.with_file_name(format!(
        ".{}.dw-{}.tmp",
        name.unwrap_or_default(),
        std::process::id()
    ));
    let _ = fs::remove_file(&temp);
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&temp)?;
        out.write_all(body)?;
        fs::set_permissions(&temp, permissions)?;
        out.sync_all()?;
        fs::rename(&temp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// 모든 설정 파일에 적는다. 하나라도 JSON이 아니면 아무것도 바꾸지 않는다.
pub fn trust(files: &[PathBuf], folder: &Path) -> Result<(), &'static str> {
    if files.is_empty() {
        return Err("no-config");
    }
    if files.iter().any(|f| read(f).is_err()) {
        return Err("unreadable");
    }
    files.iter().try_for_each(|f| write_one(f, folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("dw-trust-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const SAMPLE: &str = r#"{
  "numStartups": 12,
  "theme": "dark",
  "projects": {
    "/work/a": { "hasTrustDialogAccepted": true, "allowedTools": [] },
    "/work/b": { "hasTrustDialogAccepted": false, "x": 1.5 }
  },
  "tail": null
}
"#;

    fn setup(tag: &str, body: &str) -> (Temp, PathBuf, PathBuf) {
        let temp = Temp::new(tag);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        let file = home.join(FILE);
        fs::write(&file, body).unwrap();
        let folder = home.join("Library/App Support/agent/sessions");
        (temp, file, folder)
    }

    #[test]
    fn no_file_means_no_config_and_is_never_created() {
        let temp = Temp::new("none");
        let files = config_files(&temp.0, None, &[]);
        assert!(files.is_empty());
        assert_eq!(status(&files, Path::new("/x/y"), &temp.0), State::NoConfig);
        assert_eq!(trust(&files, Path::new("/x/y")), Err("no-config"));
        assert!(!temp.0.join(FILE).exists());
    }

    #[test]
    fn trusting_changes_only_the_one_entry() {
        let (temp, file, folder) = setup("one", SAMPLE);
        let files = config_files(&temp.0.join("home"), None, &[]);
        let home = temp.0.join("home");
        assert_eq!(status(&files, &folder, &home), State::NotTrusted);
        trust(&files, &folder).unwrap();
        assert_eq!(status(&files, &folder, &home), State::Trusted);
        let after: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let mut expected: Value = serde_json::from_str(SAMPLE).unwrap();
        expected["projects"][project_key(&folder).as_str()] =
            serde_json::json!({ "hasTrustDialogAccepted": true });
        assert_eq!(after, expected);
        let keys: Vec<_> = after.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["numStartups", "theme", "projects", "tail"]);
        assert!(fs::read_to_string(&file).unwrap().ends_with('\n'));
        // 두 번째는 아무것도 바꾸지 않는다.
        let before = fs::read(&file).unwrap();
        trust(&files, &folder).unwrap();
        assert_eq!(fs::read(&file).unwrap(), before);
        // 임시 파일이 남지 않는다.
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    }

    #[test]
    fn an_existing_entry_keeps_its_other_keys() {
        let (temp, file, folder) = setup("keep", SAMPLE);
        let key = project_key(&folder);
        let mut value: Value = serde_json::from_str(SAMPLE).unwrap();
        value["projects"][&key] =
            serde_json::json!({ "hasTrustDialogAccepted": false, "keep": [1] });
        fs::write(&file, value.to_string()).unwrap();
        let files = config_files(&temp.0.join("home"), None, &[]);
        trust(&files, &folder).unwrap();
        let after: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            after["projects"][&key],
            serde_json::json!({ "hasTrustDialogAccepted": true, "keep": [1] })
        );
        assert!(!fs::read_to_string(&file).unwrap().ends_with('\n'));
    }

    #[test]
    fn a_trusted_parent_covers_the_session_folder_but_home_does_not() {
        let (temp, file, folder) = setup("parent", SAMPLE);
        let home = temp.0.join("home");
        let files = vec![file.clone()];
        let mut value: Value = serde_json::from_str(SAMPLE).unwrap();
        value["projects"][home.to_string_lossy().as_ref()] =
            serde_json::json!({ "hasTrustDialogAccepted": true });
        fs::write(&file, value.to_string()).unwrap();
        assert_eq!(status(&files, &folder, &home), State::NotTrusted);
        let parent = folder.parent().unwrap().to_string_lossy().into_owned();
        value["projects"][&parent] = serde_json::json!({ "hasTrustDialogAccepted": true });
        fs::write(&file, value.to_string()).unwrap();
        assert_eq!(status(&files, &folder, &home), State::Trusted);
    }

    #[test]
    fn invalid_json_is_refused_and_left_alone() {
        for body in ["{ nope", "[1,2]", "", r#"{"projects": 3}"#] {
            let (temp, file, folder) = setup("bad", body);
            let files = config_files(&temp.0.join("home"), None, &[]);
            let want = if body.contains("projects") {
                State::NotTrusted
            } else {
                State::Unreadable
            };
            assert_eq!(status(&files, &folder, &temp.0.join("home")), want);
            assert!(trust(&files, &folder).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), body);
        }
    }

    #[test]
    fn every_config_is_checked_before_any_is_written() {
        let (temp, file, folder) = setup("many", SAMPLE);
        let other = temp.0.join("profile");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(FILE), "oops").unwrap();
        let files = config_files(&temp.0.join("home"), None, &[other.clone(), other]);
        assert_eq!(files.len(), 2);
        assert_eq!(trust(&files, &folder), Err("unreadable"));
        assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
    }

    #[cfg(unix)]
    #[test]
    fn permissions_survive_the_rewrite() {
        use std::os::unix::fs::PermissionsExt;
        let (temp, file, folder) = setup("mode", SAMPLE);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        trust(&config_files(&temp.0.join("home"), None, &[]), &folder).unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn config_dir_variable_replaces_the_home_file() {
        let temp = Temp::new("env");
        fs::write(temp.0.join(FILE), "{}").unwrap();
        let sub = temp.0.join("cfg");
        fs::create_dir_all(&sub).unwrap();
        assert!(config_files(&temp.0, Some(&sub), &[]).is_empty());
        fs::write(sub.join(FILE), "{}").unwrap();
        assert_eq!(config_files(&temp.0, Some(&sub), &[]), vec![sub.join(FILE)]);
    }
}
