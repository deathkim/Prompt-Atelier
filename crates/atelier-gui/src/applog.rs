//! 문제를 되짚기 위한 앱 기록 `data\logs\app.log`. 설정도 화면 안내도 없이 항상 남긴다.
//! 프롬프트·메모·작품 이름·키는 적지 않는다. 오류 글에 섞인 사용자 폴더는 가린다.

use atelier_core::util::now_iso;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 넘으면 `app.prev.log`로 옮기고 새로 쓴다. 두 파일만 남는다
const LIMIT: u64 = 1_000_000;
/// 화면 한 번을 그리는 데 이보다 오래 걸리면 멈춘 것으로 적는다
const STALL_MS: u64 = 5_000;

static FILE: OnceLock<PathBuf> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());
/// 지금 그리는 화면이 시작한 때(ms). 0이면 쉬는 중
static BUSY_SINCE: AtomicU64 = AtomicU64::new(0);
/// 멈췄을 때 직전에 무엇을 했는지
static LAST: Mutex<String> = Mutex::new(String::new());

fn elapsed_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn mask(text: &str, home: &str) -> String {
    if home.is_empty() {
        return text.to_owned();
    }
    text.replace(home, "~")
        .replace(&home.replace('\\', "/"), "~")
}

fn append(file: &Path, line: &str, limit: u64) {
    if std::fs::metadata(file).is_ok_and(|m| m.len() > limit) {
        let _ = std::fs::rename(file, file.with_extension("prev.log"));
    }
    if let Ok(mut out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = writeln!(out, "{line}");
    }
}

pub fn write(kind: &str, text: &str) {
    let Some(file) = FILE.get() else { return };
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let line = format!("{} {kind:<7} {}", now_iso(), mask(text, &home));
    // 기록 중에 죽은 스레드가 있어도 계속 적는다
    let _held = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    append(file, &line, LIMIT);
}

/// 사용자가 한 일. 내용 없이 종류만 적는다.
pub fn action(name: &str) {
    name.clone_into(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()));
    write("action", name);
}

/// 움직이는 중인데 화면 하나를 그리거나 다음 화면을 기다린 시간이 이보다 길면 끊김으로 적는다
const HITCH_MS: u128 = 120;
/// 직전 화면이 끝난 때
static LAST_END: Mutex<Option<Instant>> = Mutex::new(None);

/// 화면을 그리는 동안 들고 있는다.
pub struct Frame {
    start: Instant,
}

/// `rushed`는 직전 화면이 곧바로(예약 없이) 다시 그려 달라고 했는지. 그때만 늦게 온 것을 끊김으로 센다.
/// 조금 뒤로 예약한 다시 그리기(서버 상태 확인 등)는 원래 늦게 오므로 세지 않는다
pub fn frame(rushed: bool) -> Frame {
    BUSY_SINCE.store(elapsed_ms(), Ordering::SeqCst);
    let start = Instant::now();
    // 다시 그려 달라고 했는데 늦게 왔으면 화면 스레드가 아니라 그리기·표시(GPU)가 밀린 것이다
    if let Some(end) = LAST_END.lock().unwrap_or_else(|e| e.into_inner()).take()
        && rushed
    {
        let gap = start.duration_since(end).as_millis();
        if gap > HITCH_MS {
            write("hitch", &format!("present {gap}ms"));
        }
    }
    Frame { start }
}

impl Frame {
    /// 화면을 다 그렸다. `again`은 곧바로 다시 그려 달라고 했는지(움직이는 중인지)
    pub fn finish(&self, again: bool) {
        let spent = self.start.elapsed().as_millis();
        if again && spent > HITCH_MS {
            let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write("hitch", &format!("update {spent}ms after {last}"));
        }
        if again {
            *LAST_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        BUSY_SINCE.store(0, Ordering::SeqCst);
    }
}

/// 비정상 종료와 멈춤을 적기 시작한다.
pub fn init(root: &Path) {
    let folder = root.join("data").join("logs");
    if std::fs::create_dir_all(&folder).is_err()
        || FILE.set(folder.join("app").with_extension("log")).is_err()
    {
        return;
    }
    write("start", &format!("version {}", env!("CARGO_PKG_VERSION")));
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let trace = std::backtrace::Backtrace::force_capture();
        write(
            "panic",
            &format!("thread {} {info}\n{trace}", thread.name().unwrap_or("?")),
        );
        before(info);
    }));
    std::thread::spawn(|| {
        let mut stalled = 0;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let since = BUSY_SINCE.load(Ordering::SeqCst);
            if stalled != 0 && since != stalled {
                write("stall", "recovered");
                stalled = 0;
            }
            if stalled == 0 && since != 0 && elapsed_ms().saturating_sub(since) > STALL_MS {
                stalled = since;
                let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
                write(
                    "stall",
                    &format!(
                        "screen not responding for {}s, last action: {last}",
                        STALL_MS / 1000
                    ),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_home_and_keeps_two_files() {
        assert_eq!(
            mask(r"C:\Users\kim\a C:/Users/kim/b", r"C:\Users\kim"),
            r"~\a ~/b"
        );
        let folder = std::env::temp_dir().join(format!("atelier-applog-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("app").with_extension("log");
        for line in ["first", "second", "third"] {
            append(&file, line, 3);
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "third\n");
        assert_eq!(
            std::fs::read_to_string(file.with_extension("prev.log")).unwrap(),
            "second\n"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
