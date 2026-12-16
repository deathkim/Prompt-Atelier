//! 이 프로그램이 켜지 않은 로컬 서버를 포트로 찾아 끝낸다. 호출하기 전에 어떤 서버인지 응답으로 확인한다.

use crate::{Context, Error, Result, fail, msg};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 창을 띄우지 않는 명령
pub fn hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null());
    command
}

/// `netstat -ano -p tcp` 출력에서 그 포트를 열고 기다리는 PID.
/// 상태 문구는 Windows 언어에 따라 달라서, 상대 주소가 `:0`인 줄(대기 소켓)로 판별한다.
pub fn parse_listener_pid(netstat: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    netstat.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [protocol, local, remote, .., pid] = fields.as_slice() else {
            return None;
        };
        (*protocol == "TCP" && remote.ends_with(":0") && local.ends_with(&suffix))
            .then(|| pid.parse().ok())
            .flatten()
    })
}

/// 주소 끝의 포트 번호. 예: `http://127.0.0.1:11434`
pub fn port_of(url: &str) -> Option<u16> {
    url.trim_end_matches('/').rsplit_once(':')?.1.parse().ok()
}

/// 이 PC에서 그 포트를 열고 기다리는 프로세스
pub fn listener_pid(port: u16) -> Option<u32> {
    let output = hidden("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .ok()?;
    parse_listener_pid(&String::from_utf8_lossy(&output.stdout), port)
}

/// 그 포트를 쓰는 프로세스와 하위 프로세스를 끝낸다.
pub fn kill_listener(port: u16) -> Result<u32> {
    let output = hidden("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .context("error.process.netstat")?;
    let Some(pid) = parse_listener_pid(&String::from_utf8_lossy(&output.stdout), port) else {
        return fail(msg!("error.process.no_listener", port = port));
    };
    kill_tree(pid).map(|()| pid)
}

/// 프로세스와 하위 프로세스를 끝낸다.
pub fn kill_tree(pid: u32) -> Result<()> {
    let done = hidden("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .output()
        .context("error.process.kill")?;
    if done.status.success() {
        Ok(())
    } else {
        Err(Error::new(msg!("error.process.kill_pid", pid = pid)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETSTAT: &str = "\
  TCP    127.0.0.1:114340       0.0.0.0:0              LISTENING       111
  TCP    127.0.0.1:50000        127.0.0.1:11434        ESTABLISHED     222
  TCP    127.0.0.1:11434        127.0.0.1:50000        ESTABLISHED     333
  TCP    127.0.0.1:11434        0.0.0.0:0              LISTENING       12152";

    #[test]
    fn finds_only_the_listening_socket() {
        assert_eq!(parse_listener_pid(NETSTAT, 11434), Some(12152));
        assert_eq!(parse_listener_pid(NETSTAT, 9999), None);
        assert_eq!(port_of("http://127.0.0.1:11434/"), Some(11434));
        assert_eq!(port_of("http://localhost"), None);
    }
}
