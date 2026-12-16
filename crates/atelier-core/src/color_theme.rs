//! 색 테마. 기본으로 든 것과 `config\themes\*.json`의 사용자 테마.

use crate::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 색은 `#rrggbb`로 적는다. 파일을 메모장으로 고치거나 주고받기 쉽게 하기 위해서다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorTheme {
    pub name: String,
    /// 어두운 바탕을 기준으로 나머지 색을 채운다
    pub dark: bool,
    pub accent: String,
    pub panel: String,
    pub window: String,
    pub input: String,
    pub button: String,
    pub hover: String,
    pub text: String,
    pub strong: String,
    pub border: String,
    pub warning: String,
}

/// `#rrggbb`를 색 값으로. 모양이 다르면 `None`.
pub fn rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

pub fn hex(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

#[allow(clippy::too_many_arguments)]
fn made(dark: bool, colors: [&str; 10]) -> ColorTheme {
    let [
        accent,
        panel,
        window,
        input,
        button,
        hover,
        text,
        strong,
        border,
        warning,
    ] = colors.map(str::to_owned);
    ColorTheme {
        name: String::new(),
        dark,
        accent,
        panel,
        window,
        input,
        button,
        hover,
        text,
        strong,
        border,
        warning,
    }
}

/// 테마를 고르지 않았을 때의 색. 새 테마를 만드는 바탕이기도 하다.
pub fn base(dark: bool) -> ColorTheme {
    if dark {
        made(
            true,
            [
                "#3468c4", "#1b1b1b", "#1b1b1b", "#0a0a0a", "#3c3c3c", "#464646", "#a0a0a0",
                "#ffffff", "#3c3c3c", "#f0be5a",
            ],
        )
    } else {
        made(
            false,
            [
                "#3468c4", "#f8f8f8", "#f8f8f8", "#ffffff", "#e6e6e6", "#dcdcdc", "#505050",
                "#000000", "#bebebe", "#a05a00",
            ],
        )
    }
}

/// 기본으로 든 테마의 (id, 색). 이름은 화면이 번역해 붙인다. 고칠 수 없고 복제해서 쓴다.
pub fn builtin() -> Vec<(&'static str, ColorTheme)> {
    vec![
        (
            "midnight",
            made(
                true,
                [
                    "#5b8def", "#141a26", "#192133", "#0d121c", "#26324a", "#324261", "#c3cde0",
                    "#ffffff", "#2c3a55", "#f2c46d",
                ],
            ),
        ),
        (
            "forest",
            made(
                true,
                [
                    "#3f9d6d", "#161d19", "#1c2620", "#0f1411", "#27352d", "#33453b", "#c8d6cc",
                    "#ffffff", "#2f4036", "#e8c268",
                ],
            ),
        ),
        (
            "rose",
            made(
                true,
                [
                    "#c4567a", "#211a1d", "#2a2125", "#171214", "#3a2c32", "#4a383f", "#dccdd2",
                    "#ffffff", "#47353c", "#f0be6a",
                ],
            ),
        ),
        (
            "paper",
            made(
                false,
                [
                    "#9a6b2f", "#f3ede1", "#faf6ec", "#fffdf8", "#e6dcc8", "#dbcdb2", "#4a4234",
                    "#1f1a12", "#cdbf9f", "#8a4b00",
                ],
            ),
        ),
        (
            "sky",
            made(
                false,
                [
                    "#2878b8", "#eef4f9", "#f8fbfe", "#ffffff", "#dbe8f3", "#c9dced", "#33485a",
                    "#0c1c2a", "#b6cde0", "#9a5800",
                ],
            ),
        ),
    ]
}

pub fn folder(root: &Path) -> PathBuf {
    crate::paths::config(root).join("themes")
}

fn file(root: &Path, id: &str) -> PathBuf {
    folder(root).join(format!("{id}.json"))
}

/// 사용자 테마의 (id, 내용). 읽지 못하는 파일은 건너뛰고 지우지 않는다.
pub fn user(root: &Path) -> Vec<(String, ColorTheme)> {
    let Ok(entries) = std::fs::read_dir(folder(root)) else {
        return Vec::new();
    };
    let mut found: Vec<(String, ColorTheme)> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let extension = path.extension()?.to_str()?;
            // 예전 방식으로 지울 때 남은 `.deletedN` 파일은 더 쓸 데가 없다
            if extension.starts_with("deleted") {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            if extension != "json" {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_owned();
            let theme = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            Some((id, theme))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

pub fn save(root: &Path, id: &str, theme: &ColorTheme) -> Result<()> {
    std::fs::create_dir_all(folder(root)).context("error.theme.save")?;
    let text = serde_json::to_vec_pretty(theme).context("error.theme.save")?;
    std::fs::write(file(root, id), text).context("error.theme.save")
}

/// 새 사용자 테마를 만들고 그 id를 돌려준다. 있는 파일은 덮지 않는다.
pub fn create(root: &Path, theme: &ColorTheme) -> Result<String> {
    let id = (1..)
        .map(|n| format!("custom-{n:02}"))
        .find(|id| !file(root, id).exists())
        .unwrap_or_default();
    save(root, &id, theme)?;
    Ok(id)
}

/// 테마 파일을 지운다. 되살릴 수 없다.
pub fn remove(root: &Path, id: &str) -> Result<()> {
    std::fs::remove_file(file(root, id)).context("error.theme.save")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_written_as_hex() {
        assert_eq!(rgb("#3468c4"), Some([52, 104, 196]));
        assert_eq!(hex([52, 104, 196]), "#3468c4");
        assert!(rgb("3468c4").is_none() && rgb("#12345").is_none() && rgb("#gg0000").is_none());
        for theme in builtin()
            .into_iter()
            .map(|(_, t)| t)
            .chain([base(true), base(false)])
        {
            for color in [
                theme.accent,
                theme.panel,
                theme.window,
                theme.input,
                theme.button,
                theme.hover,
                theme.text,
                theme.strong,
                theme.border,
                theme.warning,
            ] {
                assert!(rgb(&color).is_some(), "{color}");
            }
        }
    }

    #[test]
    fn user_themes_are_created_listed_and_removed_without_loss() {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-theme-{tail:08x}"));
        let first = create(&root, &base(true)).unwrap();
        let second = create(&root, &base(false)).unwrap();
        assert_ne!(first, second);
        assert_eq!(user(&root).len(), 2);
        remove(&root, &first).unwrap();
        assert_eq!(user(&root).len(), 1);
        assert!(!file(&root, &first).exists());
        // 예전 방식으로 남은 파일은 목록을 읽을 때 함께 지워진다
        let old = folder(&root).join(format!("{first}.deleted1"));
        std::fs::write(&old, "{}").unwrap();
        assert_eq!(user(&root).len(), 1);
        assert!(!old.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
