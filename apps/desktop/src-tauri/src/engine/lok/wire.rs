//! 앱과 엔진 도우미(`--lok-helper`) 사이의 틀. 유닉스는 소켓 하나, Windows는 익명 파이프 둘로 오간다.
//!
//! 틀: `u32 길이 | u8 종류 | u64 번호 | u32 JSON 길이 | JSON | 바이너리` (모두 LE, 길이는 자신을 뺀
//! 나머지). 문서 바이트와 타일 픽셀은 바이너리 자리에 그대로 싣는다.

use std::io::{self, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(windows)]
pub use super::pipe::Stream;
#[cfg(unix)]
pub use std::os::unix::net::UnixStream as Stream;

/// 틀 하나의 상한(깨진 길이를 믿고 메모리를 잡지 않는다).
const MAX_FRAME: usize = 1 << 30;
const HEADER: usize = 1 + 8 + 4;

/// 소켓 버퍼. macOS 기본값(8KB)이면 타일 하나가 수십 번에 나뉘어 간다.
#[cfg(unix)]
const SOCKET_BUFFER: libc::c_int = 2 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Request = 1,
    Ok = 2,
    /// JSON은 오류 글 하나.
    Error = 3,
    /// 문서가 알려 온 변화(번호 0).
    Event = 4,
}

#[derive(Debug, PartialEq)]
pub struct Frame {
    pub kind: Kind,
    /// 요청 번호. 답을 바라지 않는 요청은 0.
    pub id: u64,
    pub json: Vec<u8>,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(kind: Kind, id: u64, value: &impl Serialize, data: Vec<u8>) -> Frame {
        Frame {
            kind,
            id,
            // 우리 타입만 싣는다 — 직렬화는 실패하지 않는다.
            json: serde_json::to_vec(value).unwrap_or_default(),
            data,
        }
    }

    pub fn value(&self) -> Value {
        serde_json::from_slice(&self.json).unwrap_or(Value::Null)
    }

    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let length = HEADER + self.json.len() + self.data.len();
        if length > MAX_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut head = Vec::with_capacity(4 + HEADER + self.json.len());
        head.extend_from_slice(&(length as u32).to_le_bytes());
        head.push(self.kind as u8);
        head.extend_from_slice(&self.id.to_le_bytes());
        head.extend_from_slice(&(self.json.len() as u32).to_le_bytes());
        head.extend_from_slice(&self.json);
        out.write_all(&head)?;
        out.write_all(&self.data)?;
        out.flush()
    }

    /// 상대가 닫았거나 틀이 깨졌으면 오류.
    pub fn read(input: &mut impl Read) -> io::Result<Frame> {
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let mut length = [0; 4];
        input.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length) as usize;
        if !(HEADER..=MAX_FRAME).contains(&length) {
            return Err(bad());
        }
        let mut head = [0; HEADER];
        input.read_exact(&mut head)?;
        let kind = match head[0] {
            1 => Kind::Request,
            2 => Kind::Ok,
            3 => Kind::Error,
            4 => Kind::Event,
            _ => return Err(bad()),
        };
        let id = u64::from_le_bytes(head[1..9].try_into().map_err(|_| bad())?);
        let json_length = u32::from_le_bytes(head[9..13].try_into().map_err(|_| bad())?) as usize;
        let data_length = (length - HEADER).checked_sub(json_length).ok_or_else(bad)?;
        let mut json = vec![0; json_length];
        input.read_exact(&mut json)?;
        let mut data = vec![0; data_length];
        input.read_exact(&mut data)?;
        Ok(Frame {
            kind,
            id,
            json,
            data,
        })
    }
}

/// 파이프는 만들 때 크기를 정한다(pipe.rs).
#[cfg(windows)]
pub fn widen_buffers(_stream: &Stream) {}

#[cfg(unix)]
pub fn widen_buffers(stream: &Stream) {
    use std::os::fd::AsRawFd;
    for option in [libc::SO_SNDBUF, libc::SO_RCVBUF] {
        // SAFETY: 열린 소켓에 int 하나를 넘긴다. 실패해도 느려질 뿐이다.
        unsafe {
            libc::setsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                option,
                std::ptr::from_ref(&SOCKET_BUFFER).cast(),
                size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
    }
}

/// 화면이 보내는 입력 하나(src/office-input.ts의 OfficeInput과 같은 모양).
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Input {
    Key {
        char: i32,
        code: i32,
    },
    Text {
        end: bool,
        text: String,
    },
    Mouse {
        kind: i32,
        x: i32,
        y: i32,
        count: i32,
        buttons: i32,
        modifier: i32,
    },
    Uno {
        command: String,
        args: Option<String>,
    },
}

/// 도우미에게 시키는 일. `key`는 그 도우미가 준 문서 번호다.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    Warm,
    /// 바이너리: 문서 바이트.
    Open {
        name: String,
    },
    Info {
        key: u64,
    },
    SetPart {
        key: u64,
        part: i32,
    },
    SetView {
        key: u64,
        tile_twips: i32,
        visible: [i32; 4],
    },
    /// 답 바이너리: RGBA.
    Tile {
        key: u64,
        part: i32,
        x: i32,
        y: i32,
        twips: i32,
    },
    /// 답 바이너리: 파일 바이트.
    Export {
        key: u64,
        format: String,
    },
    ExportPdf {
        key: u64,
        path: String,
    },
    Input {
        key: u64,
        inputs: Vec<Input>,
    },
    Copy {
        key: u64,
    },
    /// 바이너리: 붙일 글.
    Paste {
        key: u64,
        mime: String,
    },
    Values {
        key: u64,
        command: String,
    },
    Agent {
        key: u64,
        name: String,
        input: Value,
        apply: bool,
    },
    /// 답 JSON: 너비·높이·쪽·쪽 수, 바이너리: RGBA.
    Render {
        key: u64,
        page: usize,
    },
    /// 답 바이너리: 새 빈 문서.
    Blank {
        format: String,
    },
    Close {
        key: u64,
    },
}

impl Request {
    /// 앱이 답을 기다리는 상한. 도우미는 요청을 차례로 하나씩 처리하므로 앞 요청을 기다린 시간은
    /// 들어가지 않고, 새 도우미의 첫 요청에는 엔진 올리는 시간을 더 준다(`client.rs`). 문서를
    /// 여는·저장하는 일은 넉넉히 — 300쪽 문서의 첫 쪽은 부하 아래 5.8~8초 걸렸다. 입력·타일은 짧게.
    pub fn limit(&self) -> Duration {
        const fn secs(s: u64) -> Duration {
            Duration::from_secs(s)
        }
        match self {
            Request::Warm => secs(10),
            Request::Open { .. } | Request::Blank { .. } => secs(120),
            Request::Export { .. } | Request::ExportPdf { .. } => secs(90),
            Request::Render { .. } | Request::Agent { .. } => secs(45),
            Request::Input { .. } => secs(15),
            _ => secs(20),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_back_to_back() {
        let request = Request::Tile {
            key: 3,
            part: 1,
            x: 2,
            y: 4,
            twips: 3840,
        };
        let pixels: Vec<u8> = (0..=255).cycle().take(256 * 256 * 4).collect();
        let frames = [
            Frame::new(Kind::Request, 7, &request, Vec::new()),
            Frame::new(Kind::Ok, 7, &Value::Null, pixels),
            Frame::new(Kind::Event, 0, &serde_json::json!({"key": 1}), Vec::new()),
        ];
        let mut bytes = Vec::new();
        for frame in &frames {
            frame.write(&mut bytes).unwrap();
        }
        let mut input = bytes.as_slice();
        for frame in &frames {
            assert_eq!(&Frame::read(&mut input).unwrap(), frame);
        }
        assert!(Frame::read(&mut input).is_err(), "end of stream");
    }

    #[test]
    fn every_kind_of_request_has_a_deadline() {
        let sample = [
            Request::Open {
                name: String::new(),
            },
            Request::Blank {
                format: String::new(),
            },
            Request::Export {
                key: 1,
                format: String::new(),
            },
            Request::ExportPdf {
                key: 1,
                path: String::new(),
            },
            Request::Render { key: 1, page: 1 },
            Request::Agent {
                key: 1,
                name: String::new(),
                input: Value::Null,
                apply: true,
            },
            Request::Input {
                key: 1,
                inputs: Vec::new(),
            },
            Request::Close { key: 1 },
            Request::Warm,
        ];
        for request in &sample {
            assert!(request.limit() >= Duration::from_secs(10), "{request:?}");
        }
        // 열기·저장은 넉넉히, 입력·그리기는 짧게.
        assert!(sample[0].limit() >= sample[3].limit());
        assert!(sample[3].limit() > sample[4].limit());
        assert!(sample[6].limit() < sample[4].limit());
    }

    #[test]
    fn broken_frames_are_errors() {
        let mut good = Vec::new();
        Frame::new(Kind::Ok, 1, &1, vec![9; 8])
            .write(&mut good)
            .unwrap();
        assert!(Frame::read(&mut &good[..good.len() - 1]).is_err(), "cut");
        let mut kind = good.clone();
        kind[4] = 9;
        assert!(Frame::read(&mut kind.as_slice()).is_err(), "kind");
        let mut json = good.clone();
        json[13..17].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Frame::read(&mut json.as_slice()).is_err(), "json length");
        assert!(Frame::read(&mut u32::MAX.to_le_bytes().as_slice()).is_err());
    }
}
