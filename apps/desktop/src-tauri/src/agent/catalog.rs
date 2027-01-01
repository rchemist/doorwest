//! 에이전트 목록: 찾을 명령, 최소 판, 실행 인자, 로그인 명령.
// 출처: stablyai/orca src/shared/agent-launch/catalog/tui-agent-config.ts (MIT) — 표 구조를 옮기고
// 앱이 띄우는 세 에이전트 방식에 맞춰 고침. `agy acp` 선택은 같은 저장소의
// src/main/antigravity/antigravity-acp-launch-spec.ts를 따른다.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentKind {
    #[default]
    Claude,
    Codex,
    Agy,
    Muse,
    /// z.ai GLM: Claude Code를 앱의 키 프록시(src/glm)에 붙여 띄운다.
    Glm,
    /// 로컬 LLM: 앱의 실행 파일이 `--local-agent`로 모델 서버와 이야기한다(src/local).
    Local,
}

impl AgentKind {
    pub fn parse(id: Option<&str>) -> Self {
        match id {
            Some("codex") => Self::Codex,
            Some("agy") => Self::Agy,
            Some("muse") => Self::Muse,
            Some("glm") => Self::Glm,
            Some("local") => Self::Local,
            _ => Self::Claude,
        }
    }

    /// Claude Code를 띄우는가(stream-json 선로).
    pub fn is_claude(self) -> bool {
        matches!(self, Self::Claude | Self::Glm)
    }

    /// 찾을 명령 이름. 설정의 `<command>Path`가 있으면 그것을 쓴다.
    pub fn command(self) -> &'static str {
        match self {
            Self::Glm => Self::Claude.id(),
            other => other.id(),
        }
    }

    /// 화면과 주고받는 id.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Muse => "muse",
            Self::Glm => "glm",
            Self::Local => "local",
        }
    }

    /// 실측한 판. Claude는 시작 옵션을 모두 아는 가장 낮은 판.
    pub fn min_version(self) -> (u64, u64, u64) {
        match self {
            Self::Claude | Self::Glm => (2, 1, 259),
            Self::Codex => (0, 177, 0),
            Self::Agy => (1, 5, 0),
            Self::Muse => (1, 4, 0),
            // 앱 자신이라 판을 가리지 않는다.
            Self::Local => (0, 0, 0),
        }
    }

    /// `<명령> login`으로 로그인한다(claude는 그냥 실행).
    pub fn login_args(self) -> &'static [&'static str] {
        match self {
            Self::Claude | Self::Glm => &[],
            _ => &["login"],
        }
    }
}

/// Codex에서 끄는 기능: 명령 실행·앱·플러그인·하위 에이전트·화면 조작. 문서 작업에 필요 없고,
/// 읽기 전용 sandbox의 명령 실행은 묻지 않고 아무 파일이나 읽는다.
const CODEX_OFF: [&str; 8] = [
    "shell_tool",
    "unified_exec",
    "apps",
    "plugins",
    "multi_agent",
    "browser_use",
    "computer_use",
    "image_generation",
];

/// 사용자의 Codex 설정에 적힌 MCP 서버 이름. 세션에는 앱의 서버만 켠다.
fn codex_servers(config: &str) -> Vec<String> {
    config
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("mcp_servers")?.as_table().cloned())
        .map(|servers| servers.keys().cloned().collect())
        .unwrap_or_default()
}

/// Claude가 아닌 에이전트의 실행 인자. 토큰과 경로는 싣지 않는다(토큰은 stdin으로 전한다).
pub fn args(kind: AgentKind, codex_home: &Path, agy_home: &Path) -> Vec<String> {
    let owned = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    match kind {
        AgentKind::Claude | AgentKind::Glm => Vec::new(),
        // 사용자의 ~/.gemini(자동 허용 규칙·MCP 서버·훅) 대신 앱이 만든 폴더만 읽는다(isolate.rs).
        AgentKind::Agy => {
            let mut args = owned(&["acp", "--sandbox", "--include-default-customizations=false"]);
            args.extend([
                "--gemini-dir".into(),
                agy_home.to_string_lossy().into_owned(),
            ]);
            args
        }
        AgentKind::Local => owned(&[crate::local::AGENT_ARG]),
        AgentKind::Muse => owned(&["acp", "--disable-write", "--disable-shell"]),
        AgentKind::Codex => {
            let mut args = owned(&["app-server"]);
            let config =
                std::fs::read_to_string(codex_home.join("config.toml")).unwrap_or_default();
            for name in codex_servers(&config) {
                // 따옴표가 필요한 이름은 `-c` 경로로 적을 수 없다. 승인 요청에서 막힌다.
                if name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    args.extend(["-c".into(), format!("mcp_servers.{name}.enabled=false")]);
                }
            }
            for feature in CODEX_OFF {
                args.extend(["--disable".into(), feature.into()]);
            }
            args
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_fall_back_to_claude() {
        assert_eq!(AgentKind::parse(None), AgentKind::Claude);
        assert_eq!(AgentKind::parse(Some("gemini")), AgentKind::Claude);
        for kind in [
            AgentKind::Codex,
            AgentKind::Agy,
            AgentKind::Muse,
            AgentKind::Glm,
            AgentKind::Local,
        ] {
            assert_eq!(AgentKind::parse(Some(kind.id())), kind);
        }
    }

    #[test]
    fn no_bypass_flags_and_user_servers_are_off() {
        let home = std::env::temp_dir().join(format!("dw-catalog-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "[mcp_servers.xray]\ncommand = \"x\"\n[mcp_servers.doorwest]\ncommand = \"d\"\n",
        )
        .unwrap();
        for kind in [AgentKind::Codex, AgentKind::Agy, AgentKind::Muse] {
            let joined = args(kind, &home, &home).join(" ");
            assert!(!joined.contains("dangerously"), "{joined}");
        }
        let codex = args(AgentKind::Codex, &home, &home).join(" ");
        assert!(codex.contains("mcp_servers.xray.enabled=false"));
        assert!(codex.contains("mcp_servers.doorwest.enabled=false"));
        assert!(codex.contains("--disable shell_tool"));
        let agy = args(AgentKind::Agy, &home, Path::new("/nx/app agy")).join("\u{1}");
        assert!(agy.contains("--gemini-dir\u{1}/nx/app agy"), "{agy}");
        assert!(agy.contains("--include-default-customizations=false"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
