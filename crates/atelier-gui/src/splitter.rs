//! 칸 사이의 분리선. 가장 좁거나 넓은 너비 가까이에서는 자석처럼 붙는다.

use eframe::egui;

/// 이만큼 가까이 끌면 끝에 붙는다
const PULL: f32 = 20.0;

pub fn magnet(pulled: f32, least: f32, most: f32) -> f32 {
    let most = most.max(least);
    if pulled <= least + PULL {
        least
    } else if pulled >= most - PULL {
        most
    } else {
        pulled
    }
}

/// 그릴 너비. 끄는 동안에는 손을 바로 따라가고, 붙거나 풀리는 순간만 이어서 움직인다.
pub fn eased(ctx: &egui::Context, id: egui::Id, target: f32, follows: bool) -> f32 {
    let dragging = ctx
        .data(|d| d.get_temp::<bool>(id.with("drag")))
        .unwrap_or(false);
    let eased = crate::anim::tween(ctx, id.with("eased"), target, crate::anim::FAST);
    if dragging && follows && (eased - target).abs() < PULL {
        target
    } else {
        eased
    }
}

/// 선 없이 커서만 있는 손잡이. 끄는 동안 마우스의 x를 돌려준다.
pub fn grip(ui: &egui::Ui, id: egui::Id, x: f32, y: egui::Rangef) -> Option<f32> {
    let grip = ui.interact(
        egui::Rect::from_x_y_ranges(x - 4.0..=x + 3.0, y),
        id.with("grip"),
        egui::Sense::drag(),
    );
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let held = grip.dragged();
    ui.data_mut(|d| d.insert_temp(id.with("drag"), held));
    grip.interact_pointer_pos().filter(|_| held).map(|at| at.x)
}

#[cfg(test)]
mod tests {
    use super::magnet;

    #[test]
    fn edges_pull_the_width() {
        assert_eq!(magnet(295.0, 280.0, 600.0), 280.0);
        assert_eq!(magnet(585.0, 280.0, 600.0), 600.0);
        assert_eq!(magnet(400.0, 280.0, 600.0), 400.0);
        // 창이 좁아 범위가 없어도 어긋나지 않는다
        assert_eq!(magnet(900.0, 280.0, 200.0), 280.0);
    }
}
