//! 윈도우 알림에 적을 내용. 생성 스레드가 작품마다 언제 시작했고 몇 장을 얻었으며 왜 실패했는지 모아 두었다가,
//! 알림 소리와 같은 때(`sound::choose`)에 작품·테이크·장 수·걸린 시간·설정을 적은 알림을 만든다.

use crate::toast::Notice;
use atelier_core::config::{AnalysisBackend, Config};

use crate::engine_ui::engine_name;
use atelier_core::model::{ResultItem, Work};
use atelier_core::{history, results, sound, t};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 작품 하나에 보낸 일
#[derive(Debug, Default)]
pub struct Job {
    started: Option<Instant>,
    /// 업스케일만 보냈다
    upscale_only: Option<bool>,
    linked: Vec<String>,
    failures: Vec<String>,
    cancelled: bool,
}

/// 끝나기를 기다리는 작품들과, 끝났지만 아직 알리지 않은 작품들
#[derive(Debug, Default)]
pub struct Notes {
    jobs: BTreeMap<String, Job>,
    ended: Vec<(String, Job)>,
}

impl Notes {
    pub fn started(&mut self, work: &str, upscale: bool) {
        let job = self.jobs.entry(work.to_owned()).or_default();
        job.started.get_or_insert_with(Instant::now);
        job.upscale_only = Some(job.upscale_only.unwrap_or(true) && upscale);
        job.cancelled = false;
    }

    pub fn linked(&mut self, work: &str, ids: &[String]) {
        self.jobs
            .entry(work.to_owned())
            .or_default()
            .linked
            .extend_from_slice(ids);
    }

    pub fn failed(&mut self, work: &str, reason: &str) {
        self.jobs
            .entry(work.to_owned())
            .or_default()
            .failures
            .push(reason.to_owned());
    }

    pub fn cancelled(&mut self, work: &str) {
        self.jobs.entry(work.to_owned()).or_default().cancelled = true;
    }

    /// 작품 하나가 끝났다. 직접 취소한 일은 알리지 않는다
    pub fn finished(&mut self, work: &str) {
        if let Some(job) = self.jobs.remove(work)
            && !job.cancelled
        {
            self.ended.push((work.to_owned(), job));
        }
    }

    pub fn take_ended(&mut self) -> Vec<(String, Job)> {
        std::mem::take(&mut self.ended)
    }
}

/// `1분 12초`, `23초`
pub fn duration(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    if total >= 60 {
        t!(
            "notify.time.minutes",
            minutes = total / 60,
            seconds = total % 60
        )
    } else {
        t!("notify.time.seconds", seconds = total)
    }
}

/// 결과와 그 결과가 속한 테이크
fn find<'a>(work: &'a Work, id: &str) -> Option<(&'a ResultItem, &'a str)> {
    work.versions.iter().find_map(|v| {
        v.results
            .iter()
            .find(|r| r.id == id)
            .map(|r| (r, v.id.as_str()))
    })
}

fn take_number(version_id: &str) -> String {
    history::number_of(version_id).map_or_else(|| version_id.to_owned(), |n| n.to_string())
}

/// `ilustmix_v111 · 912×1152 · LoRA 3개`
fn settings_line(result: &ResultItem) -> Option<String> {
    let settings = &result.snapshot.as_ref()?.settings;
    let model = std::path::Path::new(&settings.model)
        .file_stem()
        .map_or_else(
            || settings.model.clone(),
            |s| s.to_string_lossy().into_owned(),
        );
    let (width, height) = (result.width, result.height);
    Some(if settings.loras.is_empty() {
        t!(
            "notify.settings",
            model = model,
            width = width,
            height = height
        )
    } else {
        t!(
            "notify.settings.loras",
            model = model,
            width = width,
            height = height,
            count = settings.loras.len()
        )
    })
}

/// 생성이 모두 끝났을 때의 알림. `load`는 작품을 읽는다
pub fn generation(
    kind: sound::Kind,
    ended: Vec<(String, Job)>,
    config: &Config,
    load: &dyn Fn(&str) -> Option<Work>,
) -> Option<Notice> {
    let started = ended.iter().filter_map(|(_, j)| j.started).min()?;
    let done: usize = ended.iter().map(|(_, j)| j.linked.len()).sum();
    let failures: Vec<&String> = ended.iter().flat_map(|(_, j)| &j.failures).collect();
    let upscale_only = ended.iter().all(|(_, j)| j.upscale_only == Some(true));
    // 마지막으로 얻은 그림이 알림의 그림이고, 누르면 그 테이크를 연다
    let (last_work, last_job) = ended
        .iter()
        .rev()
        .find(|(_, j)| !j.linked.is_empty())
        .or_else(|| ended.last())?;
    let work = load(last_work);
    let last = work
        .as_ref()
        .and_then(|w| last_job.linked.last().and_then(|id| find(w, id)));
    let target = if ended.len() > 1 {
        t!("notify.works", count = ended.len())
    } else {
        let name = work
            .as_ref()
            .map_or_else(|| last_work.clone(), |w| w.name.clone());
        match last {
            Some((_, version)) => t!("notify.target", name = name, take = take_number(version)),
            None => name,
        }
    };
    let title = match kind {
        sound::Kind::Done if failures.is_empty() && upscale_only => {
            t!("notify.upscale.done", target = target)
        }
        sound::Kind::Done if failures.is_empty() => t!("notify.generation.done", target = target),
        _ if done > 0 => t!("notify.generation.partial", target = target),
        _ => t!("notify.generation.failed", target = target),
    };
    let time = duration(started.elapsed());
    let mut lines = vec![if failures.is_empty() {
        t!("notify.count", done = done, time = time)
    } else {
        t!(
            "notify.count.failed",
            done = done,
            failed = failures.len(),
            time = time
        )
    }];
    // 실패가 있으면 그 까닭이, 없으면 설정이 둘째 줄이다
    match failures.first() {
        Some(reason) => lines.push(t!("notify.reason", reason = reason)),
        None => lines.extend(last.and_then(|(r, _)| settings_line(r))),
    }
    Some(Notice {
        title,
        lines,
        picture: last.map(|(r, _)| results::result_path(&config.output_root, r)),
        open: Some((
            last_work.clone(),
            last.map(|(_, version)| version.to_owned()),
        )),
    })
}

/// 생성 중에 그림이 붙을 때마다의 알림(「이미지 한 장마다」)
pub fn image(work_id: &str, ids: &[String], config: &Config, work: Option<Work>) -> Notice {
    let last = work
        .as_ref()
        .and_then(|w| ids.last().and_then(|id| find(w, id)));
    let name = work
        .as_ref()
        .map_or_else(|| work_id.to_owned(), |w| w.name.clone());
    let target = match last {
        Some((_, version)) => t!("notify.target", name = name, take = take_number(version)),
        None => name,
    };
    let numbers: Vec<&str> = ids.iter().map(|id| history::result_number(id)).collect();
    let mut lines = vec![t!("notify.image.number", number = numbers.join(", "))];
    lines.extend(last.and_then(|(r, _)| settings_line(r)));
    Notice {
        title: t!("notify.image", target = target),
        lines,
        picture: last.map(|(r, _)| results::result_path(&config.output_root, r)),
        open: Some((
            work_id.to_owned(),
            last.map(|(_, version)| version.to_owned()),
        )),
    }
}

/// 그림 분석이 끝났을 때의 알림. 그림은 분석한 원본이다
pub fn analysis(
    work: Option<Work>,
    work_id: &str,
    version_id: &str,
    outcome: Result<(), &str>,
    elapsed: Duration,
    config: &Config,
    source: PathBuf,
) -> Notice {
    let name = work.map_or_else(|| work_id.to_owned(), |w| w.name);
    let model = match config.analysis_backend {
        AnalysisBackend::Ollama => config.analysis_model.clone(),
        AnalysisBackend::Azure => config.azure_deployment.clone(),
        AnalysisBackend::Wd14 => config.tagger_model.clone(),
        AnalysisBackend::ChatGpt | AnalysisBackend::Claude | AnalysisBackend::Gemini => {
            engine_name(config.analysis_backend).to_owned()
        }
    };
    let mut lines = vec![t!(
        "notify.analysis.time",
        time = duration(elapsed),
        model = model
    )];
    let title = match outcome {
        Ok(()) => t!("notify.analysis.done", name = name),
        Err(reason) => {
            lines.push(t!("notify.reason", reason = reason));
            t!("notify.analysis.failed", name = name)
        }
    };
    Notice {
        title,
        lines,
        picture: Some(source),
        open: Some((work_id.to_owned(), Some(version_id.to_owned()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_work_is_not_reported_and_restart_clears_it() {
        let mut notes = Notes::default();
        notes.started("a", false);
        notes.cancelled("a");
        notes.finished("a");
        assert!(notes.take_ended().is_empty());
        notes.started("b", false);
        notes.cancelled("b");
        notes.started("b", false);
        notes.linked("b", &["r1".into()]);
        notes.finished("b");
        let ended = notes.take_ended();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].1.linked, vec!["r1".to_owned()]);
    }

    #[test]
    fn upscale_only_turns_off_once_a_generation_is_sent() {
        let mut notes = Notes::default();
        notes.started("a", true);
        notes.started("a", false);
        notes.finished("a");
        assert_eq!(notes.take_ended()[0].1.upscale_only, Some(false));
    }
}
