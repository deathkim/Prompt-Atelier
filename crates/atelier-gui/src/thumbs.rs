//! 모델·LoRA 이름 옆의 미리보기 그림.

use crate::images::{self, Picture};
use atelier_core::config::Config;
use atelier_core::model_files;
use atelier_core::t;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// 목록의 작은 그림을 읽는 크기
const SMALL: u32 = 128;
/// 세로 칸을 채우는 그림을 읽는 크기
const SHARP: u32 = 256;
pub const BOX: f32 = 36.0;
/// 가려서 보일 그림을 읽는 크기. 이렇게 작게 읽어 늘리면 알아볼 수 없게 흐려진다
pub const BLUR: u32 = 12;

/// 목록을 그릴 때마다 파일을 다시 찾지 않도록 기억한다.
#[derive(Default)]
pub struct Finder {
    known: HashMap<(String, String), Option<PathBuf>>,
    /// 모델 정보에서 찾은 (폴더, 이름) → 미리보기
    pub listed: HashMap<(&'static str, String), PathBuf>,
    /// 흐리게 보일 그림
    pub blurred: HashSet<PathBuf>,
}

impl Finder {
    fn path(&mut self, root: &Path, node: &str, name: &str) -> Option<PathBuf> {
        let listed = model_files::folders_for(node)
            .iter()
            .find_map(|folder| self.listed.get(&(*folder, name.to_owned())));
        if let Some(path) = listed {
            return Some(path.clone());
        }
        self.known
            .entry((node.to_owned(), name.to_owned()))
            .or_insert_with(|| model_files::thumbnail(root, node, name))
            .clone()
    }

    /// 목록 새로 고침이나 모델 폴더 변경 뒤에 부른다.
    pub fn clear(&mut self) {
        self.known.clear();
    }
}

/// 한 종류(모델 또는 LoRA)의 미리보기를 그리는 데 필요한 것
pub struct Previews<'a> {
    pub finder: &'a mut Finder,
    pub images: &'a mut images::Cache,
    pub config: &'a Config,
    pub node: &'a str,
}

/// 읽는 동안에는 그림이 설 자리에 고스트를 두고, 다 읽으면 겹쳐 바뀐다(`images::Cache::paint_fit`)
pub fn paint(ui: &egui::Ui, images: &mut images::Cache, path: &Path, side: u32, rect: egui::Rect) {
    images.paint_fit(ui, path, side, rect);
}

/// 영상이면 지금 장면을 `paint`처럼 그린다. 영상이 아니거나 첫 장면이 아직 없으면 그리지 않고 거짓
pub fn paint_video(
    ui: &egui::Ui,
    images: &mut images::Cache,
    path: &Path,
    blurred: bool,
    rect: egui::Rect,
) -> bool {
    let ctx = ui.ctx().clone();
    let Some(texture) = images.video(&ctx, path, blurred) else {
        return false;
    };
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    crate::theme::picture(
        ui.painter(),
        texture.id(),
        egui::Rect::from_center_size(rect.center(), size * scale),
    );
    true
}

/// 소리 있는 영상의 오른쪽 아래 스피커 단추. 가리킬 때만 나타나고(눈 알약과 같은 방식), 꺼져 있으면 빗금이 있다.
/// 소리 흐름이 없는 영상에는 만들지 않는다
pub fn sound_toggle(
    ui: &mut egui::Ui,
    images: &mut images::Cache,
    path: &Path,
    area: egui::Rect,
    pointed: bool,
) {
    let ctx = ui.ctx().clone();
    if !images.video_has_sound(&ctx, path) {
        return;
    }
    let audible = images.video_audible(path);
    let id = egui::Id::unique(("video_sound", path));
    let shown = crate::anim::flag(&ctx, id, pointed, crate::anim::FAST);
    if shown <= 0.01 {
        return;
    }
    let side = crate::model_sheet::ICON;
    let spot = egui::Rect::from_min_size(
        area.right_bottom() - egui::vec2(side + 8.0, side + 8.0),
        egui::vec2(side, side),
    );
    let mut layer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .id_salt(("video_sound", path)),
    );
    layer.multiply_opacity(shown);
    let clicked = crate::widgets::glass_icon(
        &mut layer,
        id.with("button"),
        spot,
        true,
        move |painter, rect, ink| speaker_glyph(painter, rect, ink, !audible),
    )
    .clicked();
    if clicked {
        images.toggle_video_sound(path);
    }
}

/// 스피커. 꺼져 있으면 눈 아이콘처럼 빗금, 켜져 있으면 소리 물결
fn speaker_glyph(painter: &egui::Painter, rect: egui::Rect, ink: egui::Color32, muted: bool) {
    let c = rect.center() + egui::vec2(-2.0, 0.0);
    let stroke = egui::Stroke::new(1.5, ink);
    let body = [
        c + egui::vec2(-6.0, -2.5),
        c + egui::vec2(-3.0, -2.5),
        c + egui::vec2(1.5, -6.5),
        c + egui::vec2(1.5, 6.5),
        c + egui::vec2(-3.0, 2.5),
        c + egui::vec2(-6.0, 2.5),
    ];
    painter.add(egui::Shape::closed_line(body.to_vec(), stroke));
    if muted {
        painter.line_segment(
            [
                rect.center() + egui::vec2(-8.0, 8.0),
                rect.center() + egui::vec2(8.0, -8.0),
            ],
            stroke,
        );
    } else {
        for radius in [4.5_f32, 8.0] {
            let arc: Vec<egui::Pos2> = (0..=10)
                .map(|i| {
                    let angle = (i as f32 / 10.0 - 0.5) * 1.6;
                    c + egui::vec2(1.5 + radius * angle.cos(), radius * angle.sin())
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
        }
    }
}

/// `rect` 안에 비율을 지켜 놓였을 때 그림의 자리. 아직 읽는 중이면 `None`
pub fn fitted(
    images: &mut images::Cache,
    path: &Path,
    side: u32,
    rect: egui::Rect,
) -> Option<egui::Rect> {
    // 다 읽기 전에도 파일 머리의 크기로 자리를 안다. 그래야 그림 위의 단추가 읽은 뒤에 옮겨 가지 않는다
    let _ = images.get(path, side);
    images
        .size_hint(path)
        .map(|size| images::fit(rect, Some(size)))
}

/// 모델 카드의 그림. `response`를 가리키면 아주 약하게 떠오르며 기운다(사용자 결정).
/// `video`는 영상 표지. 카드를 가리키는 동안만 그 자리에서 소리 없이 재생한다(그 밖에는 첫 장면 그림).
/// `fill`이면 그림 칸을 가득 채우고 넘치는 쪽을 가운데 기준으로 잘라 낸다(옵션 「카드 이미지 맞춤」)
#[expect(clippy::too_many_arguments)]
pub fn paint_card(
    ui: &mut egui::Ui,
    images: &mut images::Cache,
    path: &Path,
    side: u32,
    rect: egui::Rect,
    response: &egui::Response,
    video: Option<&Path>,
    fill: bool,
) {
    let ctx = ui.ctx().clone();
    let playing = video
        .filter(|_| response.contains_pointer())
        .and_then(|video| images.video(&ctx, video, side == BLUR))
        .map(|texture| (texture.id(), texture.size_vec2()));
    let shown = playing.or_else(|| match images.get(path, side) {
        Picture::Ready(texture) => Some((texture.id(), texture.size_vec2())),
        _ => None,
    });
    let arrived = images.arrived(&ctx, path, side);
    if shown.is_none() || arrived < 1.0 {
        let area = if fill {
            rect
        } else {
            images::fit(rect, images.size_hint(path))
        };
        images::ghost(ui, area, if shown.is_some() { 1.0 - arrived } else { 1.0 });
    }
    // 처음 읽힌 그림은 고스트 위로 서서히 나타난다
    let mut layer = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let ui = &mut layer;
    if shown.is_some() {
        ui.multiply_opacity(if playing.is_some() { 1.0 } else { arrived });
    }
    if let Some((texture, size)) = shown {
        if fill {
            let uv = images::cover(rect.size(), size);
            crate::look::tilted_part(ui, response, rect, texture, uv, 0.3, None);
        } else {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            crate::look::tilted_picture(
                ui,
                response,
                egui::Rect::from_center_size(rect.center(), size * scale),
                texture,
                0.3,
                None,
            );
        }
    }
}

impl Previews<'_> {
    /// 세로 칸을 빈틈없이 채우는 그림(넘치는 쪽은 잘라 낸다). 그림 파일을 찾았으면 그 경로를 돌려준다.
    pub fn portrait(
        &mut self,
        ui: &egui::Ui,
        name: &str,
        rect: egui::Rect,
        shade: egui::Color32,
    ) -> Option<PathBuf> {
        let path = self.finder.path(&self.config.model_root, self.node, name)?;
        let side = if self.finder.blurred.contains(&path) {
            BLUR
        } else {
            SHARP
        };
        if ui.is_rect_visible(rect) {
            let corner = crate::theme::radius().min(8.0);
            let shown = match self.images.get(&path, side) {
                Picture::Ready(texture) => Some((texture.id(), texture.size_vec2())),
                _ => None,
            };
            // 읽는 동안은 칸 모양의 고스트(칸을 채우는 그림이라 비율이 아니라 칸 그대로), 다 읽으면 그 위로 겹쳐 나타난다
            let landed = if shown.is_some() {
                self.images.arrived(ui.ctx(), &path, side)
            } else {
                0.0
            };
            if landed < 1.0 {
                ui.painter().rect_filled(
                    rect,
                    corner,
                    crate::look::palette(ui).field.gamma_multiply(1.0 - landed),
                );
            }
            if let Some((texture, size)) = shown {
                let scale = (rect.width() / size.x).max(rect.height() / size.y);
                let part = egui::vec2(rect.width(), rect.height()) / (size * scale);
                let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part);
                ui.painter().add(
                    egui::epaint::RectShape::filled(rect, corner, shade.gamma_multiply(landed))
                        .with_texture(texture, uv),
                );
            }
        }
        Some(path)
    }

    /// 작은 그림 칸. 그림이 없으면 빈칸이다. 옵션에서 끄면 칸도 만들지 않는다.
    /// `extra`는 그림 옆에 놓는 부품(이름)이다. 올리면 전체 이름이 툴팁으로 보인다.
    pub fn row(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        extra: impl FnOnce(&mut egui::Ui) -> Option<egui::Response>,
    ) -> bool {
        self.line(ui, name, extra)
    }

    fn line(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        extra: impl FnOnce(&mut egui::Ui) -> Option<egui::Response>,
    ) -> bool {
        if !self.config.model_thumbnails {
            return ui
                .horizontal(|ui| extra(ui).is_some_and(|r| r.on_hover_text(name).clicked()))
                .inner;
        }
        ui.horizontal(|ui| {
            let (rect, picture) =
                ui.allocate_exact_size(egui::Vec2::splat(BOX), egui::Sense::click());
            let found = self.finder.path(&self.config.model_root, self.node, name);
            if let Some(path) = &found
                && ui.is_rect_visible(rect)
            {
                let side = if self.finder.blurred.contains(path) {
                    BLUR
                } else {
                    SMALL
                };
                paint(ui, self.images, path, side, rect);
            }
            let other = extra(ui);
            let clicked = picture.clicked() || other.as_ref().is_some_and(|r| r.clicked());
            let whole = match other {
                Some(other) => picture.union(other),
                None => picture,
            };
            whole.on_hover_text(name);
            clicked
        })
        .inner
    }
}

/// 성인용으로 표시한 그림(결과)의 유리 막과 눈 알약. 흐림 자체는 그림 읽기(`images::Cache::get`)가 한다.
/// 막은 흐린 동안 덮이고, 눈 알약은 그림을 가리킬 때 가운데에 나타난다. 누르면 이번 실행 동안 걷거나 다시 덮는다.
pub fn adult_veil(
    ui: &mut egui::Ui,
    images: &mut images::Cache,
    path: &Path,
    area: egui::Rect,
    pointed: bool,
) {
    adult_cover(ui, images, path, area);
    adult_eye(ui, images, path, area, pointed);
}

fn veil_id(key: &str, area: egui::Rect) -> egui::Id {
    egui::Id::unique(("adult_veil", key)).with(area.min.x as i32)
}

/// `adult_veil`의 유리 막만. 그림 위의 표지(대표 압정, A·B)를 막 위에 그려야 할 때 먼저 부른다
pub fn adult_cover(ui: &egui::Ui, images: &images::Cache, path: &Path, area: egui::Rect) {
    let Some(key) = images.adult_key(path) else {
        return;
    };
    let veiled = images.veiled(path).is_some();
    let veil = crate::anim::flag(
        ui.ctx(),
        veil_id(key, area).with("veil"),
        veiled,
        crate::anim::FAST,
    );
    if veil > 0.01 {
        let radius = crate::theme::radius().min(area.width().min(area.height()) / 4.0);
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(veil);
        painter.rect_filled(area, radius, crate::glass::DARK);
    }
}

/// `adult_veil`의 눈 알약만. 그림을 누르는 칸보다 뒤에 만들어야 알약이 눌린다
pub fn adult_eye(
    ui: &mut egui::Ui,
    images: &mut images::Cache,
    path: &Path,
    area: egui::Rect,
    pointed: bool,
) {
    let Some(key) = images.adult_key(path).map(str::to_owned) else {
        return;
    };
    let veiled = images.veiled(path).is_some();
    let id = veil_id(&key, area);
    let eye = crate::anim::flag(ui.ctx(), id.with("eye"), pointed, crate::anim::FAST);
    if eye <= 0.01 {
        return;
    }
    // 작은 그림(갤러리 자세히 보기의 줄 그림)에서는 그림을 덮지 않게 함께 줄어든다
    let full = egui::vec2(46.0, crate::model_sheet::ICON);
    let fit = (area.width() * 0.6 / full.x)
        .min(area.height() * 0.5 / full.y)
        .clamp(0.5, 1.0);
    let spot = egui::Rect::from_center_size(area.center(), full * fit);
    let mut layer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .id_salt(("adult_eye", &key)),
    );
    layer.multiply_opacity(eye);
    let clicked = crate::widgets::glass_icon(
        &mut layer,
        id.with("button"),
        spot,
        true,
        move |painter, rect, ink| crate::model_sheet::eye_glyph(painter, rect, ink, veiled),
    )
    .on_hover_text(if veiled {
        t!("models.blur.show")
    } else {
        t!("models.blur.hide")
    })
    .clicked();
    if clicked && !images.revealed.remove(&key) {
        images.revealed.insert(key);
    }
}
