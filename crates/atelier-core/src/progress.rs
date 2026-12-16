//! ComfyUI의 진행률을 받는 최소한의 websocket 클라이언트. 이 PC의 주소에만 접속한다.
//!
//! 필요한 것만 구현한다: 접속, 서버가 보내는 글 조각 모으기, ping에 답하기.

use crate::comfy::check_loopback;
use crate::util::random_bytes;
use crate::{Context, Result, fail};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// 미리보기 그림 같은 큰 조각도 오므로 넉넉히 두되 끝없이 쌓이지 않게 한다.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub prompt_id: String,
    pub value: u64,
    pub max: u64,
    /// 진행을 보낸 노드의 id. 그래프의 열쇠 이름이 그대로 온다
    pub node: String,
}

pub fn parse_progress(text: &str) -> Option<Progress> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if value["type"].as_str()? != "progress" {
        return None;
    }
    let data = &value["data"];
    Some(Progress {
        prompt_id: data["prompt_id"].as_str()?.to_owned(),
        value: data["value"].as_u64()?,
        max: data["max"].as_u64()?,
        node: data["node"].as_str().unwrap_or_default().to_owned(),
    })
}

/// 서버가 보낸 것 하나
#[derive(Debug, PartialEq)]
pub enum Message {
    Text(String),
    /// 생성 중간 그림 (PNG 또는 JPEG 바이트)
    Preview(Vec<u8>),
}

/// ComfyUI의 이진 조각: 사건 번호(1 = 미리보기), 그림 형식, 그림. 다른 사건은 버린다.
pub fn preview_image(data: &[u8]) -> Option<&[u8]> {
    (data.len() > 8 && data[..4] == [0, 0, 0, 1]).then(|| &data[8..])
}

pub struct Socket {
    stream: TcpStream,
    buffer: Vec<u8>,
    partial: Vec<u8>,
    partial_is_text: bool,
}

/// (끝 여부, 종류, 내용, 쓴 길이)
type Frame = (bool, u8, Vec<u8>, usize);

/// 버퍼 앞에 조각 하나가 다 들어와 있으면 돌려준다.
pub fn take_frame(buffer: &[u8]) -> Result<Option<Frame>> {
    if buffer.len() < 2 {
        return Ok(None);
    }
    let (finished, opcode) = (buffer[0] & 0x80 != 0, buffer[0] & 0x0f);
    let masked = buffer[1] & 0x80 != 0;
    let (mut length, mut at) = (u64::from(buffer[1] & 0x7f), 2usize);
    let extended = match length {
        126 => 2,
        127 => 8,
        _ => 0,
    };
    if extended > 0 {
        if buffer.len() < at + extended {
            return Ok(None);
        }
        length = buffer[at..at + extended]
            .iter()
            .fold(0u64, |n, b| (n << 8) | u64::from(*b));
        at += extended;
    }
    if length > MAX_MESSAGE as u64 {
        return fail("error.socket.protocol");
    }
    if masked {
        return fail("error.socket.protocol");
    }
    let end = at + length as usize;
    if buffer.len() < end {
        return Ok(None);
    }
    Ok(Some((finished, opcode, buffer[at..end].to_vec(), end)))
}

fn masked_frame(opcode: u8, payload: &[u8]) -> Result<Vec<u8>> {
    let mask = random_bytes::<4>()?;
    let length = payload.len().min(125);
    let mut frame = vec![0x80 | opcode, 0x80 | length as u8];
    frame.extend_from_slice(&mask);
    frame.extend(
        payload[..length]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i % 4]),
    );
    Ok(frame)
}

impl Socket {
    pub fn connect(base: &str, client_id: &str) -> Result<Socket> {
        check_loopback(base)?;
        if !client_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return fail("error.comfy.client");
        }
        let authority = base.trim_start_matches("http://").trim_end_matches('/');
        let mut stream = TcpStream::connect(authority).context("error.socket.connect")?;
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .context("error.socket.connect")?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .context("error.socket.connect")?;
        let key = encode_base64(&random_bytes::<16>()?);
        write!(
            stream,
            "GET /ws?clientId={client_id} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .context("error.socket.connect")?;
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        let started = std::time::Instant::now();
        while !head.ends_with(b"\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(0) => return fail("error.socket.closed"),
                Ok(_) => head.push(byte[0]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => {
                    return Err(crate::Error {
                        msg: "error.socket.connect".into(),
                        detail: Some(e.to_string()),
                    });
                }
            }
            if head.len() > 16 * 1024 || started.elapsed() > Duration::from_secs(10) {
                return fail("error.socket.connect");
            }
        }
        if !head.starts_with(b"HTTP/1.1 101") {
            return fail("error.socket.connect");
        }
        Ok(Socket {
            stream,
            buffer: Vec::new(),
            partial: Vec::new(),
            partial_is_text: false,
        })
    }

    /// 글 하나를 받는다. 미리보기 그림은 건너뛴다. 잠시 기다려도 없으면 `Ok(None)`.
    pub fn next_text(&mut self) -> Result<Option<String>> {
        loop {
            match self.next_message()? {
                Some(Message::Text(text)) => return Ok(Some(text)),
                Some(Message::Preview(_)) => {}
                None => return Ok(None),
            }
        }
    }

    pub fn next_message(&mut self) -> Result<Option<Message>> {
        loop {
            while let Some((finished, opcode, payload, used)) = take_frame(&self.buffer)? {
                self.buffer.drain(..used);
                match opcode {
                    0x0..=0x2 => {
                        if opcode != 0 {
                            self.partial.clear();
                            self.partial_is_text = opcode == 1;
                        }
                        if self.partial.len() + payload.len() > MAX_MESSAGE {
                            return fail("error.socket.protocol");
                        }
                        self.partial.extend_from_slice(&payload);
                        if finished {
                            let whole = std::mem::take(&mut self.partial);
                            if self.partial_is_text {
                                return Ok(Some(Message::Text(
                                    String::from_utf8_lossy(&whole).into_owned(),
                                )));
                            }
                            if let Some(image) = preview_image(&whole) {
                                return Ok(Some(Message::Preview(image.to_vec())));
                            }
                        }
                    }
                    0x8 => return fail("error.socket.closed"),
                    0x9 => self
                        .stream
                        .write_all(&masked_frame(0xA, &payload)?)
                        .context("error.socket.connect")?,
                    _ => {}
                }
            }
            let mut chunk = [0u8; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return fail("error.socket.closed"),
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) => {
                    return Err(crate::Error {
                        msg: "error.socket.closed".into(),
                        detail: Some(e.to_string()),
                    });
                }
            }
        }
    }
}

pub fn encode_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
