//! [tv patch] 가리키면 커지며 떠오르고 빛이 비치는 효과. 앱이 `enable`을 불러야 돈다.

use crate::emath::TSTransform;
use crate::epaint::{Mesh, Shadow, Vertex, WHITE_UV};
use crate::{Color32, CornerRadius, Id, Pos2, Rect, Response, Shape, Ui, Vec2, layers::ShapeIdx, vec2};

fn key() -> Id {
    Id::unique("tv_effect")
}

pub fn enable(ctx: &crate::Context) {
    ctx.data_mut(|d| d.insert_temp(key(), true));
}

fn enabled(ctx: &crate::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(key())).unwrap_or(false)
}

/// 바탕 있는 단추의 채움을 이 색으로 바꾼다(앱의 유리 표식). `None`이면 그대로
pub fn set_button_fill(ctx: &crate::Context, fill: Option<Color32>) {
    ctx.data_mut(|d| d.insert_temp(key().with("fill"), fill));
}

/// 툴팁 글의 줄을 나누는 앱의 규칙. 꾸미지 않은 글에만 적용한다
pub fn set_tip_lines(ctx: &crate::Context, lines: fn(&crate::Ui, &str) -> String) {
    ctx.data_mut(|d| d.insert_temp(key().with("tip"), lines));
}

pub(crate) fn tip_text(ui: &crate::Ui, text: crate::WidgetText) -> crate::WidgetText {
    let lines = ui
        .ctx()
        .data(|d| d.get_temp::<fn(&crate::Ui, &str) -> String>(key().with("tip")));
    match (lines, text) {
        (Some(lines), crate::WidgetText::Text(plain)) => lines(ui, &plain).into(),
        (_, text) => text,
    }
}

pub(crate) fn button_fill(ctx: &crate::Context) -> Option<Color32> {
    ctx.data(|d| d.get_temp::<Option<Color32>>(key().with("fill"))).flatten()
}

/// 떠 있는 부품이 덮은 자리. 이 층에서 자리를 직접 재는 올림 효과는 여기서는 가리키지 않은 것으로 친다.
/// 덮인 내용을 그리는 동안에만 정해 두고, 그린 뒤 `None`으로 돌린다
pub fn set_covered(ctx: &crate::Context, covered: Option<(crate::LayerId, crate::Rect)>) {
    ctx.data_mut(|d| d.insert_temp(key().with("covered"), covered));
}

pub fn covered(ctx: &crate::Context, layer: crate::LayerId, pos: crate::Pos2) -> bool {
    ctx.data(|d| d.get_temp::<Option<(crate::LayerId, crate::Rect)>>(key().with("covered")))
        .flatten()
        .is_some_and(|(l, rect)| l == layer && rect.contains(pos))
}

/// 방금까지 떠 있던 단추인지
pub fn settling(ctx: &crate::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(id.with("tv_up"))).unwrap_or(false)
}

/// 단추를 그리기 전에 잡아 둔 자리
pub struct Lift {
    shadow: ShapeIdx,
}

pub fn begin(ui: &Ui) -> Option<Lift> {
    enabled(ui.ctx()).then(|| Lift { shadow: ui.painter().add(Shape::Noop) })
}

/// 단추를 그린 뒤에 부른다. 그린 것들을 함께 키우고 올린다.
pub fn end(ui: &Ui, lift: Lift, response: &Response, radius: CornerRadius) {
    // 둥근 모양 밖(사각형 모서리)에서는 가리킨 것으로 치지 않는다. 다음 화면의 판정에 쓰인다
    let table: Id = Id::NULL.with("tv_round_table");
    ui.ctx().data_mut(|d| {
        let map = d.get_temp_mut_or_default::<ahash::HashMap<Id, f32>>(table);
        if map.len() > 4000 {
            map.clear();
        }
        map.insert(response.id, f32::from(radius.nw));
    });
    let on = response.hovered() && response.enabled();
    // 화면에서 사라졌다 돌아온 단추는 남은 값을 이어 가지 않는다. 이어 가면 혼자 줄어들며 덜컥한다
    let seen = response.id.with("tv_seen");
    let pass = ui.ctx().cumulative_pass_nr();
    let before: Option<u64> = ui.ctx().data_mut(|d| {
        let before = d.get_temp(seen);
        d.insert_temp(seen, pass);
        before
    });
    let time = if before.is_some_and(|at| pass <= at + 1) { 0.18 } else { 0.0 };
    // 들어올 때보다 나갈 때를 느리게
    let time = if time > 0.0 && !on { 0.25 } else { time };
    let p = ui.ctx().animate_bool_with_time_and_easing(response.id.with("tv"), on, time, crate::emath::easing::cubic_out);
    let rect = response.rect;
    // 물방울 용수철: 중심 기준 크기와 빛의 세기
    let fresh = time == 0.0;
    let down = response.is_pointer_button_down_on();
    let spring = step_spring(ui.ctx(), response.id, rect, on, down, fresh, HOVER_GROW);
    let moving = spring.moving();
    ui.ctx().data_mut(|d| d.insert_temp(response.id.with("tv_up"), p > 0.01 || moving));
    if p <= 0.01 && !moving {
        return;
    }
    if moving {
        ui.ctx().request_repaint();
    }
    // 이웃 줄과 선에 묻히지 않게 그림자는 짧고 옅게
    let shadow = Shadow { offset: [0, 2], blur: 6, spread: 0, color: Color32::from_black_alpha((35.0 * p) as u8) };
    // 누르는 동안 바탕이 납작해진다(가운데 기준). 그림자와 빛도 같은 모양을 따른다
    let rect = squash_frame(ui, &lift, rect, spring.squash);
    ui.painter().set(lift.shadow, shadow.as_shape(rect, radius));
    // 벗어난 뒤에는 마지막 자리에서 빛이 사그라든다
    let last = response.id.with("tv_at");
    if let Some(at) = ui.ctx().pointer_latest_pos().filter(|_| on) {
        ui.ctx().data_mut(|d| d.insert_temp(last, at));
    }
    let pointer: Pos2 = ui.ctx().data(|d| d.get_temp(last)).unwrap_or(rect.center_top());
    ui.painter().add(shine(rect, radius, pointer, p.max(spring.glow.min(1.0)), spring.glow, ui.visuals().dark_mode));
    grow_drawn(ui, &lift, &spring, rect, 0.5 * p);
}

/// 단추가 지금 그려지는 크기 배율. 단추 뒤에 따로 그리는 그림을 같이 키울 때 쓴다.
pub fn scale_of(ctx: &crate::Context, id: Id) -> f32 {
    ctx.data(|d| d.get_temp::<Spring>(id.with("tv_spring"))).map_or(1.0, |s| if s.scale > 0.0 { s.scale } else { 1.0 })
}

/// [tv patch] 올림·누름 빛과 용수철이 모두 가라앉았다. 이때 `end_flat`에서 `end`로 그리기를 넘겨야
/// 남아 있던 빛·그림자가 한 화면에 갑자기 붙지 않는다(분할 선택의 고른 칸)
pub fn quiet(ctx: &crate::Context, response: &Response) -> bool {
    let on = response.hovered() && response.enabled();
    // `end`와 같은 값으로 올림 정도를 읽는다
    let p = ctx.animate_bool_with_time_and_easing(response.id.with("tv"), on, if on { 0.18 } else { 0.25 }, crate::emath::easing::cubic_out);
    let still = ctx.data(|d| d.get_temp::<Spring>(response.id.with("tv_spring"))).is_none_or(|s| !s.moving());
    p <= 0.01 && still
}

/// 배경 없는 아이콘용. 그림자와 빛 없이 용수철 크기 변화만 입힌다.
pub fn end_flat(ui: &Ui, lift: Lift, response: &Response) {
    end_flat_at(ui, lift, response, response.rect, HOVER_GROW);
}

/// `end_flat`과 같되 키우는 중심을 `rect`로, 커지는 비율의 상한을 `cap`으로 정한다.
/// 이웃을 덮지 않아야 하는 작은 그림에 쓴다.
pub fn end_flat_at(ui: &Ui, lift: Lift, response: &Response, rect: Rect, cap: f32) {
    let on = response.hovered() && response.enabled();
    let seen = response.id.with("tv_seen");
    let pass = ui.ctx().cumulative_pass_nr();
    let before: Option<u64> = ui.ctx().data_mut(|d| {
        let before = d.get_temp(seen);
        d.insert_temp(seen, pass);
        before
    });
    let fresh = !before.is_some_and(|at| pass <= at + 1);
    let spring = step_spring(ui.ctx(), response.id, rect, on, response.is_pointer_button_down_on(), fresh, cap);
    if spring.moving() {
        ui.ctx().request_repaint();
    }
    squash_frame(ui, &lift, response.rect, spring.squash);
    grow_drawn(ui, &lift, &spring, rect, 0.0);
}

/// 누른 정도(`squash`, 1이면 끝까지 눌림)만큼 좌우로 넓히고 위아래로 줄인 사각형.
/// 넓은 단추가 지나치게 벌어지지 않게 늘어나는 점 수에 상한을 둔다. 뗀 뒤 음수로 넘어가면 잠깐 길쭉해진다
fn squashed(rect: Rect, squash: f32) -> Rect {
    let wide = (rect.width() * SQUASH_WIDE).min(SQUASH_WIDE_POINTS) * squash;
    let flat = (rect.height() * SQUASH_FLAT).min(SQUASH_FLAT_POINTS) * squash;
    rect.expand2(vec2(wide / 2.0, -flat / 2.0))
}

/// `lift` 뒤에 그린 단추 바탕(단추 자리와 같은 사각형)을 납작하게 바꾸고, 바뀐 자리를 돌려준다
fn squash_frame(ui: &Ui, lift: &Lift, rect: Rect, squash: f32) -> Rect {
    if squash.abs() < 1e-4 {
        return rect;
    }
    let target = squashed(rect, squash);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        let mut done = false;
        for i in lift.shadow.0 + 1..end.0 {
            if done {
                break;
            }
            list.mutate_shape(ShapeIdx(i), |clipped| {
                if let Shape::Rect(frame) = &mut clipped.shape
                    && frame.fill.a() > 0
                    && (frame.rect.center() - rect.center()).length() < 1.5
                    && (frame.rect.width() - rect.width()).abs() < 3.0
                    && (frame.rect.height() - rect.height()).abs() < 3.0
                {
                    frame.rect = target;
                    done = true;
                }
            });
        }
    });
    target
}

/// `lift` 이후에 그린 것들을 용수철 크기만큼 중심 기준으로 키운다.
fn grow_drawn(ui: &Ui, lift: &Lift, spring: &Spring, rect: Rect, raise: f32) {
    let scale = spring.scale;
    let moved = rect.center().to_vec2() * (1.0 - scale) - vec2(0.0, raise);
    let transform = TSTransform::new(moved, scale);
    let layer = ui.layer_id();
    // 글자는 향하는 크기(`target`)로 한 번 짜서 쓰고, 그 그림을 늘리고 줄여 따라간다.
    // 끝에서 그 크기에 닿으면 늘림 없이 그대로라 마지막 프레임에 글자가 튀지 않는다
    let reference = if spring.target > 0.0 { spring.target } else { 1.0 };
    if (reference - 1.0).abs() < 1e-4 {
        // 가리킨 채 크기만 1로 돌아왔을 때 위로 뜬 만큼(`raise`)이 남아 있다. 여기서 빼면 마지막에 덜컥한다
        if scale == 1.0 && raise == 0.0 {
            return;
        }
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            list.transform_after_rounding_range(lift.shadow, end, transform);
        });
        return;
    }
    // 그래픽 잠금 밖에서 짠다
    let (end, texts) = ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        (end, list.texts_in(lift.shadow, end))
    });
    let fresh: Vec<_> = texts
        .iter()
        .map(|(at, galley)| {
            let mut job = (*galley.job).clone();
            for section in &mut job.sections {
                section.leading_space *= reference;
                section.format.font_id.size *= reference;
                section.format.extra_letter_spacing *= reference;
                section.format.line_height = section.format.line_height.map(|h| h * reference);
            }
            job.wrap.max_width *= reference;
            job.first_row_min_height *= reference;
            (*at, ui.ctx().fonts_mut(|f| f.layout_job(job)))
        })
        .collect();
    ui.ctx().graphics_mut(|g| {
        g.entry(layer).transform_with_new_text(lift.shadow, end, transform, &fresh, scale / reference);
    });
}

// 시안에서 확정한 용수철 값. 조율은 이 상수만 고친다.
const SPRING_K: f32 = 260.0;
const SPRING_C: f32 = 9.0;
const GLOW_K: f32 = 200.0;
const GLOW_C: f32 = 22.0;
/// 가리켰을 때 커지는 비율의 상한과, 한쪽으로 늘어나는 점 수의 상한
const HOVER_GROW: f32 = 0.08;
const HOVER_POINTS: f32 = 6.0;
/// 누른 채 벗어나거나 뗄 때 작아지는 반동의 초기 속도
const DIP_KICK: f32 = -1.6;
/// 누를 때 더해지는 빛의 세기
const PRESS_GLOW: f32 = 1.0;
/// 누르는 동안 납작해지는 정도: 너비에 더하는 비율과 상한, 높이에서 빼는 비율과 상한
const SQUASH_WIDE: f32 = 0.08;
const SQUASH_WIDE_POINTS: f32 = 10.0;
const SQUASH_FLAT: f32 = 0.18;
const SQUASH_FLAT_POINTS: f32 = 5.0;

#[derive(Clone, Copy, Default)]
struct Spring {
    scale: f32,
    vel: f32,
    glow: f32,
    glow_vel: f32,
    /// 누른 정도(0~1, 뗀 뒤 잠깐 음수). 크기와 같은 용수철이라 한 동작으로 보인다
    squash: f32,
    squash_vel: f32,
    was_down: bool,
    /// 뗀 뒤 커서가 벗어났다 돌아올 때까지 다시 커지지 않는다
    disarmed: bool,
    /// 크기가 목표에 정확히 멈춘 상태. 이때만 글자를 키운 크기로 다시 짠다
    settled: bool,
    glow_settled: bool,
    /// 지금 향하는 크기. 글자는 이 크기로 한 번 짜 두고 끝까지 같은 그림을 늘리고 줄인다
    target: f32,
}

impl Spring {
    fn moving(&self) -> bool {
        !self.settled || !self.glow_settled || self.squash_vel != 0.0
    }
}

fn step_spring(ctx: &crate::Context, id: Id, rect: Rect, on: bool, down: bool, fresh: bool, cap: f32) -> Spring {
    let key = id.with("tv_spring");
    let mut s: Spring = if fresh { Spring::default() } else { ctx.data(|d| d.get_temp(key)).unwrap_or_default() };
    if s.scale == 0.0 {
        s.scale = 1.0;
    }
    let grow = cap.min(HOVER_POINTS / rect.width().max(1.0));
    if !on {
        s.disarmed = false;
    }
    // 눌렀다가 떼거나 벗어난 순간: 작아졌다 커지며 돌아온다
    if s.was_down && !down {
        s.vel += DIP_KICK * (grow / HOVER_GROW);
        if on {
            s.disarmed = true;
        }
    }
    s.was_down = down;
    let target = if on && !s.disarmed { 1.0 + grow } else { 1.0 };
    s.target = target;
    let glow_target = if down && on { PRESS_GLOW } else { 0.0 };
    let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.033);
    s.vel += (SPRING_K * (target - s.scale) - SPRING_C * s.vel) * dt;
    s.scale += s.vel * dt;
    let squash_target = if down && on { 1.0 } else { 0.0 };
    s.squash_vel += (SPRING_K * (squash_target - s.squash) - SPRING_C * s.squash_vel) * dt;
    s.squash += s.squash_vel * dt;
    if (s.squash - squash_target).abs() < 0.002 && s.squash_vel.abs() < 0.02 {
        s.squash = squash_target;
        s.squash_vel = 0.0;
    }
    s.glow_vel += (GLOW_K * (glow_target - s.glow) - GLOW_C * s.glow_vel) * dt;
    s.glow += s.glow_vel * dt;
    // 목표에 닿으면 값을 정확히 맞춰 멈춘다. 매 프레임 미세하게 달라지면 글자가 떨린다
    s.settled = (s.scale - target).abs() < 0.0008 && s.vel.abs() < 0.02;
    if s.settled {
        s.scale = target;
        s.vel = 0.0;
    }
    s.glow_settled = (s.glow - glow_target).abs() < 0.003 && s.glow_vel.abs() < 0.01;
    if s.glow_settled {
        s.glow = glow_target;
        s.glow_vel = 0.0;
    }
    ctx.data_mut(|d| d.insert_temp(key, s));
    s
}

/// 둥근 모양 안에서 가리킨 자리부터 번지는 빛
fn shine(rect: Rect, radius: CornerRadius, at: Pos2, p: f32, press: f32, dark: bool) -> Shape {
    const STEPS: usize = 6;
    let r = f32::from(radius.nw).min(rect.height() / 2.0).min(rect.width() / 2.0);
    let inner = rect.shrink(r);
    let corners = [inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom()];
    let mut edge: Vec<Pos2> = Vec::new();
    for (corner, center) in corners.iter().enumerate() {
        for step in 0..=STEPS {
            let angle = (180.0 + corner as f32 * 90.0 + step as f32 * 90.0 / STEPS as f32).to_radians();
            edge.push(*center + Vec2::new(angle.cos(), angle.sin()) * r);
        }
    }
    let reach = rect.width().max(rect.height()) * 0.7;
    // 빛의 중심은 둥근 모서리 안쪽 사각형으로 가둔다. 사각형 모서리에 두면 호의 바깥이라
    // 부채꼴이 둥근 모서리 밖으로 뾰족하게 삐져나온다(포인터가 모서리 바로 밖일 때)
    // 납작하게 눌린 단추는 높이가 지름보다 작아질 수 있어, 안쪽 사각형이 뒤집혀도 쓸 수 있게 둔다
    let low = inner.min.min(inner.max);
    let high = inner.min.max(inner.max);
    let center = at.clamp(low, high);
    let fan = |color: &dyn Fn(Pos2) -> Color32| {
        let mut mesh = Mesh::default();
        mesh.vertices.push(Vertex { pos: center, uv: WHITE_UV, color: color(center) });
        for &point in &edge {
            mesh.vertices.push(Vertex { pos: point, uv: WHITE_UV, color: color(point) });
        }
        let count = edge.len() as u32;
        for i in 0..count {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
        }
        Shape::mesh(mesh)
    };
    // 모든 테마에서 같은 흰빛 하나만. 밝은 테마에서 약해 보여도 세기를 달리하지 않는다
    let _ = dark;
    fan(&|point: Pos2| {
        let near = (1.0 - point.distance(at) / reach).clamp(0.0, 1.0);
        Color32::from_white_alpha((near * (40.0 * p + 45.0 * press.max(0.0)).min(110.0)) as u8)
    })
}

/// 창 층에 이번에 그린 모양을 `p`만큼 옅게, 아래에서 올라오게 하고, 닫힐 때 되돌려 쓸 사본을 돌려준다.
pub fn settle(ctx: &crate::Context, layer: crate::LayerId, p: f32) -> Vec<crate::epaint::ClippedShape> {
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let copy: Vec<_> = list.all_entries().cloned().collect();
        if p < 1.0 {
            list.fade(p, vec2(0.0, (1.0 - p) * 8.0));
        }
        copy
    })
}

/// 닫힌 창의 사본을 `p`(1→0)만큼 옅게 그린다. 입력은 받지 않는다.
pub fn replay(ctx: &crate::Context, shapes: &[crate::epaint::ClippedShape], p: f32) {
    let layer = crate::LayerId::new(crate::Order::Foreground, Id::unique("tv_leaving"));
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        for shape in shapes {
            list.add(shape.clip_rect, shape.shape.clone());
        }
        list.fade(p, vec2(0.0, (1.0 - p) * 8.0));
    });
}

// ───────────── 팝업이 점에서 물방울처럼 자라 열리고 접혀 닫힌다 ─────────────

const DROP_OPEN: f32 = 0.28;
const DROP_CLOSE: f32 = 0.20;
/// 맨 처음 크기 비율. 0이면 변환을 되돌릴 수 없어 작은 값에서 시작한다
const DROP_FROM: f32 = 0.06;

fn drop_transform(origin: Pos2, s: f32) -> TSTransform {
    TSTransform::new(origin.to_vec2() * (1.0 - s), s)
}

/// 팝업이 자라기 시작할 점을 호출한 쪽이 정한다(예: 상자 안 글자의 중심). 열릴 때마다 매 프레임 불러도 된다.
pub fn origin_hint(ctx: &crate::Context, id: Id, at: Pos2) {
    ctx.data_mut(|d| d.insert_temp(id.with("tv_origin"), at));
}

/// 팝업을 그리기 전에 부른다. 처음 열린 순간(`fresh`)의 `origin`에서 층 전체가 자라 오른다.
/// 돌려주는 값은 0~1 진행이며, 그린 뒤 `droplet_after`에 넘긴다.
pub fn droplet_before(ctx: &crate::Context, id: Id, layer: crate::LayerId, origin: Pos2, fresh: bool) -> f32 {
    let now = ctx.input(|i| i.time);
    let at = id.with("tv_drop_at");
    if fresh {
        ctx.data_mut(|d| {
            d.insert_temp(at, (now, origin));
            d.remove::<f64>(id.with("tv_drop_closing"));
            d.remove::<(f64, Vec<crate::epaint::ClippedShape>)>(id.with("tv_drop_snap"));
        });
        ctx.set_transform_layer(leave_layer(id), TSTransform::IDENTITY);
    }
    let (start, origin): (f64, Pos2) = ctx.data(|d| d.get_temp(at)).unwrap_or((now - 10.0, origin));
    let t = ((now - start) as f32 / DROP_OPEN).clamp(0.0, 1.0);
    let e = crate::emath::easing::cubic_out(t);
    if t < 1.0 {
        ctx.set_transform_layer(layer, drop_transform(origin, DROP_FROM + (1.0 - DROP_FROM) * e));
        ctx.request_repaint();
    } else {
        ctx.set_transform_layer(layer, TSTransform::IDENTITY);
    }
    e
}

/// 팝업을 그린 뒤에 부른다. 자라는 동안 옅게 하고, 닫힐 때 되돌려 쓸 사본을 남긴다.
pub fn droplet_after(ctx: &crate::Context, id: Id, layer: crate::LayerId, e: f32) {
    let now = ctx.input(|i| i.time);
    let quiet: Option<u64> = ctx.data(|d| d.get_temp(Id::unique("tv_quiet_closing")));
    let frozen = quiet.is_some_and(|pass| ctx.cumulative_pass_nr() <= pass + 2);
    let copy = ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let copy: Vec<_> = list.all_entries().cloned().collect();
        if e < 1.0 {
            list.fade((e * 1.6).min(1.0), vec2(0.0, 0.0));
        }
        copy
    });
    // 옮겨 간 직후에는 앞 사본을 지킨다. 닫힘이 시작될 때 너무 오래된 사본으로 보지 않게 시각만 새로 한다
    ctx.data_mut(|d| {
        let key = id.with("tv_drop_snap");
        if frozen && let Some((_, old)) = d.get_temp::<(f64, Vec<crate::epaint::ClippedShape>)>(key) {
            d.insert_temp(key, (now, old));
        } else {
            d.insert_temp(key, (now, copy));
        }
    });
}

/// 우클릭 목록을 다른 자리에 다시 열었다. 이번과 다음 화면에서는 팝업의 사본을 새로 뜨지 않는다.
/// 딸린 서브 메뉴가 새 자리로 따라간 모습이 아니라, 옮기기 전 자리의 모습으로 접히며 사라진다
pub fn quiet_closing(ctx: &crate::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("tv_quiet_closing"), pass));
}

/// [tv patch] 닫히며 접히는 사본을 그리는 층. 열린 팝업(Foreground)과 같은 무리에 두면, 목록 밖의 창이나
/// 배경막을 눌러 닫는 순간 그 창이 맨 위로 올라와 사본을 덮어 깜빡인다. 그래서 창들보다 한 단계 위에 둔다
fn leave_layer(id: Id) -> crate::LayerId {
    crate::LayerId::new(crate::Order::Tooltip, id.with("tv_leave"))
}

/// 팝업이 닫힌 프레임마다 부른다. 직전에 열려 있었다면 원래 점으로 접히며 사라지는 모습을 그린다.
pub fn droplet_close(ctx: &crate::Context, id: Id) {
    let snap_key = id.with("tv_drop_snap");
    let Some((seen, shapes)) = ctx.data(|d| d.get_temp::<(f64, Vec<crate::epaint::ClippedShape>)>(snap_key)) else {
        return;
    };
    let now = ctx.input(|i| i.time);
    let closing_key = id.with("tv_drop_closing");
    let leave = leave_layer(id);
    let started: f64 = match ctx.data(|d| d.get_temp::<f64>(closing_key)) {
        Some(started) => started,
        // 닫힘이 시작될 때 사본이 너무 오래됐다면 닫힌 지 한참인 팝업이다. 그리지 않는다
        None if now - seen > 0.25 => {
            ctx.data_mut(|d| d.remove::<(f64, Vec<crate::epaint::ClippedShape>)>(snap_key));
            return;
        }
        None => {
            ctx.data_mut(|d| d.insert_temp(closing_key, now));
            now
        }
    };
    let t = ((now - started) as f32 / DROP_CLOSE).clamp(0.0, 1.0);
    if t >= 1.0 {
        ctx.data_mut(|d| {
            d.remove::<(f64, Vec<crate::epaint::ClippedShape>)>(snap_key);
            d.remove::<f64>(closing_key);
        });
        ctx.set_transform_layer(leave, TSTransform::IDENTITY);
        return;
    }
    let origin: Pos2 = ctx.data(|d| d.get_temp::<(f64, Pos2)>(id.with("tv_drop_at"))).map_or(Pos2::ZERO, |(_, o)| o);
    let e = crate::emath::easing::cubic_out(1.0 - t);
    ctx.graphics_mut(|g| {
        let list = g.entry(leave);
        for shape in &shapes {
            list.add(shape.clip_rect, shape.shape.clone());
        }
        list.fade((e * 1.6).min(1.0), vec2(0.0, 0.0));
    });
    ctx.set_transform_layer(leave, drop_transform(origin, DROP_FROM + (1.0 - DROP_FROM) * e));
    ctx.request_repaint();
}
