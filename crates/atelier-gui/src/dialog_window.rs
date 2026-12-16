//! 입력·편집하는 창. 뒤 화면은 잠근다. 크기는 고정이고 제목 줄을 끌어 옮긴다(두 번 누르면 가운데로).
//! 창마다 위치를 `config\window.json`에 기억한다.

use crate::widgets;
use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;

const SHORTEST: f32 = 220.0;
/// 창과 화면 가장자리 사이에 남기는 여백
const EDGE: f32 = 16.0;
pub const CARD_MARGIN: i8 = 10;
/// 창을 연 뒤 첫 입력 칸에 커서를 요청하는 화면 수
const FOCUS_PASSES: u64 = 2;

#[derive(Default)]
pub struct Places(BTreeMap<String, egui::Pos2>);

impl Places {
    pub fn load(root: &Path) -> Places {
        let stored = crate::viewer::load_state(root, "dialogs");
        let entries = stored
            .as_ref()
            .and_then(|v| v.as_object())
            .into_iter()
            .flatten();
        Places(
            entries
                .filter_map(|(key, value)| {
                    let number = |name: &str| {
                        value
                            .get(name)
                            .and_then(serde_json::Value::as_f64)
                            .map(|v| v as f32)
                            .filter(|v| v.is_finite())
                    };
                    Some((key.clone(), egui::pos2(number("x")?, number("y")?)))
                })
                .collect(),
        )
    }

    fn save(&self, root: &Path) {
        let content: serde_json::Map<String, serde_json::Value> = self
            .0
            .iter()
            .map(|(key, at)| (key.clone(), serde_json::json!({ "x": at.x, "y": at.y })))
            .collect();
        crate::viewer::save_state(root, "dialogs", content.into());
    }
}

pub struct Spec {
    /// 위치를 기억하는 이름
    pub key: &'static str,
    pub title: String,
    /// 제목에 올리면 보이는 설명
    pub help: Option<String>,
    pub width: f32,
}

/// 지금 그리는 창에서 이번 화면에 잰 너비들
#[derive(Clone, Copy, Default)]
struct Fit {
    left: f32,
    right: f32,
    /// 내용이 자기 너비를 알린 것 중 가장 넓은 것(창 안쪽 너비로 바꾼 값)
    widest: f32,
    /// 내용이 너비를 알렸다. 알린 창만 내용에 맞춰 줄인다
    told: bool,
}

fn fit_key() -> egui::Id {
    egui::Id::unique("dialog_fit")
}

fn note_width(ui: &egui::Ui, right_edge: f32, tells: bool) {
    let inset = ui.max_rect().right();
    ui.ctx().data_mut(|d| {
        if let Some(fit) = d.get_temp_mut_or_default::<Option<Fit>>(fit_key()) {
            // 묶음의 안쪽 여백처럼 오른쪽에 남는 몫도 함께 센다
            let needed = right_edge - fit.left + (fit.right - inset).max(0.0);
            fit.widest = fit.widest.max(needed);
            fit.told |= tells;
        }
    });
}

/// 이 창이 내용에 맞춰 줄어들게, 지금 줄의 내용이 이 화면 위치(`right_edge`)까지 필요하다고 알린다.
/// 글 칸처럼 너비를 채우는 내용만 있는 창은 알리지 않아 처음 정한 너비를 쓴다.
pub fn needs(ui: &egui::Ui, right_edge: f32) {
    note_width(ui, right_edge, true);
}

/// 줄을 바꾸지 않은 글의 너비만큼 필요하다고 알리고 글을 놓는다
pub fn fitted_label(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    let text = crate::widgets::stops(&text, &|line| crate::widgets::fits_notice(ui, line));
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = ui
        .painter()
        .layout_no_wrap(text.clone(), font, egui::Color32::WHITE)
        .size()
        .x;
    needs(ui, ui.cursor().left() + width.ceil() + 1.0);
    ui.label(text)
}

/// 창이 새로 열리면 첫 입력 칸에 커서를 둔다. 그다음에는 사용자가 옮긴 곳에 둔다.
pub fn focus_first(ui: &egui::Ui, field: &egui::Response) {
    let key = field.id.with("opened");
    let now = ui.ctx().cumulative_pass_nr();
    // (열린 때, 마지막으로 그린 때). 한 번이라도 건너뛰었으면 다시 열린 것이다
    let (opened, last): (u64, u64) = ui.data(|d| d.get_temp(key)).unwrap_or((now, now));
    let opened = if now > last + 1 { now } else { opened };
    // 창이 크기를 재는 첫 화면에서는 커서가 놓이지 않을 수 있어 잠깐 더 요청한다
    if now <= opened + FOCUS_PASSES {
        field.request_focus();
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(key, (opened, now)));
}

/// 창 안의 불투명한 묶음
pub fn card<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let shown = egui::Frame::new()
        .fill(crate::look::palette(ui).card)
        .corner_radius(crate::look::group_radius())
        .inner_margin(egui::Margin::same(CARD_MARGIN))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        });
    ui.add_space(4.0);
    shown.inner
}

/// 높이가 고정된 여러 줄 칸. 글이 길면 안에서만 스크롤한다.
pub fn text_area(
    ui: &mut egui::Ui,
    id: &str,
    text: &mut dyn egui::TextBuffer,
    width: f32,
    rows: usize,
    hint: &str,
) -> egui::Response {
    let margin = crate::look::area_margin();
    let height = rows as f32 * ui.text_style_height(&egui::TextStyle::Body);
    let radius = ui.visuals().widgets.inactive.corner_radius;
    // 바탕은 움직이지 않고 글만 스크롤한다. 바탕까지 움직이면 둥근 모서리가 잘린다
    let shown = egui::Frame::new()
        .fill(ui.visuals().text_edit_bg_color())
        .corner_radius(radius)
        .inner_margin(margin)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(height)
                .min_scrolled_height(height)
                .show(ui, |ui| {
                    let inner = width - margin.sum().x;
                    ui.add(
                        crate::look::multiline(text)
                            .frame(egui::Frame::NONE)
                            .hint_text(hint)
                            .desired_rows(rows)
                            .desired_width(inner),
                    )
                })
                .inner
        });
    if shown.inner.has_focus() {
        ui.painter().rect_stroke(
            shown.response.rect,
            radius,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    shown.inner
}

/// 창 아래의 단추 줄. 가운데에 놓는다. 너비는 앞 화면에서 잰다.
pub fn footer(ui: &mut egui::Ui, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    let id = ui.make_persistent_id("footer_width");
    let used: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
        let from = ui.cursor().left();
        buttons(ui);
        let now = ui.min_rect().right() - from;
        // 단추 줄은 창을 줄이는 이유가 되지 않고, 줄일 때 그보다 좁아지지 않게만 한다
        note_width(ui, ui.max_rect().left() + now + 8.0, false);
        if (now - used).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.ctx().request_discard("footer width");
            ui.ctx().request_repaint();
        }
    });
}

/// 창을 닫아야 하면(Esc) `true`. 입력한 것을 잃지 않게 바깥을 눌러서는 닫지 않는다.
pub fn show(
    ctx: &egui::Context,
    root: &Path,
    spec: &Spec,
    places: &mut Places,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let id = egui::Id::unique(("dialog", spec.key));
    let screen = ctx.content_rect();
    let place = places.0.get(spec.key).copied();
    let margin = egui::Frame::popup(&ctx.global_style()).total_margin().sum();
    // 내용이 너비를 알린 창은 앞 화면에서 잰 너비까지 줄인다
    let fitted_id = id.with("fitted");
    let fitted: Option<f32> = ctx.data(|d| d.get_temp(fitted_id));
    let width = fitted
        .map_or(spec.width, |f| f.min(spec.width))
        .min((screen.width() - EDGE * 2.0 - margin.x).max(200.0));
    let tallest = (screen.height() - EDGE * 2.0).max(SHORTEST);

    let mut area = egui::Area::new(id)
        .kind(egui::UiKind::Modal)
        .sense(egui::Sense::hover())
        .order(egui::Order::Foreground)
        .interactable(true);
    area = match place {
        // 화면이 작아져도 제목 줄은 보이게 한다
        Some(at) => area.fixed_pos(egui::pos2(
            at.x.clamp(
                screen.left(),
                (screen.right() - width - margin.x).max(screen.left()),
            ),
            at.y.clamp(screen.top(), (screen.bottom() - SHORTEST).max(screen.top())),
        )),
        None => area.anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO),
    };

    let natural_id = id.with("natural");
    let (mut moved, mut finished, mut reset) = (egui::Vec2::ZERO, false, false);
    let response = egui::Modal::new(id).area(area).show(ctx, |ui| {
        ui.set_width(width);
        let left = ui.max_rect().left();
        ui.data_mut(|d| {
            d.insert_temp(
                fit_key(),
                Some(Fit {
                    left,
                    right: left + width,
                    ..Fit::default()
                }),
            );
        });
        let title_height = ui
            .text_style_height(&egui::TextStyle::Heading)
            .max(ui.spacing().interact_size.y);
        let (bar, drag) = ui.allocate_exact_size(
            egui::vec2(width, title_height),
            egui::Sense::click_and_drag(),
        );
        moved = drag.drag_delta();
        finished = drag.drag_stopped();
        reset = drag.double_clicked();
        if let Some(help) = &spec.help {
            drag.on_hover_text(help);
        }
        let font = egui::TextStyle::Heading.resolve(ui.style());
        let mut job = egui::text::LayoutJob::simple_singleline(
            spec.title.clone(),
            font,
            ui.visuals().text_color(),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let title = ui.painter().layout_job(job);
        note_width(ui, left + title.size().x + 48.0, false);
        ui.painter().galley(
            bar.center() - title.size() / 2.0,
            title,
            ui.visuals().text_color(),
        );
        ui.separator();

        // 제목 줄, 구분선, 창 틀이 차지하는 높이
        let chrome = title_height + 6.0 + ui.spacing().item_spacing.y * 3.0 + margin.y;
        // 창 자리의 기본 높이(400)에 갇히지 않게 앞 화면에서 잰 내용만큼은 늘 연다. 화면이 그보다 작을 때만 스크롤한다
        let natural: f32 = ui.data(|d| d.get_temp(natural_id)).unwrap_or_default();
        let most = (tallest - chrome).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt(id.with("body"))
            .max_height(most)
            .min_scrolled_height((natural + 1.0).min(most))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let top = ui.cursor().top();
                widgets::form(ui, spec.key, content);
                let now = ui.min_rect().bottom() - top;
                let fit = ui
                    .data_mut(|d| d.remove_temp::<Option<Fit>>(fit_key()))
                    .flatten();
                let wanted = fit.filter(|f| f.told).map(|f| f.widest.ceil());
                if wanted != fitted
                    && wanted.is_none_or(|w| fitted.is_none_or(|f| (w - f).abs() > 0.5))
                {
                    ui.data_mut(|d| match wanted {
                        Some(w) => {
                            d.insert_temp(fitted_id, w);
                        }
                        None => {
                            d.remove_temp::<f32>(fitted_id);
                        }
                    });
                    // 너비가 바뀌는 화면은 보이지 않고 바로 다시 그린다
                    ui.ctx().request_discard("dialog width");
                    ui.ctx().request_repaint();
                }
                if (now - natural).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(natural_id, now));
                    ui.ctx().request_repaint();
                }
            });
    });

    if moved != egui::Vec2::ZERO {
        places
            .0
            .insert(spec.key.to_owned(), response.response.rect.min + moved);
        ctx.request_repaint();
    }
    if reset {
        places.0.remove(spec.key);
        ctx.request_repaint();
    }
    if finished || reset {
        places.save(root);
    }
    let escape = response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    escape || response.response.should_close()
}
