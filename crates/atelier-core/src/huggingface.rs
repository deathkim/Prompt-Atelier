//! Hugging Face 링크로 `.safetensors` 하나를 받는다.
//!
//! 붙여 넣은 주소에서는 저장소·가지·파일 경로만 꺼내고, 목록과 파일 주소는 `huggingface.co`로 새로
//! 만든다. 저장소 목록의 SHA256(LFS)이 있는 파일만 받는다. 어떤 계열의 무엇인지는 저장소가 알려 주지
//! 않으므로 종류와 계열은 사용자가 고른다.
//! 토큰은 `huggingface.co`에만 보내고 전송 서버에는 보내지 않는다.
//! API: https://huggingface.co/docs/hub/api (2026-12-09 확인)

use crate::catalog::kind_folder;
use crate::config::Config;
use crate::model_info::{self, Kind};
use crate::{Context, Result, fail, msg};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

const HOST: &str = "https://huggingface.co";
const MAX_REPLY: u64 = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;

/// 고를 수 있는 계열 폴더와, 정보 파일에 적을 기본 모델 이름
pub const FAMILIES: [(&str, &str); 3] = [
    ("SDXL", "SDXL 1.0"),
    ("Anima", "Anima"),
    ("Krea 2", "Krea 2"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `만든이/저장소`
    pub repo: String,
    pub revision: String,
    /// 파일을 가리킨 주소였으면 그 경로
    pub path: Option<String>,
}

/// 주소 한 조각으로 써도 되는 글자만. 위 폴더로 가는 이름은 받지 않는다
fn plain(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part
            .chars()
            .any(|c| c.is_control() || "\\?#%:@".contains(c))
}

/// `huggingface.co/만든이/저장소`와 그 아래 `blob`·`resolve`·`tree` 주소만 읽는다
pub fn parse_link(text: &str) -> Option<Link> {
    let text = text.trim();
    let text = text.strip_prefix("https://").unwrap_or(text);
    let text = text.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = text.split_once('/')?;
    if host != "huggingface.co" {
        return None;
    }
    // 주소창에서 복사한 `%20` 같은 표기는 원래 글자로 되돌린다
    let parts: Vec<String> = path
        .split('/')
        .filter(|p| !p.is_empty())
        .map(decode)
        .collect::<Option<_>>()?;
    if !parts.iter().all(|p| plain(p)) {
        return None;
    }
    let repo = |a: &str, b: &str| format!("{a}/{b}");
    match parts.as_slice() {
        [owner, name] if !matches!(owner.as_str(), "datasets" | "spaces") => Some(Link {
            repo: repo(owner, name),
            revision: "main".to_owned(),
            path: None,
        }),
        [owner, name, view, revision, rest @ ..]
            if matches!(view.as_str(), "blob" | "resolve" | "tree") =>
        {
            Some(Link {
                repo: repo(owner, name),
                revision: revision.clone(),
                path: (view != "tree" && !rest.is_empty()).then(|| rest.join("/")),
            })
        }
        _ => None,
    }
}

fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let hex = [rest.next()?, rest.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

/// 경로의 `/`는 두고 나머지는 주소에 쓸 수 있게 바꾼다
fn encode(path: &str) -> String {
    path.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// 받을 수 있는 파일 하나
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// 저장소 안의 경로
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

impl File {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Debug, Clone)]
pub struct Repo {
    pub link: Link,
    pub files: Vec<File>,
    /// 처음에 고를 파일
    pub chosen: usize,
}

impl Repo {
    pub fn page(&self) -> String {
        format!("{HOST}/{}", encode(&self.link.repo))
    }

    pub fn url(&self, file: &File) -> String {
        format!(
            "{HOST}/{}/resolve/{}/{}",
            encode(&self.link.repo),
            encode(&self.link.revision),
            encode(&file.path)
        )
    }
}

/// 사용자가 고른 종류와 계열
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub kind: Kind,
    /// `FAMILIES`의 첫 값
    pub family: &'static str,
}

impl Place {
    /// ComfyUI의 모델 폴더 이름. CivitAI에서 받을 때와 같은 규칙이다
    pub fn folder(self) -> &'static str {
        match self.kind {
            Kind::Lora => "loras",
            Kind::Checkpoint if self.family == "SDXL" => "checkpoints",
            Kind::Checkpoint => "diffusion_models",
        }
    }

    pub fn destination(self, config: &Config, file: &File) -> PathBuf {
        kind_folder(config, self.folder())
            .join(self.family)
            .join(file.name())
    }
}

/// `tree` 응답에서 받을 수 있는 파일만 고른다
fn read_files(tree: &Value) -> Option<Vec<File>> {
    let mut files: Vec<File> = tree
        .as_array()?
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("file"))
        .filter_map(|entry| {
            let path = entry.get("path")?.as_str()?;
            let sha256 = entry.pointer("/lfs/oid")?.as_str()?;
            let size = entry.pointer("/lfs/size")?.as_u64()?;
            let file = File {
                path: path.to_owned(),
                size,
                sha256: sha256.to_ascii_lowercase(),
            };
            let hashed = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
            (hashed
                && size > 0
                && path.split('/').all(plain)
                && crate::civitai::safe_name(file.name()))
            .then_some(file)
        })
        .collect();
    files.sort_by_key(|f| f.path.to_lowercase());
    Some(files)
}

/// 저장소의 파일 목록을 묻는다. 보내는 것은 저장소 이름과 가지, 저장해 둔 토큰뿐이다
pub fn lookup(link: &Link, token: Option<&str>) -> Result<Repo> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("PromptAtelier")
        .build()
        .into();
    let mut url = format!(
        "{HOST}/api/models/{}/tree/{}?recursive=true",
        encode(&link.repo),
        encode(&link.revision)
    );
    for _ in 0..=MAX_REDIRECTS {
        let mut request = agent.get(&url);
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = request.call().context("error.hf.connect")?;
        let status = response.status().as_u16();
        match status {
            200 => {
                let body = response
                    .body_mut()
                    .with_config()
                    .limit(MAX_REPLY)
                    .read_to_vec()
                    .context("error.hf.reply")?;
                let tree: Value = serde_json::from_slice(&body).context("error.hf.reply")?;
                let Some(files) = read_files(&tree) else {
                    return fail("error.hf.reply");
                };
                let chosen = link
                    .path
                    .as_ref()
                    .and_then(|path| files.iter().position(|f| f.path == *path))
                    .unwrap_or(0);
                return Ok(Repo {
                    link: link.clone(),
                    files,
                    chosen,
                });
            }
            // 없는 저장소와 권한 없는 저장소는 같은 답이 온다
            401 | 403 | 404 => return fail("error.hf.login"),
            // 이름을 바꾼 저장소. 같은 서버 안의 넘겨주기만 따라간다
            301 | 302 | 307 | 308 => {
                let next = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                if !next.starts_with("/api/") {
                    break;
                }
                url = format!("{HOST}{next}");
            }
            _ => return fail(msg!("error.download.status", status = status)),
        }
    }
    fail("error.hf.reply")
}

/// 다 받은 파일에 정보 파일을 만든다. 고른 계열이 걸러 보기와 편집에서 쓰인다
pub fn describe(config: &Config, place: Place, file: &File) -> Result<()> {
    let base = FAMILIES
        .iter()
        .find(|(family, _)| *family == place.family)
        .map_or("", |(_, base)| *base);
    let name = format!("{}\\{}", place.family, file.name());
    let model = model_info::read_file(
        place.kind,
        place.folder(),
        name,
        place.destination(config, file),
        file.size,
    );
    model_info::create_info(&model, &file.sha256, base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_model_repository_links_are_read() {
        let link = parse_link("https://huggingface.co/a/b").unwrap();
        assert_eq!(
            (link.repo.as_str(), link.revision.as_str()),
            ("a/b", "main")
        );
        let link = parse_link("huggingface.co/a/b/blob/main/x%20y/z.safetensors?download=true");
        assert_eq!(link.unwrap().path.as_deref(), Some("x y/z.safetensors"));
        assert_eq!(
            parse_link("https://huggingface.co/a/b/tree/v2")
                .unwrap()
                .revision,
            "v2"
        );
        for text in [
            "http://huggingface.co/a/b",
            "https://huggingface.co.evil.test/a/b",
            "https://user@huggingface.co/a/b",
            "https://huggingface.co/datasets/a",
            "https://huggingface.co/a/b/resolve/main/%2e%2e/c",
            "https://huggingface.co/a",
        ] {
            assert_eq!(parse_link(text), None, "{text}");
        }
    }

    #[test]
    fn only_hashed_safetensors_are_offered() {
        let hash = "ab".repeat(32);
        let entry = |path: &str, lfs: bool| {
            let mut value = json!({"type": "file", "path": path, "size": 5});
            if lfs {
                value["lfs"] = json!({"oid": hash, "size": 5});
            }
            value
        };
        let files = read_files(&json!([
            entry("sub/b.safetensors", true),
            entry("a.safetensors", true),
            entry("plain.safetensors", false),
            entry("c.ckpt", true),
            entry("d.pth", true),
        ]))
        .unwrap();
        let names: Vec<&str> = files.iter().map(File::name).collect();
        assert_eq!(names, ["a.safetensors", "b.safetensors"]);
        let repo = Repo {
            link: parse_link("huggingface.co/a/b").unwrap(),
            files,
            chosen: 0,
        };
        assert_eq!(
            repo.url(&repo.files[1]),
            "https://huggingface.co/a/b/resolve/main/sub/b.safetensors"
        );
    }

    /// 실제 서버에 목록만 묻는다. `cargo test -- --ignored`로 직접 실행한다
    #[test]
    #[ignore]
    fn lists_a_real_repository_without_downloading() {
        let link = parse_link("https://huggingface.co/ByteDance/SDXL-Lightning").unwrap();
        let repo = lookup(&link, None).unwrap();
        assert!(!repo.files.is_empty());
    }
}
