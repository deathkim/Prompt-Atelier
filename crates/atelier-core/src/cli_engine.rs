//! 구독 CLI(codex·claude·agy)로 그림을 분석한다. 사용자가 그 CLI에 직접 해 둔 로그인만 쓰고, 토큰은 읽지도
//! 다루지도 않는다.
//!
//! 부를 때마다 빈 임시 폴더를 작업 폴더로 삼아 주변의 지침 파일(`CLAUDE.md` 등)이 섞이지 않게 하고, 끈 수
//! 있는 도구는 모두 끈다(그림 속 글이 지시로 읽힐 수 있다). 입력과 출력은 파일로 주고받는다.

use crate::config::{AnalysisBackend, Config};
use crate::{Context, Error, Result, fail, msg};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 분석 한 번(그림 한 장에 대한 호출 하나)의 시간 제한
pub(crate) const LIMIT: Duration = Duration::from_secs(600);
/// 로그인 확인의 시간 제한
const CHECK_LIMIT: Duration = Duration::from_secs(30);
/// 구독 대신 API 요금으로 나가거나 다른 곳으로 보내게 하는 환경 변수는 물려주지 않는다
const DROPPED_ENV: [&str; 9] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_MODEL",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];
const PICTURE: &str = "picture.png";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Codex,
    Claude,
    Agy,
}

impl Cli {
    pub fn of(backend: AnalysisBackend) -> Option<Cli> {
        match backend {
            AnalysisBackend::ChatGpt => Some(Cli::Codex),
            AnalysisBackend::Claude => Some(Cli::Claude),
            AnalysisBackend::Gemini => Some(Cli::Agy),
            AnalysisBackend::Ollama | AnalysisBackend::Wd14 | AnalysisBackend::Azure => None,
        }
    }

    pub fn file(self) -> &'static str {
        match self {
            Cli::Codex => "codex.exe",
            Cli::Claude => "claude.exe",
            Cli::Agy => "agy.exe",
        }
    }

    /// 설치 방법을 안내하는 공식 문서
    pub fn guide(self) -> &'static str {
        match self {
            Cli::Codex => "https://developers.openai.com/codex/cli",
            Cli::Claude => "https://code.claude.com/docs/en/setup",
            Cli::Agy => "https://antigravity.google/docs/cli",
        }
    }

    /// 설정에 적은 실행 파일 위치와 모델
    fn chosen(self, config: &Config) -> (&str, &str) {
        let (exe, model) = match self {
            Cli::Codex => (&config.codex_exe, &config.codex_model),
            Cli::Claude => (&config.claude_exe, &config.claude_model),
            Cli::Agy => (&config.agy_exe, &config.agy_model),
        };
        (exe.trim(), model.trim())
    }

    pub fn model(self, config: &Config) -> String {
        self.chosen(config).1.to_owned()
    }

    /// 설정에 적은 파일, 비었으면 `PATH`와 설치 프로그램이 두는 자리
    pub fn program(self, config: &Config) -> Option<PathBuf> {
        let chosen = self.chosen(config).0;
        if !chosen.is_empty() {
            let path = PathBuf::from(chosen);
            return path.is_file().then_some(path);
        }
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let usual = match self {
            Cli::Codex => env("LOCALAPPDATA").map(|d| d.join(r"Programs\OpenAI\Codex\bin")),
            Cli::Claude => env("USERPROFILE").map(|d| d.join(r".local\bin")),
            Cli::Agy => env("LOCALAPPDATA").map(|d| d.join(r"Microsoft\WinGet\Links")),
        };
        std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .chain(usual)
            .map(|dir| dir.join(self.file()))
            .find(|path| path.is_file())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// 실행 파일이 없다
    Missing,
    SignedOut,
    Ready,
}

/// 지금 시각(UTC)의 `YYYY-MM-DDTHH:MM:SS`
fn utc_now() -> String {
    // SAFETY: 구조체 하나를 채워 주기만 하는 호출이다
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetSystemTime(&mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// `claude auth status`의 답. 로그인 기한이 지나면 `loggedIn`이 참이어도 쓸 수 없다
fn claude_signed_in(status: &str, now: &str) -> bool {
    let Some(status) = crate::analysis::parse_object(status) else {
        return false;
    };
    status.get("loggedIn").and_then(Value::as_bool) == Some(true)
        && status
            .get("loginExpiresAt")
            .and_then(Value::as_str)
            .is_none_or(|until| until.get(..19).is_none_or(|until| until > now))
}

/// 설치와 로그인 상태. 구독 사용량을 쓰지 않는 명령만 부른다. 몇 초 걸릴 수 있어 화면 스레드에서 부르지 않는다
pub fn login(cli: Cli, config: &Config) -> Login {
    let Some(program) = cli.program(config) else {
        return Login::Missing;
    };
    let args: &[&str] = match cli {
        Cli::Codex => &["login", "status"],
        Cli::Claude => &["auth", "status"],
        // 로그인하지 않으면 모델 목록을 받지 못한다
        Cli::Agy => &["models"],
    };
    let answer = Folder::new().and_then(|folder| {
        let mut command = command(&program, &folder.0);
        command.args(args);
        execute(command, &folder.0, "", CHECK_LIMIT)
    });
    let signed = answer.is_ok_and(|done| {
        done.success
            && match cli {
                Cli::Codex => true,
                Cli::Claude => claude_signed_in(&done.out, &utc_now()),
                Cli::Agy => done.out.contains("gemini"),
            }
    });
    if signed {
        Login::Ready
    } else {
        Login::SignedOut
    }
}

/// 작업 폴더. 버릴 때 지운다
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Folder> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("pa-analysis-{}-{count}", std::process::id()));
        std::fs::create_dir_all(&path)
            .context(msg!("error.download.write", path = path.display()))?;
        Ok(Folder(path))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, bytes)
            .context(msg!("error.download.write", path = path.display()))?;
        Ok(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn command(program: &Path, folder: &Path) -> Command {
    let mut command = crate::process::hidden(program);
    command.current_dir(folder);
    // agy의 자동 업데이트는 터미널 창을 따로 띄운다. 앱이 부를 때만 끈다(직접 쓸 때는 그대로 업데이트된다)
    command.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
    for name in DROPPED_ENV {
        command.env_remove(name);
    }
    command
}

struct Done {
    success: bool,
    out: String,
    err: String,
}

/// 입력·출력을 파일로 이어 실행하고, 시간이 넘으면 하위 프로세스까지 끝낸다
fn execute(mut command: Command, folder: &Path, input: &str, limit: Duration) -> Result<Done> {
    let start = || "error.cli.start";
    let [stdin, stdout, stderr] = ["stdin.txt", "stdout.txt", "stderr.txt"].map(|n| folder.join(n));
    std::fs::write(&stdin, input).context(start())?;
    command
        .stdin(Stdio::from(std::fs::File::open(&stdin).context(start())?))
        .stdout(Stdio::from(
            std::fs::File::create(&stdout).context(start())?,
        ))
        .stderr(Stdio::from(
            std::fs::File::create(&stderr).context(start())?,
        ));
    let mut child = command.spawn().context(start())?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().context(start())? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = crate::process::kill_tree(child.id());
            let _ = child.wait();
            return fail("error.cli.timeout");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let read = |path: &Path| {
        String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned()
    };
    Ok(Done {
        success: status.success(),
        out: read(&stdout),
        err: read(&stderr),
    })
}

/// 분석 한 번의 답(JSON 글)과 실제로 쓰인 모델(알 수 없으면 빈 글)
pub struct Reply {
    pub text: String,
    pub model: String,
}

fn failed(detail: &str) -> Error {
    let detail = detail.trim();
    // 로그인이 만료됐거나 없으면 까닭을 따로 알린다
    let low = detail.to_lowercase();
    let signed_out = ["auth login", "not logged in", "authenticat", "login"]
        .iter()
        .any(|word| low.contains(word));
    let count = detail.chars().count();
    Error {
        msg: if signed_out {
            "error.cli.login".into()
        } else {
            "error.cli.failed".into()
        },
        // 오류는 대개 끝에 있다
        detail: Some(detail.chars().skip(count.saturating_sub(300)).collect()),
    }
}

/// `codex exec`: 답은 `-o` 파일, 쓴 모델은 머리말의 `model:` 줄
fn codex_model(log: &str) -> String {
    log.lines()
        .find_map(|line| line.strip_prefix("model: "))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// `claude -p`의 줄마다 JSON인 출력에서 답과 모델
fn claude_reply(out: &str) -> Result<Reply> {
    let mut model = String::new();
    for event in out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => {
                model = event["model"].as_str().unwrap_or_default().to_owned();
            }
            Some("result") => {
                if event["is_error"] == true {
                    return Err(failed(event["result"].as_str().unwrap_or_default()));
                }
                let text = match &event["structured_output"] {
                    Value::Object(object) => Value::Object(object.clone()).to_string(),
                    _ => event["result"].as_str().unwrap_or_default().to_owned(),
                };
                return Ok(Reply { text, model });
            }
            _ => {}
        }
    }
    fail("error.analysis.no_text")
}

/// `agy -p --output-format json`의 답. `response`에는 꾸밈 글이 섞여 `structured_output`만 쓴다
fn agy_reply(out: &str) -> Result<Reply> {
    let Some(answer) = crate::analysis::parse_object(out) else {
        return Err(failed(out));
    };
    match (
        answer.get("status").and_then(Value::as_str),
        answer.get("structured_output"),
    ) {
        (Some("SUCCESS"), Some(object @ Value::Object(_))) => Ok(Reply {
            text: object.to_string(),
            model: String::new(),
        }),
        _ => Err(failed(out)),
    }
}

/// 지시문(그림이 있으면 함께)을 보내고 `schema` 모양의 답을 받는다. `read_note`는 agy에게 그림 파일을
/// 먼저 읽으라고 알리는 글, `role`은 claude의 시스템 지시문, `limit`은 기다리는 시간이다
#[allow(clippy::too_many_arguments)]
pub fn chat(
    cli: Cli,
    config: &Config,
    prompt: &str,
    png: Option<&[u8]>,
    schema: &Value,
    read_note: &str,
    role: &str,
    limit: Duration,
) -> Result<Reply> {
    let Some(program) = cli.program(config) else {
        return fail(msg!("error.cli.missing", file = cli.file()));
    };
    let folder = Folder::new()?;
    let picture = match png {
        Some(png) => Some(folder.write(PICTURE, png)?),
        None => None,
    };
    let model = cli.model(config);
    let mut command = command(&program, &folder.0);
    match cli {
        Cli::Codex => {
            let schema_file = folder.write("schema.json", schema.to_string().as_bytes())?;
            let last = folder.0.join("last.txt");
            command
                .args(["exec", "--skip-git-repo-check", "--ephemeral"])
                .args(["--ignore-user-config", "--ignore-rules"])
                .args(["--disable", "shell_tool", "--disable", "apps"])
                .args(["--disable", "plugins", "--disable", "multi_agent"])
                .args(["-c", "web_search=\"disabled\"", "-s", "read-only"])
                .arg("--output-schema")
                .arg(&schema_file)
                .arg("-o")
                .arg(&last);
            if !model.is_empty() {
                command.args(["-m", &model]);
            }
            // `-i`는 파일을 여럿 받으므로 지시문은 표준 입력(`-`)으로 준다
            if let Some(picture) = &picture {
                command.arg("-i").arg(picture);
            }
            command.arg("-");
            let done = execute(command, &folder.0, prompt, limit)?;
            let text = std::fs::read_to_string(&last).unwrap_or_default();
            if !done.success || text.trim().is_empty() {
                return Err(failed(&done.err));
            }
            Ok(Reply {
                text,
                model: codex_model(&done.err),
            })
        }
        Cli::Claude => {
            command
                .args(["-p", "--input-format", "stream-json"])
                .args(["--output-format", "stream-json", "--verbose"])
                .args(["--safe-mode", "--tools", "", "--strict-mcp-config"])
                .args(["--setting-sources", "", "--no-session-persistence"])
                .args(["--disable-slash-commands", "--system-prompt", role])
                .args(["--json-schema", &schema.to_string()]);
            if !model.is_empty() {
                command.args(["--model", &model]);
            }
            let mut content = vec![json!({"type": "text", "text": prompt})];
            if let Some(png) = png {
                content.push(json!({"type": "image", "source": {"type": "base64",
                    "media_type": "image/png", "data": crate::progress::encode_base64(png)}}));
            }
            let message = json!({"type": "user", "message": {"role": "user", "content": content}});
            let done = execute(command, &folder.0, &format!("{message}\n"), limit)?;
            claude_reply(&done.out).map_err(|error| {
                if done.out.trim().is_empty() {
                    failed(&done.err)
                } else {
                    error
                }
            })
        }
        Cli::Agy => {
            let schema_file = folder.write("schema.json", schema.to_string().as_bytes())?;
            command
                .arg("-p")
                .arg(match png {
                    Some(_) => format!("{read_note}\n\n{prompt}"),
                    None => prompt.to_owned(),
                })
                .args(["--sandbox", "--output-format", "json"])
                .arg("--json-schema")
                .arg(&schema_file)
                .args(["--print-timeout", &format!("{}s", limit.as_secs())]);
            if !model.is_empty() {
                command.args(["--model", &model]);
            }
            let done = execute(command, &folder.0, "", limit)?;
            if done.out.trim().is_empty() {
                return Err(failed(&done.err));
            }
            agy_reply(&done.out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expired_claude_login_is_not_ready() {
        let status = r#"{"loggedIn": true, "loginExpiresAt": "2026-12-11T01:12:17.892Z"}"#;
        assert!(claude_signed_in(status, "2026-12-11T01:00:00"));
        assert!(!claude_signed_in(status, "2026-12-12T00:00:00"));
        assert!(claude_signed_in(
            r#"{"loggedIn": true}"#,
            "2026-12-12T00:00:00"
        ));
        assert!(!claude_signed_in(r#"{"loggedIn": false}"#, ""));
    }

    #[test]
    fn replies_are_read_from_each_cli() {
        let out = concat!(
            r#"{"type":"system","subtype":"init","model":"claude-x"}"#,
            "\n",
            r#"{"type":"result","is_error":false,"result":"","structured_output":{"a":"b"}}"#,
        );
        let reply = claude_reply(out).unwrap();
        assert_eq!(
            (reply.text.as_str(), reply.model.as_str()),
            (r#"{"a":"b"}"#, "claude-x")
        );
        let expired =
            r#"{"type":"result","is_error":true,"result":"Run `claude auth login` to sign in"}"#;
        assert_eq!(
            claude_reply(expired).err().unwrap().msg.key,
            "error.cli.login"
        );

        let out = r#"{"status":"SUCCESS","response":"text {x}","structured_output":{"a":"b"}}"#;
        assert_eq!(agy_reply(out).unwrap().text, r#"{"a":"b"}"#);
        assert!(agy_reply(r#"{"status":"ERROR"}"#).is_err());
        assert_eq!(codex_model("workdir: x\nmodel: gpt-y\n"), "gpt-y");
    }
}
