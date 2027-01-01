//! 로컬 LLM: 다른 프로그램을 깔지 않고, 사용자가 정한 모델 서버(Ollama·LM Studio·OpenAI 호환 주소)와
//! 직접 이야기한다. 앱이 자기 실행 파일을 `--local-agent`로 띄우면 `agent.rs`가 다른 에이전트와 같은
//! ACP 선로로 말하므로, 카드·변경 기록·중지·이어 가기는 agent 층의 것을 그대로 쓴다.
//!
//! 이 모드의 연결은 둘뿐이다: 적어 둔 모델 서버 주소와 앱의 loopback MCP. 시스템 프록시와 주소 옮김
//! (redirect)은 따르지 않는다 — 화면에 적은 곳이 아닌 데로 문서가 가지 않게.

mod agent;
mod calc;
mod chat;
pub mod find;
pub mod servers;
#[cfg(test)]
mod tests;

pub use agent::run as run_agent;

use std::time::Duration;

use crate::agent::Language;

pub const AGENT_ARG: &str = "--local-agent";

/// 모델 서버에 말하는 방법.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Ollama의 자체 API. OpenAI 호환 주소로는 문맥 길이를 정할 수 없다(기본 4096에서 말없이 잘린다).
    Ollama,
    /// `/v1/chat/completions`: LM Studio, llama.cpp, vLLM, 회사 서버.
    Openai,
}

/// 작은 모델도 따라가게 짧게 적은 지침. 뜻은 agent/system.md와 같다.
const PROMPT: &str = include_str!("system.md");

pub fn system(language: Language) -> String {
    let closing = match language {
        Language::Korean => "The user's language is Korean. 사용자에게 보이는 모든 글과 문서 내용은 한국어로 씁니다.",
        Language::English => "The user's language is English. If the user writes in another language, follow them.",
    };
    format!("{PROMPT}\n{closing}\n")
}

/// 답이 처음 나오기까지(긴 문서를 읽는 시간)와 글 사이의 가장 긴 침묵.
const SILENCE: Duration = Duration::from_secs(600);

/// 적은 주소로만 잇는 HTTP 클라이언트.
fn client(connect: Duration, silence: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(connect)
        .read_timeout(silence)
        .build()
}
