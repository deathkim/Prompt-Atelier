//! 소스와 번역 파일이 어긋나지 않는지 확인한다.

use crate::i18n::builtin;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 만들어서 쓰는 키. 소스에 글자 그대로 나오지 않는다.
const BUILT_AT_RUN_TIME: [&str; 6] = [
    "preset.",
    "warning.",
    "change.",
    "language.name",
    "upscale.name.",
    "catalog.",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

/// 시험 코드를 뺀 소스 파일
fn sources() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for part in ["atelier-core", "atelier-cli", "atelier-gui"] {
        for entry in std::fs::read_dir(repo().join("crates").join(part).join("src")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".rs")
                || ["tests.rs", "delete_tests.rs", "tour.rs", "i18n_scan.rs"]
                    .contains(&name.as_str())
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap().to_owned();
            found.push((format!("{part}/{name}"), code));
        }
    }
    found
}

/// 주석과 글자 상수를 건너뛰고 문자열 상수를 (줄 번호, 내용)으로 뽑는다.
fn literals(code: &str) -> Vec<(usize, String)> {
    let chars: Vec<char> = code.chars().collect();
    let (mut at, mut line, mut found) = (0, 1, Vec::new());
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if c == '\n' {
            line += 1;
            at += 1;
        } else if c == '/' && next == Some('/') {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if c == '\'' {
            // 글자 상수 'x', '\n', '"'. 수명 표시(`'a`)는 그냥 지나간다
            if next == Some('\\') {
                at += 3;
                while at < chars.len() && chars[at] != '\'' {
                    at += 1;
                }
                at += 1;
            } else if chars.get(at + 2) == Some(&'\'') {
                at += 3;
            } else {
                at += 1;
            }
        } else if c == 'r'
            && (next == Some('"') || next == Some('#'))
            && (at == 0 || !chars[at - 1].is_alphanumeric())
        {
            let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
            if chars.get(at + 1 + hashes) != Some(&'"') {
                at += 1;
                continue;
            }
            let mut end = at + 2 + hashes;
            let mut text = String::new();
            while end < chars.len()
                && !(chars[end] == '"' && (0..hashes).all(|i| chars.get(end + 1 + i) == Some(&'#')))
            {
                text.push(chars[end]);
                end += 1;
            }
            found.push((line, text));
            at = end + 1 + hashes;
        } else if c == '"' {
            let start = line;
            let mut text = String::new();
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                if chars[at] == '\\' {
                    text.push(chars[at]);
                    at += 1;
                }
                if chars[at] == '\n' {
                    line += 1;
                }
                text.push(chars[at]);
                at += 1;
            }
            at += 1;
            found.push((start, text));
        } else {
            at += 1;
        }
    }
    found
}

fn looks_like_key(text: &str) -> bool {
    let files = [
        ".json",
        ".jpg",
        ".png",
        ".jpeg",
        ".txt",
        ".exe",
        ".tmp",
        ".ttf",
        ".safetensors",
    ];
    text.contains('.')
        && !files.iter().any(|e| text.ends_with(e))
        && text.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

fn places(text: &str) -> BTreeSet<String> {
    text.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name.to_owned())
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .collect()
}

#[test]
fn no_korean_text_is_written_in_the_source() {
    let mut left = Vec::new();
    for (name, code) in sources() {
        let lines: Vec<&str> = code.lines().collect();
        for (line, text) in literals(&code) {
            let korean = text.chars().any(|c| ('가'..='힣').contains(&c));
            // `.expect("…")`는 일어나면 안 되는 일의 설명이라 번역하지 않는다
            if korean && !lines[line - 1].contains(".expect(") {
                left.push(format!("{name}:{line} {text}"));
            }
        }
    }
    assert!(
        left.is_empty(),
        "번역 키로 옮기지 않은 문구:\n{}",
        left.join("\n")
    );
}

#[test]
fn every_used_key_exists_and_every_key_is_used() {
    let ko = builtin();
    let groups: BTreeSet<&str> = ko.keys().filter_map(|k| k.split('.').next()).collect();
    let mut used = BTreeSet::new();
    let mut missing = Vec::new();
    for (name, code) in sources() {
        for (line, text) in literals(&code) {
            if ko.contains_key(&text) || ko.contains_key(&format!("{text}.other")) {
                used.insert(text);
            } else if looks_like_key(&text) && groups.contains(text.split('.').next().unwrap()) {
                missing.push(format!("{name}:{line} {text}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "ko.json에 없는 키:\n{}",
        missing.join("\n")
    );
    let unused: Vec<&String> = ko
        .keys()
        .filter(|k| !BUILT_AT_RUN_TIME.iter().any(|p| k.starts_with(p)))
        .filter(|k| !used.contains(k.trim_end_matches(".one").trim_end_matches(".other")))
        .collect();
    assert!(unused.is_empty(), "쓰지 않는 키: {unused:?}");
}

#[test]
fn translations_use_the_same_places_as_korean() {
    let ko = builtin();
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(repo().join("resources").join("lang")).unwrap() {
        let path = entry.unwrap().path();
        let texts: BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (key, text) in &texts {
            let base = ko
                .get(key)
                .or_else(|| ko.get(key.trim_end_matches(".one").trim_end_matches(".other")));
            match base {
                Some(source) if places(source) == places(text) => {}
                // 기본 스타일 프리셋의 한국어 이름은 `styles/builtin/presets.json`에 있다
                None if key.starts_with("style.preset.") => {}
                _ => wrong.push(format!("{}: {key}", path.display())),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "자리 이름이 다르거나 없는 키:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn translations_have_every_text() {
    let ko = builtin();
    for entry in std::fs::read_dir(repo().join("resources").join("lang")).unwrap() {
        let path = entry.unwrap().path();
        let texts: BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let missing: Vec<&String> = ko.keys().filter(|key| !texts.contains_key(*key)).collect();
        assert!(
            missing.is_empty(),
            "{}에 없는 키: {missing:?}",
            path.display()
        );
    }
}
