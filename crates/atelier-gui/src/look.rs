//! 화면 전체가 함께 쓰는 모양: 테마에서 만든 색, 곡률 단계, 판, 흐린 바탕.

use crate::images::{self, Picture};
use eframe::egui::{self, Color32, Pos2, Rect};
use std::path::{Path, PathBuf};
/// 창 안 전체 보기에서 보는 그림을 바탕에 깔 때의 강도
const BACKDROP: u32 = 200;

#[derive(Clone, Copy)]
pub struct Palette {
    /// 창 바탕, 불투명한 판, 판 안의 입력 칸, 가는 선
    pub back: Color32,
    pub card: Color32,
    pub field: Color32,
    pub line: Color32,
}

/// 테마의 바탕색과 글자색에서 만든다. 장미·한지 같은 색 테마의 기운이 남는다.
pub fn palette_of(dark: bool, panel: Color32, ink: Color32) -> Palette {
    // 라이트는 바탕이 옅고 판이 짙으며 입력 칸이 희다(흰 면을 줄여 눈부심을 낮춘다). 다크는 판이 바탕보다 밝다
    let shade = Color32::from_rgb(196, 196, 208);
    let (back, card) = if dark {
        (
            panel.lerp_to_gamma(Color32::BLACK, 0.45),
            panel.lerp_to_gamma(Color32::WHITE, 0.012),
        )
    } else {
        (
            panel.lerp_to_gamma(shade, 0.04),
            panel.lerp_to_gamma(shade, 0.40),
        )
    };
    let field = if dark {
        card.lerp_to_gamma(ink, 0.085)
    } else {
        card.lerp_to_gamma(Color32::WHITE, 0.92)
    };
    Palette {
        back,
        card,
        field,
        line: card.lerp_to_gamma(ink, if dark { 0.15 } else { 0.12 }),
    }
}

pub fn palette(ui: &egui::Ui) -> Palette {
    let visuals = ui.visuals();
    palette_of(
        visuals.dark_mode,
        visuals.panel_fill,
        visuals.widgets.active.fg_stroke.color,
    )
}

/// 큰 판의 곡률. 모서리 곡률 설정(0이면 직각)에 비례한다.
pub fn card_radius() -> f32 {
    (crate::theme::radius() * 4.0).min(32.0)
}

/// 설정 묶음과 떠 있는 창
pub fn group_radius() -> f32 {
    (crate::theme::radius() * 3.0).min(24.0)
}

/// 단추와 입력 칸
pub fn control_radius() -> f32 {
    (crate::theme::radius() * 2.3).min(18.0)
}

/// 한 줄 입력 칸의 글 여백. 양 끝이 둥글수록 첫 글자를 안으로 들인다
pub fn line_margin() -> egui::Margin {
    let round = control_radius().min(14.0);
    egui::Margin::symmetric((round * 0.8).clamp(4.0, 12.0).round() as i8, 5)
}

/// 여러 줄 입력 칸의 글 여백. 첫 줄과 끝 줄이 모서리의 곡선에 걸리지 않게 한다
pub fn area_margin() -> egui::Margin {
    let round = control_radius();
    egui::Margin::symmetric(
        (round * 0.75).clamp(4.0, 14.0).round() as i8,
        (round * 0.45).clamp(2.0, 9.0).round() as i8,
    )
}

/// 프로그램의 모든 한 줄 입력 칸
pub fn singleline(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(line_margin())
        .align(egui::Align2::LEFT_CENTER)
}

/// 모든 검색 칸: 안내 문구 없이 왼쪽에 돋보기 하나만 둔다
pub struct Search<'a> {
    text: &'a mut String,
    width: Option<f32>,
    id: Option<egui::Id>,
    fold: bool,
    keep: bool,
    scope: Option<(&'a mut usize, &'a [String])>,
}

pub fn search(text: &mut String) -> Search<'_> {
    Search {
        text,
        width: None,
        id: None,
        fold: false,
        keep: false,
        scope: None,
    }
}

impl<'a> Search<'a> {
    /// 칸 오른쪽 끝에 검색 범위를 고르는 「⌄」를 둔다. 첫 항목(전체)이 아니면 강조색이다. `id`가 있어야 한다
    pub fn scoped(mut self, at: &'a mut usize, names: &'a [String]) -> Self {
        self.scope = Some((at, names));
        self
    }

    pub fn desired_width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// 도구줄의 검색 칸: 평소에는 돋보기 아이콘만 있고, 누르면 오른쪽으로 펼쳐진다.
    /// 초점이 떠날 때 비어 있으면 다시 아이콘으로 접히고, 검색어가 있으면 펼친 채 둔다. `id`가 있어야 한다
    pub fn folding(mut self) -> Self {
        self.fold = true;
        self
    }

    /// 접는 칸을 비어 있고 초점이 없어도 펼친 채 둔다
    pub fn keep_open(mut self, keep: bool) -> Self {
        self.keep = keep;
        self
    }
}

impl egui::Widget for Search<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        // 글과 커서는 돋보기 뒤에서 시작한다
        let mut margin = line_margin();
        let icon_left = f32::from(margin.left);
        margin.left += 20;
        // 지우기 단추 자리는 늘 비워 둔다. 글자를 넣고 지울 때 입력 칸이 흔들리지 않는다
        margin.right += 20;
        let popup = self.id.map(|id| id.with("scope_popup"));
        let choosing = popup.is_some_and(|p| egui::Popup::is_id_open(ui.ctx(), p));
        // 접는 칸: 펼친 정도(0 아이콘 ~ 1 다 펼침)에 따라 너비가 정사각에서 제 너비까지 간다
        let folded = match (self.fold, self.id) {
            (true, Some(id)) => {
                // 범위를 고르는 동안과 「⌄」를 누르고 있는 동안에도 펼친 채 둔다
                let pressing = self.scope.is_some()
                    && ui
                        .data(|d| d.get_temp::<egui::Rect>(id.with("field")))
                        .is_some_and(|field| {
                            ui.input(|i| {
                                (i.pointer.any_down() || i.pointer.any_released())
                                    && i.pointer.interact_pos().is_some_and(|p| {
                                        field.right() - 26.0 < p.x && field.contains(p)
                                    })
                            })
                        });
                let open = self.keep
                    || choosing
                    || pressing
                    || ui.memory(|m| m.has_focus(id))
                    || !self.text.is_empty();
                let p = crate::anim::flag(ui.ctx(), id.with("fold"), open, crate::anim::MOVE);
                let side: f32 = ui
                    .data(|d| d.get_temp(id.with("side")))
                    .unwrap_or(ui.spacing().interact_size.y);
                let full = self.width.unwrap_or(side).max(side);
                Some((p, side, side + (full - side) * p))
            }
            _ => None,
        };
        // 「⌄」 자리는 펼친 만큼만 잡는다
        let unfolded = folded.map_or(1.0, |(p, ..)| p);
        let chevron_room = if self.scope.is_some() {
            20.0 * unfolded
        } else {
            0.0
        };
        margin.right += chevron_room as i8;
        // 고른 범위의 이름은 「⌄」 왼쪽에 작은 글자로. 이름만큼 칸이 늘어난다
        let chip = self.scope.as_ref().zip(self.id).map(|((at, names), id)| {
            let chosen = **at > 0;
            if chosen {
                let name = names[**at].clone();
                ui.data_mut(|d| d.insert_temp(id.with("scope_name"), name));
            }
            // 전체로 되돌릴 때도 마지막 이름을 지닌 채 줄어든다
            let name: String = ui
                .data(|d| d.get_temp(id.with("scope_name")))
                .unwrap_or_default();
            let font = egui::FontId::proportional(SCOPE_TEXT);
            let galley = ui
                .painter()
                .layout_no_wrap(name, font, egui::Color32::PLACEHOLDER);
            let width = crate::anim::tween(
                ui.ctx(),
                id.with("scope_w"),
                galley.size().x,
                crate::anim::FAST,
            );
            let shown =
                crate::anim::flag(ui.ctx(), id.with("scope_chip"), chosen, crate::anim::MOVE)
                    * unfolded;
            (galley, (width + SCOPE_GAP * 2.0) * shown, shown)
        });
        let extra = chip
            .as_ref()
            .map_or(0.0, |c| c.1)
            .min(f32::from(i8::MAX - margin.right))
            .round();
        margin.right += extra as i8;
        let mut edit = singleline(self.text).margin(margin);
        if let Some(width) = folded.map(|(.., width)| width).or(self.width) {
            edit = edit.desired_width(width + extra);
        }
        if let Some(id) = self.id {
            edit = edit.id(id);
        }
        let mut response = ui.add(edit);
        if let (Some((p, ..)), Some(id)) = (folded, self.id) {
            ui.data_mut(|d| d.insert_temp(id.with("side"), response.rect.height()));
            // 접혀 있는 동안은 글 칸이 아니라 누르는 아이콘이다
            if p < 0.5 && response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        {
            // 색 이모지 대신 글자색의 선으로 그린다
            let color = ui.visuals().weak_text_color();
            let stroke = egui::Stroke::new(1.5, color);
            // 접힌 아이콘에서는 돋보기가 칸 가운데에 선다
            let shift = folded.map_or(0.0, |(p, side, _)| {
                (side / 2.0 - 6.5 - icon_left) * (1.0 - p)
            });
            let left = response.rect.left() + icon_left + shift;
            let center = Pos2::new(left + 6.5, response.rect.center().y - 1.0);
            ui.painter().circle_stroke(center, 4.8, stroke);
            ui.painter().line_segment(
                [center + egui::vec2(3.5, 3.5), center + egui::vec2(7.0, 7.0)],
                stroke,
            );
        }
        let mut clear_at = response.rect;
        clear_at.max.x -= chevron_room + extra;
        if !self.text.is_empty() && clear_button(ui, response.id, clear_at) {
            self.text.clear();
            response.mark_changed();
            response.request_focus();
        }
        if let (Some((at, names)), Some(id), Some(popup)) = (self.scope, self.id, popup) {
            ui.data_mut(|d| d.insert_temp(id.with("field"), response.rect));
            if let Some((galley, _, shown)) = chip.filter(|c| c.2 > 0.01) {
                let right = response.rect.right() - 24.0;
                let line = right - extra;
                let area = egui::Rect::from_x_y_ranges(line..=right, response.rect.y_range());
                let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
                let half = SCOPE_TEXT * 0.6;
                painter.vline(
                    line + 1.0,
                    response.rect.center().y - half..=response.rect.center().y + half,
                    egui::Stroke::new(1.0, ui.visuals().weak_text_color().gamma_multiply(shown)),
                );
                let at_text = egui::pos2(
                    line + SCOPE_GAP,
                    response.rect.center().y - galley.size().y / 2.0,
                );
                painter.galley(
                    at_text,
                    galley,
                    crate::theme::accent().gamma_multiply(shown),
                );
                // 이름을 눌러도 범위 메뉴가 열린다
                if ui
                    .interact(area, popup.with("name"), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    egui::Popup::toggle_id(ui.ctx(), popup);
                }
            }
            // 접힌 아이콘에는 없다
            if unfolded > 0.5 && scope_button(ui, popup, response.rect, at, names, unfolded) {
                response.request_focus();
            }
        }
        response
    }
}

/// 검색 칸에 보이는 범위 이름의 글자 크기와 양옆 틈
const SCOPE_TEXT: f32 = 12.0;
const SCOPE_GAP: f32 = 7.0;

/// 검색 칸 오른쪽 끝의 범위 고르기. 고른 항목이 바뀌었으면 참
fn scope_button(
    ui: &mut egui::Ui,
    popup: egui::Id,
    field: egui::Rect,
    at: &mut usize,
    names: &[String],
    opacity: f32,
) -> bool {
    let center = Pos2::new(field.right() - 14.0, field.center().y);
    let area = egui::Rect::from_center_size(center, egui::Vec2::splat(22.0));
    let button = ui
        .interact(area, popup.with("button"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if *at > 0 {
        crate::theme::accent()
    } else if button.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = egui::Stroke::new(1.5, color.gamma_multiply(opacity));
    ui.painter().line(
        vec![
            center + egui::vec2(-4.0, -2.0),
            center + egui::vec2(0.0, 2.0),
            center + egui::vec2(4.0, -2.0),
        ],
        stroke,
    );
    let mut changed = false;
    // 메뉴의 오른쪽 끝을 검색 칸의 오른쪽 끝에 맞춘다. 왼쪽에 맞추면 칸 밖으로 삐져나온다
    let menu = egui::Popup::menu(&button)
        .id(popup)
        .align(egui::RectAlign::BOTTOM_END);
    menu.show(|ui| {
        ui.set_min_width(
            crate::widgets::longest_text(ui, names) + ui.spacing().button_padding.x * 2.0,
        );
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        for (index, name) in names.iter().enumerate() {
            if ui.selectable_label(index == *at, name).clicked() {
                changed = *at != index;
                *at = index;
                ui.close();
            }
        }
    });
    changed
}

/// 검색 칸 오른쪽 끝의 지우기: 옅은 원 위의 X. 눌렸으면 참
fn clear_button(ui: &mut egui::Ui, field: egui::Id, rect: egui::Rect) -> bool {
    let center = Pos2::new(rect.right() - 15.0, rect.center().y);
    let area = egui::Rect::from_center_size(center, egui::Vec2::splat(22.0));
    let button = ui
        .interact(area, field.with("clear"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let text = ui.visuals().strong_text_color();
    let disc = if button.hovered() { 0.20 } else { 0.12 };
    ui.painter()
        .circle_filled(center, 9.0, text.gamma_multiply(disc));
    let stroke = egui::Stroke::new(1.5, text.gamma_multiply(0.7));
    for end in [egui::vec2(3.0, 3.0), egui::vec2(3.0, -3.0)] {
        ui.painter()
            .line_segment([center - end, center + end], stroke);
    }
    button.clicked()
}

/// 프로그램의 모든 여러 줄 입력 칸
pub fn multiline(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::multiline(text).margin(area_margin())
}

/// 높이 `height`인 알약
pub fn pill_radius(height: f32) -> f32 {
    (height / 2.0).min(crate::theme::radius() * 4.0)
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// 굵은 글
pub fn heading(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(bold(size))
}

/// 바탕 위에서도 읽히는 머리글 색
pub fn caption(ui: &egui::Ui) -> Color32 {
    ui.visuals().text_color().gamma_multiply(0.85)
}

/// 패널을 불투명한 판으로 만드는 틀
pub fn card(ui: &egui::Ui, margin: egui::Margin, outer: egui::Margin) -> egui::Frame {
    glass_frame(ui, card_radius(), margin).outer_margin(outer)
}

/// 유리 판의 틀(옵션의 왼쪽 판과 같은 유리와 그림자)
pub fn glass_frame(ui: &egui::Ui, radius: f32, margin: egui::Margin) -> egui::Frame {
    egui::Frame::new()
        .fill(crate::glass::PANEL)
        .shadow(panel_shadow(ui.visuals().dark_mode))
        .corner_radius(radius)
        .inner_margin(margin)
}

/// 바탕이 비치는 패널의 틀
pub fn clear(margin: egui::Margin) -> egui::Frame {
    egui::Frame::new().inner_margin(margin)
}

/// 판 안에서 묶음을 가르는 굵은 소제목(옵션의 분류, 받기의 목록 묶음)
pub fn section_title(ui: &mut egui::Ui, title: &str) -> egui::Response {
    let color = caption(ui);
    ui.add(egui::Label::new(heading(title, 13.0).color(color)).selectable(false))
}

/// 접는 설정 묶음의 머리줄. 접으면 요약이 제목 옆에 올라온다
pub struct Fold<'a> {
    pub salt: &'static str,
    pub title: &'a str,
    pub help: Option<&'a str>,
    pub summary: &'a str,
    pub open: bool,
}

/// 머리줄까지 그린 묶음. `body`에 본문을 그려야 판이 닫힌다
pub struct FoldCard {
    card: egui::containers::frame::Prepared,
    state: egui::collapsing_header::CollapsingState,
}

impl FoldCard {
    pub fn body(mut self, content: impl FnOnce(&mut egui::Ui)) -> impl FnOnce(&mut egui::Ui) {
        self.state
            .show_body_unindented(&mut self.card.content_ui, content);
        move |ui| {
            self.card.end(ui);
        }
    }
}

/// 둥근 유리 판 하나에 머리줄을 그린다. `right`는 머리줄 오른쪽 끝의 조작. 머리줄을 눌렀으면 `true`
pub fn fold_head(
    ui: &mut egui::Ui,
    fold: Fold<'_>,
    right: impl FnOnce(&mut egui::Ui),
) -> (FoldCard, bool) {
    // 묶음끼리의 틈도 판 사이 틈과 같다
    if ui.min_rect().height() > 0.5 {
        ui.add_space(f32::from(GAP) - ui.spacing().item_spacing.y);
    }
    let mut card = glass_frame(ui, group_radius(), egui::Margin::same(10)).begin(ui);
    let inner = &mut card.content_ui;
    inner.set_width(inner.available_width());
    let id = inner.make_persistent_id(fold.salt);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        inner.ctx(),
        id,
        fold.open,
    );
    // 펼침의 기준은 설정 하나뿐이다
    state.set_open(fold.open);
    let mut clicked = false;
    inner.horizontal(|ui| {
        let size = egui::vec2(ui.spacing().indent, ui.spacing().interact_size.y);
        let (slot, arrow) = ui.allocate_exact_size(size, egui::Sense::click());
        let icon =
            Rect::from_center_size(slot.center(), egui::Vec2::splat(ui.spacing().icon_width));
        let title = ui.add(
            egui::Label::new(heading(fold.title, 13.0).color(caption(ui)))
                .selectable(false)
                .sense(egui::Sense::click()),
        );
        let openness = state.openness(ui.ctx());
        egui::collapsing_header::paint_default_icon(
            ui,
            openness,
            &arrow.clone().with_new_rect(icon),
        );
        clicked = arrow.clicked() || title.clicked();
        if let Some(note) = fold.help {
            title.clone().on_hover_text(note);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right(ui);
            // 남은 자리 어디를 눌러도 접힌다. 접었을 때 요약이 여기에 올라온다
            let rest = ui.available_rect_before_wrap();
            if rest.width() > 1.0 {
                clicked |= ui.allocate_rect(rest, egui::Sense::click()).clicked();
                let from = egui::pos2(title.rect.right() + 10.0, title.rect.center().y);
                crate::anim::rising_letters(
                    ui,
                    fold.salt,
                    fold.summary,
                    from,
                    (rest.right() - from.x).max(0.0),
                    !fold.open,
                );
            }
        });
    });
    (FoldCard { card, state }, clicked)
}

/// 이 `ui` 안의 글자를 모두 `by`pt 줄인다. 촘촘한 카드에서 디자인 포인트와 자리를 함께 얻는다
pub fn smaller_text(ui: &mut egui::Ui, by: f32) {
    for font in ui.style_mut().text_styles.values_mut() {
        font.size = (font.size - by).max(8.0);
    }
}

/// 떠 있는 조작 뒤의 유리 알약(옅은 그림자 포함)
pub fn glass_shape(rect: Rect, dark: bool) -> egui::Shape {
    let radius = pill_radius(rect.height());
    let shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 80 } else { 32 }),
    };
    egui::Shape::Vec(vec![
        shadow.as_shape(rect.shrink(3.0), radius).into(),
        egui::Shape::rect_filled(rect, radius, crate::glass::CAPSULE),
    ])
}

/// 옆에 세운 판(옵션 분류, 모델 왼쪽 판). `card`와 같은 유리와 그림자다
pub fn panel_shape(rect: Rect, dark: bool) -> egui::Shape {
    let radius = card_radius();
    egui::Shape::Vec(vec![
        panel_shadow(dark).as_shape(rect, radius).into(),
        egui::Shape::rect_filled(rect, radius, crate::glass::PANEL),
    ])
}

fn panel_shadow(dark: bool) -> egui::epaint::Shadow {
    // 판 사이가 좁아 큰 그림자는 패널 경계에서 잘려 보인다
    egui::epaint::Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 80 } else { 32 }),
    }
}

/// 내용을 그리기 전에 부른다.
pub fn glass(painter: &egui::Painter, rect: Rect, dark: bool) {
    painter.add(glass_shape(rect, dark));
}

/// 크기를 조절하는 패널의 선을 지운다(커서는 그대로). 돌려받은 모양은 패널 안에서 되돌려 쓴다.
pub fn hide_resize_lines(ui: &mut egui::Ui) -> std::sync::Arc<egui::Style> {
    let normal = ui.style().clone();
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.hovered.fg_stroke.width = 0.0;
    widgets.active.fg_stroke.width = 0.0;
    widgets.noninteractive.bg_stroke.width = 0.0;
    normal
}

pub fn cover(painter: &egui::Painter, texture: &egui::TextureHandle, rect: Rect, opacity: f32) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).max(rect.height() / size.y);
    let seen = rect.size() / (size * scale);
    let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), seen);
    painter.add(
        egui::epaint::RectShape::filled(rect, 0.0, Color32::WHITE.gamma_multiply(opacity))
            .with_texture(texture.id(), uv),
    );
}

/// 바탕에 깐 그림. 텍스처를 쥐고 있어, 다시 읽는 동안에도 바탕이 비지 않는다
#[derive(Clone, Default)]
struct Shown {
    now: Option<(PathBuf, egui::TextureHandle)>,
    before: Option<(PathBuf, egui::TextureHandle)>,
    since: f64,
}

const FADE: f64 = 0.45;

/// 창 바탕. 고른 그림이 있으면 흐리게 깔고, 바뀌거나 없어지면 겹쳐 넘어간다.
pub fn backdrop(ui: &egui::Ui, images: &mut images::Cache, picture: Option<&Path>) {
    backdrop_keyed(ui, images, picture, "backdrop");
}

static FLUID: std::sync::Mutex<Option<crate::fluid::Settings>> = std::sync::Mutex::new(None);

/// 흐르는 바탕의 값. 고르지 않았으면 `None`
pub fn set_fluid(settings: Option<crate::fluid::Settings>) {
    *FLUID.lock().unwrap() = settings;
}

pub fn fluid_chosen() -> bool {
    FLUID.lock().unwrap().is_some()
}

static WATER: std::sync::Mutex<Option<crate::water::Settings>> = std::sync::Mutex::new(None);

/// 물결 바탕의 값. 고르지 않았으면 `None`
pub fn set_water(settings: Option<crate::water::Settings>) {
    *WATER.lock().unwrap() = settings;
}

/// 바탕 그림을 덮는 바탕색의 진하기
fn backdrop_veil() -> f32 {
    (255.0 - BACKDROP as f32 * 1.05).clamp(60.0, 255.0) / 255.0
}

/// 앱 창의 바탕. 단색 위에 흐르는 바탕이나 물결을 겹치고, 고른 것이 바뀌면 겹쳐 넘어간다.
/// `covered`(창 안 전체 보기)는 보는 그림이 바탕이어야 해서 둘 다 걷는다.
/// `flowing`이 거짓이면 움직임만 멈춘다
pub fn ground(
    ui: &egui::Ui,
    images: &mut images::Cache,
    picture: Option<&Path>,
    covered: bool,
    flowing: bool,
) {
    let fluid = layer(ui, "fluid_ground", *FLUID.lock().unwrap(), covered);
    let water = layer(ui, "water_ground", *WATER.lock().unwrap(), covered);
    let fluid_full = matches!(fluid, Some((opacity, _)) if opacity >= 1.0);
    let water_full = matches!(water, Some((opacity, _)) if opacity >= 1.0);
    // 다 덮였으면 아래를 그리지 않는다. 창 전체의 단색을 남기면 바탕 위 단추가 평평한 색판이 된다
    if !fluid_full && !water_full {
        backdrop(ui, images, picture);
    }
    if let Some((opacity, settings)) = fluid {
        crate::fluid::paint(ui, ui.max_rect(), settings, opacity, flowing);
    }
    if let Some((opacity, settings)) = water {
        crate::water::paint(ui, ui.max_rect(), settings, opacity, flowing);
    }
}

/// 바탕 한 겹의 불투명도와 그릴 값. 다 걷혔으면 `None`
fn layer<T: Clone + Copy + Send + Sync + 'static>(
    ui: &egui::Ui,
    name: &str,
    chosen: Option<T>,
    covered: bool,
) -> Option<(f32, T)> {
    let key = egui::Id::unique(name);
    // 끄고 걷히는 동안에도 마지막 값으로 그린다
    if let Some(settings) = chosen {
        ui.data_mut(|d| d.insert_temp(key, settings));
    }
    let shown = chosen.is_some() && !covered;
    let opacity = crate::anim::tween(
        ui.ctx(),
        key.with("opacity"),
        f32::from(u8::from(shown)),
        crate::anim::MOVE,
    );
    let settings = ui.data(|d| d.get_temp::<T>(key))?;
    (opacity > 0.0).then_some((opacity, settings))
}

/// 창마다 따로 겹쳐 넘기도록 `name`으로 상태를 나눈 바탕.
pub fn backdrop_keyed(
    ui: &egui::Ui,
    images: &mut images::Cache,
    picture: Option<&Path>,
    name: &str,
) {
    let rect = ui.max_rect();
    let back = palette(ui).back;
    ui.painter().rect_filled(rect, 0.0, back);
    let key = egui::Id::unique(name);
    let now = ui.input(|i| i.time);
    let mut shown: Shown = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    if shown.now.as_ref().map(|(path, _)| path.as_path()) != picture {
        // 새 그림을 다 읽기 전에는 지금 것을 그대로 둔다
        let next = match picture {
            Some(path) => match images.get(path, images::BACKDROP) {
                Picture::Ready(texture) => Some(Some((path.to_path_buf(), texture.clone()))),
                _ => None,
            },
            None => Some(None),
        };
        if let Some(next) = next {
            shown = Shown {
                before: shown.now.take(),
                now: next,
                since: now,
            };
            ui.data_mut(|d| d.insert_temp(key, shown.clone()));
        }
    }
    let t = ((now - shown.since) / FADE).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    // 새 그림이 있으면 옛 그림 위에 겹쳐 올리고, 없으면 옛 그림이 흐려진다
    let leaving = if shown.now.is_some() { 1.0 } else { 1.0 - t };
    let mut any = false;
    for (layer, opacity) in [
        (shown.before.as_ref().filter(|_| t < 1.0), leaving),
        (shown.now.as_ref(), t),
    ] {
        if let Some((_, texture)) = layer {
            cover(ui.painter(), texture, rect, opacity);
            any = true;
        }
    }
    if any {
        // 100이면 150/255만큼 덮는다. 글이 묻히지 않게 아주 걷어 내지는 않는다
        ui.painter()
            .rect_filled(rect, 0.0, back.gamma_multiply(backdrop_veil()));
    }
}

/// 그림을 그린다. 가리키는 동안에는 커지며 떠오르고, 가리킨 쪽으로 기울며 빛이 비친다
/// 지금부터 그리는 것들의 시작 자리
pub fn mark(ui: &egui::Ui) -> egui::layers::ShapeIdx {
    ui.painter().add(egui::Shape::Noop)
}

/// 바탕의 상대 휘도가 이보다 낮으면 흰 글자를 쓴다
const WHITE_UNDER: f32 = 0.3;

/// 보는 그림이 바탕일 때, `area` 뒤의 색을 재서 `from` 뒤의 글자를 대비가 뚜렷한 쪽으로 바꾼다.
/// `behind`는 바탕에 깐 그림, `covered`는 그림 자체가 글자 뒤에 있는지다. 색은 서서히 넘어간다
pub fn readable_over(
    ui: &egui::Ui,
    images: &images::Cache,
    behind: Option<&Path>,
    from: egui::layers::ShapeIdx,
    area: Rect,
    covered: bool,
    salt: &str,
) {
    let back = palette(ui).back;
    let luminance = behind
        .and_then(|path| images.backdrop_color(path, area, ui.ctx().content_rect()))
        .map(|picture| {
            let veil = backdrop_veil();
            let under = [back.r(), back.g(), back.b()].map(|c| f32::from(c) / 255.0);
            let linear = |i: usize| {
                let c = picture[i] * (1.0 - veil) + under[i] * veil;
                if c <= 0.040_45 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(0) + 0.7152 * linear(1) + 0.0722 * linear(2)
        });
    // 셈으로는 0.179에서 갈리지만, 중간 밝기에서는 그림자를 깐 흰 글자가 검은 글자보다 잘 읽힌다
    let dim = covered || luminance.is_some_and(|l| l < WHITE_UNDER);
    // 어두운 테마의 밝은 글자는 밝은 바탕 위에서 어둡게 바꾼다
    let bright = !dim && ui.visuals().dark_mode && luminance.is_some();
    for (name, wanted, ink) in [
        ("white", dim, Color32::WHITE),
        ("black", bright, Color32::from_rgb(28, 28, 30)),
    ] {
        let amount = crate::anim::tween(
            ui.ctx(),
            egui::Id::unique(("ink", salt, name)),
            f32::from(u8::from(wanted)),
            FADE as f32,
        );
        if amount > 0.001 {
            repaint_ink(ui, from, ink, amount);
        }
    }
}

/// `from` 뒤의 무채색 글자와 선을 `ink` 쪽으로 `amount`만큼 바꾼다. 흰색이면 아래에 그림자를 깐다
fn repaint_ink(ui: &egui::Ui, from: egui::layers::ShapeIdx, ink: Color32, amount: f32) {
    use egui::Shape;
    let grey = |c: Color32| c.r().abs_diff(c.g()) < 24 && c.g().abs_diff(c.b()) < 24;
    fn paint(shape: &mut Shape, color: &dyn Fn(Color32) -> Color32) {
        match shape {
            Shape::Vec(all) => all.iter_mut().for_each(|s| paint(s, color)),
            Shape::Text(text) => {
                let own = text.override_text_color.unwrap_or_else(|| {
                    let job = &text.galley.job;
                    job.sections
                        .first()
                        .map(|s| s.format.color)
                        .filter(|c| *c != Color32::PLACEHOLDER)
                        .unwrap_or(text.fallback_color)
                });
                text.override_text_color = Some(color(own));
            }
            Shape::Circle(circle) if circle.fill != Color32::TRANSPARENT => {
                circle.fill = color(circle.fill);
            }
            Shape::LineSegment { stroke, .. } => stroke.color = color(stroke.color),
            Shape::Path(path) => {
                if let egui::epaint::ColorMode::Solid(c) = path.stroke.color {
                    path.stroke.color = egui::epaint::ColorMode::Solid(color(c));
                }
            }
            Shape::Rect(rect) if rect.stroke.width > 0.0 => {
                rect.stroke.color = color(rect.stroke.color);
            }
            _ => {}
        }
    }
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        let drawn: Vec<_> = list
            .all_entries()
            .skip(from.0 + 1)
            .map(|c| (c.clip_rect, c.shape.clone()))
            .collect();
        let mut shadows = Vec::new();
        for (step, alpha) in [(1.0, 70), (2.5, 22)] {
            if ink != Color32::WHITE {
                break;
            }
            let alpha = (alpha as f32 * amount) as u32;
            for turn in 0..8 {
                let offset = egui::Vec2::angled(turn as f32 * std::f32::consts::TAU / 8.0) * step;
                for (_, shape) in &drawn {
                    // 단추를 가리킬 때의 바탕은 그림자를 만들지 않는다
                    if matches!(shape, Shape::Rect(r) if r.stroke.width <= 0.0) {
                        continue;
                    }
                    let mut copy = shape.clone();
                    paint(&mut copy, &|c| {
                        Color32::from_black_alpha((u32::from(c.a()) * alpha / 255) as u8)
                    });
                    copy.translate(offset);
                    shadows.push(copy);
                }
            }
        }
        let clip = drawn.iter().fold(Rect::NOTHING, |a, (c, _)| a.union(*c));
        list.set(from, clip.expand(4.0), Shape::Vec(shadows));
        for index in from.0 + 1..end {
            list.mutate_shape(egui::layers::ShapeIdx(index), |c| {
                paint(&mut c.shape, &|own| {
                    if grey(own) {
                        own.lerp_to_gamma(ink.gamma_multiply(f32::from(own.a()) / 255.0), amount)
                    } else {
                        own
                    }
                });
            });
        }
    });
}

/// `from` 뒤에 그린 것들을 `center` 기준으로 키우고 옮긴다. 픽셀에 맞춘 **뒤에** 변환해야 글자와
/// 사각형이 따로 1px씩 튀지 않는다(상위 모델 자문).
pub fn scale_since(
    ui: &egui::Ui,
    from: egui::layers::ShapeIdx,
    center: Pos2,
    scale: f32,
    offset: egui::Vec2,
) {
    if (scale - 1.0).abs() < 1e-4 && offset.length() < 1e-3 {
        return;
    }
    let transform = egui::emath::TSTransform::new(center.to_vec2() * (1.0 - scale) + offset, scale);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        list.transform_after_rounding_range(from, end, transform);
    });
}

pub fn tilted_picture(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: Rect,
    texture: egui::TextureId,
    strength: f32,
    area: Option<Rect>,
) {
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    tilted_part(ui, response, rect, texture, whole, strength, area);
}

/// `tilted_picture`와 같되 그림의 일부(`uv`, 0~1)만 그린다. 칸을 채우려고 넘치는 쪽을 잘라 낼 때 쓴다
pub fn tilted_part(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: Rect,
    texture: egui::TextureId,
    uv: Rect,
    strength: f32,
    area: Option<Rect>,
) {
    // 카드 전체(`area`)에 올려도 그림 위에 올린 것과 같이 떠오르고 빛이 따라간다
    let pointed = match area {
        Some(area) => ui.ctx().rect_contains_pointer(ui.layer_id(), area),
        None => response.contains_pointer(),
    };
    let p = crate::anim::flag(
        ui.ctx(),
        response.id.with("tilt"),
        pointed,
        crate::anim::FAST,
    );
    if p <= 0.01 {
        crate::theme::picture_part(ui.painter(), texture, rect, uv);
        return;
    }
    // 큰 카드는 비율이 아니라 몇 점만 커지고 기운다
    let longest = rect.width().max(rect.height()).max(1.0);
    let grow = (6.0 / longest).min(0.04) * strength * p;
    let lifted = Rect::from_center_size(
        rect.center() - egui::vec2(0.0, 2.0 * strength * p),
        rect.size() * (1.0 + grow),
    );
    let radius = crate::theme::radius()
        .min(lifted.width().min(lifted.height()) / 4.0)
        .max(0.0);
    // 벗어난 뒤에도 마지막 자리를 두고, 자리는 조금 늦게 따라가 마우스와 함께 떨지 않는다
    let id = response.id.with("tilt_at");
    let goal = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|_| pointed)
        .map(|at| at - rect.center())
        .or_else(|| ui.data(|d| d.get_temp(id.with("goal"))))
        .unwrap_or(egui::Vec2::ZERO);
    ui.data_mut(|d| d.insert_temp(id.with("goal"), goal));
    let at = rect.center()
        + egui::vec2(
            crate::anim::tween(ui.ctx(), id.with("x"), goal.x.round(), 0.12),
            crate::anim::tween(ui.ctx(), id.with("y"), goal.y.round(), 0.12),
        );
    let tilt = ((at - rect.center()) / (rect.size() / 2.0).max(egui::Vec2::splat(1.0)))
        .clamp(egui::Vec2::splat(-1.0), egui::Vec2::splat(1.0))
        * if strength < 1.0 { 0.08 } else { 0.5 * strength }
        * p;
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha((35.0 * p) as u8),
    };
    ui.painter().add(shadow.as_shape(lifted, radius));
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    ui.painter().add(sheet(
        lifted,
        radius,
        tilt,
        Some((texture, uv)),
        pixel,
        |_| Color32::WHITE,
    ));
    // 빛은 모델 카드와 갤러리 카드가 같다. `strength`는 움직임만 줄인다
    let reach = lifted.width().max(lifted.height()) * 1.1;
    ui.painter()
        .add(sheet(lifted, radius, tilt, None, pixel, |point: Pos2| {
            let near = (1.0 - point.distance(at) / reach).clamp(0.0, 1.0);
            Color32::from_white_alpha((near * near * 80.0 * p) as u8)
        }));
}

/// 둥근 사각형을 격자로 나눠 `tilt`만큼 원근을 준다. egui는 직접 만든 그물의 가장자리를 다듬지 않아
/// 바깥에 1픽셀짜리 투명한 띠를 둘러 계단을 없앤다
fn sheet(
    rect: Rect,
    radius: f32,
    tilt: egui::Vec2,
    texture: Option<(egui::TextureId, Rect)>,
    pixel: f32,
    color: impl Fn(Pos2) -> Color32,
) -> egui::Shape {
    const CORNER: u32 = 8;
    const MIDDLE: u32 = 14;
    // 모서리에는 점을 촘촘히 두어야 곡선이 꺾여 보이지 않는다
    let stops = |length: f32| -> Vec<f32> {
        let near: Vec<f32> = (0..CORNER)
            .map(|i| {
                radius
                    * (1.0 - (std::f32::consts::FRAC_PI_2 * (1.0 - i as f32 / CORNER as f32)).sin())
            })
            .collect();
        let mut all = near.clone();
        all.extend(
            (0..=MIDDLE).map(|i| radius + (length - radius * 2.0) * i as f32 / MIDDLE as f32),
        );
        all.extend(near.iter().rev().map(|d| length - d));
        all
    };
    let (xs, ys) = (stops(rect.width()), stops(rect.height()));
    let (columns, rows) = (xs.len() as u32, ys.len() as u32);
    let inner = rect.shrink(radius);
    let half = (rect.size() / 2.0).max(egui::Vec2::splat(1.0));
    // 작은 카드의 기울기는 그대로 두고, 큰 카드는 움직이는 거리가 늘지 않게 한다
    let bend = (8.0 / half.x.max(half.y)).min(0.1);
    let place = |flat: Pos2| {
        let d = flat - rect.center();
        rect.center() + d / (1.0 - (d.x / half.x * tilt.x + d.y / half.y * tilt.y) * bend)
    };
    let vertex = |flat: Pos2, pos: Pos2, color: Color32| egui::epaint::Vertex {
        pos,
        uv: if let Some((_, part)) = texture {
            part.lerp_inside(egui::vec2(
                (flat.x - rect.left()) / rect.width(),
                (flat.y - rect.top()) / rect.height(),
            ))
        } else {
            egui::epaint::WHITE_UV
        },
        color,
    };
    let mut mesh = egui::Mesh {
        texture_id: texture.map(|(id, _)| id).unwrap_or_default(),
        ..Default::default()
    };
    let mut flats = Vec::new();
    for y in &ys {
        for x in &xs {
            let mut flat = rect.min + egui::vec2(*x, *y);
            let near = flat.clamp(inner.min, inner.max);
            if (flat - near).length() > radius {
                flat = near + (flat - near).normalized() * radius;
            }
            flats.push(flat);
            mesh.vertices.push(vertex(flat, place(flat), color(flat)));
        }
    }
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let i = row * columns + column;
            mesh.add_triangle(i, i + 1, i + columns);
            mesh.add_triangle(i + 1, i + columns + 1, i + columns);
        }
    }
    // 둘레를 한 바퀴 도는 점들
    let mut edge: Vec<u32> = (0..columns).collect();
    edge.extend((1..rows).map(|r| r * columns + columns - 1));
    edge.extend((0..columns - 1).rev().map(|c| (rows - 1) * columns + c));
    edge.extend((1..rows - 1).rev().map(|r| r * columns));
    let points: Vec<Pos2> = edge
        .iter()
        .map(|&i| mesh.vertices[i as usize].pos)
        .collect();
    let count = points.len();
    let outer = mesh.vertices.len() as u32;
    for (n, &i) in edge.iter().enumerate() {
        // 겹친 점을 건너뛰어 바깥 방향을 구한다
        let apart = |step: usize| {
            (1..count)
                .map(|k| points[(n + k * step) % count])
                .find(|p| p.distance(points[n]) > 0.01)
                .unwrap_or(points[n])
        };
        let along = apart(1) - apart(count - 1);
        let out = egui::vec2(along.y, -along.x).normalized();
        let flat = flats[i as usize];
        mesh.vertices
            .push(vertex(flat, points[n] + out * pixel, Color32::TRANSPARENT));
    }
    for n in 0..count {
        let next = (n + 1) % count;
        mesh.add_triangle(edge[n], outer + n as u32, edge[next]);
        mesh.add_triangle(edge[next], outer + n as u32, outer + next as u32);
    }
    egui::Shape::mesh(mesh)
}

/// `turned_picture`가 돌려 그리는 그림 위의 한 점(돌리기 전 자리 `flat`)이 화면에서 놓이는 자리
pub fn turned_point(rect: Rect, angle: f32, depth: f32, flat: Pos2) -> Pos2 {
    let (sin, cos) = angle.sin_cos();
    let d = flat - rect.center();
    let near = depth / (depth + d.x * sin);
    rect.center() + egui::vec2(d.x * cos * near, d.y * near)
}

/// 세로축을 중심으로 돌려 원근을 준 그림(뷰어 아래 띠의 부채꼴 썸네일). `angle`이 양수면 오른쪽 가장자리가
/// 안쪽으로 물러난다. 모서리는 곡률 설정을 따르고, 가장자리는 1픽셀 번져 계단이 없다.
pub fn turned_picture(
    painter: &egui::Painter,
    rect: Rect,
    texture: Option<egui::TextureId>,
    color: Color32,
    angle: f32,
    depth: f32,
) {
    const ARC: usize = 6;
    let pixel = 1.0 / painter.ctx().pixels_per_point();
    let corner = crate::theme::radius()
        .min(rect.width().min(rect.height()) / 4.0)
        .max(0.0);
    let (sin, cos) = angle.sin_cos();
    let project = |flat: Pos2| {
        let d = flat - rect.center();
        let near = depth / (depth + d.x * sin);
        rect.center() + egui::vec2(d.x * cos * near, d.y * near)
    };
    let inner = rect.shrink(corner);
    let mut flats = Vec::new();
    for (center, from) in [
        (inner.right_top(), 270.0_f32),
        (inner.right_bottom(), 0.0),
        (inner.left_bottom(), 90.0),
        (inner.left_top(), 180.0),
    ] {
        for step in 0..=ARC {
            let a = (from + 90.0 * step as f32 / ARC as f32).to_radians();
            flats.push(center + egui::vec2(a.cos(), a.sin()) * corner);
        }
    }
    let uv = |flat: Pos2| {
        if texture.is_some() {
            Pos2::new(
                (flat.x - rect.left()) / rect.width().max(1.0),
                (flat.y - rect.top()) / rect.height().max(1.0),
            )
        } else {
            egui::epaint::WHITE_UV
        }
    };
    let mut mesh = egui::Mesh {
        texture_id: texture.unwrap_or_default(),
        ..Default::default()
    };
    mesh.vertices.push(egui::epaint::Vertex {
        pos: project(rect.center()),
        uv: uv(rect.center()),
        color,
    });
    let points: Vec<Pos2> = flats.iter().map(|f| project(*f)).collect();
    let count = points.len();
    for (flat, pos) in flats.iter().zip(&points) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: *pos,
            uv: uv(*flat),
            color,
        });
    }
    for n in 0..count {
        let along = points[(n + 1) % count] - points[(n + count - 1) % count];
        let out = egui::vec2(along.y, -along.x).normalized();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: points[n] + out * pixel,
            uv: uv(flats[n]),
            color: Color32::TRANSPARENT,
        });
    }
    let outer = count as u32 + 1;
    for n in 0..count as u32 {
        let next = (n + 1) % count as u32;
        mesh.add_triangle(0, 1 + n, 1 + next);
        mesh.add_triangle(1 + n, outer + n, 1 + next);
        mesh.add_triangle(1 + next, outer + n, outer + next);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 탭 화면의 왼쪽·오른쪽·아래 바깥 여백(사용자 지시 2026-12-07: 20 고정)
pub const EDGE: i8 = 20;
/// 판과 판 사이의 틈(가로·세로 같다). 판의 윗선은 위 줄에서 이만큼 아래다
pub const GAP: i8 = 8;
/// 아래에 뜨는 알약(선택·알림·진행)의 밑면과 창 아래 끝의 거리. 판(`EDGE`) 안쪽에 뜬다
pub const FLOAT_BOTTOM: f32 = 32.0;

/// 카드 아랫줄 같은 덧글: 본문보다 2pt 작다(`Small`은 너무 작다)
pub fn note_font(ui: &egui::Ui) -> egui::FontId {
    let body = egui::TextStyle::Body.resolve(ui.style());
    egui::FontId::new(body.size - 2.0, body.family)
}

/// 카드 덧글의 글꼴. `width`에 다 안 들어가는 긴 줄만 들어갈 만큼 끊김 없이 줄인다(본문보다 4pt 작은 크기까지)
pub fn note_fit(ui: &egui::Ui, text: &str, width: f32) -> egui::FontId {
    let mut font = note_font(ui);
    let natural = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x;
    if natural > width {
        let fitted = (font.size * width / natural * 4.0).floor() / 4.0;
        font.size = fitted.max(font.size - 2.0);
    }
    font
}

/// 판 끝까지 내려가는 목록의 아래 빈 자리. 선택 알약이 떠 있으면 마지막 줄이 가려지지 않게 더 비운다
pub fn list_foot(ui: &egui::Ui, id: &str, selecting: bool) -> egui::Margin {
    let up = crate::anim::tween(
        ui.ctx(),
        egui::Id::unique(("list_foot", id)),
        if selecting { 1.0 } else { 0.0 },
        crate::anim::MOVE * 1.5,
    );
    let mut margin = ui.spacing().scroll.content_margin;
    margin.bottom = 12 + (up * (crate::model_manage::BAR + 8.0)).round() as i8;
    margin
}

/// 편집 화면 밖 탭의 판 배치: 도구줄·본문·옆 칸이 바탕 위에 따로 뜬다
pub fn board(ui: &egui::Ui, left: i8, right: i8, top: i8, bottom: i8) -> egui::Frame {
    card(
        ui,
        egui::Margin::same(12),
        egui::Margin {
            left,
            right,
            top,
            bottom,
        },
    )
}

/// 한 판 안의 도구줄과 내용 사이에 긋는 얇은 선
pub fn hairline(ui: &mut egui::Ui) {
    ui.add_space(f32::from(GAP));
    let (line, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    let color = ui.visuals().text_color().gamma_multiply(0.14);
    ui.painter().rect_filled(line, 0.0, color);
    ui.add_space(f32::from(GAP));
}

/// 판 안의 부품이 판과 같은 바탕색을 쓰게 한다
pub fn on_card(ui: &mut egui::Ui) {
    let card = palette(ui).card;
    ui.visuals_mut().panel_fill = card;
}
