//! 비교: 결과 두 장을 나란히 놓고 바뀐 글과 설정만 강조한다.

use crate::app::{Action, App};
use crate::images::LARGE;
use crate::model_library;
use crate::widgets;
use atelier_core::model::{ResultItem, Status, Work};
use atelier_core::model_files;
use atelier_core::model_info::Kind;
use atelier_core::results::{result_path, upscale_of};
use atelier_core::t;
use eframe::egui;

/// 비교의 두 칸 A·B. 칸마다 (작품 id, 결과 id)를 하나씩 담는다.
#[derive(Default)]
pub struct Basket {
    pub slots: [Option<(String, String)>; 2],
}

/// 좌우 바꾸기 동작의 시작 시각을 적어 두는 자리
fn swap_id() -> egui::Id {
    egui::Id::unique("compare_swap")
}

/// 칸 이름. 0이면 A, 1이면 B
pub fn slot_name(slot: usize) -> &'static str {
    if slot == 0 { "A" } else { "B" }
}

impl Basket {
    /// 칸에 넣는다. 들어 있던 그림은 빠진다. 다른 칸에 같은 그림이 있으면 두 칸을 맞바꾼다.
    pub fn put(&mut self, slot: usize, work: String, result: String) {
        let item = Some((work, result));
        if self.slots[1 - slot] == item {
            self.slots.swap(0, 1);
        } else {
            self.slots[slot] = item;
        }
    }

    pub fn count(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// 이 그림이 든 칸
    pub fn slot_of(&self, work: &str, result: &str) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|(w, r)| w == work && r == result))
    }
}

struct Row {
    /// 항목 이름의 번역 키
    name: &'static str,
    /// 화면에 보일 값
    shown: String,
    /// 같은지 따질 값. 이름이 같은 다른 모델을 같다고 하지 않게 파일 이름으로 따진다
    value: String,
}

fn plain(name: &'static str, value: String) -> Row {
    Row {
        name,
        shown: value.clone(),
        value,
    }
}

struct Side {
    work: String,
    result: String,
    /// 이 그림이 그 작품의 대표 이미지인지
    cover: bool,
    title: String,
    /// 결과의 이미지 번호
    number: String,
    /// 작은 그림(탭 미리 보기)
    thumb: Option<std::path::PathBuf>,
    path: Option<std::path::PathBuf>,
    positive: String,
    rows: Vec<Row>,
    rating: Option<u8>,
    memo: String,
}

fn side(app: &App, slot: usize, work: &Work, result: &ResultItem) -> Side {
    let snapshot = result.snapshot.as_ref();
    let settings = snapshot.map(|s| &s.settings);
    let text = |value: Option<String>| value.unwrap_or_else(|| t!("compare.no_record"));
    // 모델과 LoRA의 이름은 다른 화면과 같은 방식으로 보인다
    let style = app.config.model_names;
    let named = |folders: &[&str], name: &str| {
        model_library::display(app.model_library.find(folders, name), name, style)
    };
    let lora_list = |show: &dyn Fn(&str) -> String| {
        settings.map(|s| {
            let list: Vec<String> = s
                .loras
                .iter()
                .filter(|l| l.enabled)
                .map(|l| format!("{} ({})", show(&l.name), l.strength_model))
                .collect();
            if list.is_empty() {
                t!("common.none")
            } else {
                list.join("\n")
            }
        })
    };
    let model = settings.map(|s| {
        let node = app
            .profiles
            .iter()
            .find(|p| p.id == s.profile)
            .map_or("", |p| p.models.node.as_str());
        (
            named(model_files::folders_for(node), &s.model),
            s.model.clone(),
        )
    });
    let (model_shown, model_value) = model.unwrap_or_else(|| (text(None), text(None)));
    let loras = Row {
        name: "compare.row.lora",
        shown: text(lora_list(&|name| named(Kind::Lora.folders(), name))),
        value: text(lora_list(&|name| name.to_owned())),
    };
    let path = match result.status {
        Status::Linked => Some(result_path(&app.config.output_root, result)),
        _ => result
            .thumbnail
            .as_ref()
            .and_then(|n| app.library.thumb_dir(&work.id).ok().map(|d| d.join(n))),
    };
    let upscale = upscale_of(result).map_or_else(
        || t!("common.none"),
        |(method, factor, _)| {
            let name = atelier_core::i18n::text(&format!("upscale.name.{method}"), &[]);
            format!("{name} {}", t!("upscale.times", factor = factor))
        },
    );
    let thumb = result
        .thumbnail
        .as_ref()
        .and_then(|n| app.library.thumb_dir(&work.id).ok().map(|d| d.join(n)));
    Side {
        work: work.id.clone(),
        result: result.id.clone(),
        cover: work.cover().is_some_and(|c| c.id == result.id),
        number: atelier_core::history::result_number(&result.id).to_string(),
        thumb,
        title: t!(
            "compare.title",
            slot = slot_name(slot),
            name = work.name,
            image = atelier_core::history::result_number(&result.id)
        ),
        path,
        positive: snapshot.map(|s| s.positive.clone()).unwrap_or_default(),
        rows: vec![
            Row {
                name: "editor.model",
                shown: model_shown,
                value: model_value,
            },
            loras,
            plain(
                "editor.resolution",
                text(settings.map(|s| format!("{}x{}", s.width, s.height))),
            ),
            plain("compare.upscale", upscale),
            plain(
                "compare.row.steps",
                text(settings.map(|s| format!("{} / {}", s.steps, s.cfg))),
            ),
            plain(
                "compare.row.sampler",
                text(settings.map(|s| format!("{} / {}", s.sampler, s.scheduler))),
            ),
            plain("editor.seed", text(snapshot.map(|s| s.seed.to_string()))),
            plain(
                "compare.row.negative",
                text(snapshot.map(|s| {
                    if s.negative.is_empty() {
                        t!("common.none")
                    } else {
                        s.negative.clone()
                    }
                })),
            ),
        ],
        rating: result.rating,
        memo: result.memo.clone(),
    }
}

fn highlighted(ui: &egui::Ui, own: &str, other: &str, width: f32) -> egui::text::LayoutJob {
    // 다른 단어는 강조색을 옅게 깐다
    let mark =
        crate::theme::accent().gamma_multiply(if ui.visuals().dark_mode { 0.35 } else { 0.18 });
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    for (word, changed) in widgets::changed_words(own, other) {
        let mut format = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
        if changed {
            format.background = mark;
        }
        job.append(&word, 0.0, format);
        job.append(
            " ",
            0.0,
            egui::TextFormat::simple(font.clone(), ui.visuals().text_color()),
        );
    }
    job
}

/// 항목 이름 칸의 너비
const NAME_WIDTH: f32 = 150.0;

impl App {
    /// 칸에 든 결과의 비교 자료. 지워졌거나 연결을 해제한 결과는 칸에서 뺀다.
    fn slot_sides(&mut self) -> [Option<Side>; 2] {
        let works = &self.shelf.works;
        for slot in &mut self.basket.slots {
            let gone = slot.as_ref().is_some_and(|(w, r)| {
                !works
                    .iter()
                    .any(|work| work.id == *w && work.results().any(|x| x.id == *r))
            });
            if gone {
                *slot = None;
            }
        }
        let mut sides: [Option<Side>; 2] = [None, None];
        for (index, slot) in self.basket.slots.iter().enumerate() {
            sides[index] = slot.as_ref().and_then(|(work_id, result_id)| {
                let work = self.shelf.works.iter().find(|w| w.id == *work_id)?;
                let result = work.results().find(|r| r.id == *result_id)?;
                Some(side(self, index, work, result))
            });
        }
        sides
    }

    /// 결과 메뉴의 「이미지 비교」: 옆으로 펼쳐지는 두 칸. 그림이 든 칸은 썸네일, 빈 칸은 「비어 있음」.
    /// 칸을 누르면 그 자리에 넣는다(이미 그 칸에 든 그림이면 조용히 막는다).
    pub fn compare_menu(
        &mut self,
        ui: &mut egui::Ui,
        work_id: &str,
        result: &ResultItem,
    ) -> Option<Action> {
        const CELL: f32 = 72.0;
        let held = self.basket.slot_of(work_id, &result.id);
        let sides = self.slot_sides();
        let mut pick = None;
        ui.menu_button(t!("editor.result.compare"), |ui| {
            ui.horizontal_top(|ui| {
                for (slot, item) in sides.iter().enumerate() {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(CELL, CELL), egui::Sense::click());
                    let enabled = held != Some(slot);
                    let radius = crate::theme::radius();
                    let hover = response.hovered() && enabled;
                    match item.as_ref().and_then(|s| s.thumb.as_deref()) {
                        Some(path) => {
                            self.fitted(ui, path, crate::images::THUMB, rect.shrink(2.0), false);
                        }
                        None => {
                            ui.painter()
                                .rect_filled(rect, radius, crate::look::palette(ui).field);
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                t!("compare.empty"),
                                egui::TextStyle::Small.resolve(ui.style()),
                                crate::look::caption(ui),
                            );
                        }
                    }
                    if !enabled {
                        // 이 그림이 이미 든 칸: 눌리지 않게 흐리게 덮는다
                        ui.painter().rect_filled(
                            rect,
                            radius,
                            ui.visuals().window_fill().gamma_multiply(0.55),
                        );
                    }
                    if hover {
                        ui.painter().rect_stroke(
                            rect,
                            radius,
                            egui::Stroke::new(1.5, crate::theme::accent()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() && enabled {
                        pick = Some(Action::PutCompare(
                            slot,
                            work_id.to_owned(),
                            result.id.clone(),
                        ));
                    }
                }
            });
        });
        pick
    }

    /// 「비교」 탭에 마우스를 올렸을 때 두 칸의 그림
    pub fn compare_peek(&mut self, ui: &mut egui::Ui) {
        let sides = self.slot_sides();
        ui.horizontal_top(|ui| {
            for (slot, item) in sides.iter().enumerate() {
                let column = egui::Layout::top_down(egui::Align::Center);
                ui.allocate_ui_with_layout(egui::vec2(96.0, 0.0), column, |ui| {
                    ui.set_width(96.0);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(96.0, 96.0), egui::Sense::hover());
                    match item.as_ref().and_then(|s| s.thumb.as_deref()) {
                        Some(path) => {
                            self.fitted(ui, path, crate::images::THUMB, rect, false);
                        }
                        None => {
                            ui.painter().rect_filled(
                                rect,
                                crate::theme::radius(),
                                crate::look::palette(ui).field,
                            );
                        }
                    }
                    let label = item.as_ref().map_or_else(
                        || t!("compare.slot", slot = slot_name(slot)),
                        |s| t!("compare.peek", slot = slot_name(slot), image = s.number),
                    );
                    ui.label(
                        egui::RichText::new(label)
                            .small()
                            .color(crate::look::caption(ui)),
                    );
                });
            }
        });
    }

    /// `rect` 안에 비율을 지켜 그린다. 읽는 중이면 그 자리에 고스트를 둔다.
    fn fitted(
        &mut self,
        ui: &egui::Ui,
        path: &std::path::Path,
        side: u32,
        rect: egui::Rect,
        shadow: bool,
    ) -> Option<egui::Rect> {
        match self.images.get(path, side) {
            crate::images::Picture::Ready(texture) => {
                let size = texture.size_vec2();
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                let target = egui::Rect::from_center_size(rect.center(), size * scale);
                let texture = texture.id();
                // 처음 읽힌 그림은 고스트 위로 겹쳐 나타난다
                let landed = self.images.arrived(ui.ctx(), path, side);
                crate::images::ghost(ui, target, 1.0 - landed);
                let mut painter = ui.painter().clone();
                painter.multiply_opacity(landed);
                if shadow {
                    let shade = egui::epaint::Shadow {
                        offset: [0, 10],
                        blur: 30,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(if ui.visuals().dark_mode {
                            110
                        } else {
                            50
                        }),
                    };
                    painter.add(shade.as_shape(target, crate::theme::radius()));
                }
                crate::theme::picture(&painter, texture, target);
                return Some(target);
            }
            // 읽는 동안은 그림이 설 자리(파일 머리의 크기로 비율을 안다)에 고스트를 둔다
            crate::images::Picture::Loading => {
                let target = crate::images::fit(rect, self.images.size_hint(path));
                crate::images::ghost(ui, target, 1.0);
            }
            crate::images::Picture::Failed => {
                ui.painter().rect_filled(
                    rect,
                    crate::theme::radius(),
                    crate::look::palette(ui).field,
                );
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    t!("image.failed"),
                    egui::FontId::proportional(13.0),
                    crate::look::caption(ui),
                );
            }
        }
        None
    }

    /// 그림 아래 설명 줄: 이름·번호·별점과 「대표」
    fn compare_caption(&mut self, ui: &mut egui::Ui, side: &Side, width: f32, pick: bool) {
        let stars = side
            .rating
            .map(|r| format!("  {}", "★".repeat(usize::from(r))))
            .unwrap_or_default();
        let text = format!("{}{stars}", side.title);
        let measured = |ui: &egui::Ui, text: &str, style: egui::TextStyle| {
            let font = style.resolve(ui.style());
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
                .size()
                .x
        };
        let short = t!("editor.result.cover_short");
        let button =
            measured(ui, &short, egui::TextStyle::Button) + ui.spacing().button_padding.x * 2.0;
        let (button, gap) = if pick {
            (button, ui.spacing().item_spacing.x)
        } else {
            (0.0, 0.0)
        };
        let label = measured(ui, &text, egui::TextStyle::Body)
            .ceil()
            .min((width - button - gap).max(0.0));
        ui.horizontal(|ui| {
            ui.add_space(((width - label - gap - button) / 2.0).max(0.0));
            let shown = egui::RichText::new(text).color(crate::look::caption(ui));
            let height = ui.spacing().interact_size.y;
            ui.add_sized(
                egui::vec2(label, height),
                egui::Label::new(shown).truncate(),
            );
            if pick
                && ui
                    .add_enabled(!side.cover, egui::Button::new(short))
                    .on_hover_text(t!("editor.result.set_cover"))
                    .clicked()
            {
                self.actions
                    .push(Action::CoverOf(side.work.clone(), side.result.clone()));
            }
        });
    }

    pub fn compare_screen(&mut self, ui: &mut egui::Ui) {
        let sides = self.slot_sides();
        let both = sides[0].is_some() && sides[1].is_some();
        self.compare_tools(ui, &sides);
        ui.add_space(10.0);
        // 좌우를 바꾸면 새 배치가 서서히 나타난다
        let key = sides
            .iter()
            .map(|s| s.as_ref().map_or("", |s| s.title.as_str()))
            .collect::<Vec<_>>()
            .join("|");
        let (was, turned) = (
            ui.make_persistent_id("compare_order"),
            ui.make_persistent_id("compare_turned"),
        );
        // 좌우 바꾸기는 두 그림이 서로 엇갈려 미끄러지므로 화면 전체를 다시 나타내지 않는다
        let swapping = ui
            .data(|d| d.get_temp::<f64>(swap_id()))
            .is_some_and(|at| ui.input(|i| i.time) - at < f64::from(crate::anim::MOVE) + 0.3);
        if !swapping
            && ui
                .data(|d| d.get_temp::<String>(was))
                .is_some_and(|old| old != key)
        {
            crate::anim::restart_appear(ui.ctx(), turned);
        }
        ui.data_mut(|d| d.insert_temp(was, key));
        ui.multiply_opacity(crate::anim::appear(ui.ctx(), turned, crate::anim::MOVE));
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                self.compare_pictures(ui, &sides);
                if let [Some(left), Some(right)] = &sides {
                    ui.add_space(14.0);
                    self.compare_table(ui, left, right);
                } else if !both {
                    ui.add_space(18.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(t!("compare.how")).color(crate::look::caption(ui)),
                        );
                    });
                }
            });
    }

    /// 위쪽 도구: 유리 알약에 좌우 바꾸기·비우기, 옆에 시드가 같은지 칩
    fn compare_tools(&mut self, ui: &mut egui::Ui, sides: &[Option<Side>; 2]) {
        ui.horizontal(|ui| {
            let behind = ui.painter().add(egui::Shape::Noop);
            let group = ui
                .scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_space(4.0);
                    let swap = egui::Button::new(t!("compare.swap")).frame_when_inactive(false);
                    if ui.add(swap).clicked() {
                        self.basket.slots.swap(0, 1);
                        crate::anim::restart_appear(ui.ctx(), swap_id());
                        // 이번 프레임의 그림은 아직 바뀌기 전이라 미끄러뜨리지 않는다
                        let pass = ui.ctx().cumulative_pass_nr();
                        ui.data_mut(|d| d.insert_temp(swap_id().with("pass"), pass));
                    }
                    let clear = egui::Button::new(t!("compare.clear")).frame_when_inactive(false);
                    if ui.add(clear).clicked() {
                        self.basket.slots = [None, None];
                        self.screen = if self.editor.is_some() && !self.quietly_opened {
                            crate::app::Screen::Editor
                        } else {
                            crate::app::Screen::Gallery
                        };
                    }
                    ui.add_space(4.0);
                })
                .response
                .rect;
            let mut open = ui.painter().clone();
            open.set_clip_rect(ui.ctx().content_rect());
            open.set(
                behind,
                crate::look::glass_shape(
                    group.expand2(egui::vec2(0.0, 4.0)),
                    ui.visuals().dark_mode,
                ),
            );
            if let [Some(left), Some(right)] = sides {
                ui.add_space(10.0);
                let seed = |s: &Side| {
                    s.rows
                        .iter()
                        .find(|r| r.name == "editor.seed")
                        .map(|r| r.value.clone())
                        .unwrap_or_default()
                };
                let same = seed(left) == seed(right);
                let (text, color) = if same {
                    (t!("compare.same_seed"), crate::look::caption(ui))
                } else {
                    (t!("compare.seed_differs"), ui.visuals().warn_fg_color)
                };
                let galley =
                    ui.painter()
                        .layout_no_wrap(text, egui::FontId::proportional(13.0), color);
                let (rect, response) = ui.allocate_exact_size(
                    galley.size() + egui::vec2(24.0, 10.0),
                    egui::Sense::hover(),
                );
                let fill = if same {
                    crate::look::palette(ui).field
                } else {
                    color.gamma_multiply(0.16)
                };
                ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
                ui.painter()
                    .galley(rect.center() - galley.size() / 2.0, galley, color);
                if !same {
                    response.on_hover_text(t!("compare.different_seed"));
                }
            }
        });
    }

    /// 두 그림을 나란히. 빈 칸은 자리만 보인다.
    fn compare_pictures(&mut self, ui: &mut egui::Ui, sides: &[Option<Side>; 2]) {
        let width = (ui.available_width() - 16.0) / 2.0;
        let height = (ui.ctx().content_rect().height() * 0.42).clamp(160.0, 460.0);
        // 바꾸기 직후: 새 A는 오른쪽에서, 새 B는 왼쪽에서 제자리로 미끄러져 온다
        let clicked_now = ui
            .data(|d| d.get_temp::<u64>(swap_id().with("pass")))
            .is_some_and(|pass| pass == ui.ctx().cumulative_pass_nr());
        let slide = if clicked_now {
            0.0
        } else {
            1.0 - crate::anim::appear(ui.ctx(), swap_id(), crate::anim::MOVE)
        };
        let layer = ui.layer_id();
        // 「대표」는 같은 작품의 두 그림 중에서 고를 때만 뜻이 있다
        let same_work = matches!(sides, [Some(a), Some(b)] if a.work == b.work);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (slot, item) in sides.iter().enumerate() {
                let from = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
                let column = egui::Layout::top_down(egui::Align::Center);
                ui.allocate_ui_with_layout(egui::vec2(width, 0.0), column, |ui| {
                    ui.set_width(width);
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
                    match item {
                        Some(side) => {
                            let drawn = side.path.as_deref().and_then(|path| {
                                self.fitted(ui, path, LARGE, rect.shrink(6.0), true)
                            });
                            // 대표 이미지면 편집 화면처럼 왼쪽 위에 압정이 꽂힌다
                            let pin_id = ui.make_persistent_id(("compare_pin", &side.result));
                            let shown = same_work && side.cover && drawn.is_some();
                            let pinned = crate::anim::flag(
                                ui.ctx(),
                                pin_id,
                                shown,
                                if shown { 0.5 } else { 0.25 },
                            );
                            if let Some(picture) = drawn {
                                crate::anim::pin_badge(
                                    ui.painter(),
                                    picture.left_top() + egui::vec2(10.0, 10.0),
                                    24.0,
                                    pinned,
                                    !shown,
                                );
                            }
                            if !side.memo.is_empty() {
                                response.on_hover_text(&side.memo);
                            }
                            self.compare_caption(ui, side, width, same_work);
                        }
                        None => {
                            let frame = egui::Rect::from_center_size(
                                rect.center(),
                                egui::vec2(height * 0.75, height).min(rect.size()),
                            );
                            ui.painter().rect_stroke(
                                frame.shrink(6.0),
                                crate::theme::radius() * 2.0,
                                egui::Stroke::new(1.5, crate::look::palette(ui).line),
                                egui::StrokeKind::Inside,
                            );
                            ui.label(
                                egui::RichText::new(t!("compare.slot", slot = slot_name(slot)))
                                    .color(crate::look::caption(ui)),
                            );
                        }
                    }
                });
                if slide > 0.0 {
                    let way = if slot == 0 { 1.0 } else { -1.0 };
                    let moved = egui::emath::TSTransform::from_translation(egui::vec2(
                        way * slide * (width + 16.0),
                        0.0,
                    ));
                    ui.ctx().graphics_mut(|g| {
                        let list = g.entry(layer);
                        let end = list.next_idx();
                        list.transform_range(from, end, moved);
                    });
                }
            }
        });
    }

    /// 바뀐 설정 표, 접힌 같은 설정, 두 프롬프트
    fn compare_table(&mut self, ui: &mut egui::Ui, left: &Side, right: &Side) {
        let card = crate::look::card(ui, egui::Margin::same(14), egui::Margin::ZERO);
        card.show(ui, |ui| {
            crate::look::on_card(ui);
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let pairs: Vec<(&Row, &Row)> = left.rows.iter().zip(&right.rows).collect();
            let changed = pairs.iter().filter(|(a, b)| a.value != b.value).count();
            let caption = crate::look::caption(ui);
            ui.label(
                crate::look::heading(t!("compare.changed", count = changed), 13.0).color(caption),
            );
            ui.add_space(4.0);
            for (a, b) in pairs.iter().filter(|(a, b)| a.value != b.value) {
                table_row(ui, width, a, b, true);
            }
            let same = pairs.len() - changed;
            if same > 0 {
                let spacing = ui.spacing().item_spacing.y;
                ui.spacing_mut().item_spacing.y = 0.0;
                let open_id = ui.make_persistent_id("compare_same_open");
                let open: bool = ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
                // 닫힘은 `>`, 열리면 아래로 돌린다
                let turn = if open {
                    std::f32::consts::TAU / 4.0
                } else {
                    0.0
                };
                ui.vertical_centered(|ui| {
                    let label = (
                        egui::containers::menu::chevron_atom(turn, Some(caption)),
                        egui::RichText::new(t!("compare.same", count = same))
                            .size(12.0)
                            .color(caption),
                    );
                    ui.spacing_mut().interact_size.y = 18.0;
                    ui.spacing_mut().button_padding.y = 0.0;
                    if ui
                        .add(egui::Button::new(label).frame_when_inactive(false))
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(open_id, !open));
                    }
                });
                crate::anim::unfold(ui, "compare_same", open, |ui| {
                    for (a, b) in pairs.iter().filter(|(a, b)| a.value == b.value) {
                        table_row(ui, width, a, b, false);
                    }
                });
                ui.spacing_mut().item_spacing.y = spacing;
            }
            ui.add_space(4.0);
            ui.label(crate::look::heading(t!("compare.prompt"), 13.0).color(caption));
            ui.add_space(4.0);
            let half = (width - 14.0) / 2.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (index, (own, other)) in [(left, right), (right, left)].into_iter().enumerate()
                {
                    let frame = egui::Frame::new()
                        .fill(crate::look::palette(ui).field)
                        .corner_radius(crate::look::control_radius())
                        .inner_margin(crate::look::area_margin())
                        .show(ui, |ui| {
                            let inner = half - crate::look::area_margin().sum().x;
                            ui.set_width(inner);
                            let job = highlighted(ui, &own.positive, &other.positive, inner);
                            ui.add(egui::Label::new(job).wrap());
                        });
                    if ui.rect_contains_pointer(frame.response.rect) {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
                    }
                    if crate::anim::copy_icon(
                        ui,
                        frame.response.rect,
                        ui.make_persistent_id(("compare_copy", index)),
                    ) {
                        ui.ctx().copy_text(own.positive.clone());
                        self.actions.push(Action::Say(t!("editor.prompt.copied")));
                    }
                }
            });
        });
    }
}

/// 표의 한 줄: 왼쪽 값 | 항목 이름 | 오른쪽 값. 바뀐 줄은 강조색으로 옅게 깐다.
fn table_row(ui: &mut egui::Ui, width: f32, left: &Row, right: &Row, changed: bool) {
    let behind = ui.painter().add(egui::Shape::Noop);
    let side_width = (width - NAME_WIDTH) / 2.0 - 14.0;
    let accent = crate::theme::accent();
    // 보이는 이름이 같은데 파일이 다르면 파일 이름을 보인다
    let text = |own: &Row, theirs: &Row| {
        let shown = if changed && own.shown == theirs.shown {
            own.value.clone()
        } else {
            own.shown.clone()
        };
        // 보이는 글이 값과 같으면 툴팁으로 되풀이하지 않는다
        let more = (shown != own.value).then(|| own.value.clone());
        let rich = egui::RichText::new(shown);
        if changed {
            (rich.color(accent).strong(), more)
        } else {
            (rich, more)
        }
    };
    let cell = |ui: &mut egui::Ui, (rich, more): (egui::RichText, Option<String>)| {
        let label = ui.add(egui::Label::new(rich).wrap());
        if let Some(more) = more {
            label.on_hover_text(more);
        }
    };
    let row = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(14.0);
            ui.allocate_ui_with_layout(
                egui::vec2(side_width, 0.0),
                egui::Layout::top_down(egui::Align::Max),
                |ui| {
                    ui.set_width(side_width);
                    cell(ui, text(left, right));
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(NAME_WIDTH, 0.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.set_width(NAME_WIDTH);
                    ui.label(
                        egui::RichText::new(t!(left.name))
                            .color(crate::look::caption(ui))
                            .size(13.0),
                    );
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(side_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side_width);
                    cell(ui, text(right, left));
                },
            );
        })
        .response
        .rect;
    if changed {
        ui.painter().set(
            behind,
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(row.left(), row.top() - 4.0),
                    egui::pos2(row.left() + width, row.bottom() + 4.0),
                ),
                10.0,
                accent.gamma_multiply(if ui.visuals().dark_mode { 0.16 } else { 0.07 }),
            ),
        );
    }
    ui.add_space(9.0);
}
