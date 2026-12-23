//! Finds an agent CLI on this machine and checks that its version is new enough.
//!
//! A GUI app does not inherit the shell's `PATH`, so besides `PATH` the usual install
//! directories are searched. A path the user chose in settings is the only candidate.

use crate::proc;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::catalog::AgentKind;
use super::env::{child_env, lookup};

/// How long `<program> --version` may run. A Windows PC with the app just started (virus scan,
/// busy cores) was seen to need 9 s for an install that answers in 0.25 s afterwards.
const PROBE_LIMIT: Duration = Duration::from_secs(if cfg!(windows) { 30 } else { 5 });
/// How much of the version output is read.
const PROBE_BYTES: u64 = 4096;
/// Upper bound on programs that are run while looking.
const MAX_PROBES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Located {
    NotInstalled,
    NeedsUpdate { path: PathBuf, version: String },
    Ready { path: PathBuf, version: String },
}

/// The first word of `text` that looks like a version: optional `v`, a digit, two or more dots.
fn version_word(text: &str) -> Option<&str> {
    text.split_whitespace().find(|word| {
        let word = word.strip_prefix('v').unwrap_or(word);
        word.starts_with(|c: char| c.is_ascii_digit()) && word.matches('.').count() >= 2
    })
}

/// `2.1.351 (Claude Code)` → (2, 1, 351). A suffix on a part (`28-R1`) is ignored.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let word = version_word(text)?;
    let word = word.strip_prefix('v').unwrap_or(word);
    let mut parts = word.split('.').map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u64>().ok()
    });
    Some((parts.next()??, parts.next()??, parts.next()??))
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

fn push_unique(list: &mut Vec<PathBuf>, path: PathBuf) {
    if is_file(&path) && !list.contains(&path) {
        list.push(path);
    }
}

fn expand_home(raw: &str, home: &Path) -> PathBuf {
    let rest = raw
        .strip_prefix("~/")
        .or_else(|| raw.strip_prefix("~\\").filter(|_| cfg!(windows)));
    match rest {
        Some(rest) => join_slashed(home, rest),
        None => PathBuf::from(raw),
    }
}

/// `base`에 `a/b`를 이 운영체제의 구분자로 붙인다.
pub fn join_slashed(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    path.extend(relative.split('/'));
    path
}

/// 명령 하나의 파일 이름들(시도하는 순서). Windows는 확장자가 있어야 실행된다 — npm이 함께 두는
/// 확장자 없는 sh 스크립트는 고르지 않는다.
pub fn file_names(command: &str) -> Vec<String> {
    if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| format!("{command}.{ext}"))
            .collect()
    } else {
        vec![command.to_string()]
    }
}

/// The `bin` directory of the npm global prefix, from the environment or `~/.npmrc`.
fn npm_bin(env: &[(String, String)], home: &Path) -> Option<PathBuf> {
    let prefix = match lookup(env, "NPM_CONFIG_PREFIX").filter(|p| !p.is_empty()) {
        Some(p) => p.to_string(),
        None => std::fs::read_to_string(home.join(".npmrc"))
            .ok()?
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("prefix=")
                    .map(|v| v.trim().to_string())
            })?,
    };
    let prefix = expand_home(&prefix, home);
    // Windows의 npm은 전역 명령을 prefix 바로 아래에 둔다.
    prefix.is_absolute().then(|| {
        if cfg!(windows) {
            prefix
        } else {
            prefix.join("bin")
        }
    })
}

/// Existing files named `command`, in the order they are tried.
pub fn candidates(
    command: &str,
    user_path: Option<&str>,
    env: &[(String, String)],
    home: &Path,
) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Some(chosen) = user_path.map(str::trim).filter(|p| !p.is_empty()) {
        let path = expand_home(chosen, home);
        if path.is_absolute() {
            push_unique(&mut found, path);
        }
        return found;
    }
    for dir in search_dirs(env, home) {
        for name in file_names(command) {
            push_unique(&mut found, dir.join(name));
        }
    }
    found
}

/// CLI를 찾는 폴더: `PATH`(맥은 `:`, Windows는 `;`) 다음에 흔한 설치 자리.
pub fn search_dirs(env: &[(String, String)], home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(lookup(env, "PATH").unwrap_or(""))
        .filter(|d| d.is_absolute())
        .collect();
    if cfg!(windows) {
        // 네이티브 설치·npm·winget·scoop·버전 관리자의 자리.
        dirs.push(join_slashed(home, ".local/bin"));
        let from = |name: &str, fallback: &str| {
            lookup(env, name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| join_slashed(home, fallback))
        };
        let roaming = from("APPDATA", "AppData/Roaming");
        let local = from("LOCALAPPDATA", "AppData/Local");
        dirs.push(roaming.join("npm"));
        dirs.push(join_slashed(&local, "Microsoft/WinGet/Links"));
        dirs.extend(
            [".claude/local", ".volta/bin", ".bun/bin", "scoop/shims"]
                .iter()
                .map(|d| join_slashed(home, d)),
        );
        dirs.push(join_slashed(&local, "Volta/bin"));
        dirs.push(local.join("pnpm"));
        dirs.extend(lookup(env, "ProgramFiles").map(|p| Path::new(p).join("nodejs")));
    } else {
        dirs.extend(
            ["/opt/homebrew/bin", "/usr/local/bin"]
                .iter()
                .map(PathBuf::from),
        );
        dirs.extend(
            [".local/bin", ".claude/local", ".volta/bin", ".bun/bin"]
                .iter()
                .map(|d| home.join(d)),
        );
    }
    dirs.extend(npm_bin(env, home));
    dirs
}

/// Runs `<program> --version` and returns what it printed, or None on failure or timeout.
fn probe(program: &Path, env: &[(String, String)]) -> Option<String> {
    let mut command = Command::new(program);
    command
        .arg("--version")
        .env_clear()
        .envs(child_env(env, program))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = proc::own_group(&mut command).spawn().ok()?;
    proc::track(child.id() as i32);
    let stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(PROBE_BYTES).read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    let deadline = Instant::now() + PROBE_LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    let Some(status) = status else {
        proc::signal_group(child.id() as i32, proc::SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    if !status.success() {
        return None;
    }
    let bytes = receiver.recv_timeout(Duration::from_millis(500)).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Picks the first candidate whose version reaches `min`; failing that, the first old one.
fn choose(
    candidates: &[PathBuf],
    min: (u64, u64, u64),
    version_of: &dyn Fn(&Path) -> Option<String>,
) -> Located {
    let mut old = None;
    for path in candidates.iter().take(MAX_PROBES) {
        let Some(text) = version_of(path) else {
            continue;
        };
        let (Some(word), Some(version)) = (version_word(&text), parse_version(&text)) else {
            continue;
        };
        let word = word.to_string();
        if version >= min {
            return Located::Ready {
                path: path.clone(),
                version: word,
            };
        }
        old.get_or_insert_with(|| Located::NeedsUpdate {
            path: path.clone(),
            version: word,
        });
    }
    old.unwrap_or(Located::NotInstalled)
}

/// Blocking: runs up to eight programs for at most five seconds each.
pub fn locate(
    kind: AgentKind,
    user_path: Option<&str>,
    env: &[(String, String)],
    home: &Path,
) -> Located {
    let list = candidates(kind.command(), user_path, env, home);
    choose(&list, kind.min_version(), &|path| probe(path, env))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-locate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[cfg(unix)]

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    fn env_path(path: &str) -> Vec<(String, String)> {
        vec![("PATH".into(), path.into())]
    }

    #[cfg(windows)]
    fn batch(dir: &Path, name: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
        path
    }

    /// `Path`처럼 대소문자가 다른 이름, `;` 목록, 확장자, npm·네이티브 설치 자리.
    #[cfg(windows)]
    #[test]
    fn windows_lookup_uses_path_extensions_and_install_folders() {
        let home = temp("win");
        let first = batch(&home.join("first"), "claude.cmd", "echo 1.0.0");
        // npm이 함께 두는 확장자 없는 sh 스크립트는 고르지 않는다.
        std::fs::write(home.join("first").join("claude"), "#!/bin/sh").unwrap();
        let native = batch(&join_slashed(&home, ".local/bin"), "claude.exe", "");
        let npm = batch(&join_slashed(&home, "AppData/Roaming/npm"), "claude.cmd", "");
        let winget = batch(&join_slashed(&home, "AppData/Local/Microsoft/WinGet/Links"), "claude.exe", "");
        let env = vec![(
            "Path".to_string(),
            format!("relative;;{}", home.join("first").display()),
        )];
        let list = candidates("claude", None, &env, &home);
        let own: Vec<&PathBuf> = list.iter().filter(|p| p.starts_with(&home)).collect();
        assert_eq!(own, [&first, &native, &npm, &winget]);
        assert_eq!(
            candidates("claude", Some("~\\first\\claude.cmd"), &env, &home),
            vec![first]
        );
        let _ = std::fs::remove_dir_all(home);
    }

    /// npm의 `.cmd` 껍데기를 실제로 돌려 판을 읽는다. 키는 자식에게 가지 않는다.
    #[cfg(windows)]
    #[test]
    fn a_batch_shim_is_probed_in_the_child_environment() {
        let dir = temp("win probe");
        let shim = batch(&dir, "claude.cmd", "echo 2.1.400 [%ANTHROPIC_API_KEY%]");
        let mut env = crate::agent::env::system_env();
        env.push(("Anthropic_Api_Key".into(), "leak".into()));
        let out = probe(&shim, &env).unwrap();
        assert_eq!(out.trim(), "2.1.400 []");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn versions_parse() {
        for (text, want) in [
            ("2.1.351 (Claude Code)", Some((2, 1, 351))),
            ("codex-cli 0.177.4", Some((0, 177, 4))),
            ("v22.3.0", Some((22, 3, 0))),
            ("1.4.28-R1", Some((1, 4, 28))),
            ("tool 1.2.3.4", Some((1, 2, 3))),
            ("1.2", None),
            ("claude", None),
            ("", None),
            ("99999999999999999999.1.1", None),
        ] {
            assert_eq!(parse_version(text), want, "{text}");
        }
        assert!(parse_version("2.1.1000") > parse_version("2.1.99"));
    }

    fn fake(list: &[(&str, Option<&str>)]) -> impl Fn(&Path) -> Option<String> {
        let table: Vec<(PathBuf, Option<String>)> = list
            .iter()
            .map(|(p, v)| (PathBuf::from(p), v.map(str::to_string)))
            .collect();
        move |path: &Path| table.iter().find(|(p, _)| p == path)?.1.clone()
    }

    #[test]
    fn selection_prefers_a_new_enough_candidate() {
        let paths: Vec<PathBuf> = ["/a", "/b", "/c"].iter().map(PathBuf::from).collect();
        let min = (2, 1, 259);
        let probe = fake(&[
            ("/a", Some("2.1.100")),
            ("/b", Some("2.1.300")),
            ("/c", None),
        ]);
        assert_eq!(
            choose(&paths, min, &probe),
            Located::Ready {
                path: "/b".into(),
                version: "2.1.300".into()
            }
        );
        let probe = fake(&[("/a", None), ("/b", Some("2.1.100")), ("/c", Some("2.0.1"))]);
        assert_eq!(
            choose(&paths, min, &probe),
            Located::NeedsUpdate {
                path: "/b".into(),
                version: "2.1.100".into()
            }
        );
        let probe = fake(&[("/a", None), ("/b", Some("junk"))]);
        assert_eq!(choose(&paths, min, &probe), Located::NotInstalled);
        assert_eq!(choose(&[], min, &probe), Located::NotInstalled);
    }

    #[test]
    fn at_most_eight_programs_are_run() {
        let paths: Vec<PathBuf> = (0..20).map(|i| PathBuf::from(format!("/p{i}"))).collect();
        let calls = std::cell::Cell::new(0);
        let probe = |_: &Path| {
            calls.set(calls.get() + 1);
            None
        };
        choose(&paths, (1, 0, 0), &probe);
        assert_eq!(calls.get(), MAX_PROBES);
    }

    #[cfg(unix)]
    #[test]
    fn a_chosen_path_is_the_only_candidate() {
        let home = temp("user");
        let bin = home.join("bin");
        let real = script(&bin, "claude", "echo 2.1.400");
        let on_path = script(&home.join("other"), "claude", "echo 2.1.400");
        let env = env_path(on_path.parent().unwrap().to_str().unwrap());
        let chosen = Some("~/bin/claude");
        assert_eq!(
            candidates("claude", chosen, &env, &home),
            vec![real.clone()]
        );
        assert_eq!(
            candidates(
                "claude",
                Some(&format!(" {} ", real.display())),
                &env,
                &home
            ),
            vec![real]
        );
        assert!(candidates("claude", Some("bin/claude"), &env, &home).is_empty());
        assert!(candidates("claude", Some("~/nope"), &env, &home).is_empty());
        assert_eq!(candidates("claude", Some("  "), &env, &home), vec![on_path]);
        let _ = std::fs::remove_dir_all(home);
    }

    #[cfg(unix)]
    #[test]
    fn search_order_and_dedupe() {
        let home = temp("order");
        let first = script(&home.join("first"), "claude", "echo 1.0.0");
        let local = script(&home.join(".local/bin"), "claude", "echo 1.0.0");
        let npm = script(&home.join("npm/bin"), "claude", "echo 1.0.0");
        std::fs::write(home.join(".npmrc"), "foo=1\nprefix=~/npm\n").unwrap();
        let path = format!(":relative/dir:{0}:{0}", first.parent().unwrap().display());
        let list = candidates("claude", None, &env_path(&path), &home);
        let own: Vec<&PathBuf> = list.iter().filter(|p| p.starts_with(&home)).collect();
        assert_eq!(own, [&first, &local, &npm]);
        let env = vec![
            ("PATH".to_string(), String::new()),
            (
                "NPM_CONFIG_PREFIX".to_string(),
                home.join("npm").to_string_lossy().into_owned(),
            ),
        ];
        assert!(candidates("claude", None, &env, &home).contains(&npm));
        let _ = std::fs::remove_dir_all(home);
    }

    #[cfg(unix)]
    #[test]
    fn a_real_program_is_probed() {
        let dir = temp("probe");
        let good = script(&dir, "good", "echo '2.1.351 (Claude Code)'; echo noise >&2");
        let env = env_path("/usr/bin:/bin");
        assert_eq!(
            probe(&good, &env).as_deref().map(str::trim),
            Some("2.1.351 (Claude Code)")
        );
        let failing = script(&dir, "failing", "echo 2.1.351; exit 3");
        assert_eq!(probe(&failing, &env), None);
        let noisy = script(
            &dir,
            "noisy",
            "head -c 2048 /dev/zero | tr '\\0' x; echo ' 1.2.3'",
        );
        assert!(parse_version(&probe(&noisy, &env).unwrap()).is_some());
        let started = Instant::now();
        let silent = script(&dir, "slow", "sleep 30");
        assert_eq!(probe(&silent, &env), None);
        assert!(started.elapsed() < PROBE_LIMIT + Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_probe_runs_in_the_child_environment() {
        let dir = temp("probe-env");
        let printer = script(
            &dir,
            "claude",
            "echo \"1.0.0 ${ANTHROPIC_API_KEY:-clean} ${PATH%%:*}\"",
        );
        let env = vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "leak".to_string()),
        ];
        let out = probe(&printer, &env).unwrap();
        assert_eq!(out.trim(), format!("1.0.0 clean {}", dir.display()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn locate_reports_ready_old_and_missing() {
        let home = temp("whole");
        let ready = script(&home.join("b"), "claude", "echo '2.1.351 (Claude Code)'");
        let old = script(&home.join("b"), "codex", "echo 'codex-cli 0.1.0'");
        let env = env_path("/usr/bin:/bin");
        let at = |kind, path: &Path| locate(kind, path.to_str(), &env, &home);
        assert_eq!(
            at(AgentKind::Claude, &ready),
            Located::Ready {
                path: ready.clone(),
                version: "2.1.351".into()
            }
        );
        assert_eq!(
            at(AgentKind::Codex, &old),
            Located::NeedsUpdate {
                path: old.clone(),
                version: "0.1.0".into()
            }
        );
        assert_eq!(
            at(AgentKind::Agy, &home.join("none")),
            Located::NotInstalled
        );
        let _ = std::fs::remove_dir_all(home);
    }
}
