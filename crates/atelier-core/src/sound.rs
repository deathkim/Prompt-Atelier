//! 생성과 분석이 끝났을 때의 알림 소리. Windows에 들어 있는 소리만 쓰고 음량은 Windows를 따른다.
//!
//! 창이 숨겨져 있어도 울려야 해서, 화면이 아니라 일을 맡은 뒤쪽 스레드에서 부른다.

use crate::config::{Config, SoundWhen};
use crate::{Result, fail, msg};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Done,
    Failed,
}

/// 알릴 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// 생성 중에 이미지가 추가됨
    ImageAdded,
    /// 요청이 모두 끝남. `succeeded`는 얻은 결과 수
    Finished { succeeded: usize, failed: bool },
}

#[derive(Debug, Clone, Copy, Default)]
struct Tally {
    succeeded: usize,
    failed: bool,
    cancelled: bool,
}

/// 여러 작품의 생성이 겹쳐도 마지막 것이 끝날 때 한 번만 알리도록 결과를 모은다.
#[derive(Debug, Default)]
pub struct Tracker {
    works: BTreeMap<String, Tally>,
    total: Tally,
}

impl Tracker {
    fn of(&mut self, work: &str) -> &mut Tally {
        self.works.entry(work.to_owned()).or_default()
    }

    pub fn started(&mut self, work: &str) {
        self.of(work).cancelled = false;
    }

    pub fn linked(&mut self, work: &str, count: usize) {
        self.of(work).succeeded += count;
    }

    pub fn failed(&mut self, work: &str) {
        self.of(work).failed = true;
    }

    pub fn cancelled(&mut self, work: &str) {
        self.of(work).cancelled = true;
    }

    /// 작품 하나가 끝났다. `idle`은 지켜보는 일이 더 없다는 뜻이며 이때만 알릴 일을 돌려준다.
    pub fn finished(&mut self, work: &str, idle: bool) -> Option<Moment> {
        let tally = self.works.remove(work).unwrap_or_default();
        if !tally.cancelled {
            self.total.succeeded += tally.succeeded;
            self.total.failed |= tally.failed;
        }
        if !idle {
            return None;
        }
        let total = std::mem::take(&mut self.total);
        Some(Moment::Finished {
            succeeded: total.succeeded,
            failed: total.failed,
        })
    }
}

/// 직접 취소한 일에는 부르지 않는다.
pub fn choose(when: SoundWhen, moment: Moment) -> Option<Kind> {
    match (when, moment) {
        (SoundWhen::EachImage, Moment::ImageAdded) => Some(Kind::Done),
        // 한 장마다 알리는 방식에서 실패는 화면으로만 알린다
        (SoundWhen::EachImage, Moment::Finished { .. }) | (_, Moment::ImageAdded) => None,
        (SoundWhen::AllDone, Moment::Finished { failed: true, .. }) => Some(Kind::Failed),
        (SoundWhen::SuccessOnly, Moment::Finished { failed: true, .. }) => None,
        (_, Moment::Finished { succeeded, .. }) => (succeeded > 0).then_some(Kind::Done),
    }
}

/// 분석은 결과가 하나라 '한 장마다'도 끝났을 때 한 번이다.
pub fn choose_for_analysis(when: SoundWhen, succeeded: bool) -> Option<Kind> {
    let when = if when == SoundWhen::EachImage {
        SoundWhen::AllDone
    } else {
        when
    };
    choose(
        when,
        Moment::Finished {
            succeeded: usize::from(succeeded),
            failed: !succeeded,
        },
    )
}

pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Media")
}

/// 고를 수 있는 소리 파일 이름
pub fn list() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_lowercase().ends_with(".wav"))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

fn file_of(name: &str) -> Option<PathBuf> {
    // 설정 파일에 다른 경로를 적어도 Windows 소리 폴더 밖은 읽지 않는다
    let plain = Path::new(name).file_name().is_some_and(|n| n == name);
    let path = folder().join(name);
    (plain && path.is_file()).then_some(path)
}

pub fn play_file(name: &str) -> Result<()> {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    let Some(path) = file_of(name) else {
        return fail(msg!("error.sound.missing", name = name));
    };
    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: 널로 끝나는 문자열을 넘기며, 비동기 재생은 파일 이름만 쓴다.
    let played = unsafe {
        PlaySoundW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if played != 0 {
        Ok(())
    } else {
        fail(msg!("error.sound.play", name = name))
    }
}

pub fn play(config: &Config, kind: Kind) -> Result<()> {
    play_file(match kind {
        Kind::Done => &config.sound_done,
        Kind::Failed => &config.sound_failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_timing_option_chooses_when_to_ring() {
        let finished = |succeeded, failed| Moment::Finished { succeeded, failed };
        let all = SoundWhen::AllDone;
        assert_eq!(choose(all, Moment::ImageAdded), None);
        assert_eq!(choose(all, finished(3, false)), Some(Kind::Done));
        assert_eq!(choose(all, finished(2, true)), Some(Kind::Failed));
        assert_eq!(
            choose(all, finished(0, false)),
            None,
            "한 일이 없으면 조용히"
        );
        assert_eq!(choose(SoundWhen::SuccessOnly, finished(2, true)), None);
        assert_eq!(
            choose(SoundWhen::SuccessOnly, finished(1, false)),
            Some(Kind::Done)
        );
        assert_eq!(
            choose(SoundWhen::EachImage, Moment::ImageAdded),
            Some(Kind::Done)
        );
        assert_eq!(choose(SoundWhen::EachImage, finished(3, true)), None);
        assert_eq!(
            choose_for_analysis(SoundWhen::EachImage, false),
            Some(Kind::Failed)
        );
        assert_eq!(choose_for_analysis(SoundWhen::SuccessOnly, false), None);
    }

    #[test]
    fn rings_once_after_the_last_work_and_ignores_cancelled_work() {
        let mut tracker = Tracker::default();
        tracker.linked("a", 2);
        tracker.failed("b");
        tracker.cancelled("b");
        assert_eq!(tracker.finished("b", false), None);
        assert_eq!(
            tracker.finished("a", true),
            Some(Moment::Finished {
                succeeded: 2,
                failed: false
            })
        );
        // 직접 취소한 것만 남았으면 울릴 것이 없다
        tracker.linked("c", 1);
        tracker.cancelled("c");
        let moment = tracker.finished("c", true).unwrap();
        assert_eq!(choose(SoundWhen::AllDone, moment), None);
        // 취소한 작품을 다시 생성하면 알린다
        tracker.cancelled("c");
        tracker.started("c");
        tracker.failed("c");
        assert_eq!(
            tracker.finished("c", true),
            Some(Moment::Finished {
                succeeded: 0,
                failed: true
            })
        );
    }

    #[test]
    fn only_windows_media_files_can_be_played() {
        assert!(file_of(r"..\..\secret.wav").is_none());
        assert!(file_of(r"C:\Windows\Media\ding.wav").is_none());
        assert!(!list().is_empty());
        let defaults = Config::default();
        assert!(
            file_of(&defaults.sound_done).is_some() && file_of(&defaults.sound_failed).is_some()
        );
    }
}
