//! 세션이 상태 기계에 시키는 일. Claude(protocol.rs)와 JSON-RPC 에이전트(rpc.rs)가 같이 따른다.

use serde_json::Value;

use super::policy::Permits;
use super::protocol::{Effect, Message, Protocol};

pub trait Backend: Send {
    /// 프로세스를 띄운 직후 보낼 것(handshake).
    fn start(&mut self) -> Vec<Effect>;
    /// (messageId, 줄 섰나, 효과)
    fn send(&mut self, message: Message) -> (u64, bool, Vec<Effect>);
    fn interrupt(&mut self) -> Vec<Effect>;
    fn answer(
        &mut self,
        request_id: &str,
        allow: bool,
        session_scope: bool,
        updated_input: Option<&Value>,
    ) -> (bool, Vec<Effect>);
    fn on_line(&mut self, line: &str) -> Vec<Effect>;
    /// MCP 호출이 앱에 닿았을 때 쓰는 판정 상태.
    fn permits(&mut self) -> &mut Permits;
    fn busy(&self) -> bool;
    /// 도구·서버 확인(또는 세션 생성)이 끝났나.
    fn verified(&self) -> bool;
    fn session_id(&self) -> Option<&str>;
    /// 대화 기록 파일(알려 주는 에이전트만).
    fn transcript(&self) -> Option<&str> {
        None
    }
    fn number_from(&mut self, next: u64);
    fn next_message_id(&self) -> u64;
}

impl Backend for Protocol {
    fn start(&mut self) -> Vec<Effect> {
        Vec::new()
    }
    fn send(&mut self, message: Message) -> (u64, bool, Vec<Effect>) {
        Protocol::send(self, message)
    }
    fn interrupt(&mut self) -> Vec<Effect> {
        Protocol::interrupt(self)
    }
    fn answer(
        &mut self,
        request_id: &str,
        allow: bool,
        session_scope: bool,
        updated_input: Option<&Value>,
    ) -> (bool, Vec<Effect>) {
        Protocol::answer(self, request_id, allow, session_scope, updated_input)
    }
    fn on_line(&mut self, line: &str) -> Vec<Effect> {
        Protocol::on_line(self, line)
    }
    fn permits(&mut self) -> &mut Permits {
        &mut self.permits
    }
    fn busy(&self) -> bool {
        Protocol::busy(self)
    }
    fn verified(&self) -> bool {
        Protocol::verified(self)
    }
    fn session_id(&self) -> Option<&str> {
        Protocol::session_id(self)
    }
    fn number_from(&mut self, next: u64) {
        Protocol::number_from(self, next)
    }
    fn next_message_id(&self) -> u64 {
        Protocol::next_message_id(self)
    }
}
