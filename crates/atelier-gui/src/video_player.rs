//! 영상 재생. 끝없이 되풀이하고, 소리는 기본으로 꺼져 있다(켠 영상만 `atelier_core::video_sound`로 낸다).
//! 장면은 뒤 스레드가 Windows 내장 해독기(`atelier_core::video`)로 풀어 보내고, 화면은 제 시각이 된 장면만 텍스처에 올린다.
//! 성인용 막 아래에서도 흐린 장면으로 계속 재생해, 막을 걷으면 같은 순간의 또렷한 장면으로 이어진다.

use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};

/// 재생하는 장면의 긴 변
const PLAY_SIDE: u32 = 1280;
/// 미리 풀어 두는 장면 수. 많으면 메모리만 쓴다
const AHEAD: usize = 2;

struct Frame {
    sharp: egui::ColorImage,
    blurred: egui::ColorImage,
    /// 처음 재생한 때부터의 초. 되풀이해도 계속 늘어난다
    at: f64,
    /// 영상 안의 시각(초). 소리를 켤 때 여기서부터 낸다
    stamp: f64,
}

/// 소리를 내는 스레드. 놓으면 멈춘다
struct Voice(Arc<AtomicBool>);

impl Voice {
    fn start(path: &Path, from: f64) -> Voice {
        let stop = Arc::new(AtomicBool::new(false));
        let (path, flag) = (path.to_path_buf(), stop.clone());
        std::thread::spawn(move || atelier_core::video_sound::play(&path, from, &flag));
        Voice(stop)
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct Player {
    frames: Receiver<Frame>,
    /// 받았지만 아직 시각이 되지 않은 장면
    waiting: Option<Frame>,
    sharp: Option<egui::TextureHandle>,
    blurred: Option<egui::TextureHandle>,
    /// 화면 시각 - 영상 시각. 첫 장면을 올릴 때 정한다
    offset: Option<f64>,
    /// 해독기가 끝났거나 열지 못했다
    ended: bool,
    /// 지금 보이는 장면의 영상 안 시각
    position: f64,
    voice: Option<Voice>,
}

fn to_color(picture: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [picture.width() as usize, picture.height() as usize],
        picture.as_raw(),
    )
}

/// 뒤 스레드. 받는 쪽이 사라지면(재생을 그만두면) 다음 장면을 보내다 멈춘다
fn decode(path: PathBuf, send: SyncSender<Frame>, ctx: egui::Context) {
    let Some(mut reader) = atelier_core::video::Reader::open(&path, PLAY_SIDE) else {
        return;
    };
    let (mut base, mut last, mut step) = (0.0, 0.0, 1.0 / 30.0);
    loop {
        match reader.next_frame() {
            Some((picture, stamp)) => {
                if stamp > last {
                    step = stamp - last;
                }
                last = stamp;
                let frame = Frame {
                    blurred: to_color(&crate::images::veil_blur(&picture)),
                    sharp: to_color(&picture),
                    at: base + stamp,
                    stamp,
                };
                if send.send(frame).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            // 끝에 닿으면 마지막 장면의 길이만큼 뒤에 처음 장면을 잇는다
            None if reader.rewind() => {
                base += last + step;
                last = 0.0;
            }
            None => return,
        }
    }
}

impl Player {
    fn start(ctx: &egui::Context, path: &Path) -> Player {
        let (send, frames) = sync_channel(AHEAD);
        let (path, ctx) = (path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || decode(path, send, ctx));
        Player {
            frames,
            waiting: None,
            sharp: None,
            blurred: None,
            offset: None,
            ended: false,
            position: 0.0,
            voice: None,
        }
    }

    /// 제 시각이 된 장면을 올린다. 다음 장면까지 남은 초를 돌려준다
    fn advance(&mut self, ctx: &egui::Context, name: &str) -> Option<f64> {
        let now = ctx.input(|i| i.time);
        loop {
            if self.waiting.is_none() {
                match self.frames.try_recv() {
                    Ok(frame) => self.waiting = Some(frame),
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => {
                        self.ended = true;
                        return None;
                    }
                }
            }
            let frame = self.waiting.as_ref().expect("방금 받은 장면");
            let offset = *self.offset.get_or_insert(now - frame.at);
            let due = frame.at + offset - now;
            if due > 0.0 {
                return Some(due);
            }
            let frame = self.waiting.take().expect("방금 받은 장면");
            self.position = frame.stamp;
            for (slot, image, kind) in [
                (&mut self.sharp, frame.sharp, "sharp"),
                (&mut self.blurred, frame.blurred, "blurred"),
            ] {
                match slot {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        *slot = Some(ctx.load_texture(
                            format!("{name}@video_{kind}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
            // 해독이 늦어 밀렸으면 기다리지 않고 따라잡는다
        }
    }

    /// 지금 보일 장면. 아직 첫 장면이 오지 않았으면 `None`(부르는 쪽은 첫 장면 그림을 보인다)
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        blurred: bool,
    ) -> Option<&egui::TextureHandle> {
        match self.advance(ctx, name) {
            Some(due) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(due)),
            None if !self.ended => ctx.request_repaint(),
            None => {}
        }
        if blurred {
            self.blurred.as_ref()
        } else {
            self.sharp.as_ref()
        }
    }
}

/// 그리는 동안만 재생기를 둔다. 한 화면 동안 그리지 않은 영상은 재생을 그만둔다(소리도 함께 멈춘다)
#[derive(Default)]
pub struct Players {
    playing: HashMap<PathBuf, (Player, u64)>,
    /// 소리를 켠 영상. 이번 실행 동안만 기억한다
    audible: HashSet<PathBuf>,
    /// 소리 흐름이 있는지. 뒤 스레드가 알아 오기 전에는 없다
    sound: Arc<Mutex<HashMap<PathBuf, bool>>>,
    probing: HashSet<PathBuf>,
}

impl Players {
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        blurred: bool,
        frame: u64,
    ) -> Option<&egui::TextureHandle> {
        let entry = self
            .playing
            .entry(path.to_path_buf())
            .or_insert_with(|| (Player::start(ctx, path), frame));
        entry.1 = frame;
        let player = &mut entry.0;
        // 켠 소리는 첫 장면이 보인 뒤 지금 장면의 시각부터 낸다
        match (self.audible.contains(path), player.voice.is_some()) {
            (true, false) if player.offset.is_some() => {
                player.voice = Some(Voice::start(path, player.position));
            }
            (false, true) => player.voice = None,
            _ => {}
        }
        player.texture(ctx, &path.display().to_string(), blurred)
    }

    /// 소리 흐름이 있는 영상인가. 처음 물으면 뒤에서 알아 오고, 그동안은 `false`
    pub fn has_sound(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        if let Some(known) = self.sound.lock().ok().and_then(|s| s.get(path).copied()) {
            return known;
        }
        if self.probing.insert(path.to_path_buf()) {
            let (sound, path, ctx) = (self.sound.clone(), path.to_path_buf(), ctx.clone());
            std::thread::spawn(move || {
                let found = atelier_core::video_sound::has_audio(&path);
                if let Ok(mut sound) = sound.lock() {
                    sound.insert(path, found);
                }
                ctx.request_repaint();
            });
        }
        false
    }

    pub fn audible(&self, path: &Path) -> bool {
        self.audible.contains(path)
    }

    pub fn toggle_sound(&mut self, path: &Path) {
        if !self.audible.remove(path) {
            self.audible.insert(path.to_path_buf());
        }
    }

    pub fn forget_unused(&mut self, frame: u64) {
        self.playing.retain(|_, (_, used)| *used + 2 >= frame);
    }
}
