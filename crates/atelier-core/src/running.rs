//! 이 프로그램이 켠 서버(ComfyUI, Ollama)를 적어 두어, 프로그램을 다시 열어도 「우리가 켠 것」으로 잇는다.
//!
//! PID는 Windows가 다시 쓰므로 프로세스를 시작한 시각까지 같아야 같은 것으로 본다.

use crate::process_info;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub pid: u32,
    pub started: u64,
    pub port: u16,
}

fn file(root: &Path, name: &str) -> PathBuf {
    root.join("data")
        .join("running")
        .join(format!("{name}.json"))
}

/// 켜자마자 적는다. 끝낼 때 적으면 비정상 종료에서 놓친다. 적지 못해도 켜는 일은 계속한다.
pub fn remember(root: &Path, name: &str, pid: u32, port: u16) {
    let Some(started) = process_info::started(pid) else {
        return;
    };
    let _ = crate::util::atomic_write(
        &file(root, name),
        json!({"pid": pid, "started": started, "port": port})
            .to_string()
            .as_bytes(),
    );
}

pub fn forget(root: &Path, name: &str) {
    let _ = std::fs::remove_file(file(root, name));
}

pub fn alive(record: &Record) -> bool {
    process_info::started(record.pid) == Some(record.started)
}

/// 적어 둔 것이 같은 포트이고 아직 살아 있으면 돌려준다. 끝난 것의 기록은 지운다.
pub fn recall(root: &Path, name: &str, port: u16) -> Option<Record> {
    let text = std::fs::read_to_string(file(root, name)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let record = Record {
        pid: u32::try_from(value["pid"].as_u64()?).ok()?,
        started: value["started"].as_u64()?,
        port: u16::try_from(value["port"].as_u64()?).ok()?,
    };
    if !alive(&record) {
        forget(root, name);
        return None;
    }
    (record.port == port).then_some(record)
}

/// `pid`가 `ancestor` 자신이거나 거기서 갈라진 것인가. 가상 환경의 python은 자식이 포트를 연다.
pub fn descends(pid: u32, ancestor: u32) -> bool {
    let mut current = pid;
    for _ in 0..6 {
        if current == ancestor {
            return true;
        }
        match process_info::read(current) {
            Some(info) => current = info.parent,
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_matches_only_the_same_living_process() {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-running-{tail:08x}"));
        let me = std::process::id();
        remember(&root, "x", me, 8188);
        let record = recall(&root, "x", 8188).expect("살아 있는 자신");
        assert_eq!(record.pid, me);
        assert!(recall(&root, "x", 1).is_none(), "포트가 다르면 잇지 않는다");
        assert!(
            !alive(&Record {
                started: record.started + 1,
                ..record
            }),
            "PID가 같아도 시작 시각이 다르면 다른 것"
        );
        assert!(descends(me, me));

        let mut child = std::process::Command::new("cmd")
            .args(["/C", "ping -n 20 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        assert!(descends(child.id(), me));
        remember(&root, "y", child.id(), 5);
        child.kill().unwrap();
        child.wait().unwrap();
        drop(child);
        assert!(recall(&root, "y", 5).is_none(), "끝난 것은 잇지 않는다");
        std::fs::remove_dir_all(root).unwrap();
    }
}
