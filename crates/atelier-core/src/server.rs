//! 설치된 ComfyUI를 직접 켜고 끈다. 다른 런처나 bat 파일에 기대지 않는다.
//!
//! 켠 ComfyUI의 출력은 파일로 바로 보낸다. 파이프로 받으면 이 프로그램이 끝난 뒤 ComfyUI가
//! 출력할 곳을 잃어 '켜 둔 채 두기'를 할 수 없다.

use crate::config::{Attention, Config};
use crate::util::lock;
use crate::{Context, Error, Result, comfy, fail, msg, process};
use crate::{process_info, running};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};

/// 프로그램이 직접 정하는 인수. 추가 인수에 적으면 값이 어긋나거나, `--listen`처럼 다른 PC에 열린다.
const RESERVED: [&str; 4] = ["--listen", "--port", "--output-directory", "--auto-launch"];

/// 따옴표로 묶은 부분은 한 인수로 본다.
/// 이 attention 방식에 필요한 패키지가 ComfyUI의 파이썬에 설치되어 있는지. 필요 없는 방식은 늘 true.
/// venv(`venv\Scripts\python.exe`)와 포터블(`python_embeded\python.exe`)을 모두 본다
pub fn attention_installed(config: &Config, attention: Attention) -> bool {
    let Some(package) = attention.package() else {
        return true;
    };
    Path::new(config.comfy_python.trim())
        .ancestors()
        .skip(1)
        .take(2)
        .any(|dir| dir.join("Lib").join("site-packages").join(package).is_dir())
}

pub fn split_args(text: &str) -> Vec<String> {
    let (mut out, mut current, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

pub fn reserved_argument(extra: &str) -> Option<String> {
    split_args(extra).into_iter().find(|arg| {
        let name = arg.split('=').next().unwrap_or_default();
        // 줄여 쓴 이름도 ComfyUI가 받아들인다 (예: --lis)
        name.len() > 3 && RESERVED.iter().any(|reserved| reserved.starts_with(name))
    })
}

/// 실행할 것. 확인 창에 그대로 보여 준다.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
}

pub fn port(config: &Config) -> Result<u16> {
    comfy::check_loopback(&config.comfy_url)?;
    process::port_of(&config.comfy_url).ok_or_else(|| Error::new("error.server.port"))
}

pub fn launch(config: &Config) -> Result<Launch> {
    let port = port(config)?;
    if config.comfy_dir.trim().is_empty() || config.comfy_python.trim().is_empty() {
        return fail("error.server.not_set");
    }
    let dir = PathBuf::from(config.comfy_dir.trim());
    let program = PathBuf::from(config.comfy_python.trim());
    if !dir.join("main.py").is_file() {
        return fail(msg!("error.server.no_main", path = dir.display()));
    }
    if !program.is_file() {
        return fail(msg!("error.server.no_python", path = program.display()));
    }
    if let Some(argument) = reserved_argument(&config.comfy_extra_args) {
        return fail(msg!("error.server.reserved", argument = argument));
    }
    let mut args = Vec::new();
    // Windows 포터블에 든 Python은 사용자 폴더의 패키지를 섞지 않도록 -s를 붙인다
    if program
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("python_embeded"))
    {
        args.push("-s".to_owned());
    }
    args.extend(["main.py".to_owned(), "--port".to_owned(), port.to_string()]);
    if config.comfy_reserve_vram > 0.0 {
        args.extend([
            "--reserve-vram".to_owned(),
            config.comfy_reserve_vram.to_string(),
        ]);
    }
    args.extend(config.comfy_attention.argument().map(str::to_owned));
    args.push("--disable-auto-launch".to_owned());
    // 프로그램이 결과를 찾는 폴더에 저장하게 한다. 적힌 경로를 바꾸지 않고 그대로 넘긴다
    args.extend([
        "--output-directory".to_owned(),
        config.output_root.to_string_lossy().into_owned(),
    ]);
    // 추가 인수의 attention 인수는 위에서 고른 것과 겹쳐 ComfyUI가 켜지지 않으므로 넘기지 않는다
    args.extend(
        split_args(&config.comfy_extra_args)
            .into_iter()
            .filter(|a| Attention::from_argument(a).is_none()),
    );
    Ok(Launch { program, args, dir })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Comfy,
    /// 다른 프로그램이 그 포트를 쓴다
    Other,
    /// 접속은 되는데 대답이 늦다 (ComfyUI가 바쁠 때)
    Silent,
    Nothing,
}

pub fn probe(url: &str) -> Probe {
    if comfy::check_loopback(url).is_err() {
        return Probe::Nothing;
    }
    let Some(port) = process::port_of(url) else {
        return Probe::Nothing;
    };
    let host: std::net::IpAddr = if url.contains("[::1]") {
        std::net::Ipv6Addr::LOCALHOST.into()
    } else {
        std::net::Ipv4Addr::LOCALHOST.into()
    };
    // 닫힌 포트에 HTTP로 바로 물으면 Windows에서 몇 초가 걸린다
    if TcpStream::connect_timeout(&SocketAddr::new(host, port), Duration::from_millis(300)).is_err()
    {
        return Probe::Nothing;
    }
    let Ok(local) = comfy::Local::new(url) else {
        return Probe::Nothing;
    };
    match local
        .with_timeout(Duration::from_secs(4))
        .get("/system_stats")
    {
        Ok(stats)
            if stats["system"]["comfyui_version"].is_string()
                || stats["system"]["argv"].is_array() =>
        {
            Probe::Comfy
        }
        Ok(_) => Probe::Other,
        Err(error)
            if error
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("timeout")) =>
        {
            Probe::Silent
        }
        Err(_) => Probe::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Off,
    Starting,
    Running,
    /// 이 프로그램이 켜지 않았다
    External,
    Stopping,
}

impl State {
    pub fn is_up(self) -> bool {
        matches!(self, State::Running | State::External)
    }
}

/// 살펴본 결과로 다음 상태를 정한다. `owned`는 이 프로그램이 켠 것이 살아 있다는 뜻.
pub fn next_state(previous: State, owned: bool, probe: Probe, misses: u32) -> State {
    match (owned, probe) {
        (true, Probe::Comfy) => State::Running,
        (true, _) if previous == State::Running => State::Running,
        (true, _) => State::Starting,
        (false, Probe::Comfy) => State::External,
        (false, Probe::Silent) if previous == State::External => State::External,
        // 한 번 대답이 없다고 꺼진 것으로 보지 않는다
        (false, _) if previous == State::External && misses < 2 => State::External,
        (false, _) => State::Off,
    }
}

/// 자식과 손자 프로세스를 한 묶음으로 다룬다. ComfyUI-Manager의 재시작은 새 프로세스를 띄운다.
struct Job(HANDLE);

// SAFETY: Job 핸들은 어느 스레드에서나 쓸 수 있다.
unsafe impl Send for Job {}

impl Job {
    fn new() -> std::io::Result<Job> {
        // SAFETY: 이름 없는 Job을 만든다.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Job(handle))
        }
    }

    /// 켜 두면 이 프로그램이 갑자기 끝나도 ComfyUI가 함께 끝난다.
    fn kill_on_close(&self, wanted: bool) -> std::io::Result<()> {
        // SAFETY: 크기가 맞는 지역 구조체만 넘긴다.
        let ok = unsafe {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = if wanted {
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            } else {
                0
            };
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn assign(&self, child: &Child) -> std::io::Result<()> {
        // SAFETY: 두 핸들 모두 호출하는 동안 살아 있다.
        let ok = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn active(&self) -> u32 {
        // SAFETY: 출력 버퍼의 크기를 정확히 알려 준다.
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            let ok = QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            );
            if ok == 0 { 0 } else { info.ActiveProcesses }
        }
    }

    fn terminate(&self) {
        // SAFETY: 유효한 Job 핸들이다.
        unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: 이 구조체만 핸들을 소유한다.
        unsafe { CloseHandle(self.0) };
    }
}

/// 실행 기록의 이름
const RECORD: &str = "comfyui";

pub struct Managed {
    /// 이번에 켠 것만 있다. 이전 실행에서 켜 둔 것을 이어받으면 둘 다 없다
    child: Option<Child>,
    job: Option<Job>,
    process: running::Record,
}

impl Managed {
    /// 창 없이 켜고 출력은 `log` 파일에 남긴다. 직전 기록은 `.prev.log`로 남긴다.
    pub fn spawn(launch: &Launch, log: &Path, port: u16, kill_with_us: bool) -> Result<Managed> {
        if let Some(folder) = log.parent() {
            std::fs::create_dir_all(folder).context("error.server.log")?;
        }
        if log.exists() {
            // 이전에 켜 둔 ComfyUI가 아직 쓰고 있으면 옮기지 못한다
            let _ = std::fs::rename(log, log.with_extension("prev.log"));
        }
        // 이어 쓰기로 연 통로는 파일 앞부분을 잘라 내도 항상 새 끝에 쓴다
        File::create(log).context("error.server.log")?;
        let file = OpenOptions::new()
            .append(true)
            .open(log)
            .context("error.server.log")?;
        let errors = file.try_clone().context("error.server.log")?;
        let mut command = process::hidden(&launch.program);
        command
            .args(&launch.args)
            .current_dir(&launch.dir)
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUNBUFFERED", "1")
            .env("HF_HUB_DISABLE_TELEMETRY", "1")
            .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(errors);
        let job = Job::new().context("error.server.start")?;
        job.kill_on_close(kill_with_us)
            .context("error.server.start")?;
        let mut child = command.spawn().context("error.server.start")?;
        if let Err(error) = job.assign(&child) {
            let _ = child.kill();
            return Err(error).context("error.server.start");
        }
        let process = running::Record {
            pid: child.id(),
            started: process_info::started(child.id()).unwrap_or_default(),
            port,
        };
        Ok(Managed {
            child: Some(child),
            job: Some(job),
            process,
        })
    }

    /// 이전 실행에서 켜 둔 것을 이어받는다.
    fn adopt(process: running::Record) -> Managed {
        Managed {
            child: None,
            job: None,
            process,
        }
    }

    fn kill_on_close(&self, kill: bool) {
        if let Some(job) = &self.job {
            let _ = job.kill_on_close(kill);
        }
    }

    pub fn is_running(&self) -> bool {
        match &self.job {
            Some(job) => job.active() > 0,
            None => running::alive(&self.process),
        }
    }

    pub fn exit_code(&mut self) -> Option<i32> {
        self.child
            .as_mut()?
            .try_wait()
            .ok()
            .flatten()
            .and_then(|status| status.code())
    }

    pub fn kill(&mut self) {
        match &self.job {
            Some(job) => job.terminate(),
            // 그 사이에 끝나 PID가 다른 프로그램에 갔을 수 있어 다시 확인한다
            None if running::alive(&self.process) => {
                let _ = process::hidden("taskkill")
                    .args(["/F", "/T", "/PID", &self.process.pid.to_string()])
                    .output();
            }
            None => {}
        }
        if let Some(child) = &mut self.child {
            let _ = child.wait();
        }
        let until = Instant::now() + Duration::from_secs(10);
        while self.is_running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// 파일이 `limit` 바이트를 넘으면 오래된 부분을 버리고 최근 3/4만 남긴다. 줄였으면 `true`.
/// ComfyUI가 쓰는 중이어도 된다. 줄이는 순간에 쓴 몇 줄은 빠지거나 순서가 바뀔 수 있다.
pub fn trim_log(path: &Path, limit: u64) -> std::io::Result<bool> {
    let length = match std::fs::metadata(path) {
        Ok(found) => found.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if length <= limit {
        return Ok(false);
    }
    let keep = limit / 4 * 3;
    let mut tail = Vec::new();
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(length - keep))?;
    file.take(keep).read_to_end(&mut tail)?;
    // 중간에서 잘린 첫 줄은 버린다
    let start = tail.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
    OpenOptions::new().write(true).open(path)?.set_len(0)?;
    OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(&tail[start..])?;
    Ok(true)
}

/// 터미널의 색상 지정 같은 제어 문자를 지운다.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                // ESC [ 값들 마지막 글자
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}

/// 기록의 끝부분. 진행 막대처럼 한 줄을 덮어쓰는 출력은 마지막 모양만 남긴다.
pub fn log_tail(path: &Path, bytes: u64) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map(|m| m.len()).unwrap_or(0);
    let from = length.saturating_sub(bytes);
    let mut data = Vec::new();
    if file.seek(SeekFrom::Start(from)).is_err() || file.take(bytes).read_to_end(&mut data).is_err()
    {
        return String::new();
    }
    let mut lines = last_forms(&String::from_utf8_lossy(&data));
    if from > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    lines.join("\n")
}

/// 줄마다 마지막으로 덮어쓴 모양만 남기고 색상 지정 문자를 지운다.
fn last_forms(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r');
            plain(line.rsplit('\r').next().unwrap_or(line))
        })
        .collect()
}

/// 밖에서 켠 ComfyUI가 기억하고 있는 최근 로그. ComfyUI의 내부용 주소라 없거나 모양이 다르면 `None`.
pub fn remote_log(url: &str) -> Option<String> {
    let client = crate::comfy::Local::new(url)
        .ok()?
        .with_timeout(Duration::from_secs(3));
    remote_text(&client.get("/internal/logs/raw").ok()?)
}

fn remote_text(reply: &serde_json::Value) -> Option<String> {
    // 항목은 출력된 조각 그대로라 이어 붙인 뒤 줄로 나눈다
    let stream: String = reply
        .get("entries")?
        .as_array()?
        .iter()
        .filter_map(|entry| entry.get("m")?.as_str())
        .collect();
    Some(last_forms(&stream).join("\n"))
}

enum Request {
    Start,
    Stop,
    Configure(Box<Config>),
}

/// 화면에 알릴 일
pub enum Notice {
    Changed(State),
    Failed(Error),
    /// 켜는 중이거나 실행 중이던 ComfyUI가 스스로 끝났다 (종료 코드)
    Exited(Option<i32>),
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    owned: Mutex<Option<Managed>>,
    /// 맡겼지만 아직 처리하지 않은 켜기 요청
    starting: AtomicUsize,
}

#[derive(Clone)]
pub struct Server {
    requests: Sender<Request>,
    shared: Arc<Shared>,
    log: PathBuf,
    root: PathBuf,
}

impl Server {
    /// 상태를 살피는 스레드를 띄운다. 창이 숨어 있어도 계속 돈다.
    pub fn start_watching(
        root: &Path,
        config: Config,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> Server {
        let (requests, receive) = channel();
        let shared = Arc::new(Shared::default());
        let log = root.join("data").join("logs").join("comfyui.log");
        let worker = Worker {
            config,
            shared: shared.clone(),
            log: log.clone(),
            root: root.to_path_buf(),
            misses: 0,
            trim_after: Instant::now(),
            notify: Box::new(notify),
        };
        std::thread::spawn(move || worker.run(receive));
        Server {
            requests,
            shared,
            log,
            root: root.to_path_buf(),
        }
    }

    pub fn state(&self) -> State {
        let state = *lock(&self.shared.state);
        if state == State::Off && self.shared.starting.load(Ordering::SeqCst) > 0 {
            State::Starting
        } else {
            state
        }
    }

    /// 이 프로그램이 켠 것이 살아 있다.
    pub fn owns_process(&self) -> bool {
        lock(&self.shared.owned)
            .as_ref()
            .is_some_and(Managed::is_running)
    }

    pub fn log_path(&self) -> &Path {
        &self.log
    }

    pub fn start(&self) {
        self.shared.starting.fetch_add(1, Ordering::SeqCst);
        let _ = self.requests.send(Request::Start);
    }

    /// 밖에서 켠 것을 끌 때는 부르는 쪽에서 먼저 확인을 받는다.
    pub fn stop(&self) {
        let _ = self.requests.send(Request::Stop);
    }

    pub fn configure(&self, config: Config) {
        if let Some(managed) = lock(&self.shared.owned).as_ref() {
            managed.kill_on_close(config.comfy_on_exit == crate::config::ComfyExit::Stop);
        }
        let _ = self.requests.send(Request::Configure(Box::new(config)));
    }

    /// 프로그램을 끝낼 때. 이 프로그램이 켠 것만 다루며, 밖에서 켠 것은 건드리지 않는다.
    pub fn close(&self, stop: bool) {
        let Some(mut managed) = lock(&self.shared.owned).take() else {
            return;
        };
        if stop {
            managed.kill();
            running::forget(&self.root, RECORD);
        } else {
            // 기록을 남겨 두어 다음에 열 때 이어받는다
            managed.kill_on_close(false);
        }
    }
}

struct Worker {
    config: Config,
    shared: Arc<Shared>,
    log: PathBuf,
    root: PathBuf,
    misses: u32,
    /// 로그 크기를 다음에 살필 때
    trim_after: Instant,
    notify: Box<dyn Fn(Notice) + Send>,
}

impl Worker {
    fn set(&self, state: State) {
        let changed = {
            let mut current = lock(&self.shared.state);
            let changed = *current != state;
            *current = state;
            changed
        };
        if changed {
            (self.notify)(Notice::Changed(state));
        }
    }

    fn current(&self) -> State {
        *lock(&self.shared.state)
    }

    /// 켠 뒤에 서버 주소를 바꿔도 실제로 켠 포트를 살핀다.
    fn watched_url(&self) -> String {
        match lock(&self.shared.owned).as_ref() {
            Some(managed) => format!("http://127.0.0.1:{}", managed.process.port),
            None => self.config.comfy_url.clone(),
        }
    }

    fn start(&mut self) {
        if lock(&self.shared.owned)
            .as_ref()
            .is_some_and(Managed::is_running)
        {
            return;
        }
        match probe(&self.config.comfy_url) {
            Probe::Comfy => return self.set(State::External),
            Probe::Other | Probe::Silent => {
                let port = process::port_of(&self.config.comfy_url).unwrap_or_default();
                return (self.notify)(Notice::Failed(Error::new(msg!(
                    "error.server.port_busy",
                    port = port
                ))));
            }
            Probe::Nothing => {}
        }
        let keep_with_us = self.config.comfy_on_exit == crate::config::ComfyExit::Stop;
        let started = launch(&self.config)
            .and_then(|l| Managed::spawn(&l, &self.log, port(&self.config)?, keep_with_us));
        match started {
            Ok(managed) => {
                running::remember(
                    &self.root,
                    RECORD,
                    managed.process.pid,
                    managed.process.port,
                );
                *lock(&self.shared.owned) = Some(managed);
                self.set(State::Starting);
            }
            Err(error) => {
                self.set(State::Off);
                (self.notify)(Notice::Failed(error));
            }
        }
    }

    fn stop(&mut self) {
        let before = self.current();
        let managed = lock(&self.shared.owned).take();
        if let Some(mut managed) = managed {
            self.set(State::Stopping);
            managed.kill();
            running::forget(&self.root, RECORD);
            self.set(State::Off);
        } else if before == State::External {
            self.set(State::Stopping);
            // 확인받는 동안 그 포트의 주인이 바뀌었을 수 있어 ComfyUI인지 다시 본다
            let outcome = match probe(&self.config.comfy_url) {
                Probe::Comfy => port(&self.config)
                    .and_then(process::kill_listener)
                    .map(|_| ()),
                Probe::Nothing => Ok(()),
                Probe::Other | Probe::Silent => fail("error.server.not_comfy"),
            };
            match outcome {
                Ok(()) => self.set(State::Off),
                Err(error) => {
                    self.set(State::External);
                    (self.notify)(Notice::Failed(error));
                }
            }
        }
    }

    /// 이전 실행에서 켜 둔 ComfyUI가 살아 있으면 다시 우리 것으로 잇는다.
    /// 포트를 다른 프로세스가 열고 있으면 잇지 않는다(아직 아무도 열지 않았으면 켜지는 중이다).
    fn adopt(&mut self) {
        if lock(&self.shared.owned).is_some() {
            return;
        }
        let Some(port) = process::port_of(&self.config.comfy_url) else {
            return;
        };
        let Some(record) = running::recall(&self.root, RECORD, port) else {
            return;
        };
        if process::listener_pid(port).is_some_and(|pid| !running::descends(pid, record.pid)) {
            return;
        }
        *lock(&self.shared.owned) = Some(Managed::adopt(record));
    }

    fn limit_logs(&mut self) {
        if Instant::now() < self.trim_after {
            return;
        }
        self.trim_after = Instant::now() + Duration::from_secs(5);
        let limit = u64::from(self.config.log_limit_mb.clamp(1, 100)) * 1024 * 1024;
        // 다른 프로그램이 파일을 잡고 있으면 다음에 다시 한다
        let _ = trim_log(&self.log, limit);
        let _ = trim_log(&self.log.with_extension("prev.log"), limit);
    }

    fn check(&mut self) {
        self.limit_logs();
        let ended = {
            let mut owned = lock(&self.shared.owned);
            match owned.as_mut() {
                Some(managed) if !managed.is_running() => {
                    let code = managed.exit_code();
                    *owned = None;
                    Some(code)
                }
                _ => None,
            }
        };
        if let Some(code) = ended {
            self.set(State::Off);
            (self.notify)(Notice::Exited(code));
        }
        self.adopt();
        let owned = lock(&self.shared.owned).is_some();
        let found = probe(&self.watched_url());
        self.misses = if found == Probe::Comfy {
            0
        } else {
            self.misses.saturating_add(1)
        };
        self.set(next_state(self.current(), owned, found, self.misses));
    }

    fn run(mut self, requests: Receiver<Request>) {
        let mut next = Instant::now();
        loop {
            match requests.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Request::Start) => {
                    self.start();
                    self.shared.starting.fetch_sub(1, Ordering::SeqCst);
                    next = Instant::now() + Duration::from_millis(500);
                }
                Ok(Request::Stop) => {
                    self.stop();
                    next = Instant::now() + Duration::from_millis(500);
                }
                Ok(Request::Configure(config)) => {
                    self.config = *config;
                    self.misses = 2;
                    self.trim_after = Instant::now();
                    next = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.check();
                    let quick = matches!(self.current(), State::Starting | State::Stopping);
                    next = Instant::now() + Duration::from_millis(if quick { 700 } else { 2000 });
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-{tag}-{tail:08x}"));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn splits_quoted_arguments_and_rejects_reserved_ones() {
        assert_eq!(
            split_args(r#"  --lowvram --temp-directory "D:\my temp" "" "#),
            vec!["--lowvram", "--temp-directory", r"D:\my temp", ""]
        );
        assert_eq!(reserved_argument("--lowvram"), None);
        for blocked in [
            "--listen",
            "--listen=0.0.0.0",
            "--lis 0.0.0.0",
            "--port 1",
            "--output-directory x",
            "--auto-launch",
            "\"--listen\"",
        ] {
            assert!(reserved_argument(blocked).is_some(), "{blocked}");
        }
    }

    #[test]
    fn builds_the_command_from_the_options() {
        let root = temp("launch");
        std::fs::write(root.join("main.py"), "").unwrap();
        std::fs::write(root.join("python.exe"), "").unwrap();
        let mut config = Config {
            comfy_url: "http://127.0.0.1:8190".into(),
            comfy_dir: root.display().to_string(),
            comfy_python: root.join("python.exe").display().to_string(),
            output_root: PathBuf::from(r"E:\output"),
            comfy_attention: Attention::Pytorch,
            comfy_extra_args: "--lowvram".into(),
            ..Config::default()
        };
        let built = launch(&config).unwrap();
        assert_eq!(
            built.args,
            vec![
                "main.py",
                "--port",
                "8190",
                "--reserve-vram",
                "0.6",
                "--use-pytorch-cross-attention",
                "--disable-auto-launch",
                "--output-directory",
                r"E:\output",
                "--lowvram"
            ]
        );
        config.comfy_reserve_vram = 0.0;
        config.comfy_attention = Attention::Auto;
        assert!(
            !launch(&config)
                .unwrap()
                .args
                .iter()
                .any(|a| a == "--reserve-vram" || a.contains("attention"))
        );
        // 추가 인수의 attention 인수는 넘기지 않고, 설정을 읽을 때 attention 방식으로 옮긴다
        config.comfy_extra_args = "--lowvram  --use-ck-attention".into();
        assert!(
            !launch(&config)
                .unwrap()
                .args
                .iter()
                .any(|a| a.contains("attention"))
        );
        assert!(config.absorb_attention_args());
        assert_eq!(config.comfy_attention, Attention::ComfyKitchen);
        assert_eq!(config.comfy_extra_args, "--lowvram");
        assert!(!config.absorb_attention_args());
        assert!(
            launch(&config)
                .unwrap()
                .args
                .iter()
                .any(|a| a == "--use-ck-attention")
        );
        config.comfy_attention = Attention::Auto;
        config.comfy_extra_args = "--listen".into();
        assert!(launch(&config).unwrap_err().is("error.server.reserved"));
        config.comfy_url = "http://192.168.0.2:8188".into();
        assert!(launch(&config).is_err(), "다른 PC의 주소로는 켜지 않는다");
        config.comfy_url = "http://127.0.0.1:8190".into();
        config.comfy_dir.clear();
        assert!(launch(&config).unwrap_err().is("error.server.not_set"));
        // 이 시험이 방금 만든 임시 폴더만 정리한다
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn state_follows_what_was_observed() {
        use State::*;
        assert_eq!(next_state(Off, true, Probe::Nothing, 1), Starting);
        assert_eq!(next_state(Starting, true, Probe::Comfy, 0), Running);
        assert_eq!(
            next_state(Running, true, Probe::Silent, 5),
            Running,
            "바쁠 때는 실행 중"
        );
        assert_eq!(next_state(Off, false, Probe::Comfy, 0), External);
        assert_eq!(next_state(External, false, Probe::Nothing, 1), External);
        assert_eq!(next_state(External, false, Probe::Nothing, 2), Off);
        assert_eq!(next_state(External, false, Probe::Silent, 9), External);
        assert_eq!(next_state(Off, false, Probe::Other, 3), Off);
    }

    fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn command(dir: &Path, line: &str) -> Launch {
        Launch {
            program: PathBuf::from("cmd"),
            args: vec!["/c".into(), line.into()],
            dir: dir.to_path_buf(),
        }
    }

    #[test]
    fn writes_output_to_the_log_and_stops_the_whole_family() {
        let root = temp("managed");
        let log = root.join("logs").join("comfyui.log");
        let mut done =
            Managed::spawn(&command(&root, "echo hello& exit /b 3"), &log, 1, true).unwrap();
        assert!(wait_until(|| !done.is_running()));
        assert_eq!(done.exit_code(), Some(3));
        assert!(log_tail(&log, 4096).contains("hello"));
        // 첫 프로세스는 바로 끝나고 손자만 남는다 (ComfyUI-Manager의 재시작과 같은 모양)
        let mut family = Managed::spawn(
            &command(&root, "start /b ping -n 30 127.0.0.1 >nul"),
            &log,
            1,
            true,
        )
        .unwrap();
        assert!(wait_until(|| family.exit_code().is_some()));
        assert!(family.is_running(), "남은 손자 프로세스를 놓쳤다");
        family.kill();
        assert!(!family.is_running());
        assert!(
            log.with_extension("prev.log").is_file(),
            "직전 기록을 남긴다"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn long_log_loses_only_its_oldest_part_while_it_is_being_written() {
        let root = temp("trim");
        let log = root.join("logs").join("comfyui.log");
        // 많이 쓰고, 잠시 쉬었다가, 한 줄을 더 쓴다
        let script = "@echo off\r\nfor /l %%i in (1,1,400) do echo line %%i xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\r\n\
            echo READY\r\nping -n 4 127.0.0.1 >nul\r\necho AFTER\r\n";
        std::fs::write(root.join("write.cmd"), script).unwrap();
        let mut writer = Managed::spawn(&command(&root, r".\write.cmd"), &log, 1, true).unwrap();
        assert!(
            wait_until(|| log_tail(&log, 4096).contains("READY")),
            "{}",
            log_tail(&log, 4096)
        );
        let before = std::fs::metadata(&log).unwrap().len();
        assert!(!trim_log(&log, before).unwrap(), "제한 안이면 그대로 둔다");
        assert!(trim_log(&log, 4096).unwrap());
        assert!(std::fs::metadata(&log).unwrap().len() <= 3072);
        assert!(wait_until(|| !writer.is_running()));
        writer.kill();
        let bytes = std::fs::read(&log).unwrap();
        assert!(!bytes.contains(&0), "잘라 낸 자리가 빈 바이트로 채워졌다");
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text.starts_with("line "),
            "줄 중간에서 시작한다: {text:.40}"
        );
        assert!(!text.contains("line 1 "), "오래된 줄이 남았다");
        assert!(text.contains("line 400") && text.contains("READY") && text.contains("AFTER"));
        assert!(!trim_log(&root.join("none.log"), 1).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_remote_log_is_joined_and_tidied() {
        let reply = serde_json::json!({"entries": [{"t": "1", "m": "first\n10%"}, {"t": "2", "m": "\r100%\n"}]});
        assert_eq!(remote_text(&reply).unwrap(), "first\n100%\n");
        assert!(remote_text(&serde_json::json!({"other": 1})).is_none());
    }

    #[test]
    fn tail_keeps_the_last_form_of_a_progress_line() {
        let root = temp("tail");
        let file = root.join("a.log");
        std::fs::write(
            &file,
            "first\r\n 10%\r 55%\r100%\r\n\u{1b}[32m[INFO]\u{1b}[0m last\r\n",
        )
        .unwrap();
        assert_eq!(log_tail(&file, 4096), "first\n100%\n[INFO] last\n");
        assert_eq!(log_tail(&root.join("none.log"), 10), "");
        let _ = std::fs::remove_dir_all(&root);
    }
}
