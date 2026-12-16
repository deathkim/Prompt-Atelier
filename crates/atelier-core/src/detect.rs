//! 설치된 ComfyUI 찾기. 폴더 이름이나 위치를 가정하지 않고 파일 구성으로 판별한다.
//! 디스크를 뒤지지 않으며, 여기서는 아무것도 실행하거나 저장하지 않는다.

use crate::server::{self, Probe, split_args};
use crate::{config::Attention, process};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// git 등으로 직접 설치
    Manual,
    /// Windows 포터블 (실행해 확인하지 못한 방식)
    Portable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Running,
    ComfyCli,
    Picked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    pub dir: PathBuf,
    /// 찾지 못하면 사용자가 직접 고른다
    pub python: Option<PathBuf>,
    pub kind: Kind,
    pub source: Source,
    /// 실행 중인 ComfyUI에서 읽은 설정
    pub running: Option<RunningArgs>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunningArgs {
    pub reserve_vram: f64,
    pub attention: Attention,
    /// 옵션에 따로 칸이 없는 나머지 인수
    pub extra: Vec<String>,
    /// 프로그램이 직접 정하거나 막는 인수 중 가져오지 않은 것
    pub dropped: Vec<String>,
}

fn has_comfy(dir: &Path) -> bool {
    dir.join("main.py").is_file() && dir.join("comfy").is_dir()
}

fn venv_python(dir: &Path) -> Option<PathBuf> {
    ["venv", ".venv"]
        .iter()
        .map(|v| dir.join(v).join("Scripts").join("python.exe"))
        .find(|p| p.is_file())
}

fn embedded_python(portable: &Path) -> Option<PathBuf> {
    Some(portable.join("python_embeded").join("python.exe")).filter(|p| p.is_file())
}

/// 고른 폴더가 어떤 설치인지. ComfyUI가 아니면 `None`.
pub fn inspect(folder: &Path, source: Source) -> Option<Install> {
    let found = |dir: PathBuf, python: Option<PathBuf>, kind| {
        Some(Install {
            dir,
            python,
            kind,
            source,
            running: None,
        })
    };
    if has_comfy(folder) {
        // 포터블의 안쪽 폴더를 고른 경우
        if let Some(python) = folder.parent().and_then(embedded_python) {
            return found(folder.to_path_buf(), Some(python), Kind::Portable);
        }
        return found(folder.to_path_buf(), venv_python(folder), Kind::Manual);
    }
    let inner = folder.join("ComfyUI");
    match embedded_python(folder) {
        Some(python) if has_comfy(&inner) => found(inner, Some(python), Kind::Portable),
        _ => None,
    }
}

/// 실행 명령에서 `main.py`의 위치와 그 뒤의 인수를 가려낸다.
pub fn script_and_args(command_line: &str) -> Option<(PathBuf, Vec<String>)> {
    let mut parts = split_args(command_line).into_iter().skip(1);
    let script = parts.find(|p| {
        Path::new(p)
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("main.py"))
    })?;
    Some((PathBuf::from(script), parts.collect()))
}

pub fn running_args(args: &[String]) -> RunningArgs {
    let mut out = RunningArgs {
        reserve_vram: 0.0,
        attention: Attention::Auto,
        ..RunningArgs::default()
    };
    let mut parts = args.iter().peekable();
    while let Some(arg) = parts.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| parts.next_if(|n| !n.starts_with("--")).cloned())
        };
        match name {
            "--reserve-vram" => {
                out.reserve_vram = value().and_then(|v| v.parse().ok()).unwrap_or(0.0)
            }
            _ if Attention::from_argument(name).is_some() => {
                out.attention = Attention::from_argument(name).unwrap_or_default()
            }
            "--disable-auto-launch" => {}
            // 서버 주소와 출력 폴더는 프로그램의 옵션을 따르고, 밖으로 여는 인수는 가져오지 않는다
            "--port" | "--output-directory" => {
                let _ = value();
            }
            "--auto-launch" => {}
            "--listen" => {
                let shown = value().map_or_else(|| name.to_owned(), |v| format!("{name} {v}"));
                out.dropped.push(shown);
            }
            _ => out.extra.push(arg.clone()),
        }
    }
    out
}

fn in_virtual_environment(python: &Path) -> bool {
    python
        .parent()
        .and_then(Path::parent)
        .is_some_and(|env| env.join("pyvenv.cfg").is_file())
}

/// 그 주소에서 실행 중인 ComfyUI의 프로세스에서 폴더, Python, 인수를 읽는다.
pub fn from_running(url: &str) -> Option<Install> {
    if server::probe(url) != Probe::Comfy {
        return None;
    }
    let output = process::hidden("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .ok()?;
    let pid = process::parse_listener_pid(
        &String::from_utf8_lossy(&output.stdout),
        process::port_of(url)?,
    )?;
    from_process(pid)
}

fn from_process(pid: u32) -> Option<Install> {
    let info = crate::process_info::read(pid)?;
    let (script, args) = script_and_args(&info.command_line)?;
    let script = if script.is_absolute() {
        script
    } else {
        info.directory.join(script)
    };
    let dir = script.parent()?.to_path_buf();
    // `.\main.py`처럼 적었어도 보기 좋은 경로로 만든다
    let dir: PathBuf = dir
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect();
    let mut install = inspect(&dir, Source::Running)?;
    // 가상환경의 python.exe는 실제 Python을 새 프로세스로 띄운다. 그때는 상위 프로세스가 가상환경의 것이다
    let parent = crate::process_info::read(info.parent)
        .map(|p| p.image)
        .filter(|p| in_virtual_environment(p));
    let python = Some(info.image.clone())
        .filter(|p| in_virtual_environment(p))
        .or(parent)
        .unwrap_or(info.image);
    install.python = Some(python);
    install.running = Some(running_args(&args));
    Some(install)
}

fn ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key && !value.trim().is_empty()).then(|| value.trim())
    })
}

fn comfy_cli_folder() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let text = std::fs::read_to_string(local.join("comfy-cli").join("config.ini")).ok()?;
    ini_value(&text, "default_workspace")
        .or_else(|| ini_value(&text, "recent_workspace"))
        .map(PathBuf::from)
}

/// Desktop 버전의 자료 폴더. 프로그램 파일이 따로 있어 이 프로그램이 직접 켜는 방식은 지원하지 않는다.
pub fn desktop_folder() -> Option<PathBuf> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    let text = std::fs::read_to_string(roaming.join("ComfyUI").join("config.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value["basePath"].as_str().map(PathBuf::from)
}

/// 실행 중인 것을 먼저, 그다음 알려진 설정에서 찾는다. 같은 폴더는 한 번만 보여 준다.
pub fn find(url: &str) -> Vec<Install> {
    let mut found: Vec<Install> = from_running(url).into_iter().collect();
    if let Some(install) = comfy_cli_folder().and_then(|f| inspect(&f, Source::ComfyCli))
        && !found
            .iter()
            .any(|i| crate::folders::same_folder(&i.dir, &install.dir))
    {
        found.push(install);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_layouts_by_files_not_names() {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-detect-{tail:08x}"));
        let make = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        let manual = root.join("내 그림 도구");
        make(manual.join("main.py"));
        assert!(
            inspect(&manual, Source::Picked).is_none(),
            "comfy 폴더가 없으면 아니다"
        );
        std::fs::create_dir_all(manual.join("comfy")).unwrap();
        assert_eq!(inspect(&manual, Source::Picked).unwrap().python, None);
        make(manual.join(".venv").join("Scripts").join("python.exe"));
        let found = inspect(&manual, Source::Picked).unwrap();
        assert_eq!(
            (found.kind, found.python),
            (
                Kind::Manual,
                Some(manual.join(".venv").join("Scripts").join("python.exe"))
            )
        );

        let portable = root.join("portable");
        make(portable.join("python_embeded").join("python.exe"));
        make(portable.join("ComfyUI").join("main.py"));
        std::fs::create_dir_all(portable.join("ComfyUI").join("comfy")).unwrap();
        for picked in [portable.clone(), portable.join("ComfyUI")] {
            let found = inspect(&picked, Source::Picked).unwrap();
            assert_eq!(
                (found.kind, found.dir),
                (Kind::Portable, portable.join("ComfyUI"))
            );
        }
        // 이 시험이 방금 만든 임시 폴더만 정리한다
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_options_from_a_running_command_line() {
        let (script, args) = script_and_args(r#""C:\x\python.exe" -s "C:\my comfy\main.py" --reserve-vram 0.6 --use-pytorch-cross-attention --listen 0.0.0.0 --port=8188 --output-directory E:\output --lowvram --disable-auto-launch"#).unwrap();
        assert_eq!(script, PathBuf::from(r"C:\my comfy\main.py"));
        let read = running_args(&args);
        assert_eq!(
            read,
            RunningArgs {
                reserve_vram: 0.6,
                attention: Attention::Pytorch,
                extra: vec!["--lowvram".into()],
                dropped: vec!["--listen 0.0.0.0".into()]
            }
        );
        assert!(script_and_args("python.exe -c pass").is_none());
        assert_eq!(
            ini_value(
                "[DEFAULT]\ndefault_workspace = C:\\AI\\ComfyUI\n",
                "default_workspace"
            ),
            Some(r"C:\AI\ComfyUI")
        );
    }
}

#[cfg(test)]
mod manual_tests {
    /// 이 PC에서 눈으로 확인하는 시험. 읽기만 한다: cargo test -- --ignored --nocapture on_this_pc
    #[test]
    #[ignore]
    fn prints_what_is_found_on_this_pc() {
        for install in super::find("http://127.0.0.1:8188") {
            println!("{install:#?}");
        }
        println!("desktop: {:?}", super::desktop_folder());
    }
}
