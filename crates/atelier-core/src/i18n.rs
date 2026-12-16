//! 화면과 명령줄에 보이는 문구. 번역은 실사용 폴더의 `lang\언어.json`에 둔다.
//!
//! 한국어 원문(`lang\ko.json`)은 실행 파일에도 담는다. 외부 파일이 없거나 깨져도 화면이 비지 않고,
//! 다른 언어에 빠진 문구는 한국어로 보인다. 문장은 조각을 이어 붙이지 않고
//! `{count}` 같은 이름 붙은 자리를 가진 한 문장으로 적는다. 언어마다 어순이 다르기 때문이다.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::RwLock;

pub const SOURCE_LANGUAGE: &str = "ko";
/// 글자를 늘려 화면이 넘치는 곳과 빠진 키를 번역 전에 찾는 시험용 언어
pub const PSEUDO_LANGUAGE: &str = "qps";
const BUILTIN: &str = include_str!("../../../resources/lang/ko.json");

pub type Texts = BTreeMap<String, String>;

static CURRENT: RwLock<Option<Texts>> = RwLock::new(None);

pub fn builtin() -> Texts {
    serde_json::from_str(BUILTIN).expect("빌드에 담은 ko.json은 시험으로 확인한다")
}

fn read_file(root: &Path, language: &str) -> Result<Option<Texts>, String> {
    let safe = !language.is_empty()
        && language.len() <= 16
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    let path = crate::paths::resources(root)
        .join("lang")
        .join(format!("{language}.json"));
    if !safe || !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// 글자를 40%쯤 늘리고 양 끝을 표시한다. `{자리}` 이름은 그대로 둔다.
fn stretch(text: &str) -> String {
    let extra = "~".repeat(text.chars().count() * 2 / 5 + 1);
    format!("⟦{text} {extra}⟧")
}

/// 언어를 바꾼다. 읽지 못한 파일의 설명을 돌려준다. 깨진 파일은 고치거나 덮어쓰지 않는다.
pub fn load(root: &Path, language: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut texts = builtin();
    let pseudo = language == PSEUDO_LANGUAGE;
    let mut order = vec![SOURCE_LANGUAGE];
    if language != SOURCE_LANGUAGE && !pseudo {
        order.push(language);
    }
    for code in order {
        match read_file(root, code) {
            Ok(Some(found)) => texts.extend(found.into_iter().filter(|(_, v)| !v.is_empty())),
            Ok(None) => {}
            Err(problem) => problems.push(problem),
        }
    }
    if pseudo {
        for value in texts.values_mut() {
            *value = stretch(value);
        }
    }
    *CURRENT
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(texts);
    problems
}

/// 고를 수 있는 언어 (코드, 그 언어로 쓴 이름). 파일을 넣으면 다시 빌드하지 않아도 나타난다.
pub fn languages(root: &Path) -> Vec<(String, String)> {
    let mut found = vec![(
        SOURCE_LANGUAGE.to_owned(),
        builtin().remove("language.name").unwrap_or_default(),
    )];
    for entry in std::fs::read_dir(crate::paths::resources(root).join("lang"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let Some(code) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if code == SOURCE_LANGUAGE || path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        if let Ok(Some(texts)) = read_file(root, &code)
            && let Some(name) = texts.get("language.name")
        {
            found.push((code, name.clone()));
        }
    }
    found.sort();
    found
}

/// `{이름}` 자리를 한 번만 훑어 채운다. 넣은 값 안의 중괄호는 다시 바꾸지 않는다.
pub fn fill(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let replaced = tail.find('}').and_then(|end| {
            let name = &tail[1..end];
            args.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (v, end + 1))
        });
        match replaced {
            Some((value, used)) => {
                out.push_str(value);
                rest = &tail[used..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn lookup(texts: &Texts, key: &str, args: &[(&str, String)]) -> Option<String> {
    // 영어처럼 단수·복수가 다른 언어를 위해 `.one`과 `.other`를 먼저 찾는다
    if let Some((_, count)) = args.iter().find(|(k, _)| *k == "count") {
        let form = if count == "1" { "one" } else { "other" };
        if let Some(text) = texts.get(&format!("{key}.{form}")) {
            return Some(text.clone());
        }
    }
    texts.get(key).cloned()
}

/// 번역한 문장. 키가 없으면 키를 그대로 보여 주어 빠진 것이 눈에 띄게 한다.
pub fn text(key: &str, args: &[(&str, String)]) -> String {
    let guard = CURRENT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let found = match guard.as_ref() {
        Some(texts) => lookup(texts, key, args),
        None => {
            static FALLBACK: std::sync::OnceLock<Texts> = std::sync::OnceLock::new();
            lookup(FALLBACK.get_or_init(builtin), key, args)
        }
    };
    match found {
        Some(template) => fill(&template, args),
        None => key.to_owned(),
    }
}

/// 저장해 둔 경고처럼 키가 없을 수도 있는 문구.
pub fn has(key: &str) -> bool {
    let guard = CURRENT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.as_ref() {
        Some(texts) => texts.contains_key(key),
        None => builtin().contains_key(key),
    }
}

/// `t!("key")` 또는 `t!("key", count = 3, name = work.name)`
#[macro_export]
macro_rules! t {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::text($key, &[$((stringify!($name), $value.to_string())),*])
    };
}

/// 나중에 번역할 문구. 오류처럼 만든 곳과 보여 주는 곳이 다를 때 쓴다.
#[macro_export]
macro_rules! msg {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::Msg::new($key, vec![$((stringify!($name), $value.to_string())),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_named_places_once() {
        let args = [("name", "{count}".to_owned()), ("count", "2".to_owned())];
        assert_eq!(
            fill("{name} x{count} {missing} {", &args),
            "{count} x2 {missing} {"
        );
    }

    #[test]
    fn plural_forms_are_chosen_by_count() {
        let texts: Texts = [("k", "{count} items"), ("k.one", "{count} item")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .into();
        assert_eq!(
            lookup(&texts, "k", &[("count", "1".into())]).unwrap(),
            "{count} item"
        );
        assert_eq!(
            lookup(&texts, "k", &[("count", "3".into())]).unwrap(),
            "{count} items"
        );
    }

    #[test]
    fn stretched_text_keeps_places() {
        let out = stretch("결과 {count}장");
        assert!(out.contains("{count}") && out.chars().count() > 10);
    }
}
