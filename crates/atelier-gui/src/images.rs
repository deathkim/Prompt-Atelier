//! 그림을 뒤에서 읽어 화면용 텍스처로 보관한다.

use atelier_core::t;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

const KEEP: usize = 160;
/// 안 보이는 그림까지 합해 쓸 그래픽 메모리(바이트). 큰 그림은 한 장이 16MB라서, 많이 넘겨 보면 ComfyUI가 쓸 메모리를 빼앗는다
const KEEP_BYTES: usize = 256 * 1024 * 1024;
/// 못 읽은 그림을 처음 다시 읽기까지의 초
const RETRY: f64 = 2.0;
pub const THUMB: u32 = 320;
pub const LARGE: u32 = 2048;
/// 창 바탕에 깔 흐린 그림. 이 값으로 읽으면 작게 줄여 흐린다
pub const BACKDROP: u32 = 97;
/// 흐린 그림(`thumbs::BLUR`로 읽은 것)을 원래 비율로 다시 키우는 긴 변
const BLUR_SHOWN: u32 = 256;

type Key = (PathBuf, u32);

enum Slot {
    Loading,
    Ready(egui::TextureHandle, f64),
    /// 못 읽었다. (다시 해 볼 시각, 그다음까지 기다릴 초). 다른 프로그램이 잠깐 잡고 있던 것일 수 있다
    Failed(f64, f64),
}

impl Slot {
    fn bytes(&self) -> usize {
        match self {
            Slot::Ready(texture, _) => texture.size()[0] * texture.size()[1] * 4,
            Slot::Loading | Slot::Failed(..) => 0,
        }
    }
}

pub enum Picture<'a> {
    Ready(&'a egui::TextureHandle),
    Loading,
    Failed,
}

pub struct Cache {
    slots: HashMap<Key, (Slot, u64)>,
    frame: u64,
    now: f64,
    refreshed: HashSet<Key>,
    ask: Sender<Key>,
    done: Receiver<(Key, Option<egui::ColorImage>)>,
    /// 성인용으로 표시한 그림 파일(원본과 썸네일)과 그 그림의 열쇠(작품/결과)
    pub adult: HashMap<PathBuf, String>,
    /// 이번 실행에서 눈 알약으로 걷어 본 그림의 열쇠
    pub revealed: HashSet<String>,
    /// 지금 재생하는 영상
    players: crate::video_player::Players,
    /// 파일 머리에서 읽은 그림 크기. 다 읽기 전에도 그림이 설 자리를 안다(영상은 `None`)
    sizes: HashMap<PathBuf, Option<egui::Vec2>>,
    /// 바탕으로 깐 그림의 성긴 색 지도. 그 위의 글자색을 고를 때 본다
    tones: HashMap<PathBuf, Tone>,
}

/// 색 지도의 한 변
const TONES: usize = 16;

struct Tone {
    size: egui::Vec2,
    cells: Vec<[f32; 3]>,
}

fn tone(image: &egui::ColorImage) -> Tone {
    let [width, height] = image.size;
    let mut cells = vec![[0.0_f32; 3]; TONES * TONES];
    let mut counts = vec![0.0_f32; TONES * TONES];
    for y in 0..height {
        for x in 0..width {
            let at = y * TONES / height * TONES + x * TONES / width;
            let color = image.pixels[y * width + x];
            for (sum, part) in cells[at].iter_mut().zip([color.r(), color.g(), color.b()]) {
                *sum += f32::from(part) / 255.0;
            }
            counts[at] += 1.0;
        }
    }
    for (cell, count) in cells.iter_mut().zip(counts) {
        cell.iter_mut().for_each(|c| *c /= f32::max(count, 1.0));
    }
    Tone {
        size: egui::vec2(width as f32, height as f32),
        cells,
    }
}

/// `rect` 안에 비율을 지켜 가운데 놓은 칸. 크기를 모르면 `rect` 그대로
pub fn fit(rect: egui::Rect, size: Option<egui::Vec2>) -> egui::Rect {
    match size.filter(|s| s.x > 0.0 && s.y > 0.0) {
        Some(size) => {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            egui::Rect::from_center_size(rect.center(), size * scale)
        }
        None => rect,
    }
}

/// 그림이 올 자리의 고스트. 다 읽으면 그림이 이 위로 겹쳐 나타난다
pub fn ghost(ui: &egui::Ui, rect: egui::Rect, opacity: f32) {
    if opacity <= 0.0 {
        return;
    }
    let corner = crate::theme::radius()
        .min(rect.width().min(rect.height()) / 4.0)
        .max(0.0);
    ui.painter().rect_filled(
        rect,
        corner,
        crate::look::palette(ui).field.gamma_multiply(opacity),
    );
}

fn decode(path: &Path, side: u32) -> Option<egui::ColorImage> {
    // 영상은 첫 장면이 그 그림이다(작은 그림·흐린 그림·표지). 재생은 `video_player`가 한다
    let picture = if atelier_core::video::is_video(path) {
        image::DynamicImage::ImageRgba8(atelier_core::video::first_frame(path, LARGE)?)
    } else {
        let mut reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        reader.limits(atelier_core::util::picture_limits());
        reader.decode().ok()?
    };
    let mut rgba = if side == crate::thumbs::BLUR {
        veil_blur(&picture.to_rgba8())
    } else if picture.width().max(picture.height()) > side {
        picture.thumbnail(side, side).to_rgba8()
    } else {
        picture.to_rgba8()
    };
    if side == BACKDROP {
        rgba = image::imageops::blur(&rgba, 5.0);
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

/// 성인용 그림을 알아볼 수 없게 흐린다: 긴 변 `thumbs::BLUR`로 줄였다가 원래 비율대로 다시 키운다.
/// 줄인 크기를 그대로 늘리면 비율이 반올림되어(640×945 → 8×12) 흐린 그림이 원래 그림보다 좁아진다
pub fn veil_blur(picture: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = (picture.width().max(1), picture.height().max(1));
    let scaled = |long: u32| {
        let k = long as f32 / width.max(height) as f32;
        (
            ((width as f32 * k).round() as u32).max(1),
            ((height as f32 * k).round() as u32).max(1),
        )
    };
    let (w, h) = scaled(crate::thumbs::BLUR);
    let small = image::imageops::thumbnail(picture, w, h);
    let (w, h) = scaled(BLUR_SHOWN);
    image::imageops::resize(&small, w, h, image::imageops::FilterType::Triangle)
}

/// 그림 하나가 해독기를 멈춰도 그 그림만 못 읽은 것으로 하고 스레드는 계속 일한다.
pub fn safely<T>(decode: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode))
        .ok()
        .flatten()
}

impl Cache {
    pub fn new(ctx: egui::Context) -> Cache {
        let (ask, requests) = channel::<Key>();
        let (finished, done) = channel();
        std::thread::spawn(move || {
            // 화면 시험에서 읽는 동안의 모습을 찍을 수 있게 그림마다 늦춘다(`scripts\tour.ps1 -SlowImages`)
            #[cfg(feature = "tour")]
            let slow = std::env::var("PA_SLOW_IMAGES")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .map(std::time::Duration::from_millis);
            for key in requests {
                #[cfg(feature = "tour")]
                if let Some(slow) = slow {
                    std::thread::sleep(slow);
                }
                let image = safely(|| decode(&key.0, key.1));
                if finished.send((key, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Cache {
            slots: HashMap::new(),
            frame: 0,
            now: 0.0,
            refreshed: HashSet::new(),
            ask,
            done,
            adult: HashMap::new(),
            revealed: HashSet::new(),
            players: crate::video_player::Players::default(),
            sizes: HashMap::new(),
            tones: HashMap::new(),
        }
    }

    /// 그림의 원래 크기(비율만 쓴다). 읽은 텍스처가 있으면 그것, 없으면 파일 머리만 읽어 기억한다
    pub fn size_hint(&mut self, path: &Path) -> Option<egui::Vec2> {
        let loaded = self
            .slots
            .iter()
            .find_map(|((p, _), (slot, _))| match slot {
                Slot::Ready(texture, _) if p == path => Some(texture.size_vec2()),
                _ => None,
            });
        if loaded.is_some() {
            return loaded;
        }
        *self.sizes.entry(path.to_path_buf()).or_insert_with(|| {
            if atelier_core::video::is_video(path) {
                return None;
            }
            image::image_dimensions(path)
                .ok()
                .map(|(w, h)| egui::vec2(w as f32, h as f32))
        })
    }

    /// 그림을 `screen`에 가득 채워 깔았을 때 `area` 뒤에 놓이는 평균 색(sRGB 0~1)
    pub fn backdrop_color(
        &self,
        path: &Path,
        area: egui::Rect,
        screen: egui::Rect,
    ) -> Option<[f32; 3]> {
        let tone = self.tones.get(path)?;
        let seen = cover(screen.size(), tone.size);
        let at = |p: egui::Pos2| {
            let part = (p - screen.min) / screen.size();
            (seen.min + part * seen.size()).to_vec2() * TONES as f32
        };
        let cell = |v: f32| (v.max(0.0) as usize).min(TONES - 1);
        let (from, to) = (at(area.min), at(area.max));
        let mut sum = [0.0_f32; 3];
        let mut count = 0.0;
        for y in cell(from.y)..=cell(to.y) {
            for x in cell(from.x)..=cell(to.x) {
                for (total, part) in sum.iter_mut().zip(tone.cells[y * TONES + x]) {
                    *total += part;
                }
                count += 1.0;
            }
        }
        Some(sum.map(|c| c / count))
    }

    /// `rect` 안에 비율을 지켜 그린다. 읽는 동안은 그 자리에 고스트가 있고, 다 읽으면 고스트에서 그림으로 겹쳐 바뀐다.
    /// 그림이 선(설) 칸을 돌려준다
    pub fn paint_fit(
        &mut self,
        ui: &egui::Ui,
        path: &Path,
        side: u32,
        rect: egui::Rect,
    ) -> egui::Rect {
        let target = fit(rect, self.size_hint(path));
        let texture = match self.get(path, side) {
            Picture::Ready(texture) => Some(texture.id()),
            _ => None,
        };
        let shown = if texture.is_some() {
            self.arrived(ui.ctx(), path, side)
        } else {
            0.0
        };
        ghost(ui, target, 1.0 - shown);
        if let Some(texture) = texture {
            let mut painter = ui.painter().clone();
            painter.multiply_opacity(shown);
            crate::theme::picture(&painter, texture, target);
        }
        target
    }

    /// 매 화면마다 한 번. 다 읽은 그림을 받고, 오래 안 본 것을 버린다.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        self.now = ctx.input(|i| i.time);
        self.players.forget_unused(self.frame);
        while let Ok((key, image)) = self.done.try_recv() {
            let slot = match image {
                Some(image) => {
                    if key.1 == BACKDROP {
                        self.tones.insert(key.0.clone(), tone(&image));
                    }
                    crate::pace::uploaded(image.width() * image.height() * 4);
                    let name = format!("{}@{}", key.0.display(), key.1);
                    // 다시 읽은 그림은 옛 그림 위에 바로 바뀐다. 처음부터 서서히 나타나면 깜빡여 보인다
                    let at = if self.refreshed.remove(&key) {
                        f64::NEG_INFINITY
                    } else {
                        ctx.input(|i| i.time)
                    };
                    Slot::Ready(
                        ctx.load_texture(name, image, egui::TextureOptions::LINEAR),
                        at,
                    )
                }
                None => match self.slots.get(&key) {
                    Some((Slot::Failed(next, wait), _)) => Slot::Failed(*next, *wait),
                    _ => Slot::Failed(self.now + RETRY, RETRY * 2.0),
                },
            };
            self.slots.insert(key, (slot, self.frame));
        }
        let mut bytes: usize = self.slots.values().map(|(slot, _)| slot.bytes()).sum();
        if self.slots.len() > KEEP || bytes > KEEP_BYTES {
            let mut old: Vec<(u64, Key)> = self
                .slots
                .iter()
                .filter(|(_, (slot, used))| {
                    !matches!(slot, Slot::Loading) && *used + 2 < self.frame
                })
                .map(|(key, (_, used))| (*used, key.clone()))
                .collect();
            old.sort();
            for (_, key) in old {
                if self.slots.len() <= KEEP && bytes <= KEEP_BYTES {
                    break;
                }
                bytes -= self.slots.remove(&key).map_or(0, |(slot, _)| slot.bytes());
            }
        }
    }

    pub fn get(&mut self, path: &Path, side: u32) -> Picture<'_> {
        // 성인용 그림은 어디서 그리든 아주 작게 읽어 흐리게 보인다. 배경은 이미 흐려서 그대로 둔다
        let side = if side != BACKDROP && self.veiled(path).is_some() {
            crate::thumbs::BLUR
        } else {
            side
        };
        let key = (path.to_path_buf(), side);
        if !self.slots.contains_key(&key) {
            self.slots.insert(key.clone(), (Slot::Loading, self.frame));
            let _ = self.ask.send(key.clone());
        }
        let entry = self.slots.get_mut(&key).expect("방금 넣은 항목");
        entry.1 = self.frame;
        if let Slot::Failed(next, wait) = &mut entry.0
            && self.now >= *next
        {
            // 정말 깨진 그림이면 점점 드물게 읽는다
            *next = self.now + *wait;
            *wait = (*wait * 2.0).min(10.0);
            let _ = self.ask.send(key);
        }
        match &entry.0 {
            Slot::Ready(texture, _) => Picture::Ready(texture),
            Slot::Loading => Picture::Loading,
            Slot::Failed(..) => Picture::Failed,
        }
    }

    /// 영상의 지금 장면(흐린 것 또는 또렷한 것). 영상이 아니거나 첫 장면이 아직 없으면 `None`이고, 그때는 `get`의 첫 장면 그림을 보인다
    pub fn video(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        blurred: bool,
    ) -> Option<&egui::TextureHandle> {
        if !atelier_core::video::is_video(path) {
            return None;
        }
        self.players.texture(ctx, path, blurred, self.frame)
    }

    /// 소리 흐름이 있는 영상인가(처음 묻는 동안은 `false`)
    pub fn video_has_sound(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        atelier_core::video::is_video(path) && self.players.has_sound(ctx, path)
    }

    pub fn video_audible(&self, path: &Path) -> bool {
        self.players.audible(path)
    }

    pub fn toggle_video_sound(&mut self, path: &Path) {
        self.players.toggle_sound(path);
    }

    /// 흐리게 보여야 하는 그림이면 그 그림의 열쇠
    pub fn veiled(&self, path: &Path) -> Option<&str> {
        self.adult
            .get(path)
            .map(String::as_str)
            .filter(|key| !self.revealed.contains(*key))
    }

    /// 성인용으로 표시한 그림이면(걷어 본 것도 포함) 그 그림의 열쇠
    pub fn adult_key(&self, path: &Path) -> Option<&str> {
        self.adult.get(path).map(String::as_str)
    }

    /// 막 읽은 그림이 나타나는 정도(0~1)
    /// 처음 읽힌 그림이 나타난 정도(0~1). 다시 읽은 그림과 아직 없는 그림은 1
    pub fn arrived(&self, ctx: &egui::Context, path: &Path, side: u32) -> f32 {
        let Some((Slot::Ready(_, at), _)) = self.slots.get(&(path.to_path_buf(), side)) else {
            return 1.0;
        };
        let t = ((ctx.input(|i| i.time) - at) as f32 / crate::anim::FAST).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint();
        }
        egui::emath::easing::cubic_out(t)
    }

    /// 파일이 바뀌었을 수 있을 때(삭제, 복원) 다시 읽게 한다.
    pub fn forget(&mut self, path: &Path) {
        self.slots.retain(|(p, _), _| p != path);
        self.sizes.remove(path);
    }

    /// 파일 내용이 바뀌었을 때. 읽는 동안 옛 그림을 그대로 보이고, 다 읽으면 바로 바꾼다.
    pub fn reload(&mut self, path: &Path) {
        self.sizes.remove(path);
        let ready: Vec<Key> = self
            .slots
            .iter()
            .filter(|((p, _), (slot, _))| p == path && matches!(slot, Slot::Ready(..)))
            .map(|(key, _)| key.clone())
            .collect();
        self.forget_unready(path);
        for key in ready {
            if self.refreshed.insert(key.clone()) {
                let _ = self.ask.send(key);
            }
        }
    }

    /// 다시 읽는 중인 그림이 있나
    pub fn reloading(&self, path: &Path) -> bool {
        self.refreshed.iter().any(|(p, _)| p == path)
    }

    fn forget_unready(&mut self, path: &Path) {
        self.slots
            .retain(|(p, _), (slot, _)| p != path || matches!(slot, Slot::Ready(..)));
    }

    /// 여러 파일을 지운 뒤에는 모두 다시 읽는다.
    pub fn clear(&mut self) {
        self.slots
            .retain(|_, (slot, _)| matches!(slot, Slot::Loading));
    }

    /// 주어진 칸 안에 비율을 지키며 그리고, 그림이 실제로 그려진 칸도 돌려준다. 눌림과 마우스 올림은 그 칸에서만 받는다.
    pub fn show_with_rect(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        side: u32,
        space: egui::Vec2,
    ) -> (egui::Response, egui::Rect) {
        self.draw(ui, path, side, space, None, false)
    }

    /// 고를 수 있는 카드의 그림. 가리키면 떠오르며 기운다.
    pub fn show_card(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        side: u32,
        space: egui::Vec2,
        area: egui::Rect,
        fill: bool,
    ) -> egui::Response {
        self.draw(ui, path, side, space, Some(area), fill).0
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        side: u32,
        space: egui::Vec2,
        tilt: Option<egui::Rect>,
        fill: bool,
    ) -> (egui::Response, egui::Rect) {
        let (rect, slot) = ui.allocate_exact_size(space, egui::Sense::hover());
        // 그림이 움직이거나 커지는 동안에도 번호가 같아야 올림과 눌림이 끊기지 않는다
        let slot = slot.id;
        let click = |ui: &mut egui::Ui, area: egui::Rect| {
            ui.interact(area, slot.with(("picture", path)), egui::Sense::click())
        };
        let shown = path.map_or(1.0, |p| self.arrived(ui.ctx(), p, side));
        let message = match path.map(|p| (p, self.get(p, side))) {
            Some((_, Picture::Ready(texture))) => {
                let size = texture.size_vec2();
                let (target, uv) = if fill {
                    (rect, cover(rect.size(), size))
                } else {
                    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                    (fit(rect, Some(size)), whole)
                };
                let texture = texture.id();
                let response = click(ui, target);
                if tilt.is_some() && shown >= 1.0 {
                    crate::look::tilted_part(ui, &response, target, texture, uv, 0.3, tilt);
                } else {
                    // 고스트에서 그림으로 겹쳐 바뀐다. 둘 다 없는 순간이 없어야 번쩍이지 않는다
                    ghost(ui, target, 1.0 - shown);
                    let mut painter = ui.painter().clone();
                    painter.multiply_opacity(shown);
                    crate::theme::picture_part(&painter, texture, target, uv);
                }
                return (response, target);
            }
            // 읽는 동안은 그림이 설 자리에 고스트만 둔다
            Some((path, Picture::Loading)) => {
                let path = path.to_path_buf();
                let target = if fill {
                    rect
                } else {
                    fit(rect, self.size_hint(&path))
                };
                ghost(ui, target, 1.0);
                return (click(ui, target), target);
            }
            Some((_, Picture::Failed)) => t!("image.failed"),
            None => t!("image.none"),
        };
        // 큰 그림 자리는 주변 배경색을 그대로 쓴다. 작은 그림 자리만 칸을 채운다.
        // 그림이 있으면 둘레를 칠하지 않는다. 여기는 그림이 없는 자리다
        if side != LARGE {
            ui.painter()
                .rect_filled(rect, crate::theme::radius(), ui.visuals().extreme_bg_color);
        }
        // 작은 칸(자세히 보기의 줄 그림 등)에는 안내 글이 들어가지 않아 옆 칸으로 새므로 빈 칸만 둔다
        if rect.width() >= 100.0 {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            );
        }
        (click(ui, rect), rect)
    }
}

/// `space` 칸을 가득 채울 때 `size` 그림에서 쓰는 부분(0~1). 넘치는 쪽은 가운데를 기준으로 자른다
pub fn cover(space: egui::Vec2, size: egui::Vec2) -> egui::Rect {
    let scale = (space.x / size.x).max(space.y / size.y);
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), space / (size * scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_picture_keeps_the_shape_of_the_original() {
        for (width, height) in [(640, 945), (945, 640), (1024, 1024), (300, 7)] {
            let blurred = veil_blur(&image::RgbaImage::new(width, height));
            let (a, b) = (
                width as f32 / height as f32,
                blurred.width() as f32 / blurred.height() as f32,
            );
            assert!(
                (a / b - 1.0).abs() < 0.01 || height < 20,
                "{width}x{height}"
            );
            assert_eq!(blurred.width().max(blurred.height()), BLUR_SHOWN);
        }
    }
}
