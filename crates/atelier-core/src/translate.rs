//! 생성할 때 한글·가나·한자로 쓴 프롬프트를 영어로 옮긴다. 정한 순서대로 엔진을 시도하고,
//! 옮긴 글은 저장해 같은 글이면 같은 번역을 다시 쓴다(시드가 같으면 그림도 같아야 한다).

use crate::cli_engine::Cli;
use crate::comfy::Local;
use crate::config::{AnalysisBackend, Config, TranslateSlot};
use crate::{Context, Result, fail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const INSTRUCTION: &str = "translate.txt";
/// 저장해 두는 번역의 수
const KEPT: usize = 500;
/// 외부 CLI 하나를 기다리는 시간. 넘으면 다음 엔진으로 간다
const CLI_LIMIT: Duration = Duration::from_secs(90);
/// Ollama는 처음에 모델을 올리는 시간이 길다
const LOCAL_LIMIT: Duration = Duration::from_secs(180);
/// 저장 파일을 여러 스레드가 함께 고치지 않게 한다
static STORE: Mutex<()> = Mutex::new(());

/// 쓸 수 있는 엔진(태그만 다는 WD14는 글을 옮기지 못한다)
const ENGINES: [AnalysisBackend; 5] = [
    AnalysisBackend::Gemini,
    AnalysisBackend::ChatGpt,
    AnalysisBackend::Azure,
    AnalysisBackend::Ollama,
    AnalysisBackend::Claude,
];

/// 화면과 번역이 쓰는 순서. 정한 적이 없으면 분석 엔진이 맨 앞이고 Claude가 맨 뒤다
pub fn order(config: &Config) -> Vec<TranslateSlot> {
    let mut list: Vec<TranslateSlot> = Vec::new();
    let mut push = |engine: AnalysisBackend, on: bool| {
        if ENGINES.contains(&engine) && !list.iter().any(|s| s.engine == engine) {
            list.push(TranslateSlot { engine, on });
        }
    };
    for slot in &config.translate_engines {
        push(slot.engine, slot.on);
    }
    if config.translate_engines.is_empty() && config.analysis_backend != AnalysisBackend::Claude {
        push(config.analysis_backend, true);
    }
    for engine in ENGINES {
        // Claude는 무료 할당량이 없어 켜지 않은 채 둔다
        push(engine, engine != AnalysisBackend::Claude);
    }
    list
}

fn foreign(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{3040}'..='\u{30ff}' | '\u{3130}'..='\u{318f}'
        | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}')
}

/// 따옴표 안에 적은 글(그림에 그대로 넣을 글)
fn quoted(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (open, close) in [
        ('"', '"'),
        ('\'', '\''),
        ('“', '”'),
        ('‘', '’'),
        ('「', '」'),
    ] {
        let mut rest = text;
        while let Some(start) = rest.find(open) {
            let after = &rest[start + open.len_utf8()..];
            let Some(end) = after.find(close) else { break };
            if after[..end].chars().any(foreign) {
                found.push(after[..end].to_owned());
            }
            rest = &after[end + close.len_utf8()..];
        }
    }
    found
}

/// 옮길 글이 있는가. 따옴표 안의 글만 있으면 옮기지 않는다
pub fn needed(text: &str) -> bool {
    let mut rest = text.to_owned();
    for keep in quoted(text) {
        rest = rest.replace(&keep, "");
    }
    rest.chars().any(foreign)
}

/// 답을 번역으로 받아들일 수 있는가. 옮기지 않았거나 거절한 답은 실패다
fn accept(source: &str, raw: &str) -> Option<String> {
    let object = crate::analysis::parse_object(raw)?;
    let text = object.get("translation")?.as_str()?.trim();
    let mut rest = text.to_owned();
    for keep in quoted(source) {
        rest = rest.replace(&keep, "");
    }
    let start = text.to_lowercase();
    let refused = ["i can't", "i cannot", "i'm sorry", "i am sorry", "i won't"]
        .iter()
        .any(|word| start.starts_with(word));
    (!text.is_empty() && !refused && !rest.chars().any(foreign)).then(|| text.to_owned())
}

fn store_path(root: &Path) -> PathBuf {
    root.join("data").join("translations.json")
}

fn stored(root: &Path) -> BTreeMap<String, String> {
    std::fs::read(store_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// 저장해 둔 번역
pub fn cached(root: &Path, text: &str) -> Option<String> {
    stored(root).remove(text)
}

fn keep(root: &Path, source: &str, english: &str) -> Result<()> {
    let _guard = STORE.lock();
    let mut all = stored(root);
    if all.len() >= KEPT {
        all.clear();
    }
    all.insert(source.to_owned(), english.to_owned());
    let data = serde_json::to_vec_pretty(&all).context("error.translate.failed")?;
    crate::util::atomic_write(&store_path(root), &data)
}

fn schema() -> Value {
    json!({"type": "object", "properties": {"translation": {"type": "string"}},
        "required": ["translation"]})
}

fn ask(config: &Config, engine: AnalysisBackend, instruction: &str, text: &str) -> Result<String> {
    let prompt = format!("{instruction}\n\n{text}");
    match engine {
        AnalysisBackend::Ollama => {
            // 꺼져 있으면 켠다. 켠 프로세스는 분석 때와 같이 그대로 둔다
            let _ = crate::ollama::ensure(config)?;
            let client = Local::new(&config.ollama_url)?.with_timeout(LOCAL_LIMIT);
            let body = json!({"model": config.translate_model, "stream": false, "think": false,
                "keep_alive": "1m", "format": schema(), "options": {"temperature": 0.0},
                "messages": [{"role": "system", "content": instruction},
                    {"role": "user", "content": text}]});
            let reply = client.post("/api/chat", &body)?;
            match reply["message"]["content"].as_str() {
                Some(text) => Ok(text.to_owned()),
                None => fail("error.translate.failed"),
            }
        }
        AnalysisBackend::Azure => {
            crate::azure::chat(config, &prompt, None, &crate::azure::strict(&schema()))
        }
        _ => {
            let Some(cli) = Cli::of(engine) else {
                return fail("error.translate.failed");
            };
            let schema = crate::azure::strict(&schema());
            crate::cli_engine::chat(
                cli,
                config,
                &prompt,
                None,
                &schema,
                "",
                instruction,
                CLI_LIMIT,
            )
            .map(|reply| reply.text)
        }
    }
}

/// 엔진 하나가 번역하지 못한 까닭을 화면에 보일 짧은 말의 키로 가른다. 답을 받고도 못 쓰면 `None`을 준다
fn reason(error: Option<&crate::Error>) -> &'static str {
    let Some(error) = error else {
        return "error.translate.reason.refused";
    };
    let detail = error.detail.as_deref().unwrap_or_default().to_lowercase();
    let limited = ["rate limit", "rate_limit", "usage limit", "quota", "429"]
        .iter()
        .any(|word| detail.contains(word));
    match error.msg.key {
        "error.cli.login" => "error.translate.reason.login",
        "error.ollama.no_exe" => "error.translate.reason.missing",
        "error.azure.key" | "error.azure.deployment" => "error.translate.reason.settings",
        "error.azure.filtered" | "error.azure.declined" => "error.translate.reason.refused",
        "error.cli.timeout" | "error.ollama.timeout" => "error.translate.reason.timeout",
        "error.azure.connect" | "error.ollama.off" | "error.ollama.start" => {
            "error.translate.reason.connect"
        }
        "error.azure.busy" => "error.translate.reason.limit",
        _ if limited => "error.translate.reason.limit",
        _ => "error.translate.reason.unknown",
    }
}

/// 설치하거나 연결한 적이 있는 엔진인가. 아닌 것은 화면에서도 흐리게 두므로 실패를 알리지 않고 넘긴다
fn set_up(error: &crate::Error) -> bool {
    ![
        "error.cli.missing",
        "error.azure.no_key",
        "error.azure.endpoint",
    ]
    .iter()
    .any(|key| error.is(key))
}

/// 켠 엔진을 순서대로 시도해 영어 글과 옮긴 엔진을 돌려준다.
/// 실패한 엔진은 까닭의 키와 함께 `failed`로 바로 알린다.
pub fn run(
    root: &Path,
    config: &Config,
    text: &str,
    failed: &mut dyn FnMut(AnalysisBackend, &'static str),
) -> Result<(String, AnalysisBackend)> {
    let (instruction, _) = crate::analysis::read_instruction(root, INSTRUCTION)?;
    let mut last = None;
    for slot in order(config).into_iter().filter(|s| s.on) {
        match ask(config, slot.engine, &instruction, text) {
            Ok(raw) => {
                if let Some(english) = accept(text, &raw) {
                    return Ok((english, slot.engine));
                }
                failed(slot.engine, reason(None));
                last = Some(raw.chars().take(200).collect());
            }
            Err(error) => {
                if set_up(&error) {
                    failed(slot.engine, reason(Some(&error)));
                }
                last = Some(error.to_string());
            }
        }
    }
    Err(crate::Error {
        msg: "error.translate.failed".into(),
        detail: last,
    })
}

/// 보낼 글. 옮길 것이 없으면 그대로, 저장한 번역이 있으면 그것을 쓴다
pub fn english(
    root: &Path,
    config: &Config,
    text: &str,
    failed: &mut dyn FnMut(AnalysisBackend, &'static str),
) -> Result<String> {
    if !config.translate || !needed(text) {
        return Ok(text.to_owned());
    }
    if let Some(found) = cached(root, text) {
        return Ok(found);
    }
    let (translated, _) = run(root, config, text, failed)?;
    keep(root, text, &translated)?;
    Ok(translated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_foreign_text_outside_quotes_needs_translation() {
        assert!(!needed("1girl, (red eyes:1.2), neon sign"));
        assert!(!needed("a sign that says \"서울\""));
        assert!(needed("1girl, 은색 긴 머리"));
    }

    #[test]
    fn untranslated_and_refused_answers_are_rejected() {
        let ok = r#"{"translation":"a sign that says \"서울\""}"#;
        assert!(accept("\"서울\"이라고 적힌 간판", ok).is_some());
        assert!(accept("소녀", r#"{"translation":"소녀"}"#).is_none());
        assert!(accept("소녀", r#"{"translation":"I'm sorry, I can't."}"#).is_none());
        assert!(accept("소녀", "girl").is_none());
    }

    #[test]
    fn claude_is_tried_last_and_the_analysis_engine_first() {
        let mut config = Config {
            analysis_backend: AnalysisBackend::ChatGpt,
            ..Config::default()
        };
        let list = order(&config);
        assert_eq!(list[0].engine, AnalysisBackend::ChatGpt);
        let last = list.last().map(|s| (s.engine, s.on));
        assert_eq!(last, Some((AnalysisBackend::Claude, false)));
        config.translate_engines = vec![TranslateSlot {
            engine: AnalysisBackend::Ollama,
            on: false,
        }];
        let list = order(&config);
        assert_eq!(
            (list[0].engine, list[0].on),
            (AnalysisBackend::Ollama, false)
        );
        assert_eq!(list.len(), ENGINES.len());
    }

    /// 실제 엔진을 불러 속도와 답을 본다. `TRANSLATE_ROOT`에 프로그램 폴더를 준다
    #[test]
    #[ignore]
    fn live_engines() {
        let root = PathBuf::from(std::env::var("TRANSLATE_ROOT").expect("TRANSLATE_ROOT"));
        let config = Config::load(&root).expect("config");
        let (instruction, _) = crate::analysis::read_instruction(&root, INSTRUCTION).expect("txt");
        let cases = [
            "비 오는 저녁, 빨간 우산을 쓴 단발머리 소녀가 네온 간판이 비치는 골목에 서 있다. 낮은 시점, 얕은 심도.",
            "1girl, 은색 긴 머리, (붉은 눈:1.2), 고딕 드레스, 달빛, masterpiece, 역광",
            "한복을 입은 여인이 툇마루에 앉아 부채로 턱을 살짝 가리고 있다. 뒤에는 반쯤 열린 창호지 문, 마당에는 매화나무.",
        ];
        let engines = [
            AnalysisBackend::Gemini,
            AnalysisBackend::ChatGpt,
            AnalysisBackend::Azure,
        ];
        for engine in engines {
            for case in cases {
                let at = std::time::Instant::now();
                let out = ask(&config, engine, &instruction, case);
                let secs = at.elapsed().as_secs_f32();
                match out {
                    Ok(raw) => println!("[{engine:?} {secs:.1}s] {:?}", accept(case, &raw)),
                    Err(error) => println!("[{engine:?} {secs:.1}s] ERR {error}"),
                }
            }
        }
    }
}
