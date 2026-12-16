//! 앱의 새 판 확인. GitHub의 최신 Release(초안·pre-release 제외)만 묻고, 로그인 값은 보내지 않는다.

use crate::{Context, Result, fail, msg};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/deathkim/Prompt-Atelier/releases/latest";
/// 설치 파일 주소의 경로는 이것으로 시작해야 한다
pub(crate) const DOWNLOADS: &str = "deathkim/Prompt-Atelier/releases/download/";
/// Release 설명을 포함한 응답의 최대 크기
const LIMIT: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// 설치 파일 주소
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Release {
    pub fn file_name(&self) -> String {
        format!("Prompt-Atelier-{}-setup-x64.exe", self.version)
    }
}

/// `v0.9.0`, `0.9.0` 꼴의 번호. 숫자 셋이 아니면 읽지 않는다
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        *slot = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// 최신 Release의 응답에서 `current`보다 높은 판을 고른다. 설치 파일이나 SHA256이 없으면 실패다
fn newer(body: &str, current: &str) -> Result<Option<Release>> {
    let bad = "error.download.mismatch";
    let json: serde_json::Value = serde_json::from_str(body).context(bad)?;
    let Some(found) = json["tag_name"].as_str().and_then(numbers) else {
        return fail(bad);
    };
    let Some(current) = numbers(current) else {
        return fail(bad);
    };
    if found <= current {
        return Ok(None);
    }
    // 파일 이름은 번호로 우리가 만든다. 응답의 이름을 경로에 그대로 쓰지 않는다
    let mut release = Release {
        version: format!("{}.{}.{}", found[0], found[1], found[2]),
        url: String::new(),
        size: 0,
        sha256: String::new(),
    };
    let name = release.file_name();
    let asset = json["assets"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["name"].as_str() == Some(&name)));
    let Some(asset) = asset else {
        return fail(bad);
    };
    let digest = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    let (Some(url), Some(size), Some(sha256)) = (
        asset["browser_download_url"].as_str(),
        asset["size"].as_u64(),
        digest,
    ) else {
        return fail(bad);
    };
    release.url = url.to_owned();
    release.size = size;
    release.sha256 = sha256.to_owned();
    Ok(Some(release))
}

/// GitHub에 새 판이 있는지 묻는다
pub fn check(current: &str) -> Result<Option<Release>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("PromptAtelier")
        .build()
        .into();
    let mut response = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("error.download.connect")?;
    let status = response.status().as_u16();
    if status != 200 {
        return fail(msg!("error.download.status", status = status));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_string()
        .context("error.download.interrupted")?;
    newer(&body, current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(tag: &str, version: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"Prompt-Atelier-{version}-setup-x64.exe",
            "size":10,"digest":"sha256:{}","browser_download_url":"https://github.com/x"}}]}}"#,
            "a".repeat(64)
        )
    }

    #[test]
    fn only_a_higher_version_is_offered() {
        let offered = |tag: &str, v: &str, now: &str| newer(&body(tag, v), now).unwrap().is_some();
        assert!(offered("v0.9.0", "0.9.0", "0.8.1"));
        assert!(offered("v0.10.0", "0.10.0", "0.9.0"));
        assert!(!offered("v0.8.1", "0.8.1", "0.8.1"));
        assert!(!offered("v0.8.0", "0.8.0", "0.8.1"));
    }

    #[test]
    fn a_release_without_a_checksum_or_installer_is_refused() {
        assert!(newer(&body("v0.9.0", "0.9.0").replace("sha256:", "md5:"), "0.8.1").is_err());
        assert!(newer(&body("v0.9.0", "0.9.1"), "0.8.1").is_err());
        assert!(newer(&body("nightly", "0.9.0"), "0.8.1").is_err());
    }
}
