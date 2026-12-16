//! 이미지를 끌어다 놓기. 끌어오는 동안 놓을 수 있는 칸과 놓으면 일어날 일을 보여 준다.
//!
//! 창 라이브러리(winit)는 놓은 위치를 알려 주지 않고, 끄는 동안 마우스 이동도 보내지 않는다.
//! 그래서 Windows에서 마우스 위치를 직접 읽는다.

use crate::app::{Action, App, Screen};
use crate::droptarget::Dropped;
use atelier_core::analysis::{self, Original};
use atelier_core::model::Work;
use atelier_core::webdrop;
use atelier_core::{Context, t};
use eframe::egui;
use std::path::{Path, PathBuf};

/// 뒤에서 내려받거나 읽고 있는 그림
pub struct Incoming {
    target: Target,
    /// 편집 화면에 놓았을 때의 (작품, 테이크)
    place: Option<(String, String)>,
    result: std::sync::mpsc::Receiver<atelier_core::Result<Original>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// 지금 고른 버전의 결과로 추가
    AddResult,
    /// 그림을 첫 테이크의 결과로 올린 새 작품
    NewWork,
    /// 상세창에 연 모델의 미리보기
    ModelPreview,
}

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_lowercase().as_str()))
}

/// 점선 칸. 클릭할 수 있는 응답을 돌려준다.
pub fn drop_box(ui: &mut egui::Ui, size: egui::Vec2, title: &str, hint: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let active = response.hovered() || response.has_focus();
    let color = if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    dashed(
        ui.painter(),
        rect.shrink(3.0),
        egui::Stroke::new(1.2, color),
    );
    let middle = rect.center();
    let lines = if hint.is_empty() { 0.0 } else { 11.0 };
    ui.painter().text(
        middle - egui::vec2(0.0, lines),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(15.0),
        ui.visuals().text_color(),
    );
    if !hint.is_empty() {
        ui.painter().text(
            middle + egui::vec2(0.0, lines),
            egui::Align2::CENTER_CENTER,
            hint,
            egui::FontId::proportional(12.0),
            ui.visuals().weak_text_color(),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 점선 테두리. 모서리는 다른 칸처럼 곡률 설정을 따른다
fn dashed(painter: &egui::Painter, rect: egui::Rect, stroke: egui::Stroke) {
    const STEPS: usize = 8;
    let r = crate::look::group_radius().min(rect.width().min(rect.height()) / 2.0);
    let inner = rect.shrink(r);
    let corners = [
        (inner.right_top(), 270.0_f32),
        (inner.right_bottom(), 0.0),
        (inner.left_bottom(), 90.0),
        (inner.left_top(), 180.0),
    ];
    let mut path = Vec::new();
    for (center, from) in corners {
        for step in 0..=STEPS {
            let angle = (from + 90.0 * step as f32 / STEPS as f32).to_radians();
            path.push(center + egui::vec2(angle.cos(), angle.sin()) * r);
        }
    }
    path.push(path[0]);
    painter.extend(egui::Shape::dashed_line(&path, stroke, 8.0, 5.0));
}

/// 칸을 왼쪽부터 같은 너비로 놓는다. 화면 어디에 놓아도 가장 가까운 칸이 받는다.
fn zones(area: egui::Rect, count: usize) -> Vec<egui::Rect> {
    let width = area.width() / count.max(1) as f32;
    (0..count)
        .map(|i| {
            egui::Rect::from_min_size(
                area.min + egui::vec2(width * i as f32, 0.0),
                egui::vec2(width, area.height()),
            )
        })
        .collect()
}

fn zone_at(area: egui::Rect, count: usize, x: f32) -> usize {
    (((x - area.left()) / (area.width() / count.max(1) as f32))
        .floor()
        .max(0.0) as usize)
        .min(count.saturating_sub(1))
}

impl App {
    /// 이 작품에 사용자의 그림을 올릴 수 있는가. 그림이 하나라도 있는 작품에는 다른 그림이 끼어들 수 없고,
    /// 분석이나 생성 중에는 받지 않는다.
    pub fn can_add_picture(&self, work: &Work) -> bool {
        self.analyzing.is_none() && !self.batches.contains_key(&work.id) && !has_picture(work)
    }

    /// 놓을 수 있는 칸. `None`이면 아무 표시 없이 무시한다.
    fn drop_targets(&self) -> Option<Vec<(Target, String)>> {
        if self.modal.is_some() {
            return Some(Vec::new());
        }
        if self.models.selected.is_some() {
            return Some(vec![(Target::ModelPreview, t!("models.preview.drop"))]);
        }
        match (&self.screen, &self.editor) {
            (Screen::Editor, Some(editor)) => self.can_add_picture(&editor.work).then(|| {
                let number =
                    atelier_core::history::number_of(&editor.version_id).unwrap_or_default();
                vec![(Target::AddResult, t!("drop.add", version = number))]
            }),
            _ => self
                .analyzing
                .is_none()
                .then(|| vec![(Target::NewWork, t!("drop.new_work"))]),
        }
    }

    /// 창 안의 마우스 위치 (화면 좌표 단위)
    fn drop_position(&self, ctx: &egui::Context) -> Option<egui::Pos2> {
        #[cfg(feature = "tour")]
        if let Some(position) = self.tour.as_ref().and_then(|t| t.cursor) {
            return Some(position);
        }
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut point = POINT::default();
        // SAFETY: 넘긴 구조체를 채우기만 한다.
        unsafe { GetCursorPos(&mut point) }.ok()?;
        let inner = ctx.input(|i| i.viewport().inner_rect)?;
        let scale = ctx.pixels_per_point();
        Some(egui::pos2(
            point.x as f32 / scale - inner.left(),
            point.y as f32 / scale - inner.top(),
        ))
    }

    /// 매 화면마다 한 번. 끌어오는 중이면 안내를 덮어 그리고, 놓았으면 처리한다.
    pub fn handle_drops(&mut self, ctx: &egui::Context) {
        self.finish_incoming();
        // 화면 시험은 egui 입력으로, 실제 끌어놓기는 이 프로그램의 놓기 받개로 온다
        let (mut hovering, mut dropped) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect::<Vec<_>>(),
            )
        });
        let (web_hovering, arrived) = self.web_drop.take();
        hovering |= web_hovering;
        let mut web = None;
        for item in arrived {
            match item {
                Dropped::Files(paths) => dropped.extend(paths),
                Dropped::Web { bytes, urls } => web = Some((bytes, urls)),
            }
        }
        // 안내는 서서히 나타나고 서서히 사라진다
        let over_id = egui::Id::unique("drop-fade");
        if !hovering && dropped.is_empty() && web.is_none() {
            let p = crate::anim::flag(ctx, over_id, false, crate::anim::FAST);
            let kept = ctx.data(|d| d.get_temp::<Vec<egui::epaint::ClippedShape>>(over_id));
            if let Some(shapes) = kept.filter(|_| p > 0.001) {
                egui::tv::replay(ctx, &shapes, p);
            }
            return;
        }
        let Some(targets) = self.drop_targets() else {
            return;
        };
        let at = self.drop_position(ctx);
        let mut area = ctx.content_rect().shrink(12.0);
        // 편집 화면에서는 점선 상자 안에서만 받는다
        let first = targets.first().map(|(target, _)| *target);
        let boxed = matches!(first, Some(Target::AddResult | Target::ModelPreview));
        if boxed {
            let rect = if first == Some(Target::ModelPreview) {
                self.models.sheet.drop_rect
            } else {
                self.drop_box_rect
            };
            let Some(rect) = rect else {
                return;
            };
            if !at.is_some_and(|p| rect.contains(p)) {
                ctx.request_repaint();
                return;
            }
            area = rect;
        }
        let chosen = at.map_or(0, |p| zone_at(area, targets.len(), p.x));
        if !dropped.is_empty() || web.is_some() {
            match (targets.get(chosen), web) {
                (Some((target, _)), Some((bytes, urls))) => self.receive_web(*target, bytes, urls),
                (Some((target, _)), None) => self.receive_drop(*target, dropped),
                (None, _) => self.say(&t!("drop.close_first")),
            }
            return;
        }
        // 끄는 동안에는 마우스 이동이 오지 않으므로 계속 다시 그린다
        ctx.request_repaint();
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drop-overlay"));
        let painter = ctx.layer_painter(layer);
        let p = crate::anim::flag(ctx, over_id, true, crate::anim::FAST);
        let visuals = ctx.global_style().visuals.clone();
        painter.rect_filled(
            if boxed { area } else { ctx.content_rect() },
            // 상세창의 그림 받침은 둥글다
            if first == Some(Target::ModelPreview) {
                crate::look::group_radius()
            } else {
                0.0
            },
            visuals.window_fill.gamma_multiply(0.92),
        );
        if targets.is_empty() {
            painter.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                t!("drop.close_first"),
                egui::FontId::proportional(20.0),
                visuals.text_color(),
            );
            return;
        }
        for (index, ((_, label), rect)) in
            targets.iter().zip(zones(area, targets.len())).enumerate()
        {
            let rect = rect.shrink(8.0);
            let active = index == chosen;
            if active {
                painter.rect_filled(
                    rect,
                    crate::theme::radius(),
                    visuals.selection.bg_fill.gamma_multiply(0.45),
                );
            }
            let color = if active {
                visuals.strong_text_color()
            } else {
                visuals.weak_text_color()
            };
            dashed(
                &painter,
                rect,
                egui::Stroke::new(if active { 2.5 } else { 1.2 }, color),
            );
            let galley = painter.layout(
                label.clone(),
                egui::FontId::proportional(20.0),
                color,
                (rect.width() - 24.0).max(40.0),
            );
            painter.galley(rect.center() - galley.size() / 2.0, galley, color);
        }
        // 나타나는 동안은 옅게 하고, 사라질 때 쓸 사본을 남긴다
        let copy = egui::tv::settle(ctx, layer, p);
        ctx.data_mut(|d| d.insert_temp(over_id, copy));
    }

    fn receive_web(&mut self, target: Target, bytes: Option<Vec<u8>>, urls: Vec<String>) {
        if let Some(bytes) = bytes.filter(|b| webdrop::kind(b).is_some()) {
            self.receive(target, move |root| webdrop::save(root, &bytes));
            return;
        }
        if urls.is_empty() {
            self.problem(t!("error.drop.not_picture"));
            return;
        }
        self.receive(target, move |root| {
            // 그림이 아닌 것(그림을 감싼 링크의 주소 등)은 건너뛴다
            let mut last = atelier_core::fail("error.drop.not_picture");
            for url in urls {
                last = webdrop::fetch(&url).and_then(|b| {
                    if webdrop::kind(&b).is_some() {
                        Ok(b)
                    } else {
                        atelier_core::fail("error.drop.not_picture")
                    }
                });
                if last.is_ok() {
                    break;
                }
            }
            webdrop::save(root, &last?)
        });
        self.say(&t!("drop.downloading"));
    }

    /// 그림을 화면 밖에서 준비하고 읽는다. 큰 그림은 읽고 줄이는 데 시간이 걸린다.
    fn receive(
        &mut self,
        target: Target,
        prepare: impl FnOnce(&Path) -> atelier_core::Result<PathBuf> + Send + 'static,
    ) {
        if target == Target::ModelPreview {
            self.models.preview_for = self.models.selected.clone();
        }
        let place = self
            .editor
            .as_ref()
            .filter(|_| target == Target::AddResult)
            .map(|e| (e.work.id.clone(), e.version_id.clone()));
        let (send, result) = std::sync::mpsc::channel();
        let (root, report) = (self.library.root.clone(), self.report.clone());
        std::thread::spawn(move || {
            let read = crate::images::safely(|| Some(prepare(&root).and_then(Original::read)));
            let _ = send.send(read.unwrap_or_else(|| atelier_core::fail("error.drop.not_picture")));
            report.wake();
        });
        self.incoming.push(Incoming {
            target,
            place,
            result,
        });
    }

    fn finish_incoming(&mut self) {
        let mut index = 0;
        while index < self.incoming.len() {
            let Ok(result) = self.incoming[index].result.try_recv() else {
                index += 1;
                continue;
            };
            let arrived = self.incoming.remove(index);
            let here = self
                .editor
                .as_ref()
                .map(|e| (e.work.id.clone(), e.version_id.clone()));
            match result {
                Err(error) => self.problem(error.to_string()),
                Ok(_) if arrived.place.is_some() && arrived.place != here => {
                    self.problem(t!("drop.moved_away"))
                }
                Ok(original) if arrived.target == Target::ModelPreview => {
                    self.preview_picked(original.path)
                }
                Ok(original) if arrived.target == Target::NewWork => self
                    .actions
                    .push(Action::NewFromPicture(Box::new(original))),
                Ok(original) => self.add_picture(&original),
            }
        }
    }

    fn receive_drop(&mut self, target: Target, paths: Vec<PathBuf>) {
        let webp = |path: &Path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("webp"))
        };
        let (pictures, others): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| is_picture(p) || webp(p));
        if !others.is_empty() {
            let names: Vec<String> = others
                .iter()
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .collect();
            self.problem(t!("drop.unsupported", names = names.join(", ")));
        }
        let Some(first) = pictures.first().cloned() else {
            return;
        };
        let extra = pictures.len() - 1;
        // WebP 파일은 PNG로 바꿔 받는다. 원래 파일은 그대로 둔다
        let convert = webp(&first);
        self.receive(target, move |root| {
            if !convert {
                return Ok(first);
            }
            webdrop::save(
                root,
                &std::fs::read(&first).context("error.drop.not_picture")?,
            )
        });
        if extra > 0 {
            self.say(&t!("drop.one_only"));
        }
    }

    /// Ctrl+V(나 갤러리 메뉴의 붙여넣기)로 온 이미지. 갤러리에서는 새 작품이 되고,
    /// 그림이 없는 작품의 편집 화면에서는 그 작품의 그림이 된다.
    pub fn paste_new_work(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() || self.models.selected.is_some() {
            return;
        }
        let wanted = match (&self.screen, &self.editor) {
            (Screen::Gallery, _) => self.analyzing.is_none(),
            (Screen::Editor, Some(editor)) => self.can_add_picture(&editor.work),
            _ => false,
        };
        if !wanted {
            return;
        }
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else { return };
        let target = if self.screen == Screen::Editor {
            Target::AddResult
        } else {
            Target::NewWork
        };
        self.receive(target, move |root| {
            let pixels = image
                .pixels
                .iter()
                .flat_map(|p| p.to_srgba_unmultiplied())
                .collect();
            analysis::save_pasted(root, image.width() as u32, image.height() as u32, pixels)
        });
    }

    /// 파일 창에서 고른 그림
    pub fn receive_picture(&mut self, path: PathBuf) {
        self.receive(Target::AddResult, move |_| Ok(path));
    }

    /// 그림이 없는 작품의 지금 테이크에 그림을 올린다(생성 폴더에 복사본을 둔다).
    fn add_picture(&mut self, original: &Original) {
        let Some(editor) = &self.editor else { return };
        if !self.can_add_picture(&editor.work) {
            return;
        }
        let (id, version) = (editor.work.id.clone(), editor.version_id.clone());
        let output = self.config.output_root.clone();
        let written =
            !editor.draft.render().trim().is_empty() || !editor.draft.negative.trim().is_empty();
        let added = self.change_work(&id, |lib, work| {
            analysis::add_original(lib, work, &version, original, &output)
        });
        match added {
            Ok(()) => {
                self.refresh_work(&id, true);
                self.say(&t!("app.linked", count = 1));
                match original.recipe.clone() {
                    Some(recipe) if written => {
                        self.modal = Some(crate::app::Modal::ApplyRecipe {
                            work: id,
                            version,
                            recipe: Box::new(recipe),
                        });
                    }
                    Some(recipe) => self.apply_recipe(&id, &version, &recipe),
                    None => {}
                }
            }
            Err(error) => self.problem(error.to_string()),
        }
    }
}

/// 작품에 그림(결과나 분석 원본)이 하나라도 있는가
pub fn has_picture(work: &Work) -> bool {
    !work.references.is_empty() || work.versions.iter().any(|v| !v.results.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drop_position_belongs_to_a_zone() {
        let area = egui::Rect::from_min_size(egui::pos2(12.0, 12.0), egui::vec2(1000.0, 600.0));
        assert_eq!(zone_at(area, 2, -50.0), 0);
        assert_eq!(zone_at(area, 2, 400.0), 0);
        assert_eq!(zone_at(area, 2, 600.0), 1);
        assert_eq!(zone_at(area, 2, 5000.0), 1);
        assert_eq!(zone_at(area, 1, 900.0), 0);
        assert!(
            is_picture(Path::new("a.PNG"))
                && is_picture(Path::new("b.jpeg"))
                && !is_picture(Path::new("c.webp"))
        );
    }
}
