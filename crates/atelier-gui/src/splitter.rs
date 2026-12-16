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

/// 끌어서 정한 너비가 자석에 붙은 것인지 적는다. `pulled`는 손의 자리, `next`는 정한 너비다
pub fn hold(ctx: &egui::Context, id: egui::Id, pulled: f32, next: f32) {
    ctx.data_mut(|d| d.insert_temp(id.with("snapped"), (next - pulled).abs() > 0.5));
}

/// 그릴 너비. 끄는 동안에는 아무리 빨라도 손을 바로 따라가고, 자석에 붙거나 풀리는 순간만 이어서 움직인다.
pub fn eased(ctx: &egui::Context, id: egui::Id, target: f32, follows: bool) -> f32 {
    let flag = |key: &str| {
        ctx.data(|d| d.get_temp::<bool>(id.with(key)))
            .unwrap_or(false)
    };
    let (moving, last) = (id.with("eased"), id.with("shown"));
    let shown = if flag("drag") && follows {
        let (snapped, blend) = (flag("snapped"), id.with("blend"));
        // (직전에 붙어 있었는지, 옮겨 가기 시작한 너비)
        let (was, mut from) = ctx
            .data(|d| d.get_temp::<(bool, f32)>(id.with("from")))
            .unwrap_or((snapped, target));
        if was != snapped {
            from = ctx.data(|d| d.get_temp::<f32>(last)).unwrap_or(target);
            crate::anim::set(ctx, blend, 0.0);
        }
        ctx.data_mut(|d| d.insert_temp(id.with("from"), (snapped, from)));
        let part = crate::anim::tween(ctx, blend, 1.0, crate::anim::FAST);
        let shown = egui::lerp(from..=target, part);
        // 손을 놓으면 이 너비에서 이어 간다
        crate::anim::set(ctx, moving, shown);
        shown
    } else {
        ctx.data_mut(|d| d.remove::<(bool, f32)>(id.with("from")));
        crate::anim::tween(ctx, moving, target, crate::anim::FAST)
    };
    ctx.data_mut(|d| d.insert_temp(last, shown));
    shown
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
    use super::{eased, hold, magnet};
    use eframe::egui;

    #[test]
    fn a_fast_drag_is_followed_exactly() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("test_width");
        let frame = |time: f64, pulled: f32| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut shown = 0.0;
            let mut out = ctx.run_ui(input, |ui| {
                ui.data_mut(|d| d.insert_temp(id.with("drag"), true));
                let next = magnet(pulled, 280.0, 600.0);
                hold(ui.ctx(), id, pulled, next);
                shown = eased(ui.ctx(), id, next, true);
            });
            // 그리지 않는 시험이라 글꼴 그림 변경은 버린다
            out.textures_delta.clear();
            shown
        };
        // 한 화면에 20px 넘게 오가도 손의 자리 그대로다
        for (at, pulled) in [340.0, 420.0, 330.0, 500.0, 360.0].into_iter().enumerate() {
            assert_eq!(frame(at as f64 / 60.0, pulled), pulled);
        }
        // 자석에 붙는 순간에는 직전 너비에서 이어 가고, 곧 끝에 닿는다
        assert_eq!(frame(1.0, 310.0), 310.0);
        assert!(frame(1.016, 290.0) > 280.0);
        assert!(frame(1.033, 290.0) < 310.0);
        assert_eq!(frame(2.0, 290.0), 280.0);
    }

    #[test]
    fn edges_pull_the_width() {
        assert_eq!(magnet(295.0, 280.0, 600.0), 280.0);
        assert_eq!(magnet(585.0, 280.0, 600.0), 600.0);
        assert_eq!(magnet(400.0, 280.0, 600.0), 400.0);
        // 창이 좁아 범위가 없어도 어긋나지 않는다
        assert_eq!(magnet(900.0, 280.0, 200.0), 280.0);
    }
}
