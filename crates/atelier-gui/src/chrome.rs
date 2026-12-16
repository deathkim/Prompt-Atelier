//! Windows 테두리를 대신하는 창 틀: 위 줄을 끌어 옮기기, 가장자리 크기 조절, 창 단추.
//! 옵션 「Windows 제목 표시줄 사용」을 켜면 아무것도 하지 않는다.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, CursorIcon, Rect, ResizeDirection, Stroke, ViewportCommand, pos2, vec2,
};

static OWN: AtomicBool = AtomicBool::new(false);
/// 가장자리에서 크기 조절을 받는 폭
const EDGE: f32 = 5.0;
const BUTTON: egui::Vec2 = vec2(26.0, 26.0);

pub fn set_own(own: bool) {
    OWN.store(own, Ordering::Relaxed);
}

pub fn own() -> bool {
    OWN.load(Ordering::Relaxed)
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// 화면 부품보다 먼저 부른다. 가장자리를 누르면 Windows의 크기 조절을 시작한다.
pub fn resize_edges(ctx: &egui::Context) {
    if !own() || maximized(ctx) {
        return;
    }
    let screen = ctx.content_rect();
    // 끄는 동안에는 Windows가 마우스를 쥐고 있어 이쪽에는 움직임이 오지 않는다. 그동안 egui가 기본 화살표로
    // 되돌리지 않게, 누른 자리에서 마우스가 그대로(또는 사라진 채)이면 방향 화살표를 유지한다
    let held = egui::Id::unique("window_resize_cursor");
    if let Some((cursor, from)) = ctx.data(|d| d.get_temp::<(CursorIcon, egui::Pos2)>(held)) {
        match ctx.pointer_hover_pos() {
            Some(now) if now != from => {
                ctx.data_mut(|d| d.remove_temp::<(CursorIcon, egui::Pos2)>(held));
            }
            _ => {
                ctx.set_cursor_icon(cursor);
                return;
            }
        }
    }
    let Some(at) = ctx.pointer_hover_pos() else {
        return;
    };
    let (left, right) = (at.x <= screen.left() + EDGE, at.x >= screen.right() - EDGE);
    let (top, bottom) = (at.y <= screen.top() + EDGE, at.y >= screen.bottom() - EDGE);
    use ResizeDirection as D;
    let (direction, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNorthWest),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNorthEast),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (D::West, CursorIcon::ResizeWest),
        (_, true, ..) => (D::East, CursorIcon::ResizeEast),
        (_, _, true, _) => (D::North, CursorIcon::ResizeNorth),
        (.., true) => (D::South, CursorIcon::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        ctx.data_mut(|d| d.insert_temp(held, (cursor, at)));
        // 같은 누름이 아래의 부품까지 가지 않게 한다
        ctx.input_mut(|i| i.pointer = Default::default());
    }
}

/// 위 줄의 빈 곳: 끌면 창이 옮겨지고 두 번 누르면 최대화한다. 단추들보다 먼저 불러야 단추가 눌림을 먼저 받는다.
pub fn drag_area(ui: &mut egui::Ui) {
    if !own() {
        return;
    }
    let room = ui.max_rect();
    let area = Rect::from_min_size(
        room.min - vec2(8.0, 8.0),
        vec2(room.width() + 16.0, ui.spacing().interact_size.y + 14.0),
    );
    let response = ui.interact(
        area,
        egui::Id::unique("window_drag"),
        egui::Sense::click_and_drag(),
    );
    if response.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized(ui.ctx())));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// 위쪽 줄에서 알약과 창 단추를 뺀 빈 곳(`bar`와 `blocked`는 `App::top_bar`가 적어 둔다)
fn top_gap_id() -> egui::Id {
    egui::Id::NULL.with("top_bar_gap")
}

pub fn remember_top_bar(ctx: &egui::Context, bar: Rect, blocked: Vec<Rect>) {
    ctx.data_mut(|d| d.insert_temp(top_gap_id(), (bar, blocked)));
}

/// 화면을 덮는 창(상세창 등) 뒤에서도 위쪽 줄의 빈 곳을 끌어 창을 옮긴다. 알약과 창 단추에는 닿지 않는다.
pub fn drag_top_gap(response: &egui::Response) {
    if !own() {
        return;
    }
    let ctx = &response.ctx;
    let Some((bar, blocked)) = ctx.data(|d| d.get_temp::<(Rect, Vec<Rect>)>(top_gap_id())) else {
        return;
    };
    let Some(at) = response.interact_pointer_pos() else {
        return;
    };
    if !bar.contains(at) || blocked.iter().any(|b| b.contains(at)) {
        return;
    }
    if response.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized(ctx)));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// 오른쪽 끝의 닫기, 최대화, 최소화. 오른쪽에서 왼쪽으로 놓는 줄에서 부른다.
pub fn buttons(ui: &mut egui::Ui) {
    if !own() {
        return;
    }
    let full = maximized(ui.ctx());
    // 단추끼리는 붙여, 옆의 상태 캡슐과 탭 자리를 빼앗지 않는다
    let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
    for kind in 0..3 {
        let (rect, response) = ui.allocate_exact_size(BUTTON, egui::Sense::click());
        let hot = response.hovered();
        // 닫기 빨강, 최대화 초록, 최소화 노랑. 서서히 칠해진다
        let (fill, over) = match kind {
            0 => (Color32::from_rgb(232, 17, 35), Color32::WHITE),
            1 => (Color32::from_rgb(40, 167, 69), Color32::WHITE),
            _ => (Color32::from_rgb(254, 188, 46), Color32::from_gray(20)),
        };
        let p = crate::anim::flag(ui.ctx(), response.id.with("hot"), hot, crate::anim::FAST);
        ui.painter()
            .rect_filled(rect, rect.height() / 2.0, fill.gamma_multiply(p));
        let color = ui.visuals().text_color().lerp_to_gamma(over, p);
        let line = Stroke::new(1.2, color);
        let c = rect.center();
        let p = ui.painter();
        match kind {
            0 => {
                p.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], line);
                p.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], line);
            }
            1 if full => {
                p.rect_stroke(
                    Rect::from_min_size(pos2(c.x - 5.0, c.y - 2.0), vec2(8.0, 7.0)),
                    1.5,
                    line,
                    egui::StrokeKind::Middle,
                );
                p.line(
                    vec![
                        c + vec2(-2.0, -2.0),
                        c + vec2(-2.0, -5.0),
                        c + vec2(5.0, -5.0),
                        c + vec2(5.0, 2.0),
                        c + vec2(3.0, 2.0),
                    ],
                    line,
                );
            }
            1 => {
                p.rect_stroke(
                    Rect::from_center_size(c, vec2(10.0, 10.0)),
                    2.0,
                    line,
                    egui::StrokeKind::Middle,
                );
            }
            _ => {
                p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], line);
            }
        }
        if response.clicked() {
            ui.ctx().send_viewport_cmd(match kind {
                0 => ViewportCommand::Close,
                1 => ViewportCommand::Maximized(!full),
                _ => ViewportCommand::Minimized(true),
            });
        }
    }
    ui.spacing_mut().item_spacing.x = spacing;
}

/// 화면이 망가지지 않는 가장 작은 창. 글자 크기를 바꾸면 함께 커지고, 모니터보다 커지지는 않는다.
pub fn keep_least_size(ctx: &egui::Context) {
    const LEAST: egui::Vec2 = egui::vec2(960.0, 600.0);
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(egui::Vec2::INFINITY);
    let wanted = (LEAST.min(monitor * 0.95), ctx.pixels_per_point());
    let key = egui::Id::unique("least_window");
    if ctx.data(|d| d.get_temp(key)) != Some(wanted) {
        ctx.data_mut(|d| d.insert_temp(key, wanted));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(wanted.0));
        // 이미 그보다 작은 창은 Windows가 늘려 주지 않는다
        let size = ctx.content_rect().size();
        if !maximized(ctx) && (size.x < wanted.0.x || size.y < wanted.0.y) {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size.max(wanted.0)));
        }
    }
}
