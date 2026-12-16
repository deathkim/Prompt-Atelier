//! 웹 브라우저에서 끌어온 그림. 브라우저가 넘긴 파일 데이터를 쓰고, 주소만 오면 내려받는다.

use crate::{Context, Result, fail};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 이보다 큰 것은 그림으로 받지 않는다
pub const LIMIT: u64 = 50 * 1024 * 1024;

/// 앞머리 바이트로 본 그림 형식. 주소나 파일 이름의 확장자는 믿지 않는다.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// 붙여넣기와 같은 임시 자리에 둔다. PNG·JPG는 바이트 그대로(담긴 생성 정보를 살린다), WebP는 PNG로 바꾼다.
pub fn save(root: &Path, bytes: &[u8]) -> Result<PathBuf> {
    match kind(bytes) {
        Some("webp") => {
            let picture = image::load_from_memory(bytes)
                .context("error.drop.not_picture")?
                .to_rgba8();
            crate::analysis::save_pasted(
                root,
                picture.width(),
                picture.height(),
                picture.into_raw(),
            )
        }
        Some(extension) => crate::analysis::save_pasted_bytes(root, extension, bytes),
        None => fail("error.drop.not_picture"),
    }
}

pub fn is_web_address(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

pub fn fetch(url: &str) -> Result<Vec<u8>> {
    if !is_web_address(url) {
        return fail("error.drop.download");
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .context("error.drop.download")?;
    response
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_vec()
        .context("error.drop.download")
}

/// 끌어온 HTML 조각의 첫 `<img src>`
pub fn html_image(html: &str) -> Option<String> {
    let tag = &html[html.find("<img")?..];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    let rest = &tag[tag.find(" src=")? + 5..];
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let url = rest[1..].split(quote).next()?.replace("&amp;", "&");
    is_web_address(&url).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_bytes_are_judged_by_content() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\nxxxx"), Some("png"));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(kind(b"<html>"), None);
        assert_eq!(
            html_image(
                r#"<a href="https://x/p"><img alt="a" src="https://x/a.png?w=1&amp;h=2"></a>"#
            )
            .as_deref(),
            Some("https://x/a.png?w=1&h=2")
        );
        assert_eq!(html_image(r#"<img src="data:image/png;base64,AA">"#), None);
        assert!(fetch("file:///C:/x.png").is_err());
    }
}
