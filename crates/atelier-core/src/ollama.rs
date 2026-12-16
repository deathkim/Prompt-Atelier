//! Ollama 찾기, 상태 지켜보기, 켜기, 중지.
//!
//! 2026-12-01에 확인한 Ollama의 동작 (github.com/ollama/ollama의 `app\cmd\app\app.go`, `app\server\server.go`):
//! - 트레이 앱 `ollama app.exe`는 `serve` 인수를 받지 않는다. 서버를 켤 때는 같은 폴더의 `ollama.exe serve`를 쓴다.
//! - 트레이 앱은 자신이 띄운 서버가 끝나면 약 1초 뒤 다시 띄운다. 그래서 서버만 끄면 소용이 없고,
//!   트레이 앱을 하위 프로세스와 함께 끝내야 한다.

use crate::comfy::Local;
use crate::config::{Config, OllamaExit};
use crate::process::{self, CREATE_NO_WINDOW};
use crate::process_info;
use crate::running;
use crate::util::lock;
use crate::{Context, Error, Result, fail};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 설치를 안내하는 공식 페이지. 프로그램은 설치 파일을 내려받지 않는다
pub const INSTALL_PAGE: &str = "https://docs.ollama.com/windows";
const EXE: &str = "ollama.exe";
const TRAY_EXE: &str = "ollama app.exe";
/// 상태를 보는 간격
const INTERVAL: Duration = Duration::from_secs(3);
/// 누가 켠 것인지, 설치 위치가 어디인지는 이 간격으로 다시 본다
const RECHECK: Duration = Duration::from_secs(20);
const START_WAIT: Duration = Duration::from_secs(30);
/// 끈 뒤 다시 살아나는지 보는 시간. 트레이 앱은 약 1초 뒤에 다시 띄운다
const SETTLE: Duration = Duration::from_millis(2500);

// ───────────── 찾기 ─────────────

fn named(path: &Path, name: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// 트레이 앱을 골랐으면 같은 폴더의 `ollama.exe`로 바꾼다.
pub fn server_exe(chosen: &Path) -> PathBuf {
    if named(chosen, TRAY_EXE) {
        chosen.with_file_name(EXE)
    } else {
        chosen.to_path_buf()
    }
}

/// `reg query …\Uninstall /s`의 출력에서 Ollama의 설치 폴더
fn install_folders(output: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let (mut ollama, mut folder) = (false, None);
    let value = |line: &str, name: &str| -> Option<String> {
        let rest = line
            .trim_start()
            .strip_prefix(name)?
            .trim_start()
            .strip_prefix("REG_SZ")?;
        Some(rest.trim().to_owned()).filter(|v| !v.is_empty())
    };
    for line in output.lines().chain(std::iter::once("HKEY_END")) {
        if line.starts_with("HKEY_") {
            if ollama {
                found.extend(folder.take());
            }
            (ollama, folder) = (false, None);
        } else if let Some(name) = value(line, "DisplayName") {
            ollama = name.starts_with("Ollama");
        } else if let Some(path) = value(line, "InstallLocation") {
            folder = Some(PathBuf::from(path));
        }
    }
    found
}

fn from_registry() -> Vec<PathBuf> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let output = process::hidden("reg").args(["query", key, "/s"]).output();
    output.map_or_else(
        |_| Vec::new(),
        |o| install_folders(&String::from_utf8_lossy(&o.stdout)),
    )
}

/// 설치된 `ollama.exe`. 실행 중인 것, 기본 설치 위치, 설치 정보, PATH 순으로 본다.
/// 디스크를 뒤지지 않으며, 아무것도 실행하거나 저장하지 않는다.
pub fn find(url: &str) -> Option<PathBuf> {
    let running = listener(url)
        .and_then(process_info::read)
        .map(|info| info.image)
        .filter(|p| named(p, EXE));
    if let Some(path) = running.filter(|p| p.is_file()) {
        return Some(path);
    }
    let usual = std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join(r"Programs\Ollama").join(EXE));
    if let Some(path) = usual.filter(|p| p.is_file()) {
        return Some(path);
    }
    if let Some(path) = from_registry()
        .into_iter()
        .map(|folder| folder.join(EXE))
        .find(|p| p.is_file())
    {
        return Some(path);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|folder| folder.join(EXE))
            .find(|p| p.is_file())
    })
}

/// 쓸 `ollama.exe`. 옵션에 적은 파일이 있으면 그것을, 비었거나 없으면 자동으로 찾는다.
pub fn exe(config: &Config) -> Option<PathBuf> {
    let configured = config.ollama_exe.trim();
    let chosen = (!configured.is_empty())
        .then(|| server_exe(Path::new(configured)))
        .filter(|p| p.is_file());
    chosen.or_else(|| find(&config.ollama_url))
}

// ───────────── 상태 ─────────────

fn client(url: &str, wait: Duration) -> Result<Local> {
    Ok(Local::new(url)?.with_timeout(wait))
}

/// 그 주소에서 Ollama가 답하면 판 번호
pub fn version(url: &str) -> Option<String> {
    let reply = client(url, Duration::from_secs(3))
        .ok()?
        .get("/api/version")
        .ok()?;
    reply["version"].as_str().map(str::to_owned)
}

/// 메모리에 올라온 모델
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub name: String,
    /// 전체 크기와 그중 그래픽 메모리에 올라간 크기 (바이트)
    pub size: u64,
    pub vram: u64,
}

fn parse_running(reply: &serde_json::Value) -> Vec<Loaded> {
    reply["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            Some(Loaded {
                name: model["name"].as_str()?.to_owned(),
                size: model["size"].as_u64().unwrap_or(0),
                vram: model["size_vram"].as_u64().unwrap_or(0),
            })
        })
        .collect()
}

pub fn running_models(url: &str) -> Vec<Loaded> {
    client(url, Duration::from_secs(3))
        .and_then(|c| c.get("/api/ps"))
        .map_or_else(|_| Vec::new(), |r| parse_running(&r))
}

/// 지금 서버를 띄운 것
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// 이 프로그램이 켰다
    Ours,
    /// Ollama의 트레이 앱
    Tray,
    /// 다른 곳(터미널 등). 알 수 없는 경우도 여기에 넣는다
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presence {
    /// 아직 확인하지 않았다
    #[default]
    Unknown,
    /// 설치를 찾지 못했고 응답도 없다
    Missing,
    Off,
    Starting,
    Running(Owner),
    Stopping,
}

impl Presence {
    pub fn is_up(self) -> bool {
        matches!(self, Presence::Running(_))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub presence: Presence,
    pub models: Vec<Loaded>,
    /// 찾은 `ollama.exe`
    pub exe: Option<PathBuf>,
}

/// 응답이 없을 때의 상태
fn down(exe: Option<&PathBuf>) -> Presence {
    if exe.is_some() {
        Presence::Off
    } else {
        Presence::Missing
    }
}

// ───────────── 켜기와 중지 ─────────────

fn listener(url: &str) -> Option<u32> {
    process::listener_pid(process::port_of(url)?)
}

/// 중지할 때 끝낼 프로세스
#[derive(Debug, PartialEq)]
struct Target {
    pid: u32,
    owner: Owner,
}

/// 포트의 주인(`pid`)과 그 부모를 보고 정한다. `image`는 (부모 PID, 실행 파일)을 돌려준다.
fn target(pid: u32, ours: &[u32], image: impl Fn(u32) -> Option<(u32, PathBuf)>) -> Option<Target> {
    if ours.contains(&pid) {
        return Some(Target {
            pid,
            owner: Owner::Ours,
        });
    }
    let (parent, exe) = image(pid)?;
    if let Some((_, above)) = image(parent)
        && named(&above, TRAY_EXE)
    {
        return Some(Target {
            pid: parent,
            owner: Owner::Tray,
        });
    }
    // Ollama가 아닌 프로그램은 끝내지 않는다
    let ollama = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().starts_with("ollama"));
    ollama.then_some(Target {
        pid,
        owner: Owner::Other,
    })
}

fn find_target(url: &str, ours: &[u32]) -> Option<Target> {
    target(listener(url)?, ours, |pid| {
        process_info::read(pid).map(|i| (i.parent, i.image))
    })
}

/// 서버를 끝낸다. 트레이 앱이 띄운 것이면 트레이 앱까지 끝낸다. 사용자의 확인은 부르는 쪽이 받는다.
pub fn stop(url: &str, ours: &[u32]) -> Result<()> {
    // 확인받는 동안 그 포트의 주인이 바뀌었을 수 있어 Ollama인지 다시 본다
    if version(url).is_none() {
        return Ok(());
    }
    let Some(found) = find_target(url, ours) else {
        return fail("error.ollama.stop_unknown");
    };
    process::kill_tree(found.pid)?;
    std::thread::sleep(SETTLE);
    if version(url).is_some() {
        return fail("error.ollama.restarted");
    }
    Ok(())
}

/// 창 없이 `ollama.exe serve`를 켜고 응답할 때까지 기다린다.
pub fn spawn(config: &Config) -> Result<Child> {
    let Some(exe) = exe(config) else {
        return fail("error.ollama.no_exe");
    };
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(exe);
    command
        .arg("serve")
        .env(
            "OLLAMA_HOST",
            config
                .ollama_url
                .trim_start_matches("http://")
                .trim_end_matches('/'),
        )
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    keep_std_handles_private();
    let mut child = command.spawn().context("error.ollama.start")?;
    let until = Instant::now() + START_WAIT;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(500));
        if version(&config.ollama_url).is_some() {
            return Ok(child);
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            return fail("error.ollama.start");
        }
    }
    stop_started(child);
    fail("error.ollama.timeout")
}

/// 응답이 없고 자동 실행이 켜져 있으면 창 없이 켠다. 켰으면 그 프로세스를 돌려준다.
pub fn ensure(config: &Config) -> Result<Option<Child>> {
    // 주소가 이 PC인지부터 확인한다
    Local::new(&config.ollama_url)?;
    if version(&config.ollama_url).is_some() {
        return Ok(None);
    }
    if !config.ollama_autostart {
        return fail("error.ollama.off");
    }
    spawn(config).map(Some)
}

/// 계속 실행되는 서버가 우리의 출력 통로를 물려받으면, 이 프로그램이 끝나도
/// 출력을 기다리는 쪽(셸 등)이 끝나지 않는다. 켜기 전에 상속을 끈다.
fn keep_std_handles_private() {
    use windows_sys::Win32::Foundation::{
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    for kind in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: 이 프로세스의 표준 핸들에서 상속 표시만 지운다.
        unsafe {
            let handle = GetStdHandle(kind);
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// 이 프로그램이 직접 켠 Ollama와 그 하위 프로세스만 끝낸다.
pub fn stop_started(mut child: Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = process::kill_tree(child.id());
        let _ = child.wait();
    }
}

/// 프로그램을 끝낼 때의 정리. `started`는 이 프로그램이 켠 것이다.
pub fn finish(root: &Path, config: &Config, started: Vec<Child>) {
    let port = process::port_of(&config.ollama_url);
    let kept = port.and_then(|port| running::recall(root, RECORD, port));
    match config.ollama_on_exit {
        OllamaExit::StopStarted => {
            started.into_iter().for_each(stop_started);
            // 이전 실행에서 켜 둔 것도 우리가 켠 것이다
            if let Some(record) = kept.filter(running::alive) {
                let _ = process::kill_tree(record.pid);
            }
            running::forget(root, RECORD);
        }
        // 놓아 두면 계속 실행된다
        OllamaExit::KeepRunning => {
            // 감시 스레드가 적기 전에 끝날 수 있어 여기서도 적는다
            if let (Some(child), Some(port)) = (started.last(), port) {
                running::remember(root, RECORD, child.id(), port);
            }
            drop(started);
        }
        OllamaExit::AlwaysStop => {
            started.into_iter().for_each(stop_started);
            // 끝내는 중이라 알릴 곳이 없다. Ollama가 아닌 것은 `stop`이 끝내지 않는다
            let _ = stop(&config.ollama_url, &[]);
            running::forget(root, RECORD);
        }
    }
}

// ───────────── 지켜보기 ─────────────

pub enum Request {
    Configure(Box<Config>),
    Start,
    Stop,
    /// 올라온 모델을 모두 내린다
    Unload,
    /// 이 프로그램의 다른 곳(분석)에서 켠 서버
    Mine(u32),
    /// 설치 위치까지 지금 다시 본다
    Recheck,
}

pub enum Notice {
    Changed,
    /// 「켜기」로 켠 것. 종료할 때 정리하도록 부른 쪽이 맡는다
    Started(Child),
    Unloaded(Vec<String>),
    Failed(Error),
}

#[derive(Clone)]
pub struct Watcher {
    send: Sender<Request>,
    shared: Arc<Mutex<Status>>,
}

/// 실행 기록의 이름
const RECORD: &str = "ollama";

struct Worker {
    root: PathBuf,
    config: Config,
    shared: Arc<Mutex<Status>>,
    notify: Box<dyn Fn(Notice) + Send>,
    ours: Vec<u32>,
    owner: Option<Owner>,
    exe: Option<PathBuf>,
    recheck_after: Instant,
}

impl Worker {
    fn publish(&self, presence: Presence, models: Vec<Loaded>) {
        let next = Status {
            presence,
            models,
            exe: self.exe.clone(),
        };
        let changed = {
            let mut current = lock(&self.shared);
            let changed = *current != next;
            *current = next;
            changed
        };
        if changed {
            (self.notify)(Notice::Changed);
        }
    }

    fn check(&mut self) {
        let again = Instant::now() >= self.recheck_after;
        if again {
            self.exe = exe(&self.config);
            self.recheck_after = Instant::now() + RECHECK;
        }
        if version(&self.config.ollama_url).is_none() {
            self.owner = None;
            self.publish(down(self.exe.as_ref()), Vec::new());
            return;
        }
        if again || self.owner.is_none() {
            // 이전 실행에서 켜 둔 것은 다시 우리 것으로 본다
            let kept = process::port_of(&self.config.ollama_url)
                .and_then(|port| running::recall(&self.root, RECORD, port));
            if let Some(record) = kept
                && !self.ours.contains(&record.pid)
            {
                self.ours.push(record.pid);
            }
            self.owner = Some(
                find_target(&self.config.ollama_url, &self.ours).map_or(Owner::Other, |t| t.owner),
            );
        }
        let owner = self.owner.unwrap_or(Owner::Other);
        self.publish(
            Presence::Running(owner),
            running_models(&self.config.ollama_url),
        );
    }

    fn refresh(&mut self) {
        self.owner = None;
        self.recheck_after = Instant::now();
        self.check();
    }

    fn handle(&mut self, request: Request) {
        match request {
            Request::Configure(config) => {
                self.config = *config;
                self.refresh();
            }
            Request::Recheck => self.refresh(),
            Request::Mine(pid) => {
                self.remember(pid);
                self.ours.push(pid);
                self.refresh();
            }
            Request::Start => {
                self.publish(Presence::Starting, Vec::new());
                if version(&self.config.ollama_url).is_none() {
                    match spawn(&self.config) {
                        Ok(child) => {
                            self.remember(child.id());
                            self.ours.push(child.id());
                            (self.notify)(Notice::Started(child));
                        }
                        Err(error) => (self.notify)(Notice::Failed(error)),
                    }
                }
                self.refresh();
            }
            Request::Stop => {
                let models = lock(&self.shared).models.clone();
                self.publish(Presence::Stopping, models);
                match stop(&self.config.ollama_url, &self.ours) {
                    Ok(()) => running::forget(&self.root, RECORD),
                    Err(error) => (self.notify)(Notice::Failed(error)),
                }
                self.refresh();
            }
            Request::Unload => {
                match crate::comfy::release_ollama(&self.config.ollama_url) {
                    Ok(names) => (self.notify)(Notice::Unloaded(names)),
                    Err(error) => (self.notify)(Notice::Failed(error)),
                }
                // 내려간 것이 목록에 반영될 때까지 잠깐 기다린다
                std::thread::sleep(Duration::from_millis(500));
                self.check();
            }
        }
    }

    fn remember(&self, pid: u32) {
        if let Some(port) = process::port_of(&self.config.ollama_url) {
            running::remember(&self.root, RECORD, pid, port);
        }
    }

    fn run(mut self, requests: Receiver<Request>) {
        loop {
            self.check();
            match requests.recv_timeout(INTERVAL) {
                Ok(request) => self.handle(request),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}

impl Watcher {
    pub fn start(
        root: PathBuf,
        config: Config,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> Watcher {
        let (send, requests) = channel();
        let shared = Arc::new(Mutex::new(Status::default()));
        let worker = Worker {
            root,
            config,
            shared: shared.clone(),
            notify: Box::new(notify),
            ours: Vec::new(),
            owner: None,
            exe: None,
            recheck_after: Instant::now(),
        };
        std::thread::spawn(move || worker.run(requests));
        Watcher { send, shared }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared).clone()
    }

    pub fn request(&self, request: Request) {
        // 접속 확인이 끝나기를 기다리지 않고, 누른 즉시 「켜는 중」이 보이게 한다
        if matches!(request, Request::Start) {
            let mut current = lock(&self.shared);
            if current.presence == Presence::Off {
                current.presence = Presence::Starting;
            }
        }
        let _ = self.send.send(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_app_is_swapped_for_the_server_program() {
        let tray = Path::new(r"C:\x\Ollama\Ollama App.exe");
        assert_eq!(server_exe(tray), PathBuf::from(r"C:\x\Ollama\ollama.exe"));
        assert_eq!(
            server_exe(Path::new(r"D:\o\ollama.exe")),
            PathBuf::from(r"D:\o\ollama.exe")
        );
    }

    #[test]
    fn install_folders_come_only_from_ollama_entries() {
        let output = "\r\nHKEY_CURRENT_USER\\a\\{1}\r\n    DisplayName    REG_SZ    Other App\r\n    InstallLocation    REG_SZ    C:\\other\\\r\n\r\n\
HKEY_CURRENT_USER\\a\\{2}_is1\r\n    InstallLocation    REG_SZ    D:\\My Apps\\Ollama\\\r\n    DisplayName    REG_SZ    Ollama version 0.40.19\r\n";
        assert_eq!(
            install_folders(output),
            vec![PathBuf::from(r"D:\My Apps\Ollama\")]
        );
        assert!(install_folders("").is_empty());
    }

    #[test]
    fn stopping_takes_the_tray_app_with_it_and_spares_other_programs() {
        let table = |pid: u32| -> Option<(u32, PathBuf)> {
            match pid {
                10 => Some((1, PathBuf::from(r"C:\o\ollama app.exe"))),
                11 => Some((10, PathBuf::from(r"C:\o\ollama.exe"))),
                20 => Some((2, PathBuf::from(r"C:\o\ollama.exe"))),
                30 => Some((2, PathBuf::from(r"C:\web\server.exe"))),
                _ => None,
            }
        };
        assert_eq!(
            target(11, &[], table),
            Some(Target {
                pid: 10,
                owner: Owner::Tray
            })
        );
        assert_eq!(
            target(20, &[], table),
            Some(Target {
                pid: 20,
                owner: Owner::Other
            })
        );
        assert_eq!(
            target(20, &[20], table),
            Some(Target {
                pid: 20,
                owner: Owner::Ours
            })
        );
        assert_eq!(
            target(30, &[], table),
            None,
            "Ollama가 아니면 끝내지 않는다"
        );
        assert_eq!(target(99, &[], table), None, "알 수 없으면 끝내지 않는다");
    }

    #[test]
    fn reads_the_loaded_models_and_the_missing_state() {
        let reply = serde_json::json!({"models": [
            {"name": "qwen3-vl:4b", "size": 6_000_000_000u64, "size_vram": 5_333_539_264u64}, {"size": 1}]});
        assert_eq!(
            parse_running(&reply),
            vec![Loaded {
                name: "qwen3-vl:4b".into(),
                size: 6_000_000_000,
                vram: 5_333_539_264
            }]
        );
        assert!(parse_running(&serde_json::json!({})).is_empty());
        assert_eq!(down(None), Presence::Missing);
        assert_eq!(down(Some(&PathBuf::from("a"))), Presence::Off);
    }

    #[test]
    fn a_wrong_configured_path_does_not_hide_an_install() {
        let missing = Config {
            ollama_exe: r"Z:\nothing\ollama.exe".into(),
            ollama_url: "http://127.0.0.1:1".into(),
            ..Default::default()
        };
        assert_eq!(exe(&missing), find("http://127.0.0.1:1"));
    }
}
