//! 모델 상세창과 링크로 받기 창이 함께 쓰는 큰 창의 틀. 뒤 화면을 어둡게 덮고, 불투명한 판이
//! `RISE_FROM`에서 떠오르며 열린다(닫기는 거꾸로). 윗줄의 빈 곳을 끌어 옮기고, 가장자리·모서리를 끌어
//! 크기를 바꾼다.

use eframe::egui::{self, Id, Rect, Stroke, pos2, vec2};

/// 열릴 때 떠오르기 시작하는 크기(창 안 전체 보기와 같다)
pub const RISE_FROM: f32 = 0.92;
/// 판 안쪽 여백과 윗줄(이름·단추 줄)의 높이
pub const PAD: f32 = 12.0;
pub const HEAD: f32 = 38.0;
/// 가장자리를 잡는 두께와 모서리 한 변
const GRIP: f32 = 8.0;
const CORNER: f32 = 16.0;

pub struct Shown {
    /// 옮기고 늘린 뒤의 창
    pub rect: Rect,
    /// 창 바깥을 눌렀다
    pub outside: bool,
}

/// 창이 놓일 자리. 옮긴 적이 없으면 가운데의 기본 크기
pub fn place(screen: Rect, kept: Option<Rect>, size: egui::Vec2, least: egui::Vec2) -> Rect {
    let size = vec2(
        size.x.min(screen.width() - 32.0),
        size.y.min(screen.height() - 32.0),
    );
    kept.map_or_else(
        || Rect::from_center_size(screen.center(), size),
        |window| fit(window, screen, least),
    )
}

/// 틀을 그리고 `content(ui, 창)`으로 안을 채운다. `p`는 열린 정도, 닫히는 동안(`open`이 아니면) 입력은 받지 않는다.
pub fn show(
    ctx: &egui::Context,
    name: &'static str,
    p: f32,
    open: bool,
    rect: Rect,
    least: egui::Vec2,
    content: impl FnOnce(&mut egui::Ui, Rect),
) -> Shown {
    let screen = ctx.content_rect();
    let visuals = ctx.global_style().visuals.clone();
    let palette = crate::look::palette_of(
        visuals.dark_mode,
        visuals.panel_fill,
        visuals.widgets.active.fg_stroke.color,
    );
    let mut shown = Shown {
        rect,
        outside: false,
    };
    egui::Area::new(Id::unique((name, "sheet")))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            let back = ui.allocate_rect(screen, egui::Sense::click_and_drag());
            crate::chrome::drag_top_gap(&back);
            ui.painter().rect_filled(
                screen,
                0.0,
                egui::Color32::from_black_alpha((110.0 * p) as u8),
            );
            if !open {
                ui.disable();
            }
            let layer = ui.layer_id();
            let from = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
            let rect = if open {
                frame_input(ui, name, rect, screen, least)
            } else {
                rect
            };
            shown.rect = rect;
            ui.interact(rect, Id::unique((name, "sheet_body")), egui::Sense::click());
            shown.outside = back.clicked()
                && back
                    .interact_pointer_pos()
                    .is_some_and(|at| !rect.contains(at));
            let shadow = egui::epaint::Shadow {
                offset: [0, 12],
                blur: 40,
                spread: 0,
                color: egui::Color32::from_black_alpha(90),
            };
            let radius = crate::look::card_radius();
            ui.multiply_opacity(p);
            ui.painter().add(shadow.as_shape(rect, radius));
            ui.painter().rect(
                rect,
                radius,
                palette.back,
                Stroke::new(1.0, palette.line),
                egui::StrokeKind::Inside,
            );
            content(ui, rect);
            crate::look::scale_since(
                ui,
                from,
                rect.center(),
                RISE_FROM + (1.0 - RISE_FROM) * p,
                egui::Vec2::ZERO,
            );
        });
    shown
}

/// 창이 화면 밖으로 나가거나 한계보다 작아지지 않게 맞춘다
fn fit(window: Rect, screen: Rect, least: egui::Vec2) -> Rect {
    let bound = screen.shrink(8.0);
    let size = vec2(
        window.width().clamp(least.x, bound.width().max(least.x)),
        window.height().clamp(least.y, bound.height().max(least.y)),
    );
    let at = pos2(
        window
            .min
            .x
            .clamp(bound.left(), (bound.right() - size.x).max(bound.left())),
        window
            .min
            .y
            .clamp(bound.top(), (bound.bottom() - size.y).max(bound.top())),
    );
    Rect::from_min_size(at, size)
}

/// 윗줄 끌기와 여덟 곳의 크기 조절. 돌려받는 것은 바뀐 창
fn frame_input(
    ui: &mut egui::Ui,
    name: &'static str,
    rect: Rect,
    screen: Rect,
    least: egui::Vec2,
) -> Rect {
    let mut next = rect;
    // 윗줄: 단추와 이름 칸이 뒤에 놓이므로 빈 곳만 잡힌다
    let bar = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.top() + PAD + HEAD));
    let grab = ui.interact(bar, Id::unique((name, "sheet_move")), egui::Sense::drag());
    if grab.dragged() {
        next = next.translate(grab.drag_delta());
    }
    let half = GRIP / 2.0;
    let area = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    // (이름, 자리, 커서, [왼쪽·오른쪽·위·아래 중 움직이는 변])
    let grips = [
        (
            "left",
            area(l - half, t + CORNER, l + half, b - CORNER),
            egui::CursorIcon::ResizeHorizontal,
            [true, false, false, false],
        ),
        (
            "right",
            area(r - half, t + CORNER, r + half, b - CORNER),
            egui::CursorIcon::ResizeHorizontal,
            [false, true, false, false],
        ),
        (
            "top",
            area(l + CORNER, t - half, r - CORNER, t + half),
            egui::CursorIcon::ResizeVertical,
            [false, false, true, false],
        ),
        (
            "bottom",
            area(l + CORNER, b - half, r - CORNER, b + half),
            egui::CursorIcon::ResizeVertical,
            [false, false, false, true],
        ),
        (
            "nw",
            area(l - half, t - half, l + CORNER, t + CORNER),
            egui::CursorIcon::ResizeNwSe,
            [true, false, true, false],
        ),
        (
            "ne",
            area(r - CORNER, t - half, r + half, t + CORNER),
            egui::CursorIcon::ResizeNeSw,
            [false, true, true, false],
        ),
        (
            "sw",
            area(l - half, b - CORNER, l + CORNER, b + half),
            egui::CursorIcon::ResizeNeSw,
            [true, false, false, true],
        ),
        (
            "se",
            area(r - CORNER, b - CORNER, r + half, b + half),
            egui::CursorIcon::ResizeNwSe,
            [false, true, false, true],
        ),
    ];
    for (grip, spot, cursor, [left, right, top, bottom]) in grips {
        let response = ui.interact(
            spot,
            Id::unique((name, "sheet_grip", grip)),
            egui::Sense::drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        if response.dragged() {
            let delta = response.drag_delta();
            if left {
                next.min.x = (next.min.x + delta.x).min(next.max.x - least.x);
            }
            if right {
                next.max.x = (next.max.x + delta.x).max(next.min.x + least.x);
            }
            if top {
                next.min.y = (next.min.y + delta.y).min(next.max.y - least.y);
            }
            if bottom {
                next.max.y = (next.max.y + delta.y).max(next.min.y + least.y);
            }
        }
    }
    fit(next, screen, least)
}
