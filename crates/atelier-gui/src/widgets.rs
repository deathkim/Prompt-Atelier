//! 여러 화면에서 함께 쓰는 작은 부품.

use crate::model_library::{self, Choice, LoraPick, MenuTop};
use crate::thumbs::Previews;
use atelier_core::profile::Profile;
use atelier_core::{i18n, t};
use eframe::egui;

pub fn stars_sized(ui: &mut egui::Ui, owner: &str, rating: Option<u8>, cell: f32) -> Option<u8> {
    crate::anim::star_row_sized(ui, owner, rating, cell, |count| {
        t!("widgets.stars", count = count)
    })
}

/// 즐겨찾기는 어디서나 하트 아이콘 하나로 보인다(켜면 붉게). 글자 「즐겨찾기」는 오른쪽 클릭 메뉴 같은 서브 메뉴에서만 쓴다.
pub fn heart_toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    heart(ui, on, true)
}

/// 목록을 즐겨찾기만 보이게 거르는 하트. 카드의 하트처럼 켜면 색이 차오르며 한 번 부푼다
pub fn heart_filter(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    heart(ui, on, true)
}

fn heart(ui: &mut egui::Ui, on: &mut bool, soft: bool) -> egui::Response {
    let size = egui::vec2(22.0, ui.spacing().interact_size.y);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    let popped = response.id.with("pop");
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
        if *on && soft {
            crate::anim::restart_appear(ui.ctx(), popped);
        }
    }
    // 색은 켤 때도 끌 때도 서서히. 켜는 순간에는 감쇠 스프링으로 한 번 부푼다
    let p = if soft {
        crate::anim::flag(ui.ctx(), response.id.with("red"), *on, crate::anim::MICRO)
    } else {
        f32::from(*on)
    };
    let color = ui
        .visuals()
        .weak_text_color()
        .lerp_to_gamma(egui::Color32::from_rgb(235, 90, 110), p);
    let swell = if soft { swell(ui, popped, *on) } else { 1.0 };
    let from = crate::look::mark(ui);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "♥",
        egui::FontId::proportional(17.0),
        color,
    );
    crate::look::scale_since(ui, from, rect.center(), swell, egui::Vec2::ZERO);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, "♥"));
    response
}

/// 켠 직후 감쇠 스프링으로 한 번 부푸는 배율
fn swell(ui: &egui::Ui, popped: egui::Id, on: bool) -> f32 {
    let now = ui.input(|i| i.time);
    let t = ui
        .data(|d| d.get_temp::<f64>(popped))
        .map_or(1.0, |at| (now - at) as f32);
    if t < 0.6 && on {
        ui.ctx().request_repaint();
        1.0 + 0.4 * (-7.0 * t).exp() * (10.0 * t).sin()
    } else {
        1.0
    }
}

/// 카드 그림 왼쪽 위의 즐겨찾기. 켜져 있으면 늘 보이고, 아니면 카드를 가리킬 때만 빈 하트가 나타난다.
/// 누르면 `true`
pub fn card_heart(
    ui: &mut egui::Ui,
    id: egui::Id,
    picture: egui::Rect,
    pointed: bool,
    on: bool,
    compact: bool,
) -> bool {
    // 자세히 보기의 작은 그림에서는 하트를 75%로 줄여 모서리 쪽으로 붙인다
    let k = if compact { 0.75 } else { 1.0 };
    let shown = crate::anim::flag(
        ui.ctx(),
        id.with("shown"),
        pointed || on,
        crate::anim::MICRO,
    );
    if shown <= 0.01 {
        return false;
    }
    let area = egui::Rect::from_min_size(
        picture.left_top()
            + if compact {
                egui::vec2(-1.75, -2.0)
            } else {
                egui::vec2(2.0, 2.0)
            },
        egui::vec2(26.0, 24.0) * k,
    );
    let response = ui
        .interact(area, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // 원 두 개와 아래 꼭짓점. 날카롭게 되돌아가는 점이 있으면 윤곽선이 뾰족하게 튄다
    let heart = |center: egui::Pos2| -> Vec<egui::Pos2> {
        let arc = |x: f32, from: f32, to: f32| {
            (0..=14).map(move |i| {
                let a = (from + (to - from) * i as f32 / 14.0).to_radians();
                egui::vec2(x + 3.8 * a.cos(), -2.0 + 3.8 * a.sin())
            })
        };
        std::iter::once(egui::vec2(0.0, 6.4))
            .chain(arc(-3.2, 138.0, 327.0))
            .chain(arc(3.2, 213.0, 402.0))
            .map(|at| center + at * 1.15 * k)
            .collect()
    };
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(shown);
    let red = egui::Color32::from_rgb(235, 90, 110);
    let center = area.center();
    let outline = |painter: &egui::Painter, center: egui::Pos2, stroke: egui::Stroke| {
        let points = heart(center);
        let (left, right) = points[1..].split_at(15);
        for side in [left, right] {
            let mut line = side.to_vec();
            if side.first() == left.first() {
                line.insert(0, points[0])
            } else {
                line.push(points[0])
            }
            painter.add(egui::Shape::line(line, stroke));
        }
    };
    let popped = id.with("pop");
    if response.clicked() && !on {
        crate::anim::restart_appear(ui.ctx(), popped);
    }
    let swell = swell(ui, popped, on);
    let mark = crate::look::mark(ui);
    outline(
        &painter,
        center + egui::vec2(0.5, 1.0),
        egui::Stroke::new(2.6, egui::Color32::from_black_alpha(130)),
    );
    let fill = crate::anim::flag(ui.ctx(), id.with("fill"), on, crate::anim::MICRO);
    if fill > 0.01 {
        let points = heart(center);
        // 가운데에서 부채꼴로 채운다(하트는 가운데에서 모든 둘레가 보인다)
        let color = red.gamma_multiply(fill);
        let middle = center - egui::vec2(0.0, 1.0);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(middle, color);
        for point in &points {
            mesh.colored_vertex(*point, color);
        }
        let count = points.len() as u32;
        for i in 0..count {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
        }
        painter.add(mesh);
    }
    let line = egui::Color32::WHITE.lerp_to_gamma(red, fill);
    outline(&painter, center, egui::Stroke::new(1.6, line));
    crate::look::scale_since(ui, mark, center, swell, egui::Vec2::ZERO);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "♥"));
    response.clicked()
}

/// 빈 목록의 안내. 남은 자리의 가운데(상하좌우)에 놓는다.
pub fn centered_message(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    ui.allocate_ui_with_layout(
        ui.available_size(),
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            ui.add(
                egui::Label::new(text)
                    .halign(egui::Align::Center)
                    .selectable(false),
            )
        },
    )
    .response
}

/// 카드에 올렸을 때·고른 때의 바탕 자리. 카드보다 조금 넓히되(`CARD_BACK`) 옆 카드와의 틈 `gap`과
/// 아래 줄과의 틈의 반을 넘지 않아 이웃 바탕과 겹치지 않는다
pub fn card_back(ui: &egui::Ui, card: egui::Rect, gap: f32) -> egui::Rect {
    let side = (gap / 2.0 - 1.0).clamp(0.0, CARD_BACK);
    let down = (ui.spacing().item_spacing.y / 2.0 - 0.5).clamp(0.0, CARD_BACK);
    card.expand2(egui::vec2(side, down))
}

/// 카드 바탕이 카드 밖으로 넓어지는 가장 큰 폭
const CARD_BACK: f32 = 8.0;

/// 켜고 끄는 알약. 꺼져 있어도 유리 바탕이 있고, 올림·반동 효과를 받는다.
/// 켜진 색은 분할 선택의 고른 칸과 같은 강조색, 글자는 그 위에서 읽히는 색(흰색)이고, 켜고 끌 때 서서히 바뀐다
pub fn toggle_pill(ui: &mut egui::Ui, on: bool, label: impl Into<String>) -> egui::Response {
    let label = label.into();
    // 바탕(유리)과 올림은 단추가 그리고, 강조색 막과 그 위의 글자를 켜진 정도만큼 덧그린다
    let response = ui.add(
        egui::Button::new(label.clone())
            .frame_when_inactive(true)
            .lifted(),
    );
    let lit = crate::anim::flag(ui.ctx(), response.id.with("lit"), on, crate::anim::FAST);
    if lit > 0.002 {
        // 가리켜 커진 만큼 막과 글자도 함께 커진다
        let grown = egui::tv::scale_of(ui.ctx(), response.id);
        let rect =
            egui::Rect::from_center_size(response.rect.center(), response.rect.size() * grown);
        let accent = crate::theme::accent();
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            crate::look::pill_radius(rect.height()),
            accent.gamma_multiply(lit),
        );
        let mut font = egui::TextStyle::Button.resolve(ui.style());
        font.size *= grown;
        let normal = ui.visuals().widgets.inactive.text_color();
        let color = normal.lerp_to_gamma(crate::anim::readable_on(accent), lit);
        let galley = painter.layout_no_wrap(label, font, color);
        painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    response
}

/// 그림 위에 얹는 유리 단추(원·알약). 올리면 떠오르고 빛이 번진다. 안의 그림은 `icon`이 그린다.
/// `enabled`가 아니면 흐리게 두고 누르지 못한다.
pub fn glass_icon(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    enabled: bool,
    icon: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    let dark = ui.visuals().dark_mode;
    let lift = egui::tv::begin(ui);
    ui.painter().add(crate::look::glass_shape(rect, dark));
    let ink = ui
        .visuals()
        .strong_text_color()
        .gamma_multiply(if enabled { 1.0 } else { 0.4 });
    icon(ui.painter(), rect, ink);
    if let Some(lift) = lift {
        egui::tv::end(
            ui,
            lift,
            &response,
            egui::CornerRadius::from(rect.height() / 2.0),
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 카드 위 선택 동그라미의 반지름
pub const PICK_RADIUS: f32 = 10.0;

/// 선택 모드의 동그라미 표시: 빈 동그라미가 옅게 나타나고(`choosing`), 고르면 색이 차오른다(`pick`).
/// 모델 카드와 갤러리 카드가 같이 쓴다. `radius`는 카드에서 `PICK_RADIUS`, 자세히 보기에서는 줄 앞에서 자라나는 크기.
pub fn pick_circle(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    choosing: f32,
    pick: f32,
) {
    if choosing <= 0.01 || radius <= 0.5 {
        return;
    }
    let k = radius / PICK_RADIUS;
    // 세로 그림의 옆 흰 바탕에서도 보이게 옅은 어둠을 먼저 깐다
    painter.circle_filled(
        center,
        radius,
        egui::Color32::from_black_alpha(70).gamma_multiply(choosing),
    );
    painter.circle(
        center,
        radius,
        crate::theme::accent()
            .gamma_multiply(pick)
            .gamma_multiply(choosing),
        egui::Stroke::new(1.5, egui::Color32::WHITE.gamma_multiply(choosing)),
    );
    if pick > 0.01 {
        let ink = egui::Stroke::new(2.0, egui::Color32::WHITE.gamma_multiply(pick * choosing));
        painter.line(
            vec![
                center + egui::vec2(-4.0, 0.0) * k,
                center + egui::vec2(-1.0, 3.0) * k,
                center + egui::vec2(4.5, -3.0) * k,
            ],
            ink,
        );
    }
}

#[derive(Clone)]
struct Lasso<K> {
    start: egui::Pos2,
    base: Vec<K>,
}

/// 선택 모드에서 빈 곳이나 고르지 않은 카드를 끌면 사각형이 그려지고 닿는 카드가 골라진다.
/// 끄는 동안 고른 전체를 돌려준다. Ctrl·Shift를 누른 채 시작하면 앞서 고른 것을 남긴다.
/// `grab`은 그 점에서 끌기를 시작해도 되는지(이미 고른 카드 위에서는 옮기기가 먼저다).
/// 카드를 다 그린 뒤에 부른다.
pub fn lasso<K: Clone + PartialEq + Send + Sync + 'static>(
    ui: &egui::Ui,
    id: egui::Id,
    view: egui::Rect,
    cards: &[(K, egui::Rect)],
    chosen: &[K],
    grab: impl Fn(egui::Pos2) -> bool,
) -> Option<Vec<K>> {
    let key = id.with("lasso");
    let mut state: Option<Lasso<K>> = ui.data(|d| d.get_temp(key));
    let (pressed, origin, now, down, modifiers) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
            i.modifiers,
        )
    });
    if pressed
        && let Some(at) = origin
        && view.contains(at)
        && ui.rect_contains_pointer(view)
        && grab(at)
    {
        state = Some(Lasso {
            start: at,
            base: if modifiers.ctrl || modifiers.shift {
                chosen.to_vec()
            } else {
                Vec::new()
            },
        });
    }
    if !down {
        ui.data_mut(|d| d.remove::<Lasso<K>>(key));
        return None;
    }
    let state = state?;
    let reached = now.filter(|now| (*now - state.start).length() >= 6.0);
    let result = reached.map(|now| {
        let band = egui::Rect::from_two_pos(state.start, now);
        let mut all = state.base.clone();
        for (card, rect) in cards {
            if band.intersects(*rect) && !all.contains(card) {
                all.push(card.clone());
            }
        }
        let painter = ui.painter().with_clip_rect(view);
        let accent = crate::theme::accent();
        painter.rect(
            band,
            crate::theme::radius().min(6.0),
            accent.gamma_multiply(0.16),
            egui::Stroke::new(1.0, accent),
            egui::StrokeKind::Inside,
        );
        ui.ctx().request_repaint();
        all
    });
    ui.data_mut(|d| d.insert_temp(key, state));
    result
}

/// 순위 값 255: 자리와 상관없이 처음부터 「⋯」 메뉴 안에 둔다.
pub const ALWAYS_FOLDED: u8 = 255;

/// 한 줄 도구줄. 좁아서 넘치면 접는 순위가 큰 것부터 끝의 「⋯」 메뉴로 들어간다(순위 0은 접지 않는다).
/// `items`에는 지금 보이는 것만 넣는다. `draw`의 마지막 인자는 메뉴 안에서 그리는지다.
pub fn overflow_row(
    ui: &mut egui::Ui,
    id_src: &str,
    items: &[(&'static str, u8)],
    draw: impl FnMut(&mut egui::Ui, &'static str, bool),
) {
    overflow_row_split(ui, id_src, items, 0, draw);
}

/// `overflow_row`와 같되, 마지막 `right`개는 줄의 오른쪽 끝에 붙인다.
pub fn overflow_row_split(
    ui: &mut egui::Ui,
    id_src: &str,
    items: &[(&'static str, u8)],
    right: usize,
    mut draw: impl FnMut(&mut egui::Ui, &'static str, bool),
) {
    const DOTS: f32 = 30.0;
    let id = ui.make_persistent_id(("overflow", id_src));
    let room = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    // 너비는 직접 그려 본 값을 기억해 쓴다. 글자 크기를 바꿔도 따라온다.
    let widths: Vec<f32> = items
        .iter()
        .map(|(key, _)| ui.data(|d| d.get_temp(id.with(key))).unwrap_or(0.0))
        .collect();
    // 우선순위 255는 처음부터 「⋯」 안에 둔다
    let mut folded: Vec<bool> = items
        .iter()
        .map(|(_, rank)| *rank == ALWAYS_FOLDED)
        .collect();
    loop {
        let mut total: f32 = widths
            .iter()
            .zip(&folded)
            .filter(|(_, f)| !**f)
            .map(|(w, _)| w + gap)
            .sum::<f32>()
            - gap;
        if folded.contains(&true) {
            total += DOTS + gap;
        }
        if total <= room + 0.5 {
            break;
        }
        let next = (0..items.len())
            .filter(|i| !folded[*i] && items[*i].1 > 0 && items[*i].1 != ALWAYS_FOLDED)
            .max_by_key(|i| items[*i].1);
        match next {
            Some(i) => folded[i] = true,
            None => break,
        }
    }
    let mut changed = false;
    // 오른쪽 묶음 앞에 둘 빈칸. 너비를 아직 모르는 단추가 있으면 그 프레임은 버리고 다시 그린다
    let shown = || (0..items.len()).filter(|i| !folded[*i]);
    let known = shown().all(|i| widths[i] > 0.0);
    let used: f32 = shown().map(|i| widths[i] + gap).sum::<f32>() - gap
        + if folded.contains(&true) {
            DOTS + gap
        } else {
            0.0
        };
    let start = items.len() - right;
    if right > 0 && !known {
        ui.ctx().request_discard("overflow_split");
    }
    let mut spare = (right > 0 && known).then(|| (room - used).max(0.0));
    ui.horizontal(|ui| {
        for (index, (key, _)) in items.iter().enumerate() {
            if folded[index] {
                continue;
            }
            if index >= start
                && let Some(spare) = spare.take()
            {
                ui.add_space(spare);
            }
            let width = ui.scope(|ui| draw(ui, key, false)).response.rect.width();
            if (width - widths[index]).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(id.with(key), width));
                changed = true;
            }
        }
        if folded.contains(&true) {
            let dots = crate::anim::dots_button(ui, id_src, true);
            egui::Popup::menu(&dots).show(|ui| {
                for (index, (key, _)) in items.iter().enumerate() {
                    if folded[index] {
                        draw(ui, key, true);
                    }
                }
            });
        }
    });
    if changed {
        ui.ctx().request_discard("overflow_row");
    }
}

/// 한 줄에 값 둘: 「이름 [값] 이름2 [값2]」. 첫 이름은 왼쪽 열에, 둘째 이름은 입력 열 가운데에 놓는다.
pub fn pair(
    ui: &mut egui::Ui,
    label: &str,
    second_label: &str,
    first: impl FnOnce(&mut egui::Ui, f32),
    second: impl FnOnce(&mut egui::Ui, f32),
) {
    field(ui, label, |ui, width| {
        let gap = ui.spacing().item_spacing.x;
        let font = egui::TextStyle::Body.resolve(ui.style());
        let name = ui
            .painter()
            .layout_no_wrap(
                second_label.to_owned(),
                font,
                ui.visuals().weak_text_color(),
            )
            .size()
            .x;
        let each = ((width - name - gap * 2.0) / 2.0).max(40.0);
        ui.horizontal(|ui| {
            first(ui, each);
            ui.label(egui::RichText::new(second_label).weak());
            second(ui, each);
        });
    });
}

/// 주사위 아이콘 단추(새 시드). 눌렀으면 true.
pub fn dice_icon(ui: &mut egui::Ui, tip: &str) -> bool {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let lift = egui::tv::begin(ui);
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let body = egui::Rect::from_center_size(rect.center(), egui::vec2(side * 0.62, side * 0.62));
    // 누르면 4분의 1바퀴 구른다. 정사각형이라 끝 모습은 처음과 같다
    let spun = response.id.with("spin");
    if response.clicked() {
        crate::anim::restart_appear(ui.ctx(), spun);
    }
    let turn = egui::emath::Rot2::from_angle(
        std::f32::consts::FRAC_PI_2 * crate::anim::appear(ui.ctx(), spun, crate::anim::FAST),
    );
    let at = |x: f32, y: f32| body.center() + turn * (egui::vec2(x, y) * body.width());
    let edge = vec![
        at(-0.5, -0.38),
        at(-0.38, -0.5),
        at(0.38, -0.5),
        at(0.5, -0.38),
        at(0.5, 0.38),
        at(0.38, 0.5),
        at(-0.38, 0.5),
        at(-0.5, 0.38),
    ];
    ui.painter().add(egui::Shape::closed_line(
        edge,
        egui::Stroke::new(1.4, color),
    ));
    for (dx, dy) in [
        (-0.2, -0.2),
        (0.2, -0.2),
        (0.0, 0.0),
        (-0.2, 0.2),
        (0.2, 0.2),
    ] {
        ui.painter().circle_filled(at(dx, dy), 1.3, color);
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, crate::theme::radius().into());
    }
    response.on_hover_text(tip).clicked()
}
/// 생성 프리셋의 이름. 번역이 있으면 그것을, 사용자가 만든 프리셋은 파일의 이름을 쓴다.
pub fn preset_name(profile: &Profile) -> String {
    let key = format!("preset.{}.name", profile.id);
    if i18n::has(&key) {
        i18n::text(&key, &[])
    } else {
        profile.name.clone()
    }
}

pub fn preset_notes(profile: &Profile) -> Vec<String> {
    let translated: Vec<String> = (1..)
        .map(|n| format!("preset.{}.note.{n}", profile.id))
        .take_while(|key| i18n::has(key))
        .map(|key| i18n::text(&key, &[]))
        .collect();
    if translated.is_empty() {
        profile.notes.clone()
    } else {
        translated
    }
}

/// 원 안의 물음표. 마우스를 올리거나, 클릭하거나, 키보드로 눌러 설명을 본다.
pub fn help(ui: &mut egui::Ui, text: &str) {
    let text = &sentence_lines(ui, text);
    let side = ui.text_style_height(&egui::TextStyle::Body);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let lift = egui::tv::begin(ui);
    let active = response.hovered() || response.has_focus();
    let color = if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    ui.painter()
        .circle_stroke(rect.center(), side * 0.42, egui::Stroke::new(1.2, color));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(side * 0.62),
        color,
    );
    if let Some(lift) = lift {
        egui::tv::end_flat(ui, lift, &response);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    egui::Popup::menu(&response).show(|ui| {
        // 창을 글 너비에 맞춘다. 오른쪽에 빈 자리를 남기지 않는다
        let font = egui::TextStyle::Body.resolve(ui.style());
        let widest = ui
            .painter()
            .layout(text.to_string(), font, egui::Color32::WHITE, HELP_WIDTH)
            .size()
            .x;
        ui.set_max_width(widest.ceil() + 1.0);
        ui.add(egui::Label::new(text).wrap());
    });
    if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response)) {
        response.on_hover_text(text);
    }
}

/// 줄 안의 작은 아이콘 단추. 되돌리기 아이콘과 같은 모양(가리키면 바탕, 올림)이고 이름은 툴팁으로만 보인다.
/// 그림은 `paint`가 칸과 색을 받아 그린다
pub fn glyph_icon(
    ui: &mut egui::Ui,
    hint: &str,
    paint: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) -> bool {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let color = icon_color(ui, &response, true);
    let lift = egui::tv::begin(ui);
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    paint(ui.painter(), rect, color);
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, crate::theme::radius().into());
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    response.on_hover_text(hint).clicked()
}

/// 글자 높이에 맞춘 아이콘 그림 칸. 단추 칸(`interact_size.y`)보다 작게 그려 옆 제목 글자보다 커 보이지 않는다
fn glyph_box(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.height() * 0.56))
}

/// 문서(분석 원문): 오른쪽 위가 접힌 종이와 글줄 둘
pub fn paint_document(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let r = glyph_box(rect);
    let w = r.height() * 0.78;
    let page = egui::Rect::from_center_size(r.center(), egui::vec2(w, r.height()));
    let fold = w * 0.36;
    let stroke = egui::Stroke::new(1.3, color);
    let outline = vec![
        page.left_top(),
        page.right_top() - egui::vec2(fold, 0.0),
        page.right_top() + egui::vec2(0.0, fold),
        page.right_bottom(),
        page.left_bottom(),
        page.left_top(),
    ];
    painter.add(egui::Shape::line(outline, stroke));
    painter.line_segment(
        [
            page.right_top() - egui::vec2(fold, 0.0),
            page.right_top() + egui::vec2(-fold, fold),
        ],
        stroke,
    );
    painter.line_segment(
        [
            page.right_top() + egui::vec2(-fold, fold),
            page.right_top() + egui::vec2(0.0, fold),
        ],
        stroke,
    );
    for y in [0.58, 0.8] {
        let at = page.top() + page.height() * y;
        painter.line_segment(
            [
                egui::pos2(page.left() + w * 0.24, at),
                egui::pos2(page.right() - w * 0.24, at),
            ],
            stroke,
        );
    }
}

/// 전구(추천 문장): 둥근 유리와 아래 받침 두 줄
pub fn paint_bulb(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let r = glyph_box(rect);
    let stroke = egui::Stroke::new(1.3, color);
    let radius = r.width() * 0.34;
    let center = egui::pos2(r.center().x, r.top() + radius);
    painter.circle_stroke(center, radius, stroke);
    let neck = r.width() * 0.17;
    for y in [r.bottom() - r.height() * 0.2, r.bottom()] {
        painter.line_segment(
            [
                egui::pos2(center.x - neck, y),
                egui::pos2(center.x + neck, y),
            ],
            stroke,
        );
    }
}

fn icon_color(ui: &egui::Ui, response: &egui::Response, enabled: bool) -> egui::Color32 {
    if !enabled {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    } else if response.hovered() || response.has_focus() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    }
}

/// 눈 아이콘. `closed`면 빗금 친 눈(숨김)이다. 성인용 블러 알약과 같은 한 쌍(`model_sheet::eye_glyph`)이다.
pub fn paint_eye(painter: &egui::Painter, rect: egui::Rect, closed: bool, color: egui::Color32) {
    crate::model_sheet::eye_glyph(painter, rect, color, !closed);
}

/// 숫자 칸 옆의 둥근 「‹」「›」. `enabled`가 거짓이면 흐리고 눌러도 `false`다.
pub fn step_button(ui: &mut egui::Ui, up: bool, enabled: bool) -> bool {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::click());
    let lift = egui::tv::begin(ui);
    let fade = if enabled { 1.0 } else { 0.4 };
    ui.painter()
        .rect_filled(rect, side / 2.0, crate::glass::BUTTON.gamma_multiply(fade));
    let stroke = egui::Stroke::new(1.5, ui.visuals().strong_text_color().gamma_multiply(fade));
    let c = rect.center();
    let sign = if up { 1.0 } else { -1.0 };
    ui.painter().line_segment(
        [
            c + egui::vec2(-1.8 * sign, -3.6),
            c + egui::vec2(1.8 * sign, 0.0),
        ],
        stroke,
    );
    ui.painter().line_segment(
        [
            c + egui::vec2(1.8 * sign, 0.0),
            c + egui::vec2(-1.8 * sign, 3.6),
        ],
        stroke,
    );
    if enabled && let Some(lift) = lift {
        egui::tv::end_flat(ui, lift, &response);
    }
    response.clicked() && enabled
}

/// 값을 처음으로 되돌리는 아이콘(둥글게 말린 화살표). 눌렀으면 `true`.
/// 이미 처음 값이면 자리만 두고 보이지 않는다. 값을 바꾸면 제 중심에서 돌며 짙어진다.
pub fn reset_icon(ui: &mut egui::Ui, hint: &str, enabled: bool) -> bool {
    reset_icon_response(ui, hint, enabled).clicked() && enabled
}

/// `reset_icon`과 같되 응답을 그대로 돌려준다(커서 등을 호출한 쪽이 정할 때)
pub fn reset_icon_response(ui: &mut egui::Ui, hint: &str, enabled: bool) -> egui::Response {
    reset_icon_keyed(ui, hint, enabled, None)
}

/// 값이 바뀔 때에만 자리를 만드는 곳은 `key`로 나타남의 상태를 둔다
pub fn reset_icon_keyed(
    ui: &mut egui::Ui,
    hint: &str,
    enabled: bool,
    key: Option<egui::Id>,
) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    let key = key.unwrap_or(response.id);
    let shown = crate::anim::flag(ui.ctx(), key.with("rise"), enabled, crate::anim::MOVE);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, hint));
    if shown <= 0.0 {
        return response;
    }
    let color = icon_color(ui, &response, true).gamma_multiply(shown);
    let center = rect.center();
    let radius = side * 0.27;
    // 누르면 화살표가 한 바퀴 돈다
    let spun = response.id.with("spun");
    let now = ui.input(|i| i.time);
    if response.clicked() && enabled {
        ui.data_mut(|d| d.insert_temp(spun, now));
    }
    let t = ui
        .data(|d| d.get_temp::<f64>(spun))
        .map_or(1.0, |at| ((now - at) as f32 / 0.45).clamp(0.0, 1.0));
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    let turn = std::f32::consts::TAU * egui::emath::easing::cubic_out(t);
    let at = |t: f32| center + radius * egui::vec2(t.cos(), t.sin());
    // 나타나고 사라질 때는 원의 중심에서 반 바퀴 돈다
    let coming = (shown - 1.0) * std::f32::consts::PI;
    let (start, sweep) = (0.55_f32 + turn + coming, 5.2_f32);
    let points: Vec<egui::Pos2> = (0..=20)
        .map(|i| at(start + sweep * i as f32 / 20.0))
        .collect();
    let stroke = egui::Stroke::new(1.5, color);
    ui.painter().add(egui::Shape::line(points, stroke));
    // 화살촉은 호가 끝나는 곳에서 진행 방향의 반대로 벌어진다
    let end = start + sweep;
    let (tip, forward, outward) = (
        at(end),
        egui::vec2(-end.sin(), end.cos()),
        egui::vec2(end.cos(), end.sin()),
    );
    for side_sign in [-1.0_f32, 1.0] {
        ui.painter().line_segment(
            [
                tip,
                tip - forward * radius * 0.55 + outward * radius * 0.5 * side_sign,
            ],
            stroke,
        );
    }
    if enabled {
        response.on_hover_text(hint)
    } else {
        response
    }
}

/// 끌어서 순서를 바꾸는 손잡이(점 여섯 개). 누르고 끌면 `dragged()`가 된다.
/// 켜고 끄는 알약 스위치. 배치가 바뀌어도 손잡이의 움직임이 이어지게 `key`로 상태를 둔다
pub fn switch_keyed(ui: &mut egui::Ui, value: &mut bool, key: egui::Id) -> egui::Response {
    switch_with(ui, value, false, Some(key))
}

fn switch_with(
    ui: &mut egui::Ui,
    value: &mut bool,
    bounce: bool,
    key: Option<egui::Id>,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(34.0, 20.0), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let key = key.unwrap_or(response.id);
    let on = crate::anim::flag(ui.ctx(), key, *value, crate::anim::FAST);
    let off = crate::look::palette(ui).line;
    let fill = off.lerp_to_gamma(crate::theme::accent(), on);
    let lift = bounce.then(|| egui::tv::begin(ui)).flatten();
    ui.painter().rect_filled(rect, 10.0, fill);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, on);
    ui.painter().circle(
        egui::pos2(x, rect.center().y),
        8.0,
        egui::Color32::WHITE,
        egui::Stroke::new(0.5, egui::Color32::from_gray(150)),
    );
    if let Some(lift) = lift {
        egui::tv::end_flat(ui, lift, &response);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *value, ""));
    response
}

pub fn warning_color(ui: &egui::Ui) -> egui::Color32 {
    ui.visuals().warn_fg_color
}

/// 테이크 그림이 가리켰을 때 커지는 비율의 상한. 작게 두어 이웃 줄을 덮지 않는다.
const THUMB_GROW: f32 = 0.04;

/// 테이크 목록의 한 줄: 작은 그림 모서리에 번호표. 제목과 설명은 호출한 쪽의 툴팁에 있다.
/// `picture`가 그림 칸에 그림을 그린다(결과가 없으면 빈 칸).
pub fn version_row(
    ui: &mut egui::Ui,
    selected: bool,
    number: u64,
    title: &str,
    picture: &mut dyn FnMut(&mut egui::Ui, egui::Rect),
) -> egui::Response {
    const PICTURE: egui::Vec2 = egui::vec2(44.0, 50.0);
    let body = egui::TextStyle::Body.resolve(ui.style());
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), PICTURE.y + 14.0),
        egui::Sense::click(),
    );
    // 고른 줄의 배경은 호출한 쪽이 하나만 그려 줄 사이로 미끄러뜨린다. 누르고 난 줄에는 어떤 배경도 깔지 않는다
    let frame = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, rect.center().y - PICTURE.y / 2.0),
        PICTURE,
    );
    // 가리키면 작은 그림과 번호표가 물방울처럼 커진다(배경을 깔지 않고 그림만 자란다)
    let lift = egui::tv::begin(ui);
    if ui.is_rect_visible(frame) {
        picture(ui, frame);
    }
    // 번호표: 그림 왼쪽 위 모서리에 걸친 작은 원
    let digits = number.to_string();
    let number_galley = ui.painter().layout_no_wrap(
        digits,
        egui::FontId::proportional(body.size * 0.72),
        egui::Color32::WHITE,
    );
    let side = 17.0f32.max(number_galley.size().x + 8.0);
    let badge = egui::Rect::from_min_size(
        frame.left_top() + egui::vec2(-5.0, -5.0),
        egui::vec2(side, 17.0),
    );
    ui.painter().rect_filled(
        badge,
        8.5,
        if selected {
            crate::theme::accent()
        } else {
            egui::Color32::from_gray(90)
        },
    );
    ui.painter().galley(
        badge.center() - number_galley.size() / 2.0,
        number_galley,
        egui::Color32::WHITE,
    );
    if let Some(lift) = lift {
        egui::tv::end_flat_at(ui, lift, &response, frame, THUMB_GROW);
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!("{number} {title}"),
        )
    });
    response
}

/// 너비에 들어가는 카드 수와, 남는 자리를 고르게 나눈 틈(양 끝 포함). 탐색기처럼 오른쪽에 큰 여백이 남지 않는다.
pub fn spread(width: f32, side: f32, least: f32) -> (usize, f32) {
    let columns = (((width - least) / (side + least)).floor() as usize).max(1);
    let gap = ((width - columns as f32 * side) / (columns as f32 + 1.0)).max(0.0);
    (columns, gap)
}

/// 위쪽 줄의 프로그램 상태 글 색: 실행 중, 바뀌는 중, 그 밖
pub fn state_color(ui: &egui::Ui, up: bool, changing: bool) -> egui::Color32 {
    let dark = ui.visuals().dark_mode;
    match (up, changing) {
        (true, _) if dark => egui::Color32::from_rgb(80, 190, 110),
        (true, _) => egui::Color32::from_rgb(25, 130, 65),
        (_, true) if dark => egui::Color32::from_rgb(225, 180, 60),
        (_, true) => egui::Color32::from_rgb(150, 95, 0),
        _ => ui.visuals().weak_text_color(),
    }
}

pub fn warning(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(warning_color(ui))).wrap());
}

// ───────────── 항목 | 입력 배치 ─────────────

/// 옵션 줄에서 나눔선과 내용 사이에 더 두는 여백. 선 위와 아래에 똑같이 두어 내용이 가운데에 선다
pub const OPTION_PAD: f32 = 3.0;

/// 이름 열과 입력 열 사이의 여백
const FORM_GAP: f32 = 10.0;
const FORM_NARROWEST: f32 = 120.0;
/// 이름 열이 차지할 수 있는 가장 큰 몫. 이보다 긴 이름은 줄을 바꾼다
const FORM_LABEL_SHARE: f32 = 0.45;

/// 이름 열의 너비를 함께 쓰는 줄 묶음의 상태
#[derive(Clone, Copy, Default)]
struct Labels {
    /// 지금 쓰는 너비 (지난번에 잰 가장 긴 이름)
    shared: f32,
    /// 이번에 그리면서 잰 가장 긴 이름
    longest: f32,
}

fn current_form() -> egui::Id {
    egui::Id::unique("current_form")
}

/// 안에서 그리는 `항목 | 입력` 줄들의 이름 열을 가장 긴 이름에 맞춘다.
pub fn form<R>(ui: &mut egui::Ui, name: &str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let key = egui::Id::unique(("form", name));
    let outer: Option<egui::Id> = ui.data(|d| d.get_temp(current_form()));
    ui.data_mut(|d| {
        let labels: Labels = d.get_temp(key).unwrap_or_default();
        d.insert_temp(
            key,
            Labels {
                longest: 0.0,
                ..labels
            },
        );
        d.insert_temp(current_form(), key);
    });
    let result = content(ui);
    let changed = ui.data_mut(|d| {
        match outer {
            Some(outer) => {
                d.insert_temp(current_form(), outer);
            }
            None => {
                d.remove::<egui::Id>(current_form());
            }
        }
        let labels: Labels = d.get_temp(key).unwrap_or_default();
        let changed = (labels.longest - labels.shared).abs() > 0.5;
        d.insert_temp(
            key,
            Labels {
                shared: labels.longest,
                ..labels
            },
        );
        changed
    });
    if changed {
        // 어긋난 화면은 보이지 않고 다시 그린다
        ui.ctx().request_discard("form label width");
        ui.ctx().request_repaint();
    }
    result
}

/// 지금 보이지 않는 이름의 자리도 열에 잡아 둔다(줄이 바뀌어도 값 열이 옆으로 옮겨 가지 않게)
pub fn reserve_label(ui: &egui::Ui, label: &str) {
    label_width(ui, label, ui.available_width());
}

/// 이번 줄의 이름 열 너비. 묶음 밖에서는 이 이름에 맞춘다.
fn label_width(ui: &egui::Ui, label: &str, total: f32) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x;
    let own = if label.is_empty() {
        0.0
    } else {
        text.ceil() + 1.0
    };
    let shared = ui.data_mut(|d| {
        let key: egui::Id = d.get_temp(current_form())?;
        let mut labels: Labels = d.get_temp(key).unwrap_or_default();
        labels.longest = labels.longest.max(own);
        d.insert_temp(key, labels);
        Some(labels.shared.max(own))
    });
    shared.unwrap_or(own).min(total * FORM_LABEL_SHARE).floor()
}

fn row_gutter_key() -> egui::Id {
    egui::Id::unique("row_gutter")
}

fn last_row_key() -> egui::Id {
    egui::Id::unique("last_setting_row")
}

/// 이 다음에 그리는 설정 줄의 오른쪽에 비워 둘 너비
pub fn set_row_gutter(ctx: &egui::Context, width: f32) {
    ctx.data_mut(|d| d.insert_temp(row_gutter_key(), width));
}

/// 방금 그린 설정 줄의 첫 줄 자리
pub fn last_row(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp(last_row_key()))
}

/// `항목 | 입력` 한 줄의 틀. 이름은 오른쪽에 맞추고, `content`에는 입력 열의 너비를 준다.
fn two_columns<R>(
    ui: &mut egui::Ui,
    label: &str,
    narrowest: f32,
    content: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    let total = ui.available_width();
    let left = label_width(ui, label, total);
    // 줄 오른쪽 끝에 늘 같은 자리의 초기화 아이콘을 두는 화면은 그만큼 값 칸을 좁힌다
    let gutter = ui
        .data(|d| d.get_temp::<f32>(row_gutter_key()))
        .unwrap_or(0.0);
    let width = (total - left - FORM_GAP - gutter).max(narrowest);
    let height = ui.spacing().interact_size.y;
    // 이름의 첫 줄을 입력의 첫 줄과 높이 가운데로 맞춘다
    let drop = ((height - ui.text_style_height(&egui::TextStyle::Body)) / 2.0).max(0.0);
    let tip = ui.data_mut(|d| d.remove_temp::<String>(label_tip()));
    // 편집 화면의 설정 묶음은 목록 모양이다: 이름은 왼쪽에 붙이고, 줄 사이에 들여 그은 선을 둔다
    let listed = ui
        .data(|d| d.get_temp::<egui::Id>(current_form()))
        .is_some_and(|form| {
            [
                "settings",
                "options",
                "model_info",
                "style_edit",
                "style_save",
                "comfy_setup",
                "upscale",
            ]
            .iter()
            .any(|name| form == egui::Id::unique(("form", name)))
        });
    // 편집 화면의 설정 묶음과 옵션에는 줄 사이 선을 긋지 않는다. 옵션은 간격과 올린 줄의 띠로 나눈다
    let form: Option<egui::Id> = ui.data(|d| d.get_temp(current_form()));
    let options = form == Some(egui::Id::unique(("form", "options")));
    let ruled = listed && !options && form != Some(egui::Id::unique(("form", "settings")));
    if ruled && !label.is_empty() && ui.min_rect().height() > 4.0 {
        let (line, _) = ui.allocate_exact_size(egui::vec2(total, 1.0), egui::Sense::hover());
        let ends = line.left() + 2.0..=line.right() + 10.0;
        ui.painter()
            .with_clip_rect(line.expand2(egui::vec2(12.0, 1.0)))
            .hline(
                ends,
                line.center().y,
                egui::Stroke::new(1.0, crate::look::palette(ui).line),
            );
    }
    if options {
        ui.add_space(OPTION_PAD);
    }
    let band = ui.painter().add(egui::Shape::Noop);
    let side = if listed {
        egui::Align::Min
    } else {
        egui::Align::Max
    };
    let mut used = 0.0;
    let row = ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            egui::vec2(left, height),
            egui::Layout::top_down(side),
            |ui| {
                ui.set_width(left);
                if !label.is_empty() {
                    ui.add_space(drop);
                    let order = if listed {
                        egui::Layout::left_to_right(egui::Align::Min)
                    } else {
                        egui::Layout::right_to_left(egui::Align::Min)
                    };
                    ui.with_layout(order, |ui| {
                        ui.spacing_mut().interact_size.y = 0.0;
                        let name = ui.add(egui::Label::new(label).wrap().halign(side));
                        if let Some(tip) = &tip {
                            hover_rows(name, tip);
                        }
                    });
                }
            },
        );
        ui.add_space(FORM_GAP);
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                ui.set_width(width);
                let out = ui.scope(|ui| content(ui, width));
                used = out.response.rect.right();
                out.inner
            },
        )
        .inner
    });
    if options {
        let mut area = row.response.rect.expand2(egui::vec2(
            8.0,
            OPTION_PAD + ui.spacing().item_spacing.y / 2.0,
        ));
        // 초기화 아이콘 자리까지 띠에 넣는다
        area.max.x += gutter;
        // 이름이 빈 줄이 여럿이라 줄의 자동 id로 가른다
        let id = row.response.id.with("band");
        let over = crate::anim::flag(
            ui.ctx(),
            id,
            ui.rect_contains_pointer(area),
            crate::anim::FAST,
        );
        if over > 0.0 {
            let fill = crate::look::palette(ui).line.gamma_multiply(0.45 * over);
            ui.painter().set(
                band,
                egui::Shape::rect_filled(area, crate::theme::radius(), fill),
            );
        }
    }
    // 첫 줄의 자리. 오른쪽 끝은 조절칸이 실제로 차지한 곳이다(초기화 아이콘이 바로 옆에 선다)
    let first = egui::Rect::from_min_max(
        row.response.rect.min,
        egui::pos2(used, row.response.rect.top() + height),
    );
    ui.data_mut(|d| d.insert_temp(last_row_key(), first));
    row.inner
}

/// 설명이 물음표 없이 이름의 툴팁인 줄(편집 화면의 설정 열).
pub fn field_tip<R>(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    content: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    ui.data_mut(|d| d.insert_temp(label_tip(), tip.to_owned()));
    two_columns(ui, label, FORM_NARROWEST, content)
}

/// 탭 글자가 있는 설명은 `항목 | 뜻` 두 칸으로 놓고 두 칸 모두 왼쪽에 맞춘다.
fn hover_rows(response: egui::Response, tip: &str) {
    if !tip.contains('\t') {
        response.on_hover_text(tip);
        return;
    }
    response.on_hover_ui(|ui| {
        // 줄 간격은 입력 부품 높이가 아니라 글 높이를 따른다
        ui.spacing_mut().interact_size.y = 0.0;
        egui::Grid::new("tip_rows").num_columns(2).show(ui, |ui| {
            for (name, meaning) in tip
                .lines()
                .map(|line| line.split_once('\t').unwrap_or((line, "")))
            {
                ui.add(egui::Label::new(name).extend());
                ui.add(egui::Label::new(meaning).extend());
                ui.end_row();
            }
        });
    });
}

fn label_tip() -> egui::Id {
    egui::Id::unique("form_label_tip")
}

/// `항목 | 입력` 한 줄. `content`에는 입력 열의 너비를 준다. 입력 부품은 그 너비를 채운다.
pub fn field<R>(
    ui: &mut egui::Ui,
    label: &str,
    content: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    two_columns(ui, label, FORM_NARROWEST, content)
}

/// 설정 화면의 한 줄. 설정 열에는 부품을 왼쪽부터 놓고, 자리가 없으면 줄을 바꾼다.
pub fn setting(ui: &mut egui::Ui, label: &str, content: impl FnOnce(&mut egui::Ui)) {
    two_columns(ui, label, 160.0, |ui, _| {
        ui.horizontal_wrapped(|ui| {
            content(ui);
            let on = ui.is_enabled();
            ui.data_mut(|d| d.insert_temp(last_row_off_key(), !on));
        });
    });
}

fn last_row_off_key() -> egui::Id {
    egui::Id::unique("last_setting_row_off")
}

/// 방금 그린 설정 줄의 조절칸이 비활성이었는지
pub fn last_row_off(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(last_row_off_key()))
        .unwrap_or(false)
}

/// 슬라이더 손잡이의 반지름
const KNOB: f32 = 9.0;

/// 가는 선과 흰 손잡이의 슬라이더. 위치는 0~1이고, 색 줄은 `from`에서 손잡이까지만 칠한다.
/// 바뀌었으면 새 위치를 돌려준다. 누른 뒤에는 좌우 키로 `key_step`씩 옮긴다.
pub fn slider(ui: &mut egui::Ui, width: f32, at: f32, from: f32, key_step: f32) -> Option<f32> {
    tinted_slider(ui, width, at, from, key_step, crate::theme::accent())
}

/// 색 줄의 색을 정하는 슬라이더
pub fn tinted_slider(
    ui: &mut egui::Ui,
    width: f32,
    at: f32,
    from: f32,
    key_step: f32,
    tint: egui::Color32,
) -> Option<f32> {
    tinted_slider_with_reset(ui, width, at, from, key_step, tint).0
}

/// `tinted_slider`와 같되, 손잡이(동그라미)를 두 번 눌렀는지도 돌려준다
pub fn tinted_slider_with_reset(
    ui: &mut egui::Ui,
    width: f32,
    at: f32,
    from: f32,
    key_step: f32,
    tint: egui::Color32,
) -> (Option<f32>, bool) {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, ui.spacing().interact_size.y),
        egui::Sense::click_and_drag(),
    );
    let track = egui::Rangef::new(rect.left() + KNOB, rect.right() - KNOB);
    let mut picked = None;
    if response.clicked() || response.dragged() {
        response.request_focus();
        picked = response
            .interact_pointer_pos()
            .map(|p| ((p.x - track.min) / track.span().max(1.0)).clamp(0.0, 1.0));
    }
    if response.has_focus() {
        keep_arrows(ui, response.id);
        let step = ui.input_mut(|i| {
            i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) as f32
                - i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) as f32
        });
        if step != 0.0 {
            picked = Some((at + step * key_step).clamp(0.0, 1.0));
        }
    }
    let shown = picked.unwrap_or(at).clamp(0.0, 1.0);
    let x = |t: f32| egui::lerp(track, t);
    let y = rect.center().y;
    let palette = crate::look::palette(ui);
    let painter = ui.painter();
    painter.line_segment(
        [egui::pos2(track.min, y), egui::pos2(track.max, y)],
        egui::Stroke::new(4.0, palette.line),
    );
    let (a, b) = (x(from.clamp(0.0, 1.0)), x(shown));
    painter.line_segment(
        [egui::pos2(a.min(b), y), egui::pos2(a.max(b), y)],
        egui::Stroke::new(4.0, tint),
    );
    let knob = egui::pos2(x(shown), y);
    let shadow = egui::epaint::Shadow {
        offset: [0, 1],
        blur: 5,
        spread: 0,
        color: egui::Color32::from_black_alpha(60),
    };
    painter.add(shadow.as_shape(
        egui::Rect::from_center_size(knob, egui::Vec2::splat(KNOB * 2.0)),
        KNOB,
    ));
    let ring = egui::Stroke::new(0.5, egui::Color32::from_gray(150));
    painter.circle(knob, KNOB, egui::Color32::WHITE, ring);
    let on_knob = response
        .interact_pointer_pos()
        .is_some_and(|p| p.distance(knob) <= KNOB + 4.0);
    (picked, response.double_clicked() && on_knob)
}

/// 정수 값의 슬라이더와 오른쪽의 숫자 입력 칸. 칸 너비는 가장 큰 값에 맞춘다. 바뀌었으면 true.
pub fn whole_slider(ui: &mut egui::Ui, value: &mut u32, most: u32, suffix: &str) -> bool {
    let at = *value as f32 / most as f32;
    let picked = slider(ui, 170.0, at, 0.0, 1.0 / most as f32);
    if let Some(t) = picked {
        *value = (t * most as f32).round() as u32;
    }
    let longest = [format!("{most}{suffix}")];
    let width =
        steady_text(ui, egui::TextStyle::Button, &longest) + ui.spacing().button_padding.x * 2.0;
    let field = egui::DragValue::new(value)
        .range(0..=most)
        .suffix(suffix.to_owned());
    let typed = number(ui, width, field).changed();
    picked.is_some() || typed
}

/// 입력 열을 채우는 숫자 칸.
pub fn number(ui: &mut egui::Ui, width: f32, value: egui::DragValue) -> egui::Response {
    ui.add_sized([width, ui.spacing().interact_size.y], value)
}

/// 몇 개 중 하나를 고르는 단추들. 한 줄에 들어가면 입력 열을 나눠 채우고, 아니면 한 줄에 하나씩 채운다.
pub fn segments(
    ui: &mut egui::Ui,
    width: f32,
    labels: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let shown = ui.scope(|ui| segments_fitted(ui, width, labels, selected));
    let mut picked = shown.inner;
    // 줄을 가리키는 동안에는 좌우 키(A·D)로 바꾼다
    if ui.rect_contains_pointer(shown.response.rect) {
        let at = selected.unwrap_or(0);
        let next = moved(at, crate::keys::sideways(ui.ctx()), labels.len());
        if next != at {
            picked = Some(next);
        }
    }
    picked
}

fn segments_fitted(
    ui: &mut egui::Ui,
    width: f32,
    labels: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let mut font = egui::TextStyle::Button.resolve(ui.style());
    let count = labels.len() as f32;
    // 글자·안쪽 여백·사이 간격을 칸 너비를 따라 함께 끊김 없이 줄인다. `part`가 1이면 원래 크기, 0이면 10pt
    let full = (
        font.size,
        ui.spacing().button_padding.x,
        ui.spacing().item_spacing.x,
    );
    let least = (full.0.min(10.0), full.1.min(1.0), full.2.min(1.0));
    let at = |part: f32| {
        (
            (egui::lerp(least.0..=full.0, part) * 4.0).floor() / 4.0,
            egui::lerp(least.1..=full.1, part),
            egui::lerp(least.2..=full.2, part),
        )
    };
    let used = |ui: &egui::Ui, (size, side, gap): (f32, f32, f32)| {
        let font = egui::FontId::new(size, font.family.clone());
        let texts: f32 = labels
            .iter()
            .map(|l| {
                ui.painter()
                    .layout_no_wrap(l.clone(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x
                    .ceil()
                    + side * 2.0
            })
            .sum();
        texts + gap * (count - 1.0)
    };
    let (narrowest, widest) = (used(ui, at(0.0)), used(ui, at(1.0)));
    let mut part = ((width - narrowest) / (widest - narrowest).max(1.0)).clamp(0.0, 1.0);
    // 글자 폭 올림 때문에 조금 넘치면 더 줄인다
    while part > 0.0 && used(ui, at(part)) > width {
        part = (part - 0.02).max(0.0);
    }
    let (size, side, gap) = at(part);
    font.size = size;
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Button, font.clone());
    ui.spacing_mut().button_padding.x = side;
    ui.spacing_mut().item_spacing.x = gap;
    let padding = ui.spacing().button_padding.x * 2.0;
    let natural: Vec<f32> = labels
        .iter()
        .map(|l| {
            ui.painter()
                .layout_no_wrap(l.clone(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
                .ceil()
                + padding
        })
        .collect();
    let gaps = ui.spacing().item_spacing.x * labels.len().saturating_sub(1) as f32;
    let spare = width - gaps - natural.iter().sum::<f32>();
    let row = spare >= 0.0;
    let extra = (spare / labels.len().max(1) as f32).floor().max(0.0);
    let mut picked = None;
    let layout = if row {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::top_down(egui::Align::Center)
    };
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        // 고른 칸의 배경이 칸 사이를 미끄러진다. 좁아서 세로로 놓일 때도 같다
        let mut tabs = crate::anim::Tabs::begin(ui, &labels.join("|"));
        for (index, (label, natural)) in labels.iter().zip(natural).enumerate() {
            let wide = if row { natural + extra } else { width };
            if tabs.tab_min(ui, selected == Some(index), label, wide) {
                picked = Some(index);
            }
        }
        tabs.finish(ui);
    });
    picked
}

// ───────────── 목록의 키보드 조작 ─────────────

/// 방향키로 옮긴 뒤의 자리. 처음과 끝에서 멈춘다.
pub fn moved(at: usize, step: isize, count: usize) -> usize {
    at.saturating_add_signed(step).min(count.saturating_sub(1))
}

const PAGE: isize = 10;

#[derive(Default)]
pub struct Keys {
    pub step: isize,
    pub enter: bool,
}

/// 펼친 목록의 키를 가로챈다. 글 칸이나 단추가 같은 키를 쓰기 전에 불러야 한다.
pub fn list_keys(ctx: &egui::Context) -> Keys {
    ctx.input_mut(|input| {
        let mut count = |key| input.count_and_consume_key(egui::Modifiers::NONE, key) as isize;
        let step = count(egui::Key::ArrowDown) - count(egui::Key::ArrowUp)
            + PAGE * (count(egui::Key::PageDown) - count(egui::Key::PageUp));
        Keys {
            step,
            enter: input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
        }
    })
}

/// 방향키가 다른 부품으로 초점을 옮기지 않게 한다.
fn keep_arrows(ui: &egui::Ui, id: egui::Id) {
    let filter = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
}

#[derive(Clone, Default)]
struct ListState {
    search: String,
    /// 키보드가 가리키는 자리(검색으로 걸러진 목록 기준)
    at: usize,
    /// 가리키는 줄이 보이게 목록을 옮긴다. `Some(true)`는 가운데로(처음 펼칠 때)
    follow: Option<bool>,
    upward: bool,
    focus: bool,
    /// 마우스가 목록 위에서 움직이면 키보드 커서 바탕을 감춘다. 방향키를 누르면 다시 나타난다
    hide_cursor: bool,
    /// 오른쪽 클릭 메뉴가 열린 항목과 그 자리
    menu: Option<(String, egui::Pos2)>,
}

// ───────────── 드롭다운 ─────────────

/// 항목이 이보다 많으면 검색 칸을 둔다.
const SEARCH_FROM: usize = 13;

/// 정렬 방향 단추. 평소에는 아래 화살표, 역순이면 위 화살표다. 눌렀으면 true.
pub fn sort_direction(ui: &mut egui::Ui, reverse: bool) -> bool {
    let side = ui.spacing().interact_size.y;
    let response = ui
        .add(egui::Button::new("").min_size(egui::Vec2::splat(side)))
        .on_hover_text(atelier_core::t!("sort.reverse"));
    let turn = crate::anim::flag(
        ui.ctx(),
        response.id.with("turn"),
        reverse,
        crate::anim::FAST,
    );
    let center = response.rect.center();
    // 단추 배경이 커지는 만큼 화살표도 커진다
    let grown = egui::tv::scale_of(ui.ctx(), response.id);
    let rotation = egui::emath::Rot2::from_angle(turn * std::f32::consts::PI) * grown;
    let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
    let line = |from: egui::Vec2, to: egui::Vec2| {
        ui.painter()
            .line_segment([center + rotation * from, center + rotation * to], stroke)
    };
    line(egui::vec2(0.0, -5.0), egui::vec2(0.0, 5.0));
    line(egui::vec2(-4.0, 1.0), egui::vec2(0.0, 5.0));
    line(egui::vec2(4.0, 1.0), egui::vec2(0.0, 5.0));
    response.clicked()
}

/// 도구줄의 드롭다운: 닫힌 상자는 보이는 글자에 약간의 여분만 더한 너비(최대 `most`)로, 바뀔 때 부드럽게 따라간다.
pub fn dropdown_fit(
    ui: &mut egui::Ui,
    id: &str,
    most: f32,
    current: &str,
    items: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui
        .painter()
        .layout_no_wrap(current.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x;
    // 글자 양옆 안쪽 여백, 꺾쇠와 그 앞 간격, 약간의 여분
    let wanted = (text.ceil() + ui.spacing().button_padding.x * 2.0 + 30.0).min(most);
    let width = crate::anim::tween(
        ui.ctx(),
        ui.make_persistent_id(("dropdown_fit", id)),
        wanted,
        crate::anim::FAST,
    );
    dropdown(ui, id, width, current, items, selected)
}

/// 단추 글꼴로 쓴 항목 중 가장 긴 것의 너비
pub fn longest_text(ui: &egui::Ui, items: &[String]) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    items
        .iter()
        .map(|item| {
            ui.painter()
                .layout_no_wrap(item.clone(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max)
        .ceil()
}

/// 목록의 가장 긴 항목이 다 보이는 드롭다운 상자의 너비(최대 `most`)
pub fn list_box_width(ui: &egui::Ui, items: &[String], current: &str, most: f32) -> f32 {
    let longest = longest_text(ui, items).max(longest_text(ui, &[current.to_owned()]));
    // 글자 양옆 안쪽 여백, 꺾쇠와 그 앞 간격
    (longest + ui.spacing().button_padding.x * 2.0 + 30.0).min(most)
}

/// 상자 너비를 목록의 가장 긴 항목에 맞춘 드롭다운(최대 `most`). 설정 화면의 드롭다운은 모두 이것을 쓴다.
pub fn dropdown_list(
    ui: &mut egui::Ui,
    id: &str,
    most: f32,
    current: &str,
    items: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let width = list_box_width(ui, items, current, most);
    dropdown(ui, id, width, current, items, selected)
}

/// 프로그램의 모든 드롭다운. 닫힌 상자는 `width`를 채우고, 펼친 목록은 가장 긴 항목에 여백을 더한
/// 너비(상자와 상관없이, `docs\화면.md`)와 창에 남은 높이를 쓴다. 방향키·PageUp/Down·Enter·Esc로 조작한다.
/// 고른 항목의 순번을 돌려준다.
pub fn dropdown(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    current: &str,
    items: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    dropdown_noted(ui, id, width, current, items, &[], selected)
}

/// `dropdown`과 같되 줄 오른쪽 끝에 작은 덧글을 붙인다. `notes`는 `items`와 같은 순서다
pub fn dropdown_noted(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    current: &str,
    items: &[String],
    notes: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    dropdown_with(ui, id, width, current, items, notes, None, selected)
}

/// `dropdown`과 같되 앞의 `top`개를 `title` 아래에 모으고 구분선으로 나머지와 가른다.
/// `top`이 0이면 보통 목록이다
pub fn dropdown_headed(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    current: &str,
    items: &[String],
    (title, top): (&str, usize),
    selected: Option<usize>,
) -> Option<usize> {
    let head = (top > 0).then_some((title, top));
    dropdown_with(ui, id, width, current, items, &[], head, selected)
}

#[allow(clippy::too_many_arguments)]
fn dropdown_with(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    current: &str,
    items: &[String],
    notes: &[String],
    group: Option<(&str, usize)>,
    selected: Option<usize>,
) -> Option<usize> {
    const RULE: f32 = 8.0;
    let key = ui.make_persistent_id(("dropdown", id));
    let popup = key.with("popup");
    let open = egui::Popup::is_id_open(ui.ctx(), popup);
    let mut state: ListState = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut keys = open.then(|| list_keys(ui.ctx()));
    if let Some(keys) = keys.as_mut().filter(|_| items.len() < SEARCH_FROM) {
        let letters = ui.input_mut(|i| {
            i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::S) as isize
                - i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::W) as isize
        });
        keys.step += letters;
    }
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    let response = ui
        .allocate_ui_with_layout(
            size,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                ui.push_id(id, |ui| ui.add(selector(current, size))).inner
            },
        )
        .inner;
    // 목록은 상자 전체가 아니라 보이는 글자의 가운데에서 자란다
    {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let shown = ui
            .painter()
            .layout_no_wrap(current.to_owned(), font, egui::Color32::WHITE)
            .size()
            .x;
        let pad = ui.spacing().button_padding.x;
        let room = (response.rect.width() - pad * 2.0 - 20.0).max(10.0);
        let shown = shown.min(room);
        let x = response.rect.left() + pad + shown / 2.0;
        egui::tv::origin_hint(ui.ctx(), popup, egui::pos2(x, response.rect.center().y));
    }
    let searching = items.len() >= SEARCH_FROM;
    let screen = ui.ctx().content_rect();
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let head = if searching { row } else { 0.0 };
    // 묶음 제목 한 줄과 구분선이 차지하는 높이
    let extra = group.map_or(0.0, |_| row + RULE + ui.spacing().item_spacing.y);
    let below = screen.bottom() - response.rect.bottom() - 20.0;
    let above = response.rect.top() - screen.top() - 20.0;
    if response.clicked() && !open {
        // 위아래는 펼칠 때 한 번 정한다
        let wanted = items.len() as f32 * row + head + extra;
        state = ListState {
            at: selected.unwrap_or(0),
            follow: Some(true),
            upward: below < wanted.min(320.0) && above > below,
            focus: true,
            search: String::new(),
            hide_cursor: false,
            menu: None,
        };
    }
    let font = egui::TextStyle::Button.resolve(ui.style());
    let longest = items
        .iter()
        .map(|i| {
            ui.painter()
                .layout_no_wrap(i.clone(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    // 덧글이 있으면 이름과 덧글 사이의 틈까지 자리를 둔다
    let noted = notes
        .iter()
        .map(|n| {
            ui.painter()
                .layout_no_wrap(n.clone(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
                + 16.0
        })
        .fold(0.0, f32::max);
    let titled = group.map_or(0.0, |(title, _)| {
        ui.painter()
            .layout_no_wrap(title.to_owned(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    });
    let longest = (longest + noted).max(titled);
    // 목록의 너비는 가장 긴 항목을 따르되 상자보다 좁지 않다. 검색 칸이 있으면 칸이 설 만큼은 둔다
    // 항목 글자 둘레: 팝업 테두리, 줄의 안쪽 여백, 스크롤 막대, 고른 항목의 굵은 글자
    let around = egui::Frame::popup(ui.style()).total_margin().sum().x
        + ui.spacing().button_padding.x * 2.0
        // 스크롤 막대는 목록이 화면에 다 안 들어갈 때만 자리를 차지한다
        + if items.len() as f32 * row + head + extra > below.max(above) - 12.0 {
            ui.spacing().scroll.allocated_width()
        } else {
            0.0
        }
        + 2.0;
    // 상자보다 좁으면 열리면서 자라다 상자 안쪽으로 줄어드는 것처럼 보여 상자 너비는 늘 채운다
    let wide = (longest.ceil() + around)
        .max(if searching { 110.0 } else { 64.0 })
        .max(response.rect.width())
        .min(screen.width() - 32.0);
    // 오른쪽에 자리가 모자라면 상자의 오른쪽 끝에 맞춘다
    // 설정 묶음의 값은 오른쪽에 붙어 있어 목록도 오른쪽 끝에 맞춘다
    let leftward = response.rect.left() + wide > screen.right() - 12.0;
    let align = match (state.upward, leftward) {
        (false, false) => egui::RectAlign::BOTTOM_START,
        (false, true) => egui::RectAlign::BOTTOM_END,
        (true, false) => egui::RectAlign::TOP_START,
        (true, true) => egui::RectAlign::TOP_END,
    };
    // 정한 너비는 테두리까지의 너비다. 안쪽은 팝업의 여백만큼 좁혀야 상자와 양 끝이 맞는다
    let inside = wide - egui::Frame::popup(ui.style()).total_margin().sum().x;
    let mut picked = None;
    egui::Popup::from_toggle_button_response(&response)
        .id(popup)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .align_alternatives(&[])
        .show(|ui| {
            ui.set_width(inside);
            if searching {
                let field =
                    ui.add(crate::look::search(&mut state.search).desired_width(f32::INFINITY));
                if state.focus {
                    field.request_focus();
                    state.focus = false;
                }
                if field.changed() {
                    (state.at, state.follow) = (0, Some(false));
                }
            } else {
                if state.focus {
                    response.request_focus();
                    state.focus = false;
                }
                keep_arrows(ui, response.id);
            }
            let query = state.search.to_lowercase();
            let found: Vec<usize> = (0..items.len())
                .filter(|&i| items[i].to_lowercase().contains(&query))
                .collect();
            if let Some(keys) = &keys {
                if keys.step != 0 {
                    (state.at, state.follow) =
                        (moved(state.at, keys.step, found.len()), Some(false));
                }
                if keys.enter {
                    picked = found.get(state.at).copied();
                }
            }
            let room = (if state.upward { above } else { below }) - head - 12.0;
            // 검색으로 위 묶음이 다 빠지면 제목과 구분선도 숨긴다
            let grouped = group.filter(|&(_, top)| found.iter().any(|&i| i < top));
            let extra = if grouped.is_some() { extra } else { 0.0 };
            let height = (found.len() as f32 * row + extra).min(room).max(row);
            egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if found.is_empty() {
                        ui.label(egui::RichText::new(t!("widgets.list.none")).weak());
                    }
                    let pointing = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        if let Some((title, _)) = grouped {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                                egui::Sense::hover(),
                            );
                            ui.painter().text(
                                egui::pos2(
                                    rect.left() + ui.spacing().button_padding.x,
                                    rect.center().y,
                                ),
                                egui::Align2::LEFT_CENTER,
                                title,
                                egui::TextStyle::Button.resolve(ui.style()),
                                ui.visuals().weak_text_color(),
                            );
                        }
                        for (place, &index) in found.iter().enumerate() {
                            if let Some((_, top)) = grouped
                                && index >= top
                                && place > 0
                                && found[place - 1] < top
                            {
                                ui.add(egui::Separator::default().spacing(RULE));
                            }
                            let mut text = egui::RichText::new(items[index].as_str());
                            if selected == Some(index) {
                                text = text.strong();
                            }
                            // 가리킨 줄은 그리기 전에 고른 줄로 삼는다. 그린 뒤에 바꾸면 한 프레임 동안
                            // 가리킨 색(흰색)으로 그려졌다가 고른 색(하늘색)이 되어 깜빡인다
                            let next = egui::Rect::from_min_size(
                                ui.cursor().min,
                                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            );
                            if pointing && ui.rect_contains_pointer(next) {
                                state.at = place;
                            }
                            let mut button =
                                egui::Button::selectable(place == state.at, text).truncate();
                            if let Some(note) = notes.get(index) {
                                button = button.right_text(egui::RichText::new(note).small());
                            }
                            let line = ui.add(button);
                            if place == state.at
                                && let Some(center) = state.follow
                            {
                                line.scroll_to_me(center.then_some(egui::Align::Center));
                            }
                            if pointing && line.hovered() {
                                state.at = place;
                            }
                            if line.clicked() {
                                picked = Some(index);
                            }
                        }
                    });
                });
            state.follow = None;
        });
    if picked.is_some() {
        egui::Popup::close_id(ui.ctx(), popup);
        // 상자에 포커스를 되돌리면 닫힌 뒤에 회색 바탕이 갑자기 켜져 깜빡여 보인다. 포커스는 놓는다
        ui.memory_mut(|m| m.surrender_focus(response.id));
    }
    ui.data_mut(|d| d.insert_temp(key, state));
    picked
}

/// 아래를 가리키는 꺾쇠(`>`를 90도 돌린 것)의 회전
const DOWN: f32 = std::f32::consts::TAU / 4.0;

/// 목록을 펼치는 단추. 어디서나 유리 알약에 아래 꺾쇠다.
fn selector<'a>(current: &str, size: egui::Vec2) -> egui::Button<'a> {
    egui::Button::new(current.to_owned())
        .truncate()
        .right_text(egui::containers::menu::chevron_atom(DOWN, None))
        .min_size(size)
}

/// 고르는 목록의 처음 크기와 가장 작은 크기
pub const LIST_SIZE: egui::Vec2 = egui::vec2(340.0, 380.0);
const LIST_SMALLEST: egui::Vec2 = egui::vec2(260.0, 180.0);
/// 크기 조절을 잡는 모서리의 크기
const GRIP: f32 = 16.0;

/// 선택 목록의 오른쪽 클릭 메뉴를 만들 때 항목마다 묻는 값 (첫 줄, 정보를 찾았는지, 트리거가 있는지)
pub type MenuFor<'a> = dyn Fn(&str) -> (MenuTop, bool, bool) + 'a;

pub struct Picked {
    pub chosen: Option<String>,
    /// 목록의 크기를 바꾸고 손을 뗐다
    pub resized: bool,
    /// 오른쪽 클릭 메뉴에서 고른 (항목, 할 일)
    pub menu: Option<(String, LoraPick)>,
    /// 목록 맨 위에 따로 둔 줄(`top_row`)을 눌렀다
    pub top_picked: bool,
}

/// 검색어가 있는 목록 고르기. 목록은 왼쪽 모서리를 끌어 크기를 바꾼다.
/// `empty`는 고를 것이 하나도 없을 때의 안내다. `top_row`가 있으면 목록 맨 위에 구분선과 함께 그 줄을 둔다.
#[expect(clippy::too_many_arguments)]
pub fn pick_from_list(
    ui: &mut egui::Ui,
    id: &str,
    button: &str,
    search: &mut String,
    items: &[Choice],
    empty: &str,
    previews: &mut Previews,
    size: &mut egui::Vec2,
    menu: Option<&MenuFor>,
    top_row: Option<&str>,
) -> Picked {
    let (mut chosen, mut resized, mut menu_pick) = (None, false, None);
    let mut top_picked = false;
    // 이번 프레임에 오른쪽 클릭으로 메뉴를 (다시) 열었는가. 물방울이 그 점에서 처음부터 자란다
    let mut menu_opened = false;
    let width = ui.available_width();
    // 긴 이름이 설정 창을 넓히지 않게 자른다. 전체 이름은 목록을 넓히거나 올려놓으면 보인다
    let response = ui
        .push_id(id, |ui| {
            let size = egui::vec2(width, 0.0);
            ui.add(selector(button, size))
        })
        .inner;
    let popup = egui::Popup::default_response_id(&response);
    let key = response.id.with("list");
    let mut state: ListState = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    if !egui::Popup::is_id_open(ui.ctx(), popup) {
        state = ListState {
            follow: Some(true),
            focus: true,
            ..Default::default()
        };
    }
    let screen = ui.ctx().content_rect();
    let below = screen.bottom() - response.rect.bottom() - 16.0;
    let above = response.rect.top() - screen.top() - 16.0;
    // 위로 펼칠지는 열 때 한 번 정한다. 끄는 동안 방향이 바뀌면 손잡이가 달아난다
    let way = response.id.with("upward");
    if !egui::Popup::is_id_open(ui.ctx(), popup) {
        let upward = below < size.y.min(320.0) && above > below;
        ui.data_mut(|d| d.insert_temp(way, upward));
    }
    let upward = ui.data(|d| d.get_temp::<bool>(way)).unwrap_or_default();
    let room = egui::vec2(
        response.rect.right() - screen.left() - 28.0,
        if upward { above } else { below } - 20.0,
    );
    // 끌어 늘릴 수 있는 끝: 가로는 가장 긴 이름이 보이는 너비, 세로는 항목을 모두 보이는 높이
    let room = {
        let spacing = ui.spacing().item_spacing;
        // 줄 글자는 본문보다 1pt 작다(`look::smaller_text`). 같은 크기로 재야 목록이 이름보다 넓어지지 않는다
        let mut font = egui::TextStyle::Button.resolve(ui.style());
        font.size = (font.size - 1.0).max(8.0);
        let longest = items
            .iter()
            .map(|i| i.label.as_str())
            .chain(top_row)
            .map(|label| {
                ui.painter()
                    .layout_no_wrap(label.to_owned(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0, f32::max);
        let picture = if previews.config.model_thumbnails {
            crate::thumbs::BOX + spacing.x
        } else {
            0.0
        };
        let line = if previews.config.model_thumbnails {
            crate::thumbs::BOX
        } else {
            ui.spacing().interact_size.y
        };
        // 맨 위에 따로 둔 줄은 구분선이 자리를 더 차지한다
        let divided = if top_row.is_some() {
            6.0 + spacing.y
        } else {
            0.0
        };
        let tallest = GRIP
            + ui.spacing().interact_size.y
            + spacing.y * 2.0
            + (items.len() + usize::from(top_row.is_some())) as f32 * (line + spacing.y)
            - spacing.y
            + divided;
        // `shown`은 팝업 안쪽 너비라 테두리 여백은 더하지 않는다. 그래야 이름의 좌우 여백이 같다.
        // 스크롤 막대 자리는 목록이 다 들어가지 않을 때만 둔다
        let height = size.y.min(room.y).max(LIST_SMALLEST.y);
        let scrolls = height < tallest - (line + spacing.y) / 2.0;
        let widest = longest.ceil()
            + picture
            + ui.spacing().button_padding.x * 2.0
            + if scrolls {
                ui.spacing().scroll.allocated_width()
            } else {
                0.0
            }
            + 2.0;
        egui::vec2(room.x.min(widest), room.y.min(tallest))
    };
    // 이름이 짧으면 최소 너비보다도 좁아진다(가장 긴 이름이 너비의 상한)
    let smallest = egui::vec2(LIST_SMALLEST.x.min(room.x), LIST_SMALLEST.y);
    let mut shown = size.clamp(smallest, room.max(smallest));
    // 손을 놓으면 높이를 항목 단위에 딱 맞춰 붙인다(끄는 동안에는 자유롭게)
    let dragging_key = response.id.with("sizing");
    let dragging = ui
        .data(|d| d.get_temp::<bool>(dragging_key))
        .unwrap_or(false);
    if !dragging {
        let spacing = ui.spacing().item_spacing.y;
        let line = if previews.config.model_thumbnails {
            crate::thumbs::BOX
        } else {
            ui.spacing().interact_size.y
        };
        let around = ui.spacing().interact_size.y
            + spacing
            + if top_row.is_some() {
                6.0 + spacing
            } else {
                0.0
            };
        let mut rows = ((shown.y - around + spacing) / (line + spacing))
            .round()
            .max(2.0);
        while rows > 2.0 && around + rows * (line + spacing) - spacing > room.y.max(LIST_SMALLEST.y)
        {
            rows -= 1.0;
        }
        shown.y = around + rows * (line + spacing) - spacing;
    }
    let eased = crate::anim::tween(
        ui.ctx(),
        response.id.with("list_height"),
        shown.y,
        crate::anim::FAST,
    );
    // 끄는 동안에는 늦추지 않는다. 늦추면 손이 움직인 거리가 줄어든다
    if !dragging {
        shown.y = eased;
    }
    let align = if upward {
        egui::RectAlign::TOP_END
    } else {
        egui::RectAlign::BOTTOM_END
    };
    // egui는 팝업을 하나만 열 수 있어, 메뉴는 목록 위에 따로 그린다. 그동안 바깥 클릭으로 목록을 닫지 않는다
    let close = if state.menu.is_some() {
        egui::PopupCloseBehavior::IgnoreClicks
    } else {
        egui::PopupCloseBehavior::CloseOnClickOutside
    };
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(close)
        .align(align)
        .align_alternatives(&[])
        .show(|ui| {
            ui.set_width(shown.x);
            let mut keys = list_keys(ui.ctx());
            if state.menu.is_some() {
                keys = Default::default();
            }
            // 태그도 검색어로 찾는다(`Choice::search`에 들어 있다)
            let top = ui.cursor().min.y;
            let field = ui.add(crate::look::search(search).desired_width(f32::INFINITY));
            if state.focus {
                field.request_focus();
                state.focus = false;
            }
            if field.changed() {
                (state.at, state.follow) = (0, Some(false));
            }
            let used = ui.cursor().min.y - top;
            let height = (shown.y - used).max(80.0);
            egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink(false)
                .show(ui, |ui| {
                    // 촘촘한 목록의 줄은 1pt 작게(검색 칸은 그대로)
                    crate::look::smaller_text(ui, 1.0);
                    let query = search.to_lowercase();
                    let found: Vec<&Choice> =
                        items.iter().filter(|i| i.search.contains(&query)).collect();
                    if keys.step != 0 {
                        (state.at, state.follow) =
                            (moved(state.at, keys.step, found.len()), Some(false));
                        state.hide_cursor = false;
                    }
                    let pointing = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
                    if let Some(row) = top_row {
                        if ui
                            .add(egui::Button::selectable(false, row).truncate())
                            .clicked()
                        {
                            top_picked = true;
                        }
                        ui.separator();
                    }
                    if found.is_empty() {
                        let text = if items.is_empty() {
                            empty.to_owned()
                        } else {
                            t!("widgets.list.none")
                        };
                        ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
                    }
                    for (place, item) in found.into_iter().enumerate() {
                        let here = place == state.at && !state.hide_cursor;
                        let follow = state.follow;
                        let mut asked = false;
                        let mut over = false;
                        let clicked = previews.row(ui, &item.value, |ui| {
                            let line = ui.add(
                                egui::Button::selectable(here, item.label.as_str()).truncate(),
                            );
                            asked = line.secondary_clicked();
                            over = line.hovered();
                            if place == state.at
                                && let Some(center) = follow
                            {
                                line.scroll_to_me(center.then_some(egui::Align::Center));
                            }
                            Some(line)
                        });
                        if pointing && over {
                            state.hide_cursor = true;
                        }
                        if asked
                            && menu.is_some()
                            && let Some(at) = ui.ctx().pointer_interact_pos()
                        {
                            state.menu = Some((item.value.clone(), at));
                            menu_opened = true;
                        }
                        if clicked || (here && keys.enter) {
                            chosen = Some(item.value.clone());
                        }
                    }
                });
            state.follow = None;
            // 크기 조절: 그림 없이, 왼쪽 가장자리·단추에서 먼 쪽 가장자리·그 모서리를 끈다
            let frame = ui
                .min_rect()
                .expand(f32::from(ui.spacing().menu_margin.left));
            let edge = f32::from(ui.spacing().menu_margin.left) + 2.0;
            let (corner, cursor) = if upward {
                (frame.left_top(), egui::CursorIcon::ResizeNwSe)
            } else {
                (frame.left_bottom(), egui::CursorIcon::ResizeNeSw)
            };
            let inward = egui::vec2(GRIP, if upward { GRIP } else { -GRIP }) / 2.0;
            let far = if upward {
                frame.top()..=frame.top() + edge
            } else {
                frame.bottom() - edge..=frame.bottom()
            };
            // (자리, 이름, 커서, 너비를 바꾸는지, 높이를 바꾸는지). 겹치는 곳은 뒤의 것(모서리)이 잡는다
            let handles = [
                (
                    egui::Rect::from_x_y_ranges(
                        frame.left()..=frame.left() + edge,
                        frame.y_range(),
                    ),
                    "list_left",
                    egui::CursorIcon::ResizeHorizontal,
                    true,
                    false,
                ),
                (
                    egui::Rect::from_x_y_ranges(frame.x_range(), far),
                    "list_far",
                    egui::CursorIcon::ResizeVertical,
                    false,
                    true,
                ),
                (
                    egui::Rect::from_center_size(corner + inward, egui::Vec2::splat(GRIP)),
                    "list_grip",
                    cursor,
                    true,
                    true,
                ),
            ];
            let mut held = false;
            for (rect, name, cursor, wide, tall) in handles {
                let drag = ui
                    .interact(rect, ui.scope_id().with(name), egui::Sense::drag())
                    .on_hover_and_drag_cursor(cursor);
                if drag.dragged() {
                    let moved = drag.drag_delta();
                    let mut next = shown;
                    if wide {
                        next.x -= moved.x;
                    }
                    if tall {
                        next.y += if upward { -moved.y } else { moved.y };
                    }
                    *size = next.clamp(smallest, room.max(smallest));
                }
                resized |= drag.drag_stopped();
                held |= drag.dragged();
            }
            ui.data_mut(|d| d.insert_temp(dragging_key, held));
        });
    if let (Some(menu), Some((value, at))) = (menu, state.menu.clone()) {
        let (top, known, has_trigger) = menu(&value);
        // 메뉴 밖을 누른 클릭이 목록 뒤의 화면에 닿지 않게 창 전체를 덮는다. 먼저 그려야 메뉴가 그 위에 놓인다
        let blocker = egui::Area::new(response.id.with("menu_blocker"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag())
                    .1
            })
            .inner;
        // 다른 오른쪽 클릭 메뉴처럼 누른 점에서 물방울로 자란다
        let menu_id = response.id.with("menu");
        let layer = egui::LayerId::new(egui::Order::Tooltip, menu_id);
        let grown = egui::tv::droplet_before(ui.ctx(), menu_id, layer, at, menu_opened);
        let area = egui::Area::new(menu_id)
            .order(egui::Order::Tooltip)
            .fixed_pos(at)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                // 다른 곳의 오른쪽 클릭 메뉴와 같은 모양으로 그린다
                egui::containers::menu::menu_style(ui.style_mut());
                egui::Frame::menu(ui.style())
                    .show(ui, |ui| {
                        model_library::lora_menu(ui, &top, None, known, has_trigger, false)
                    })
                    .inner
            });
        egui::tv::droplet_after(ui.ctx(), menu_id, layer, grown);
        // 바깥을 눌렀던 층은 맨 위로 올라간다. 다시 열어도 메뉴가 항상 그 바로 위에 놓이게 묶는다
        ui.ctx()
            .set_sublayer(blocker.layer_id, area.response.layer_id);
        if let Some(what) = area.inner {
            menu_pick = Some((value, what));
            state.menu = None;
        } else if blocker.clicked() || blocker.secondary_clicked() || blocker.drag_started() {
            state.menu = None;
        }
    }
    if !egui::Popup::is_id_open(ui.ctx(), popup) {
        state.menu = None;
    }
    // 목록에서 다른 화면이나 창으로 옮기는 일은 목록도 닫는다
    let leaves = matches!(menu_pick, Some((_, LoraPick::Add | LoraPick::Edit)));
    ui.data_mut(|d| d.insert_temp(key, state));
    if chosen.is_some() || top_picked || leaves {
        egui::Popup::close_id(ui.ctx(), popup);
    }
    Picked {
        chosen,
        resized,
        menu: menu_pick,
        top_picked,
    }
}

/// 글 속의 수가 가장 넓어질 때의 꼴. 진행 수가 바뀌어도 너비가 흔들리지 않게 미리 잰다:
/// 「3/120」·「512MB / 6.5GB」의 앞 수는 뒤 수만큼 자라고, 「7%」·「45MB/s」는 세 자리까지 자라며,
/// 모든 숫자는 그 글꼴에서 가장 넓은 숫자(`widest`)로 바꾼다
pub fn widest_count_text(text: &str, widest: char) -> String {
    let chars: Vec<char> = text.chars().collect();
    // 수 하나(소수점 포함)와 바로 붙은 단위 글자의 끝
    let token = |at: usize| -> Option<usize> {
        if !chars.get(at)?.is_ascii_digit() {
            return None;
        }
        let mut end = at;
        while end < chars.len()
            && (chars[end].is_ascii_digit()
                || (chars[end] == '.' && chars.get(end + 1).is_some_and(char::is_ascii_digit)))
        {
            end += 1;
        }
        while end < chars.len() && chars[end].is_ascii_alphabetic() {
            end += 1;
        }
        Some(end)
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let starts = at == 0 || !(chars[at - 1].is_ascii_alphanumeric() || chars[at - 1] == '.');
        let Some(end) = token(at).filter(|_| starts) else {
            out.push(chars[at]);
            at += 1;
            continue;
        };
        let mut shape: Vec<char> = chars[at..end].to_vec();
        // 「a / b」의 a는 b만큼 자랄 수 있다
        let mut slash = end;
        while chars.get(slash) == Some(&' ') {
            slash += 1;
        }
        if chars.get(slash) == Some(&'/') {
            let mut next = slash + 1;
            while chars.get(next) == Some(&' ') {
                next += 1;
            }
            if let Some(after) = token(next)
                && after - next > shape.len()
            {
                shape = chars[next..after].to_vec();
            }
        }
        let per_second = chars.get(end) == Some(&'/') && chars.get(end + 1) == Some(&'s');
        if chars.get(end) == Some(&'%') || per_second {
            let whole = shape.iter().take_while(|c| c.is_ascii_digit()).count();
            for _ in whole..3 {
                shape.insert(0, '0');
            }
        }
        out.extend(
            shape
                .iter()
                .map(|c| if c.is_ascii_digit() { widest } else { *c }),
        );
        at = end;
    }
    out
}

/// `widest_count_text`로 바꾼 글의 너비. 수가 없으면 0
pub fn widest_count(ui: &egui::Ui, font: &egui::FontId, text: &str) -> f32 {
    if !text.chars().any(|c| c.is_ascii_digit()) {
        return 0.0;
    }
    let measure = |sample: String| {
        ui.painter()
            .layout_no_wrap(sample, font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    let widest = ('0'..='9')
        .max_by(|a, b| measure(a.to_string()).total_cmp(&measure(b.to_string())))
        .unwrap_or('0');
    measure(widest_count_text(text, widest))
}

/// 상태에 따라 글이 바뀌는 칸·단추에 잡아 둘 글 너비. 그 자리에 올 수 있는 글을 모두 준다.
/// 글이 바뀌어도 그 칸과 뒤에 놓인 단추가 옮겨 가지 않는다
pub fn steady_text(ui: &egui::Ui, style: egui::TextStyle, texts: &[String]) -> f32 {
    let font = style.resolve(ui.style());
    texts
        .iter()
        .map(|text| {
            let shown = ui
                .painter()
                .layout_no_wrap(text.clone(), font.clone(), egui::Color32::WHITE)
                .size()
                .x;
            shown.max(widest_count(ui, &font, text))
        })
        .fold(0.0, f32::max)
        .ceil()
}

/// `texts`가운데 가장 긴 글에 맞춘 너비의 단추
pub fn steady_button(ui: &egui::Ui, label: &str, texts: &[String]) -> egui::Button<'static> {
    let width =
        steady_text(ui, egui::TextStyle::Button, texts) + ui.spacing().button_padding.x * 2.0;
    egui::Button::new(label.to_owned()).min_size(egui::vec2(width, 0.0))
}

/// 확인·안내 창의 글 한 덩어리
pub enum Line {
    Text(String),
    Warning(String),
    /// 복사할 일이 있는 글
    Copyable(String),
    /// 길어질 수 있는 목록
    List(Vec<String>),
}

impl Line {
    /// 글 줄의 마침표를 `stops`대로 정리한 것. 복사할 글·목록은 그대로 둔다
    fn stopped(&self, fits: &dyn Fn(&str) -> bool) -> Line {
        match self {
            Line::Text(text) => Line::Text(stops(text, fits)),
            Line::Warning(text) => Line::Warning(stops(text, fits)),
            Line::Copyable(text) => Line::Copyable(text.clone()),
            Line::List(items) => Line::List(items.clone()),
        }
    }
}

/// 창 글의 마침표: 한 줄에 놓이는 문장 사이에는 두고 줄 끝에서는 뺀다.
/// 한 줄에 안 들어가면(`fits`) 문장 사이에서 줄을 바꾼다
pub fn stops(text: &str, fits: &dyn Fn(&str) -> bool) -> String {
    let lines: Vec<String> = by_sentence(text, fits)
        .into_iter()
        .map(|line| halved(line, fits))
        .collect();
    lines.join("\n")
}

/// 문장 사이에서만 나눈 줄
fn by_sentence(text: &str, fits: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.trim_end().split('\n') {
        let mut line = String::new();
        let mut joint = "";
        for (sentence, stop) in sentences(paragraph.trim()) {
            if line.is_empty() {
                line = sentence.to_owned();
            } else {
                let joined = format!("{line}{joint}{sentence}");
                if fits(&joined) {
                    line = joined;
                } else {
                    lines.push(std::mem::replace(&mut line, sentence.to_owned()));
                }
            }
            joint = stop;
        }
        lines.push(line);
    }
    lines
}

/// 한 문장이 한 줄에 안 들어가면 가운데에 가장 가까운 빈칸에서 두 줄로 나눈다(끝에 낱말 하나만 남지 않게).
/// 빈칸이 없으면 그대로 두고 화면이 알아서 접게 한다
fn halved(line: String, fits: &dyn Fn(&str) -> bool) -> String {
    if fits(&line) {
        return line;
    }
    let half = line.chars().count() / 2;
    let middle = line
        .chars()
        .enumerate()
        .zip(line.char_indices())
        .filter(|((_, c), _)| *c == ' ')
        .min_by_key(|((index, _), _)| index.abs_diff(half))
        .map(|(_, (at, _))| at);
    match middle {
        Some(at) => format!("{}\n{}", &line[..at], &line[at + 1..]),
        None => line,
    }
}

/// 문장과, 다음 문장을 같은 줄에 이을 때 사이에 놓는 마침표. 줄임표(`...`)와 숫자·파일 이름 속 점은 나누지 않는다
fn sentences(text: &str) -> Vec<(&str, &'static str)> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        let rest = &text[at + c.len_utf8()..];
        let stop = match c {
            '。' => "。",
            '.' if before != '.' && rest.starts_with(' ') => ". ",
            _ => {
                before = c;
                continue;
            }
        };
        found.push((text[start..at].trim(), stop));
        start = at + c.len_utf8();
        before = c;
    }
    let last = text[start..].trim();
    if !last.is_empty() {
        let last = match last.strip_suffix('.') {
            Some(rest) if !rest.ends_with('.') => rest,
            _ => last,
        };
        found.push((last, ""));
    }
    found
}

/// 안내 창에서 글 한 줄이 넓어질 수 있는 한도와, 창이 가장 좁을 때의 너비
const NOTICE_WIDEST: f32 = 420.0;
const NOTICE_NARROWEST: f32 = 240.0;

/// 안내 창의 글 한 줄 너비에 들어가는가
pub fn fits_notice(ui: &egui::Ui, text: &str) -> bool {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x
        <= NOTICE_WIDEST
}

/// 도움말·툴팁의 긴 글은 마침표와 절을 나누는 쉼표에서만 줄을 바꾼다. 그 밖의 곳에서는 나누지 않는다
pub fn sentence_lines(ui: &egui::Ui, text: &str) -> String {
    punctuation_lines(text, &|line| fits_notice(ui, line))
}

fn punctuation_lines(text: &str, fits: &dyn Fn(&str) -> bool) -> String {
    let mut lines = Vec::new();
    for sentence in by_sentence(text, fits) {
        if fits(&sentence) {
            lines.push(sentence);
            continue;
        }
        let mut line = String::new();
        for clause in clauses(&sentence) {
            let gap = if line.ends_with(',') { " " } else { "" };
            let joined = format!("{line}{gap}{clause}");
            if line.is_empty() || fits(&joined) {
                line = joined;
            } else {
                lines.push(std::mem::replace(&mut line, clause.to_owned()));
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// 절을 나누는 쉼표에서 자른 조각(쉼표는 앞 조각에 남는다). 괄호·낫표 안의 쉼표와,
/// 앞뒤 어느 쪽이 짧은 쉼표(낱말을 늘어놓는 것)는 자르지 않는다
fn clauses(sentence: &str) -> Vec<&str> {
    // 반각 글자 수로 센 너비. 이보다 짧은 쪽은 늘어놓은 낱말로 본다
    const CLAUSE: usize = 12;
    let width = |part: &str| -> usize {
        part.trim()
            .chars()
            .map(|c| if c.is_ascii() { 1 } else { 2 })
            .sum()
    };
    let mut depth = 0usize;
    let mut commas = Vec::new();
    for (at, c) in sentence.char_indices() {
        match c {
            '(' | '（' | '「' | '『' => depth += 1,
            ')' | '）' | '」' | '』' => depth = depth.saturating_sub(1),
            ',' if depth == 0 && sentence[at + 1..].starts_with(' ') => commas.push((at, 1)),
            '，' | '、' if depth == 0 => commas.push((at, c.len_utf8())),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut start = 0;
    let mut before = 0;
    for (index, &(at, len)) in commas.iter().enumerate() {
        let next = commas.get(index + 1).map_or(sentence.len(), |c| c.0);
        if width(&sentence[before..at]) >= CLAUSE && width(&sentence[at + len..next]) >= CLAUSE {
            found.push(sentence[start..at + len].trim());
            start = at + len;
        }
        before = at + len;
    }
    found.push(sentence[start..].trim());
    found
}

/// 확인·안내 창. 창은 내용 크기에 맞추고 제목, 글, 단추를 가운데로 맞춘다.
/// `check`는 단추 위의 선택 칸 (값, 이름, 설명). 누른 단추의 순번을 돌려준다.
pub fn notice(
    ui: &mut egui::Ui,
    title: &str,
    lines: &[Line],
    check: Option<(&mut bool, &str, &str)>,
    buttons: &[(String, bool)],
) -> Option<usize> {
    notice_with(ui, title, lines, check, buttons, None, None)
}

/// `above`는 버튼 바로 위에 그릴 것이다(진행 막대). `primary`는 처음 초점을 둘 버튼이며,
/// 없거나 비활성이면 마지막 버튼에 둔다
pub fn notice_with(
    ui: &mut egui::Ui,
    title: &str,
    lines: &[Line],
    check: Option<(&mut bool, &str, &str)>,
    buttons: &[(String, bool)],
    above: Option<&dyn Fn(&mut egui::Ui)>,
    primary: Option<usize>,
) -> Option<usize> {
    // 마침표는 줄 끝에서 빼고, 한 줄에 놓이는 문장 사이에만 둔다
    let fits = |text: &str| fits_notice(ui, text);
    let lines: Vec<Line> = lines.iter().map(|line| line.stopped(&fits)).collect();
    let lines = lines.as_slice();
    let measure = |ui: &egui::Ui, text: &str, style: egui::TextStyle| {
        ui.painter()
            .layout(
                text.to_owned(),
                style.resolve(ui.style()),
                ui.visuals().text_color(),
                NOTICE_WIDEST,
            )
            .size()
            .x
    };
    let padding = ui.spacing().button_padding.x * 2.0;
    let gap = ui.spacing().item_spacing.x;
    let widths: Vec<f32> = buttons
        .iter()
        .map(|(label, _)| (measure(ui, label, egui::TextStyle::Button) + padding).max(72.0))
        .collect();
    let row: f32 = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let check_width = check.as_ref().map(|(_, label, _)| {
        measure(ui, label, egui::TextStyle::Body) + ui.spacing().icon_width + gap
    });
    let mut width = measure(ui, title, egui::TextStyle::Heading)
        .max(row)
        .max(check_width.unwrap_or(0.0))
        .max(NOTICE_NARROWEST);
    for line in lines {
        width = width.max(match line {
            Line::Text(text) | Line::Warning(text) | Line::Copyable(text) => {
                measure(ui, text, egui::TextStyle::Body)
            }
            Line::List(items) => items
                .iter()
                .map(|i| measure(ui, i, egui::TextStyle::Body) + 20.0)
                .fold(0.0, f32::max),
        });
    }
    // 한 글자 차이로 줄이 바뀌지 않게 조금 여유를 둔다
    let width = width.ceil() + 4.0;
    ui.set_width(width);
    let mut clicked = None;
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(egui::RichText::new(title).heading())
                .wrap()
                .halign(egui::Align::Center),
        );
        ui.add_space(4.0);
        for line in lines {
            match line {
                Line::Text(text) => {
                    ui.add(egui::Label::new(text).wrap().halign(egui::Align::Center));
                }
                Line::Warning(text) => {
                    let text = egui::RichText::new(text).color(warning_color(ui));
                    ui.add(egui::Label::new(text).wrap().halign(egui::Align::Center));
                }
                Line::Copyable(text) => {
                    ui.add(
                        egui::Label::new(text)
                            .wrap()
                            .halign(egui::Align::Center)
                            .selectable(false),
                    );
                }
                Line::List(items) => {
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            for item in items {
                                ui.add(
                                    egui::Label::new(format!("• {item}"))
                                        .wrap()
                                        .halign(egui::Align::Center),
                                );
                            }
                        });
                }
            }
        }
    });
    ui.add_space(8.0);
    if let Some(above) = above {
        above(ui);
        ui.add_space(8.0);
    }
    let side = |ui: &egui::Ui, content: f32| ((ui.available_width() - content) / 2.0).max(0.0);
    if let (Some((value, label, help)), Some(content)) = (check, check_width) {
        ui.horizontal(|ui| {
            ui.add_space(side(ui, content));
            crate::anim::checkbox(ui, value, label).on_hover_text(help);
        });
    }
    // 처음 뜰 때 마지막 단추(취소·닫기)에 초점을 둔다. 방향키·A/D로 옮기고 Enter로 누른다
    let seen = egui::Id::unique(("notice_seen", title));
    let frame = ui.ctx().cumulative_frame_nr();
    let appeared = ui
        .data(|d| d.get_temp::<u64>(seen))
        .is_none_or(|last| last + 1 < frame);
    ui.data_mut(|d| d.insert_temp(seen, frame));
    let mut ids = Vec::new();
    // 선택은 색이 아니라 선명함으로: 고른 버튼만 선명하게 떠오르고 나머지는 옅어진다.
    // 이번 프레임에 누가 초점을 갖는지는 그리고 난 뒤에야 알 수 있어 앞 프레임의 값을 쓴다.
    let seen_focus = egui::Id::unique(("notice_focus", title));
    let was: Option<usize> = ui.data(|d| d.get_temp(seen_focus));
    let first = primary
        .filter(|&at| buttons.get(at).is_some_and(|(_, enabled)| *enabled))
        .or_else(|| buttons.iter().rposition(|(_, enabled)| *enabled));
    let on_now = if appeared { first } else { was };
    let mut focus_index = None;
    ui.horizontal(|ui| {
        ui.add_space(side(ui, row));
        for (index, ((label, enabled), width)) in buttons.iter().zip(&widths).enumerate() {
            let height = ui.spacing().interact_size.y;
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(*width, height), egui::Sense::hover());
            let lit = crate::anim::tween(
                ui.ctx(),
                egui::Id::unique(("notice_lit", title, index)),
                if on_now == Some(index) { 1.0 } else { 0.0 },
                crate::anim::FAST,
            );
            let dim = 1.0 - 0.5 * (1.0 - lit);
            if lit > 0.01 {
                let round = ui.visuals().widgets.inactive.corner_radius;
                ui.painter().add(
                    egui::epaint::Shadow {
                        offset: [0, 2],
                        blur: 10,
                        spread: 0,
                        color: egui::Color32::from_black_alpha((70.0 * lit) as u8),
                    }
                    .as_shape(rect, round),
                );
            }
            let text_color = ui.visuals().text_color().gamma_multiply(dim);
            let mut text = egui::RichText::new(label.as_str()).color(text_color);
            if lit > 0.5 {
                text = text.strong();
            }
            let idle = ui
                .visuals()
                .widgets
                .inactive
                .weak_bg_fill
                .gamma_multiply(dim);
            // 가리킨 단추는 밝아진다. 라이트는 판이 회색이라 흰 칸 색을 쓴다
            let palette = crate::look::palette(ui);
            let raised = if ui.visuals().dark_mode {
                palette.card
            } else {
                palette.field
            };
            let fill = idle.lerp_to_gamma(raised, lit);
            let response = ui
                .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.add_enabled(
                        *enabled,
                        egui::Button::new(text)
                            .fill(fill)
                            .stroke(egui::Stroke::NONE)
                            .min_size(rect.size()),
                    )
                })
                .inner;
            if *enabled {
                ids.push(response.id);
                // 마우스가 움직여 올라온 단추가 키보드 초점보다 앞선다
                let moving = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
                if response.hovered() && (moving || appeared) && !response.has_focus() {
                    response.request_focus();
                    focus_index = Some(index);
                }
                if response.has_focus() {
                    focus_index = Some(index);
                }
            }
            if response.clicked() {
                clicked = Some(index);
            }
        }
    });
    if let Some(i) = focus_index.or(if appeared { first } else { None }) {
        ui.data_mut(|d| d.insert_temp(seen_focus, i));
    }
    if appeared
        && focus_index.is_none()
        && let Some(at) = first
        && let Some(id) = ids.get(buttons[..at].iter().filter(|(_, on)| *on).count())
    {
        ui.memory_mut(|m| m.request_focus(*id));
    }
    let focused = ui.memory(|m| m.focused());
    if let Some(at) = ids.iter().position(|id| Some(*id) == focused) {
        // 방향키는 egui가 초점을 옮긴다. 글자 키만 여기서 옮긴다
        let step = ui.input_mut(|i| {
            i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::D) as isize
                - i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::A) as isize
        });
        if step != 0 {
            ui.memory_mut(|m| m.request_focus(ids[moved(at, step, ids.len())]));
        }
    }
    clicked
}

/// 두 글을 낱말 단위로 비교해, 상대에 없는 낱말에 표시를 한다.
pub fn changed_words(own: &str, other: &str) -> Vec<(String, bool)> {
    // 쉼표나 마침표만 다른 것은 같은 낱말로 본다
    let key = |word: &str| word.trim_end_matches([',', '.', ';']).to_owned();
    let a: Vec<&str> = own.split_whitespace().collect();
    let b: Vec<&str> = other.split_whitespace().collect();
    if a.len() * b.len() > 4_000_000 {
        return a.iter().map(|w| ((*w).to_owned(), false)).collect();
    }
    let (keys_a, keys_b): (Vec<String>, Vec<String>) = (
        a.iter().map(|w| key(w)).collect(),
        b.iter().map(|w| key(w)).collect(),
    );
    // 가장 긴 공통 부분 순서
    let mut table = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if keys_a[i] == keys_b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::with_capacity(a.len());
    while i < a.len() {
        if j < b.len() && keys_a[i] == keys_b[j] {
            out.push((a[i].to_owned(), false));
            i += 1;
            j += 1;
        } else if j < b.len() && table[i][j + 1] >= table[i + 1][j] {
            j += 1;
        } else {
            out.push((a[i].to_owned(), true));
            i += 1;
        }
    }
    out
}

/// 키보드 커서 표시 여부. 마우스가 카드 위에서 움직이면 즉시 마우스를 우선해 커서 바탕을 감추고,
/// 방향키를 다시 누르면 돌아온다. 두 카드가 동시에 선택된 것처럼 보이지 않게 한다.
fn kb_cursor_id() -> egui::Id {
    egui::Id::NULL.with("keyboard_cursor_visible")
}

pub fn kb_cursor_visible(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(kb_cursor_id())).unwrap_or(true)
}

/// 마우스를 썼으면 키보드 커서를 감추고, 마우스가 가리키던 항목은 새로 잡는다.
pub fn mouse_used(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(kb_cursor_id(), false);
        d.remove_temp::<String>(mouse_on_id());
        d.remove_temp::<std::path::PathBuf>(mouse_on_id());
    });
}

fn mouse_on_id() -> egui::Id {
    egui::Id::NULL.with("mouse_on_item")
}

/// 마우스가 이 항목 위에 있다. 이어서 방향키를 누르면 여기서부터 옮긴다(작품은 `String`, 모델은 경로)
pub fn mouse_on<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, item: &T, here: bool) {
    if here && ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
        ctx.data_mut(|d| d.insert_temp(mouse_on_id(), item.clone()));
    }
}

/// 마우스를 쓰다가 키를 눌렀을 때 마우스가 가리키던 항목
pub fn pointed_item<T: Clone + Send + Sync + 'static>(ctx: &egui::Context) -> Option<T> {
    if kb_cursor_visible(ctx) {
        return None;
    }
    ctx.data(|d| d.get_temp(mouse_on_id()))
}

/// 방향키를 눌렀으면 키보드 커서를 다시 보인다.
pub fn keyboard_moved(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(kb_cursor_id(), true));
}

/// `on`이면 안의 글자·숫자를 붉게 그린다(권장 범위를 벗어난 값)
pub fn red_if<R>(ui: &mut egui::Ui, on: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        if on {
            let red = if ui.visuals().dark_mode {
                egui::Color32::from_rgb(255, 110, 110)
            } else {
                egui::Color32::from_rgb(200, 30, 30)
            };
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                state.fg_stroke.color = red;
            }
        }
        add(ui)
    })
    .inner
}

/// 채운 부분 위를 왼쪽에서 오른쪽으로 끊임없이 달리는 혜성 같은 빛(끝에 닿으면 처음부터 다시).
/// 진행 막대는 모두 이것을 쓴다
pub fn comet(ui: &egui::Ui, fill: egui::Rect) {
    const LOOP: f64 = 1.4;
    let reach = 34.0_f32.min(fill.width());
    let at = (ui.input(|i| i.time) / LOOP).fract() as f32;
    let head = egui::lerp(fill.left()..=(fill.right() + reach), at);
    let clear = egui::Color32::from_white_alpha(0);
    let peak = egui::Color32::from_white_alpha(230);
    let mut mesh = egui::Mesh::default();
    // 꼬리는 길고 머리는 짧은 혜성
    for y in [fill.top(), fill.bottom()] {
        mesh.colored_vertex(egui::pos2(head - reach, y), clear);
        mesh.colored_vertex(egui::pos2(head, y), peak);
        mesh.colored_vertex(egui::pos2(head + 4.0, y), clear);
    }
    for [a, b, c] in [[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]] {
        mesh.add_triangle(a, b, c);
    }
    ui.painter().with_clip_rect(fill).add(mesh);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
}

/// 도움말과 툴팁 글이 접히는 너비
pub const HELP_WIDTH: f32 = 840.0;

/// `glass_progress`의 높이
pub const PROGRESS_HEIGHT: f32 = 26.0;

/// 진행 막대. 글은 막대 위에 두어 대비를 가장 크게 하고, 아래의 가는 선이 차오르며 그 위로
/// 혜성 같은 빛이 왼쪽에서 오른쪽으로 끊임없이 달린다(채운 부분 끝에 닿으면 처음부터 다시).
pub fn glass_progress(ui: &mut egui::Ui, width: f32, part: f32, text: &str) -> egui::Response {
    const HEIGHT: f32 = PROGRESS_HEIGHT;
    const LINE: f32 = 4.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let dark = ui.visuals().dark_mode;
    painter.text(
        egui::pos2(rect.left(), rect.top()),
        egui::Align2::LEFT_TOP,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().strong_text_color(),
    );
    let line = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - LINE),
        rect.right_bottom(),
    );
    let radius = LINE / 2.0;
    painter.rect_filled(
        line,
        radius,
        egui::Color32::from_black_alpha(if dark { 150 } else { 45 }),
    );
    let part = part.clamp(0.0, 1.0);
    if part > 0.0 {
        let fill =
            egui::Rect::from_min_size(line.min, egui::vec2((line.width() * part).max(LINE), LINE));
        painter.rect_filled(fill, radius, crate::theme::accent());
        comet(ui, fill);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::{changed_words, moved, widest_count_text};
    use super::{punctuation_lines, stops};

    #[test]
    fn counts_are_measured_at_their_widest() {
        assert_eq!(widest_count_text("확인 중 3/120", '8'), "확인 중 888/888");
        assert_eq!(widest_count_text("2/9장 · 7%", '8'), "8/8장 · 888%");
        assert_eq!(widest_count_text("없음", '8'), "없음");
        assert_eq!(
            widest_count_text("512MB / 16.5GB · 45MB/s", '8'),
            "88.8GB / 88.8GB · 888MB/s"
        );
    }

    #[test]
    fn a_period_stays_only_between_sentences_on_one_line() {
        let wide = |_: &str| true;
        let narrow = |_: &str| false;
        assert_eq!(stops("A. B.", &wide), "A. B");
        // 툴팁은 절을 나누는 쉼표에서만 자르고, 늘어놓는 쉼표와 괄호 안에서는 자르지 않는다
        let none = |_: &str| false;
        assert_eq!(
            punctuation_lines(
                "Leave it empty to use defaults, relative paths start here.",
                &none
            ),
            "Leave it empty to use defaults,\nrelative paths start here"
        );
        assert_eq!(
            punctuation_lines("Krea2, Anima, SDXL", &none),
            "Krea2, Anima, SDXL"
        );
        assert_eq!(
            punctuation_lines(
                "하위 폴더(긴 이름의 폴더 하나, 긴 이름의 폴더 둘)에 둡니다.",
                &none
            ),
            "하위 폴더(긴 이름의 폴더 하나, 긴 이름의 폴더 둘)에 둡니다"
        );
        assert_eq!(stops("A. B.", &narrow), "A\nB");
        assert_eq!(stops("A.\nB.", &wide), "A\nB");
        assert_eq!(stops("지울까요。", &wide), "지울까요");
        assert_eq!(
            stops("削除します。戻せません。", &wide),
            "削除します。戻せません"
        );
        assert_eq!(stops("기다리는 중...", &wide), "기다리는 중...");
        assert_eq!(stops("v1.5 ollama.exe.", &narrow), "v1.5\nollama.exe");
        let short = |line: &str| line.chars().count() <= 10;
        assert_eq!(
            stops("가나다 라마바 사아자 차카타.", &short),
            "가나다 라마바\n사아자 차카타"
        );
    }

    #[test]
    fn arrow_keys_stop_at_both_ends_of_a_list() {
        assert_eq!(moved(0, -1, 5), 0);
        assert_eq!(moved(0, 1, 5), 1);
        assert_eq!(moved(4, 1, 5), 4);
        assert_eq!(moved(3, 10, 5), 4);
        assert_eq!(moved(3, -10, 5), 0);
        assert_eq!(moved(2, 1, 0), 0);
    }

    #[test]
    fn marks_only_words_missing_from_the_other_text() {
        let marks: Vec<(String, bool)> =
            changed_words("a red cat at night", "a black cat at night");
        let changed: Vec<&str> = marks
            .iter()
            .filter(|(_, c)| *c)
            .map(|(w, _)| w.as_str())
            .collect();
        assert_eq!(changed, vec!["red"]);
        let added: Vec<bool> = changed_words("wide shot", "wide shot, flying seagulls")
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        assert_eq!(added, vec![false, false]);
        assert!(
            changed_words("same text", "same text")
                .iter()
                .all(|(_, c)| !c)
        );
        assert!(changed_words("new words", "").iter().all(|(_, c)| *c));
        assert!(changed_words("", "anything").is_empty());
    }
}
