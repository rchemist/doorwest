//! Environment of every agent child process.
//!
//! Agent traffic must be billed to the user's own subscription login. Claude Code ranks several
//! variables above that login (cloud-provider switches, auth token, API key, profile and
//! federation credentials) and honours base-URL and header overrides, so those are removed here.
//! Names of the Codex and agy families are defensive hygiene and not confirmed by documentation.

use std::path::Path;

/// Names removed from the child environment (exact, case-sensitive match).
const REMOVED: &[&str] = &[
    // Claude Code: credentials that outrank the subscription login, and traffic overrides.
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_FEDERATION_RULE_ID",
    // Set by Claude Code only for the subprocesses it spawns itself.
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    // Codex logs in through CODEX_HOME; a key in the shell is not wanted.
    "CODEX_API_KEY",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    // agy / Gemini family (names unverified).
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_USE_VERTEXAI",
];

/// Provider switches share this prefix; Anthropic adds new ones over time.
const PROVIDER_PREFIX: &str = "CLAUDE_CODE_USE_";
/// A tool toggle that merely shares the provider prefix.
const PROVIDER_EXCEPTION: &str = "CLAUDE_CODE_USE_POWERSHELL_TOOL";

/// Windows treats environment names case-insensitively (`Path` is `PATH`).
pub fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// The value of `name` in `env`.
pub fn lookup<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter()
        .find(|(k, _)| same_name(k, name))
        .map(|(_, v)| v.as_str())
}

/// Separator of the entries of `PATH`.
const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

fn removed(name: &str) -> bool {
    let upper;
    let name = if cfg!(windows) {
        upper = name.to_ascii_uppercase();
        upper.as_str()
    } else {
        name
    };
    REMOVED.contains(&name) || (name.starts_with(PROVIDER_PREFIX) && name != PROVIDER_EXCEPTION)
}

/// This process's variables; entries that are not valid UTF-8 are skipped.
pub fn system_env() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// The environment for a child that runs `program`, derived from `base` (the real environment is
/// never read). The program's own directory leads `PATH` so a sibling interpreter shim is found.
pub fn child_env(base: &[(String, String)], program: &Path) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = base
        .iter()
        .filter(|(name, _)| !removed(name) && !same_name(name, "DISABLE_AUTOUPDATER"))
        .cloned()
        .collect();
    // A running session must not have its binary replaced by a background update.
    vars.push(("DISABLE_AUTOUPDATER".into(), "1".into()));

    let dir = program
        .parent()
        .filter(|d| d.is_absolute())
        .map(|d| d.to_string_lossy().into_owned());
    if let Some(dir) = dir {
        match vars.iter_mut().find(|(name, _)| same_name(name, "PATH")) {
            Some((_, value)) if !value.is_empty() => {
                *value = format!("{dir}{PATH_SEPARATOR}{value}")
            }
            Some((_, value)) => *value = dir,
            None => vars.push(("PATH".into(), dir)),
        }
    }
    vars
}

fn set(vars: &mut Vec<(String, String)>, name: &str, value: String) {
    vars.retain(|(k, _)| !same_name(k, name));
    vars.push((name.into(), value));
}

/// Point a Claude Code child at the GLM proxy. The subscription token must never reach that host.
pub fn with_glm(env: &mut Vec<(String, String)>, base_url: &str, token: &str, config_dir: &Path) {
    env.retain(|(k, _)| !same_name(k, "CLAUDE_CODE_OAUTH_TOKEN"));
    set(env, "ANTHROPIC_BASE_URL", base_url.to_string());
    set(env, "ANTHROPIC_AUTH_TOKEN", token.to_string());
    set(
        env,
        "CLAUDE_CONFIG_DIR",
        config_dir.to_string_lossy().into_owned(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn has(vars: &[(String, String)], name: &str) -> bool {
        vars.iter().any(|(k, _)| k == name)
    }

    fn count(vars: &[(String, String)], name: &str) -> usize {
        vars.iter().filter(|(k, _)| k == name).count()
    }

    fn get<'a>(vars: &'a [(String, String)], name: &str) -> Option<&'a str> {
        vars.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn credential_and_routing_variables_are_removed() {
        let base: Vec<(String, String)> = REMOVED
            .iter()
            .chain(&["CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_NEWCLOUD"])
            .map(|n| (n.to_string(), "x".to_string()))
            .collect();
        let out = child_env(&base, Path::new("claude"));
        for (name, _) in &base {
            assert!(!has(&out, name), "{name}");
        }
    }

    #[test]
    fn the_powershell_toggle_and_user_choices_stay() {
        let base = pairs(&[
            ("CLAUDE_CODE_USE_POWERSHELL_TOOL", "1"),
            ("CLAUDE_CONFIG_DIR", "/c"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "t"),
            ("ANTHROPIC_ORGANIZATION_ID", "o"),
            ("HOME", "/h"),
            ("HTTPS_PROXY", "http://p"),
            ("FOO", "1"),
            #[cfg(unix)]
            ("claudecode", "case matters"),
        ]);
        let out = child_env(&base, Path::new("claude"));
        for (name, value) in &base {
            assert_eq!(get(&out, name), Some(value.as_str()), "{name}");
        }
    }

    #[test]
    fn the_updater_is_disabled_exactly_once() {
        let out = child_env(&pairs(&[("DISABLE_AUTOUPDATER", "0")]), Path::new("claude"));
        assert_eq!(count(&out, "DISABLE_AUTOUPDATER"), 1);
        assert_eq!(get(&out, "DISABLE_AUTOUPDATER"), Some("1"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_names_ignore_case_and_path_uses_semicolons() {
        let base = pairs(&[
            ("Anthropic_Api_Key", "k"),
            ("claude_code_use_bedrock", "1"),
            ("Claude_Code_Oauth_Token", "secret"),
            ("Path", r"C:\Windows"),
        ]);
        let mut out = child_env(&base, Path::new(r"C:\x y\claude.exe"));
        assert!(!has(&out, "Anthropic_Api_Key") && !has(&out, "claude_code_use_bedrock"));
        assert_eq!(get(&out, "Path"), Some(r"C:\x y;C:\Windows"));
        with_glm(&mut out, "http://127.0.0.1:9", "tok", Path::new(r"C:\glm"));
        assert!(!has(&out, "Claude_Code_Oauth_Token"));
    }

    #[cfg(unix)]
    #[test]
    fn the_program_directory_leads_path() {
        let p = Path::new("/opt/x/bin/claude");
        let with = child_env(&pairs(&[("PATH", "/usr/bin:/bin")]), p);
        assert_eq!(get(&with, "PATH"), Some("/opt/x/bin:/usr/bin:/bin"));
        assert_eq!(
            get(&child_env(&pairs(&[("PATH", "")]), p), "PATH"),
            Some("/opt/x/bin")
        );
        assert_eq!(get(&child_env(&[], p), "PATH"), Some("/opt/x/bin"));
        let relative = child_env(&pairs(&[("PATH", "/usr/bin")]), Path::new("bin/claude"));
        assert_eq!(get(&relative, "PATH"), Some("/usr/bin"));
        assert_eq!(get(&child_env(&[], Path::new("claude")), "PATH"), None);
    }

    #[test]
    fn untouched_variables_keep_their_order() {
        let base = pairs(&[
            ("B", "1"),
            ("ANTHROPIC_API_KEY", "k"),
            ("A", "2"),
            ("C", "3"),
        ]);
        let out = child_env(&base, Path::new("claude"));
        let names: Vec<&str> = out.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(&names[..3], ["B", "A", "C"]);
    }

    #[test]
    fn glm_never_gets_the_subscription_token() {
        let mut env = child_env(
            &pairs(&[
                ("CLAUDE_CODE_OAUTH_TOKEN", "secret"),
                ("CLAUDE_CONFIG_DIR", "/old"),
            ]),
            Path::new("claude"),
        );
        for _ in 0..2 {
            with_glm(&mut env, "http://127.0.0.1:9", "tok", Path::new("/glm"));
        }
        assert!(!has(&env, "CLAUDE_CODE_OAUTH_TOKEN"));
        assert_eq!(get(&env, "ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:9"));
        assert_eq!(get(&env, "ANTHROPIC_AUTH_TOKEN"), Some("tok"));
        assert_eq!(get(&env, "CLAUDE_CONFIG_DIR"), Some("/glm"));
        for name in [
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CONFIG_DIR",
        ] {
            assert_eq!(count(&env, name), 1);
        }
    }

    #[test]
    fn system_env_does_not_panic() {
        assert!(!system_env().is_empty());
    }
}
