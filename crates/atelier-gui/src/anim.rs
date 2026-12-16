//! 애니메이션 부품. 모든 움직임은 `tween` 하나로 만든다:
//! 목표 값이 바뀌면 지금 값에서 새 목표까지 0.2초 안팎으로 이어 간다.

use eframe::egui::{self, Color32, Context, Id, Rect, Stroke, vec2};

/// 올림·색 / 나타남 / 이동의 기준 시간
pub const MICRO: f32 = 0.14;
pub const FAST: f32 = 0.18;
pub const MOVE: f32 = 0.28;

fn ease(t: f32) -> f32 {
    egui::emath::easing::cubic_out(t)
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    start: f64,
}

fn progress(now: f64, start: f64, duration: f32) -> f32 {
    ((now - start) as f32 / duration).clamp(0.0, 1.0)
}

/// 끝없이 도는 장식(반짝임, 돌아가는 표시)이 다음 화면을 부르는 방법.
/// 시간 간격 대신 매 프레임 다시 그려, 화면 주사율(60·144Hz…)에 그대로 맞춰 움직인다.
pub fn keep_alive(ctx: &Context) {
    ctx.request_repaint();
}

/// 값이 목표로 부드럽게 따라간다. 중간에 목표가 바뀌어도 지금 값에서 다시 출발해 끊기지 않는다.
pub fn tween(ctx: &Context, id: Id, target: f32, duration: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let stored = ctx.data(|d| d.get_temp::<Tween>(id));
    let mut state = stored.unwrap_or(Tween {
        from: target,
        to: target,
        start: now - 1000.0,
    });
    if stored.is_none() {
        // 처음 부른 값도 저장해야 다음 프레임에서 바뀐 것을 알아본다
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    let value = |s: &Tween| s.from + (s.to - s.from) * ease(progress(now, s.start, duration));
    if (state.to - target).abs() > 1e-4 {
        state = Tween {
            from: value(&state),
            to: target,
            start: now,
        };
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    if progress(now, state.start, duration) < 1.0 {
        ctx.request_repaint();
    }
    value(&state)
}

/// `tween`의 값을 움직임 없이 `value`로 둔다. 다음 목표는 여기서 출발한다
pub fn set(ctx: &Context, id: Id, value: f32) {
    let start = ctx.input(|i| i.time) - 1000.0;
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            Tween {
                from: value,
                to: value,
                start,
            },
        );
    });
}

/// 점 세 개(「⋯」) 단추. 메뉴를 여는 데 쓴다.
/// `glass`면 창 윗줄의 다른 원 단추(이전·다음·닫기)처럼 늘 유리 바탕이 있다.
pub fn dots_button(ui: &mut egui::Ui, id_src: &str, glass: bool) -> egui::Response {
    // 너비를 높이와 같게 해 완전한 원으로 만든다(닫기 단추와 같은 크기)
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), egui::Sense::click());
    let _ = id_src;
    let round = egui::CornerRadius::from(rect.height() / 2.0);
    let lift = egui::tv::begin(ui);
    if glass {
        ui.painter().rect_filled(rect, round, crate::glass::BUTTON);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, round, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    for step in [-6.0, 0.0, 6.0] {
        ui.painter()
            .circle_filled(rect.center() + vec2(step, 0.0), 1.8, color);
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, round);
    }
    response
}

/// 휴지통 아이콘 단추. 점 세 개 단추와 같은 크기와 올림 효과
pub fn trash_button(ui: &mut egui::Ui) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), egui::Sense::click());
    let round = egui::CornerRadius::from(rect.height() / 2.0);
    let lift = egui::tv::begin(ui);
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, round, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = egui::Stroke::new(1.5, color);
    let at = |x: f32, y: f32| rect.center() + vec2(x, y);
    let painter = ui.painter();
    painter.line_segment([at(-6.0, -4.0), at(6.0, -4.0)], stroke);
    painter.line(
        vec![at(-2.5, -4.0), at(-2.5, -6.5), at(2.5, -6.5), at(2.5, -4.0)],
        stroke,
    );
    painter.line(
        vec![at(-4.5, -4.0), at(-3.5, 6.5), at(3.5, 6.5), at(4.5, -4.0)],
        stroke,
    );
    for x in [-1.4, 1.4] {
        painter.line_segment([at(x, -1.0), at(x, 3.5)], stroke);
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, round);
    }
    response
}

/// 점 세 개 단추(`dots_button`)와 같은 높이·같은 빛번짐의 닫기 단추. 너비는 높이와 같아 완전한 원이고,
/// 이전·다음 단추처럼 늘 유리 바탕이 있다. 하트·점 세 개와 한 줄에 같은 높이로 놓인다.
pub fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), egui::Sense::click());
    let round = egui::CornerRadius::from(side / 2.0);
    let lift = egui::tv::begin(ui);
    ui.painter().rect_filled(rect, round, crate::glass::BUTTON);
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let arm = 4.5;
    let stroke = egui::Stroke::new(1.8, color);
    for sign in [-1.0, 1.0] {
        ui.painter().line_segment(
            [
                rect.center() + vec2(-arm, -arm * sign),
                rect.center() + vec2(arm, arm * sign),
            ],
            stroke,
        );
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, round);
    }
    response
}

/// 팝업이 열릴 때 부른다. ppear가 이 순간부터 0에서 1로 올라간다.
pub fn restart_appear(ctx: &Context, id: Id) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, now));
}

/// 팝업이 나타나는 정도(0~1). 열린 뒤 duration초 동안 올라간다.
pub fn appear(ctx: &Context, id: Id, duration: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let start = ctx.data(|d| d.get_temp::<f64>(id)).unwrap_or(now - 1000.0);
    let p = progress(now, start, duration);
    if p < 1.0 {
        ctx.request_repaint();
    }
    ease(p)
}

/// 글자들이 왼쪽부터 하나씩 아래에서 올라오며 나타난다. `shown`이 꺼지면 빠르게 한꺼번에 사라진다.
/// `from`은 첫 글자의 왼쪽 가운데, `room`은 쓸 수 있는 너비다.
pub fn rising_letters(
    ui: &mut egui::Ui,
    salt: &str,
    text: &str,
    from: egui::Pos2,
    room: f32,
    shown: bool,
) {
    let id = ui.make_persistent_id(salt);
    let q = tween(
        ui.ctx(),
        id,
        if shown { 1.0 } else { 0.0 },
        if shown { 0.55 } else { 0.12 },
    );
    if q <= 0.001 || room < 8.0 {
        return;
    }
    let font = egui::FontId::proportional(13.0);
    let color = ui.visuals().weak_text_color();
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font.clone(), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let galley = ui.painter().layout_job(job);
    let Some(row) = galley.rows.first() else {
        return;
    };
    if q >= 0.999 {
        ui.painter()
            .galley(from - vec2(0.0, galley.size().y / 2.0), galley, color);
        return;
    }
    let count = row.glyphs.len().max(1) as f32;
    // 뒤 글자일수록 늦게 시작해, 파도처럼 왼쪽에서 오른쪽으로 번진다
    const WAVE: f32 = 1.4;
    for (index, glyph) in row.glyphs.iter().enumerate() {
        let a = (q * (1.0 + WAVE) - index as f32 / count * WAVE).clamp(0.0, 1.0);
        if a <= 0.0 {
            continue;
        }
        let a = ease(a);
        ui.painter().text(
            from + vec2(glyph.pos.x, (1.0 - a) * 7.0),
            egui::Align2::LEFT_CENTER,
            glyph.chr,
            font.clone(),
            color.gamma_multiply(a),
        );
    }
}

/// 아래로 펼쳐지고 위로 접히는 자리. 접힌 뒤에는 아무것도 차지하지 않는다.
pub fn unfold(ui: &mut egui::Ui, salt: &str, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    unfold_peek(ui, salt, open, 0.0, add, |_, _, _| {});
}

/// `unfold`와 같되, 접힌 칸에도 `closed` 높이의 한 줄이 남는다. 칸 전체가 한 번에 자리를 잡고
/// 높이가 `full*p + closed*(1-p)`로 이어져, 줄이 생기고 사라지는 순간 아래가 튀지 않는다.
/// `peek(ui, 칸, 접힌 정도)`는 그 한 줄을 그린다(접힌 정도는 0이 펼침, 1이 접힘).
pub fn unfold_peek(
    ui: &mut egui::Ui,
    salt: &str,
    open: bool,
    closed: f32,
    add: impl FnOnce(&mut egui::Ui),
    peek: impl FnOnce(&egui::Ui, Rect, f32),
) {
    let id = ui.make_persistent_id(salt);
    let p = flag(ui.ctx(), id, open, MOVE);
    let full: f32 = ui.data(|d| d.get_temp(id.with("height"))).unwrap_or(0.0);
    let resting = p <= 0.001;
    if resting && closed <= 0.0 {
        // 한 번도 그려 본 적 없는 칸이 펼쳐지려 하면 높이를 미리 재 둔다. 모르는 채로 시작하면 몇 프레임 뒤에
        // 높이를 알게 되는 순간 칸이 한 번에 튀어나온다. 그리지 않고 자리도 잡지 않는다
        if open && full <= 0.0 {
            probe(ui, salt, id, add);
        }
        return;
    }
    if resting && open && full <= 0.0 {
        probe(ui, salt, id, add);
        // 높이를 알게 된 다음 프레임부터 자란다. 이번에는 한 줄만 남겨 둔다
        let (slot, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), closed), egui::Sense::hover());
        peek(ui, slot, 1.0);
        return;
    }
    // 한 줄이 남는 칸은 앞 간격이 늘 그대로여야 한다. 없어지는 칸은 앞 간격(머리줄과 이 칸 사이)도 함께
    // 자라고 줄어야 끝에서 튀지 않는다. 뒤 간격은 블록을 감싼 범위가 삼켜서 줄여도 소용없다
    if closed <= 0.0 {
        ui.add_space(-ui.spacing().item_spacing.y * (1.0 - p));
    }
    let height = full * p + closed * (1.0 - p);
    let (slot, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    if closed > 0.0 {
        peek(ui, slot, 1.0 - p);
    }
    if resting {
        return;
    }
    let area = Rect::from_min_size(slot.min, vec2(slot.width(), f32::INFINITY));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt(salt));
    // 아래 여유는 마지막 줄에 두르는 경고 테두리 몫이다
    child.set_clip_rect(slot.expand2(vec2(8.0, 3.0 * p)).intersect(ui.clip_rect()));
    // 높이가 줄어드는 동안 맨 위 한두 줄만 남은 띠가 비쳐 끝에서 사라질 때 덜컥해 보인다. 높이보다 빨리 흐려진다
    child.multiply_opacity(p * p * p);
    let focused = ui.ctx().memory(|m| m.focused());
    add(&mut child);
    if !open {
        // 접히는 칸은 건드릴 수 없게만 한다. 비활성(disable)으로 만들면 첫 프레임에 입력 상자의 모양이
        // 한꺼번에 바뀌어 덜컥으로 보이므로, 위를 덮는 영역으로 입력만 막는다
        ui.interact(slot, id.with("block_input"), egui::Sense::click_and_drag());
        if let Some(focus) = focused
            && ui
                .ctx()
                .read_response(focus)
                .is_some_and(|r| slot.intersects(r.rect))
        {
            ui.ctx().memory_mut(|m| m.surrender_focus(focus));
        }
    }
    let used = child.min_rect().height();
    if (used - full).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(id.with("height"), used));
}

/// 그리지도 자리를 잡지도 않고 칸의 높이만 재서 적어 둔다.
fn probe(ui: &mut egui::Ui, salt: &str, id: Id, add: impl FnOnce(&mut egui::Ui)) {
    let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), f32::INFINITY));
    let mut probe = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .id_salt(salt)
            .invisible(),
    );
    add(&mut probe);
    let used = probe.min_rect().height();
    ui.data_mut(|d| d.insert_temp(id.with("height"), used));
    ui.ctx().request_repaint();
}

pub fn flag(ctx: &Context, id: Id, on: bool, duration: f32) -> f32 {
    tween(ctx, id, if on { 1.0 } else { 0.0 }, duration)
}

/// 서로 이어 붙은 칸(고른 테이크와 큰 그림 칸)이 함께 쓰는 배경색.
pub fn connected_fill(ui: &egui::Ui) -> Color32 {
    crate::look::palette(ui).card
}

/// 고른 테이크 줄의 자리. 큰 그림 칸과 잇는 데 쓴다.
pub fn selected_take_id() -> Id {
    Id::unique("selected_take_row")
}

/// 네 갈래 반짝임
fn sparkle(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let stroke = egui::Stroke::new((size * 0.28).max(0.6), color);
    painter.line_segment(
        [
            center - egui::vec2(size, 0.0),
            center + egui::vec2(size, 0.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center - egui::vec2(0.0, size),
            center + egui::vec2(0.0, size),
        ],
        stroke,
    );
    painter.circle_filled(center, size * 0.24, color);
}

/// 그림 가운데의 마법 지팡이 단추. 지팡이 끝이 반짝이고 바로 아래에 이름이 붙는다.
pub fn wand_button(ui: &mut egui::Ui, center: egui::Pos2, name: &str, enabled: bool) -> bool {
    let disc = egui::Rect::from_center_size(center, egui::vec2(84.0, 84.0));
    let galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        egui::FontId::proportional(15.0),
        Color32::WHITE,
    );
    let pill = egui::Rect::from_center_size(
        center + egui::vec2(0.0, 60.0),
        galley.size() + egui::vec2(18.0, 8.0),
    );
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let id = ui.scope_id().with("wand");
    let response = ui.interact(disc.union(pill), id, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    let hot = tween(
        ui.ctx(),
        id.with("hot"),
        if enabled && response.hovered() {
            1.0
        } else {
            0.0
        },
        FAST,
    );
    let strength = if enabled { 1.0 } else { 0.4 };
    let lift = egui::tv::begin(ui);
    let painter = ui.painter();
    let round = 40.0 + hot * 3.0;
    painter.rect_filled(
        Rect::from_center_size(center, vec2(round, round) * 2.0),
        round,
        crate::glass::DARK,
    );
    painter.rect_filled(pill, crate::theme::radius(), crate::glass::DARK);
    painter.galley(
        pill.center() - galley.size() / 2.0,
        galley,
        Color32::WHITE.gamma_multiply(strength),
    );
    let white = Color32::WHITE.gamma_multiply(strength);
    let gold = Color32::from_rgb(255, 214, 90).gamma_multiply(strength);
    let tip = center + egui::vec2(8.0, -8.0);
    painter.line_segment(
        [center + egui::vec2(-18.0, 18.0), tip],
        egui::Stroke::new(5.0, white),
    );
    painter.line_segment(
        [tip - egui::vec2(6.0, -6.0), tip],
        egui::Stroke::new(5.0, gold),
    );
    let time = ui.input(|i| i.time) as f32;
    for (index, (offset, size)) in [
        (egui::vec2(9.0, -10.0), 8.0),
        (egui::vec2(-9.0, -13.0), 5.5),
        (egui::vec2(14.0, 7.0), 5.0),
    ]
    .into_iter()
    .enumerate()
    {
        let pulse = if enabled {
            0.5 + 0.5 * (time * 4.2 + index as f32 * 2.1).sin()
        } else {
            0.6
        };
        sparkle(
            ui.painter(),
            tip + offset,
            size * (0.35 + 0.65 * pulse),
            gold.gamma_multiply(0.35 + 0.65 * pulse),
        );
    }
    if let Some(lift) = lift {
        egui::tv::end_flat(ui, lift, &response);
    }
    if enabled {
        keep_alive(ui.ctx());
        return response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }
    false
}

/// 배경 위에서 읽히는 글자색(밝기로 검정·흰색 중 고름).
pub fn readable_on(background: Color32) -> Color32 {
    let luma = 0.299 * f32::from(background.r())
        + 0.587 * f32::from(background.g())
        + 0.114 * f32::from(background.b());
    if luma > 150.0 {
        Color32::from_rgb(20, 22, 28)
    } else {
        Color32::WHITE
    }
}

// ───────────── 화면 전환: 옆으로 밀려 나가고 들어온다 ─────────────

#[derive(Default)]
pub struct Slide {
    prev: usize,
    cur: usize,
    start: f64,
    ready: bool,
    /// 화면이 바뀐 프레임(무거운 첫 그리기). 시간은 그다음 프레임부터 센다
    changed: Option<u64>,
}

const SLIDE_TIME: f32 = 0.34;

/// 탭 전환용 곡선. 처음과 끝이 부드럽게 붙는다(끝이 뚝 멈추지 않는다).
fn glide(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    // 5차 smootherstep: 속도와 가속도가 양 끝에서 0
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

impl Slide {
    pub fn moving(&self, now: f64) -> bool {
        self.changed.is_some() || progress(now, self.start, SLIDE_TIME) < 1.0
    }

    /// `index`가 바뀌면 이전 쪽은 밀려 나가고 새 쪽이 들어온다. 움직이지 않을 때는 한 쪽만 그린다.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        index: usize,
        mut content: impl FnMut(&mut egui::Ui, usize),
    ) {
        let now = ui.ctx().input(|i| i.time);
        if !self.ready {
            (self.prev, self.cur, self.start, self.ready) = (index, index, now - 1000.0, true);
        } else if index != self.cur {
            (self.prev, self.cur, self.start) = (self.cur, index, now);
            self.changed = Some(ui.ctx().cumulative_frame_nr());
        }
        // 바뀐 프레임은 새 화면을 처음 짜느라 오래 걸린다. 그 시간이 움직임을 잡아먹지 않게 다음 프레임부터 센다
        if let Some(frame) = self.changed {
            if ui.ctx().cumulative_frame_nr() > frame {
                self.start = now;
                self.changed = None;
            } else {
                self.start = now;
            }
        }
        let t = progress(now, self.start, SLIDE_TIME);
        let e = glide(t);
        let direction = if self.cur > self.prev { 1.0 } else { -1.0 };
        let width = rect.width();
        let clip = rect.intersect(ui.clip_rect());
        let mut draw = |ui: &mut egui::Ui, page: usize, offset: f32| {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.translate(vec2(offset, 0.0)))
                    .id_salt(("slide", page)),
            );
            child.set_clip_rect(clip);
            content(&mut child, page);
        };
        if t < 1.0 {
            ui.ctx().request_repaint();
            draw(ui, self.prev, -direction * width * e);
            // 두 번 누르면 둘째 클릭이 밀려 나가는 쪽의 엉뚱한 것을 누르지 않게 가린다
            let leaving = rect
                .translate(vec2(-direction * width * e, 0.0))
                .intersect(clip);
            ui.interact(
                leaving,
                ui.scope_id().with("leaving"),
                egui::Sense::click_and_drag(),
            );
            draw(ui, self.cur, direction * width * (1.0 - e));
        } else {
            draw(ui, self.cur, 0.0);
            // 움직이는 동안 자식을 둘 쓰므로, 멈춘 뒤에도 자동 번호를 같은 수만큼 써서 번호가 바뀌지 않게 한다
            ui.skip_ahead_auto_ids(1);
        }
    }
}

// ───────────── 위쪽 탭: 고른 탭의 배경이 다음 탭으로 미끄러진다 ─────────────

/// 탭 줄. `begin` → 탭마다 `tab` → `finish` 순으로 부른다. 배경은 탭 글자 뒤에 깔린다.
pub struct Tabs {
    id: Id,
    slot: egui::layers::ShapeIdx,
    /// 지난 프레임에 그린 배경(묶음의 첫 탭 모서리 기준). 글자색을 정하는 데 쓴다
    shown: Option<Rect>,
    active: Option<Rect>,
    /// 고른 칸이 몇째인지와 지금까지 놓은 칸 수
    chosen: u64,
    count: u64,
    /// 칸 하나의 높이. 홈의 곡률은 묶음 전체가 아니라 이것을 따른다
    row: f32,
    /// 묶음의 첫 탭 모서리. 배경은 이것을 기준으로 움직여, 스크롤·화면 전환으로 묶음 전체가 옮겨 가도 뒤처지지 않는다
    origin: Option<egui::Pos2>,
    /// 위쪽 탭 줄처럼 밑줄로 표시한다(아니면 배경을 채운다)
    underline: bool,
    /// 그림 줄처럼 고른 칸 둘레에 테두리를 둘러 표시한다
    ring: bool,
    /// 유리 캡슐 안의 탭: 강조색 대신 밝은 알약
    neutral: bool,
    /// 칸들을 두르는 홈을 그린다(유리 캡슐 안에서는 그리지 않는다)
    grooved: bool,
    /// 이어진 선택의 홈: 자리와 칸들을 합친 범위
    groove: egui::layers::ShapeIdx,
    bounds: Rect,
    /// 밑줄을 칸 아래로 더 내리는 거리. 바로 아래 분리선에 붙인다
    lower: f32,
    /// 마지막으로 놓은 탭의 반응. 칸마다 툴팁을 붙일 때 쓴다
    last: Option<egui::Response>,
    /// 그림 줄의 묶음(테이크)을 가르는 열쇠. 바뀌면 테두리는 첫 그림에서 고른 그림까지 이동한다
    scope: u64,
    /// 묶음의 첫 칸 자리(묶음 안 상대 좌표)
    first: Option<Rect>,
    /// 고른 칸의 알약이 제자리에 멈춰 있어 그 칸 안에서 그렸다(그래서 다른 칸과 같은 효과를 받는다)
    pill_in_tab: bool,
    /// 고른 칸의 반응 id. 미끄러지는 알약이 그 칸의 올림 크기를 함께 따른다
    active_id: Option<Id>,
    /// 고른 칸의 글자를 굵게 한다(메인 알약). 알약이 걸친 만큼 보통 글자와 겹쳐 바뀐다
    weighted: bool,
}

/// 고른 칸(`key`)이 바뀔 때만 앞 자리에서 새 자리로 미끄러진다. 같은 칸이면 칸의 너비가 변해도
/// 늦지 않고 바로 따라간다.
#[derive(Clone, Copy)]
struct Slid {
    key: u64,
    from: Rect,
    shown: Rect,
    start: f64,
    /// 향하는 자리
    target: Rect,
}

impl Slid {
    fn shown_target(&self) -> Rect {
        self.target
    }
}

pub fn rect_of(ctx: &Context, id: Id, key: u64, target: Rect) -> Rect {
    let now = ctx.input(|i| i.time);
    let mut state = ctx.data(|d| d.get_temp::<Slid>(id)).unwrap_or(Slid {
        key,
        from: target,
        shown: target,
        start: now - 1000.0,
        target,
    });
    if state.key != key {
        state = Slid {
            key,
            from: state.shown,
            shown: state.shown,
            start: now,
            target,
        };
    }
    state.target = target;
    let t = progress(now, state.start, MOVE);
    if t < 1.0 {
        ctx.request_repaint();
    }
    state.shown = state.from.lerp_towards(&target, ease(t));
    ctx.data_mut(|d| d.insert_temp(id, state));
    state.shown
}

/// 알약이 도착한 뒤 부풀었다 돌아오는 시간
const SETTLE: f32 = 0.42;
/// 옮겨 가는 한가운데에서 진행 방향으로 늘어나는 비율과 가로로 줄어드는 비율
const STRETCH: f32 = 0.35;
const THIN: f32 = 0.32;
/// 도착 반동의 가장 큰 부풂
const BOUNCE: f32 = 0.2;

/// 고른 줄을 따라 미끄러지는 알약의 지금 자리. 분할 선택과 같은 움직임(옮기는 동안 늘어나며 가늘어지고,
/// 도착하면 한 번 부풀었다 돌아온다). `key`가 바뀔 때만 옮겨 가고, 같으면 자리를 바로 따른다
pub fn sliding_pill(ctx: &Context, id: Id, key: u64, target: Rect) -> Rect {
    let shown = rect_of(ctx, id, key, target);
    let stretch = pill_motion(ctx, id, target.height());
    Rect::from_center_size(shown.center(), shown.size() * stretch)
}

/// 알약이 옮겨 가거나 도착 반동 중인지
fn pill_moving(ctx: &Context, id: Id) -> bool {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<Slid>(id))
        .is_some_and(|s| ((now - s.start) as f32) < MOVE + SETTLE && s.from != s.shown_target())
}

/// 지금 알약의 가로·세로 배율. 옮긴 거리가 알약 하나보다 짧으면 그만큼 약하게 한다
fn pill_motion(ctx: &Context, id: Id, row: f32) -> egui::Vec2 {
    let now = ctx.input(|i| i.time);
    let Some(state) = ctx.data(|d| d.get_temp::<Slid>(id)) else {
        return egui::Vec2::splat(1.0);
    };
    let travel = state.shown_target().center() - state.from.center();
    let along = travel.x.abs() >= travel.y.abs();
    let reach = if along {
        state.from.width().max(1.0)
    } else {
        row.max(1.0)
    };
    let k = (travel.length() / reach).min(1.0);
    if k <= 0.0 {
        return egui::Vec2::splat(1.0);
    }
    let elapsed = (now - state.start) as f32;
    if elapsed < MOVE {
        ctx.request_repaint();
        // 늘어남은 빠르기를 따른다. 위치가 처음에 빨리 가므로(`ease`) 3분의 1 지점에서 가장 길고,
        // 도착할 때는 기울기 없이 0이 되어 반동과 이어진다(다 와서 제자리에서 늘어나 보이지 않게)
        let t = elapsed / MOVE;
        let bend = 6.75 * t * (1.0 - t) * (1.0 - t) * k;
        let (long, thin) = (1.0 + STRETCH * bend, 1.0 - THIN * bend);
        return if along {
            egui::vec2(long, thin)
        } else {
            egui::vec2(thin, long)
        };
    }
    let settle = (elapsed - MOVE) / SETTLE;
    if settle >= 1.0 {
        return egui::Vec2::splat(1.0);
    }
    ctx.request_repaint();
    // 0에서 시작해 부풀고, 살짝 작아졌다가 제 크기로 잦아든다. 끝에서 정확히 0이 되어 튀지 않는다
    let bump = BOUNCE
        * k
        * (-3.5 * settle).exp()
        * (std::f32::consts::TAU * settle).sin()
        * (1.0 - settle);
    egui::Vec2::splat(1.0 + bump)
}

impl Tabs {
    pub fn begin(ui: &mut egui::Ui, id_src: &str) -> Tabs {
        let id = ui.make_persistent_id(("tabs", id_src));
        let shown = ui.ctx().data(|d| d.get_temp::<Rect>(id));
        let groove = ui.painter().add(egui::Shape::Noop);
        Tabs {
            grooved: true,
            groove,
            bounds: Rect::NOTHING,
            id,
            slot: ui.painter().add(egui::Shape::Noop),
            shown,
            active: None,
            chosen: 0,
            count: 0,
            row: 0.0,
            origin: None,
            underline: false,
            ring: false,
            neutral: false,
            lower: 0.0,
            last: None,
            scope: 0,
            first: None,
            pill_in_tab: false,
            active_id: None,
            weighted: false,
        }
    }

    /// 칸들을 두른 홈 없이, 바탕 판 위에 바로 놓는다
    pub fn bare(mut self) -> Tabs {
        self.grooved = false;
        self
    }

    pub fn begin_capsule(ui: &mut egui::Ui, id_src: &str) -> Tabs {
        Tabs {
            neutral: true,
            ..Tabs::begin(ui, id_src)
        }
    }

    /// 고른 칸의 글자를 굵게 하는 묶음으로 만든다
    pub fn weighted(mut self) -> Tabs {
        self.weighted = true;
        self
    }

    /// 칸 너비를 잡는 글꼴. 굵어지는 묶음은 굵은 글 기준이라 고른 칸이 바뀌어도 너비가 그대로다
    pub fn width_font(&self, ui: &egui::Ui) -> egui::FontId {
        let font = egui::TextStyle::Button.resolve(ui.style());
        if self.weighted {
            crate::look::bold(font.size)
        } else {
            font
        }
    }

    /// 고른 칸의 자리를 직접 알린다. 아래에서 올라오는 탭은 올라오는 중의 자리가 아니라 다 올라온 자리로
    /// 밑줄을 보내야, 밑줄이 사라지지 않고 옆으로 옮겨 간다.
    pub fn aim(&mut self, rect: Rect) {
        // 올라오는 탭은 번호와 따로 구별해야 다른 탭에서 옮겨 올 때 미끄러진다
        self.chosen = u64::MAX;
        let origin = *self.origin.get_or_insert(rect.min);
        self.active = Some(rect.translate(-origin.to_vec2()));
    }

    /// 마지막으로 놓은 탭의 반응
    pub fn last(&self) -> Option<egui::Response> {
        self.last.clone()
    }

    /// 탭 하나. 눌렀으면 true.
    pub fn tab(&mut self, ui: &mut egui::Ui, active: bool, text: &str) -> bool {
        self.tab_min(ui, active, text, 0.0)
    }

    /// 너비를 `min_width` 이상으로 하는 탭. 입력 열을 나눠 채울 때 쓴다.
    pub fn tab_min(&mut self, ui: &mut egui::Ui, active: bool, text: &str, min_width: f32) -> bool {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let normal = ui.visuals().widgets.inactive.text_color();
        // 색을 정하지 않고 배치해야 그릴 때 고른 색이 적용된다
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
        let heavy = self.weighted.then(|| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), self.width_font(ui), Color32::PLACEHOLDER)
        });
        let width = heavy.as_ref().map_or(galley.size().x, |g| g.size().x);
        let padding = ui.spacing().button_padding;
        let size = vec2(
            (width + padding.x * 2.0).max(min_width),
            ui.spacing().interact_size.y,
        );
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        self.bounds = self.bounds.union(rect);
        let origin = *self.origin.get_or_insert(rect.min);
        if active {
            self.active = Some(rect.translate(-origin.to_vec2()));
            self.chosen = self.count;
        }
        self.count += 1;
        self.row = rect.height();
        let lift = egui::tv::begin(ui);
        // 고른 칸의 알약이 이 칸에 멈춰 있으면 여기서 그린다. 미끄러지고 반동하는 동안, 그리고 그 뒤
        // 가리킨 채 커져 있는 동안에는 묶음 뒤의 한 장으로 그린다(도중에 바꾸면 그림자·떠오름이 갑자기 붙어 떨린다)
        if active {
            self.active_id = Some(response.id);
        }
        let resting = active
            && !self.ring
            && !self.underline
            && !pill_moving(ui.ctx(), self.id.with("slid"))
            && (egui::tv::scale_of(ui.ctx(), response.id) - 1.0).abs() < 1e-3
            && !response.hovered()
            // 올림 빛이 아직 사그라드는 중에 넘기면 남은 빛·그림자가 한 번에 붙어 번쩍인다
            && egui::tv::quiet(ui.ctx(), &response)
            && self.shown.is_some_and(|pill| {
                let here = rect.translate(-origin.to_vec2());
                (pill.min - here.min).length() < 0.5 && (pill.max - here.max).length() < 0.5
            });
        if resting {
            ui.painter().rect_filled(
                rect,
                crate::look::pill_radius(rect.height()),
                self.pill_fill(ui),
            );
            self.pill_in_tab = true;
        }
        // 올린 칸의 바탕은 벗어나면 가운데로 작아지며 사라진다
        let hover = flag(
            ui.ctx(),
            response.id.with("hover_bg"),
            response.hovered() && !active,
            FAST,
        );
        // 고른 칸에는 그리지 않는다. 올려 둔 채 누르면 사라지는 회색 바탕이 도착하는 알약 위에 겹쳐 번쩍인다
        if hover > 0.01 && !active {
            let shown = Rect::from_center_size(rect.center(), rect.size() * (0.6 + 0.4 * hover));
            ui.painter().rect_filled(
                shown,
                crate::look::pill_radius(shown.height()),
                ui.visuals()
                    .widgets
                    .hovered
                    .weak_bg_fill
                    .gamma_multiply(hover),
            );
        }
        // 배경이 이 탭에 걸친 만큼 글자색이 바뀐다: 짙은 파랑 위에서는 흰 글자
        // 세로로 놓인 탭은 너비만 겹치므로 높이도 겹치는지 본다
        let cover = self.shown.map_or(if active { 1.0 } else { 0.0 }, |pill| {
            let shared = pill.translate(origin.to_vec2()).intersect(rect);
            if shared.height() > rect.height() / 2.0 {
                shared.width().max(0.0) / rect.width()
            } else {
                0.0
            }
        });
        let marked = if self.underline || self.neutral {
            ui.visuals().strong_text_color()
        } else {
            readable_on(crate::theme::accent())
        };
        let color = normal.lerp_to_gamma(marked, cover.clamp(0.0, 1.0));
        let place = |galley: &egui::Galley| rect.center() - galley.size() / 2.0;
        match heavy {
            Some(heavy) => {
                // 가운데에서 둘 다 옅어져 글자가 흐려지지 않게 곡선으로 섞는다
                let part = cover.clamp(0.0, 1.0);
                if part < 1.0 {
                    let color = color.gamma_multiply(1.0 - part * part);
                    ui.painter().galley(place(&galley), galley, color);
                }
                if part > 0.0 {
                    let color = color.gamma_multiply(1.0 - (1.0 - part) * (1.0 - part));
                    ui.painter().galley(place(&heavy), heavy, color);
                }
            }
            None => ui.painter().galley(place(&galley), galley, color),
        }
        // 글자까지 그린 뒤에 불러야 글자도 배경과 함께 커진다
        if let Some(lift) = lift {
            if active && !resting {
                // 고른 탭의 알약은 탭들보다 먼저 그려져 있어서, 그림자를 입히면 알약 위를 어둡게 덮는다
                // (알약이 회색으로 번지고 오른쪽 아래에 그림자 조각이 보인다). 크기 변화만 준다
                egui::tv::end_flat(ui, lift, &response);
            } else {
                egui::tv::end(
                    ui,
                    lift,
                    &response,
                    crate::look::pill_radius(rect.height()).into(),
                );
            }
        }
        let clicked = response.clicked();
        self.last = Some(response);
        clicked
    }

    pub fn finish(self, ui: &mut egui::Ui) {
        if self.grooved
            && !self.ring
            && !self.underline
            && !self.neutral
            && self.bounds.is_positive()
        {
            let around = self.bounds.expand(2.0);
            let fill = crate::glass::BUTTON;
            ui.painter().set(
                self.groove,
                egui::Shape::rect_filled(around, crate::look::pill_radius(self.row) + 2.0, fill),
            );
        }
        let (Some(target), Some(origin)) = (self.active, self.origin) else {
            ui.painter().set(self.slot, egui::Shape::Noop);
            // 고른 칸이 없으면(뷰어를 휠로 확대) 지난 배경 자리를 잊어, 배경 없이 흰 글자가 남지 않게 한다
            ui.ctx().data_mut(|d| d.remove::<Rect>(self.id));
            return;
        };
        // 묶음 안의 상대 자리로 움직인다
        // `aim`으로 알린 묶음은 자리 자체가 열쇠다
        let key = if self.count == 0 {
            target.min.x.to_bits() as u64
        } else {
            self.chosen
        };
        let slid = self.id.with("slid");
        if self.ring {
            // 줄이 바뀌면(다른 테이크) 앞 자리에서 따라오지 않고 첫 그림에서 시작해 고른 그림까지 간다.
            // 화면에 없던 동안 바뀐 것은 이동하지 않고 그 자리에 놓는다
            let seen = self.id.with("slid_scope");
            let now = ui.input(|i| i.time);
            let pass = ui.ctx().cumulative_pass_nr();
            let last: Option<(u64, u64)> = ui.ctx().data(|d| d.get_temp(seen));
            ui.ctx()
                .data_mut(|d| d.insert_temp(seen, (self.scope, pass)));
            let visible = last.is_some_and(|(_, at)| pass <= at + 2);
            let changed = last.is_none_or(|(scope, _)| scope != self.scope);
            if changed {
                let from = if visible {
                    self.first.unwrap_or(target)
                } else {
                    target
                };
                let start = if visible { now } else { now - 1000.0 };
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        slid,
                        Slid {
                            key,
                            from,
                            shown: from,
                            start,
                            target,
                        },
                    )
                });
            }
        }
        let pill = rect_of(ui.ctx(), slid, key, target);
        ui.ctx().data_mut(|d| d.insert_temp(self.id, pill));
        let pill = pill.translate(origin.to_vec2());
        let shape = if self.ring {
            // 그림의 모서리(작은 그림은 곡률이 줄어든다)와 같은 중심의 곡선으로 두른다. 곡률이 커도 그림과 겹치지 않는다
            // 테이크가 바뀌면(scope) 자리 열쇠가 새로워져 테두리는 미끄러지지 않고 바로 놓인다(컷)
            let picture_corner = crate::theme::radius().min(pill.width().min(pill.height()) / 4.0);
            egui::Shape::rect_stroke(
                pill.expand(2.5),
                picture_corner + 2.5,
                Stroke::new(2.0, crate::theme::accent()),
                egui::StrokeKind::Outside,
            )
        } else if self.underline {
            let bottom = pill.max.y + self.lower;
            // 강조색을 글자색 쪽으로 당겨 밝은 화면에서는 더 짙게, 어두운 화면에서는 더 또렷하게
            let color =
                crate::theme::accent().lerp_to_gamma(ui.visuals().strong_text_color(), 0.25);
            egui::Shape::rect_filled(
                Rect::from_min_max(
                    egui::pos2(pill.min.x + 4.0, bottom - 3.5),
                    egui::pos2(pill.max.x - 4.0, bottom),
                ),
                1.0,
                color,
            )
        } else {
            // 옮겨 가는 동안 진행 방향으로 늘어나며 가늘어지고, 도착하면 한 번 부풀었다 돌아온다.
            // 고른 칸을 가리켜 커진 만큼도 함께 커진다(그 칸의 글자와 같은 크기)
            let stretch = pill_motion(ui.ctx(), slid, self.row);
            let grown = self
                .active_id
                .map_or(1.0, |id| egui::tv::scale_of(ui.ctx(), id));
            let size = pill.size() * stretch * grown;
            let shown = Rect::from_center_size(pill.center(), size);
            egui::Shape::rect_filled(
                shown,
                crate::look::pill_radius(shown.height()),
                self.pill_fill(ui),
            )
        };
        let shape = if self.pill_in_tab {
            egui::Shape::Noop
        } else {
            shape
        };
        ui.painter().set(self.slot, shape);
    }

    /// 고른 칸 알약의 색
    fn pill_fill(&self, ui: &egui::Ui) -> Color32 {
        if !self.neutral {
            crate::theme::accent()
        } else if ui.visuals().dark_mode {
            Color32::from_gray(99)
        } else {
            Color32::WHITE
        }
    }
}

/// 글이 길어지면 높이가 부드럽게 늘어나는 여러 줄 입력 칸. 최소 `rows`줄.
pub fn growing_text(
    ui: &mut egui::Ui,
    id_src: &str,
    text: &mut String,
    rows: usize,
) -> egui::Response {
    growing_text_hint(ui, id_src, text, rows, "")
}

/// `growing_text`에 빈 칸일 때 흐리게 보이는 글을 더한 것.
pub fn growing_text_hint(
    ui: &mut egui::Ui,
    id_src: &str,
    text: &mut String,
    rows: usize,
    hint: &str,
) -> egui::Response {
    let id = ui.make_persistent_id(("grow", id_src));
    let width = ui.available_width();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let margin = crate::look::area_margin();
    let (side, top) = (f32::from(margin.left) * 2.0, f32::from(margin.top) * 2.0);
    let galley = ui.painter().layout(
        text.clone(),
        font,
        Color32::WHITE,
        (width - side - 2.0).max(10.0),
    );
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let target = (galley.size().y + top).max(rows as f32 * line + top);
    let height = tween(ui.ctx(), id, target, 0.18);
    ui.add_sized(
        [width, height],
        crate::look::multiline(text)
            .desired_rows(1)
            .desired_width(width)
            .hint_text(hint),
    )
}

/// 몇 개 중 하나를 고르는 단추들. 고른 것의 배경이 단추 사이를 미끄러진다. 바뀌었으면 true.
/// `id_src`는 같은 화면에서 이 묶음을 구별하는 이름이다.
pub fn choice<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id_src: &str,
    value: &mut T,
    items: &[(T, String)],
) -> bool {
    choice_hinted(ui, id_src, value, items, &[])
}

/// `choice`와 같되 칸마다 툴팁을 붙인다. `hints`는 `items`와 같은 순서다.
pub fn choice_hinted<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id_src: &str,
    value: &mut T,
    items: &[(T, String)],
    hints: &[String],
) -> bool {
    let tabs = Tabs::begin(ui, id_src);
    choose(ui, tabs, value, items, hints)
}

fn choose<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    mut tabs: Tabs,
    value: &mut T,
    items: &[(T, String)],
    hints: &[String],
) -> bool {
    let mut changed = false;
    let start = ui.cursor().min;
    for (index, (item, name)) in items.iter().enumerate() {
        if tabs.tab(ui, *value == *item, name) && *value != *item {
            *value = *item;
            changed = true;
        }
        if let (Some(hint), Some(response)) = (hints.get(index), tabs.last.take()) {
            response.on_hover_ui(|ui| {
                ui.set_max_width(340.0);
                ui.add(egui::Label::new(hint).wrap());
            });
        }
    }
    tabs.finish(ui);
    // 줄을 가리키는 동안에는 좌우 키(A·D)로 바꾼다
    let row = Rect::from_min_max(
        start,
        egui::pos2(ui.cursor().min.x, start.y + ui.spacing().interact_size.y),
    );
    if ui.rect_contains_pointer(row) {
        let at = items
            .iter()
            .position(|(item, _)| *item == *value)
            .unwrap_or(0);
        let next = crate::widgets::moved(at, crate::keys::sideways(ui.ctx()), items.len());
        if next != at {
            *value = items[next].0;
            changed = true;
        }
    }
    changed
}

// ───────────── 체크 박스: 틀은 그대로, 색이 섞이며 체크 표시가 그려진다 ─────────────

/// `ui.checkbox`를 그대로 바꿔 쓸 수 있다. 채움과 테두리가 같은 진행값으로 섞여 끝에서 색이 튀지 않는다.
pub fn checkbox(
    ui: &mut egui::Ui,
    value: &mut bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let galley_text: egui::WidgetText = text.into();
    let side = ui.spacing().icon_width;
    let spacing = ui.spacing().icon_spacing;
    let wrap_width = ui.available_width() - side - spacing;
    let galley = galley_text.into_galley(ui, None, wrap_width, egui::TextStyle::Button);
    let size = vec2(
        side + spacing + galley.size().x,
        galley.size().y.max(ui.spacing().interact_size.y),
    );
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let p = flag(ui.ctx(), response.id.with("check"), *value, FAST);
    if ui.is_rect_visible(rect) {
        let boxed = Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - side / 2.0),
            vec2(side, side),
        );
        let widget = ui.style().interact(&response);
        let border = ui
            .visuals()
            .widgets
            .inactive
            .fg_stroke
            .color
            .gamma_multiply(0.7);
        ui.painter()
            .rect_filled(boxed, 3.0, crate::theme::accent().gamma_multiply(p));
        ui.painter().rect_stroke(
            boxed,
            3.0,
            Stroke::new(1.3, border.lerp_to_gamma(crate::theme::accent(), p)),
            egui::StrokeKind::Inside,
        );
        if p > 0.01 {
            draw_tick(
                ui.painter(),
                boxed,
                p,
                Stroke::new(1.8, Color32::WHITE.gamma_multiply(p)),
            );
        }
        let text_pos = egui::pos2(
            rect.left() + side + spacing,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(text_pos, galley, widget.text_color());
    }
    response
}

// ───────────── 별점: 하나씩 채워지고, 같은 별을 다시 누르면 위로 사라진다 ─────────────

#[derive(Clone, Copy)]
struct StarState {
    prev: u8,
    cur: u8,
    start: f64,
}

/// 별을 한 개씩 차례로 채운다: 앞 별이 튀어 오르기 시작한 뒤 이만큼 있다가 다음 별
const STAR_TIME: f32 = 0.55;
/// 앞 별들이 한 번에 박히는 시간, 마지막 별이 시작하기까지의 틈, 지워지는 시간
const STAR_QUICK: f32 = 0.16;
const STAR_CASCADE: f32 = 0.03;
const STAR_FADE: f32 = 0.12;

/// 별 하나가 채워지는 크기 배율. `t`는 0~1.
/// 빈 별보다 훨씬 큰 별(1.7배)이 내려와 박히고, 두 번 튀어 오른(+18%, +7%) 뒤 1.0에 고정된다.
fn star_drop(t: f32) -> f32 {
    let sine = |u: f32| (std::f32::consts::PI * u.clamp(0.0, 1.0)).sin();
    if t < 0.30 {
        let u = t / 0.30;
        1.7 - 0.7 * u * u
    } else if t < 0.62 {
        1.0 + 0.18 * sine((t - 0.30) / 0.32)
    } else if t < 0.88 {
        1.0 + 0.07 * sine((t - 0.62) / 0.26)
    } else {
        1.0
    }
}

fn star_points(center: egui::Pos2, radius: f32) -> Vec<egui::Pos2> {
    (0..10)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let r = if i % 2 == 0 { radius } else { radius * 0.46 };
            center + vec2(angle.cos(), angle.sin()) * r
        })
        .collect()
}

/// 별 아이콘 `count`개를 채워 그린다. 갤러리 표처럼 값을 보여 주기만 하는 자리용.
/// 한 칸의 너비는 `star_strip_width`가 알려 준다.
pub fn paint_stars(painter: &egui::Painter, rect: Rect, align: egui::Align, count: u8, cell: f32) {
    let width = star_strip_width(count, cell);
    let left = match align {
        egui::Align::Max => rect.right() - width,
        egui::Align::Center => rect.center().x - width / 2.0,
        egui::Align::Min => rect.left(),
    };
    let gold = Color32::from_rgb(240, 180, 50);
    for n in 0..count {
        let center = egui::pos2(left + cell * (f32::from(n) + 0.5), rect.center().y);
        let points = star_points(center, cell * 0.45);
        for i in 0..10 {
            painter.add(egui::Shape::convex_polygon(
                vec![center, points[i], points[(i + 1) % 10]],
                gold,
                Stroke::new(1.0, gold),
            ));
        }
    }
}

pub fn star_strip_width(count: u8, cell: f32) -> f32 {
    f32::from(count) * cell
}

/// `owner`마다 따로 상태를 둔다(테이크를 바꿀 때 별이 움직이지 않게). 누른 값을 돌려준다.
/// 이미 매겨 둔 값과 같은 별을 누르면 0(별점 없앰)을 돌려준다.
/// `cell`은 별 한 칸의 한 변. 좁은 자리에서는 줄인다.
pub fn star_row_sized(
    ui: &mut egui::Ui,
    owner: &str,
    rating: Option<u8>,
    cell: f32,
    tip: impl Fn(u8) -> String,
) -> Option<u8> {
    let radius = cell * 0.375;
    let gold = Color32::from_rgb(240, 180, 50);
    let ctx = ui.ctx().clone();
    let state_id = ui.make_persistent_id(("star_state", owner));
    let now = ctx.input(|i| i.time);
    let want = rating.unwrap_or(0);
    let mut state = ctx
        .data(|d| d.get_temp::<StarState>(state_id))
        .unwrap_or(StarState {
            prev: want,
            cur: want,
            start: now - 1000.0,
        });
    if state.cur != want {
        state = StarState {
            prev: state.cur,
            cur: want,
            start: now,
        };
    }
    ctx.data_mut(|d| d.insert_temp(state_id, state));
    let elapsed = (now - state.start) as f32;
    if elapsed < 0.2 + STAR_TIME + 0.2 {
        ctx.request_repaint();
    }
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for value in 1..=5u8 {
            let (rect, response) = ui.allocate_exact_size(vec2(cell, cell), egui::Sense::click());
            let filled = value <= state.cur;
            let was_filled = value <= state.prev;
            // (크기 배율, 불투명도). 채울 때는 큰 별이 와서 박히고 두 번 튀며 자리 잡는다
            let (scale, alpha) = if filled == was_filled {
                if filled { (1.0, 1.0) } else { (0.0, 0.0) }
            } else {
                if filled {
                    // 한 번에 여러 별이 채워지면 앞 별들은 한 번 박히고, 마지막 별만 크게 튀며 자리 잡는다
                    let fresh = state.cur - state.prev;
                    let position = value - state.prev - 1;
                    if value == state.cur {
                        // 앞 별들이 모두 시작한 직후에 마지막 별이 시작한다. 별이 몇 개든 한 덩어리로 박히는 느낌이다
                        let delay = if fresh > 1 {
                            f32::from(fresh - 2) * STAR_CASCADE + 0.01
                        } else {
                            0.0
                        };
                        let t = ((elapsed - delay) / STAR_TIME).clamp(0.0, 1.0);
                        (star_drop(t), (t / 0.12).min(1.0))
                    } else {
                        let delay = f32::from(position) * STAR_CASCADE;
                        let t = ((elapsed - delay) / STAR_QUICK).clamp(0.0, 1.0);
                        // 큰 별이 한 번에 박힌다(튐 없음)
                        (1.5 - 0.5 * t * t, (t / 0.2).min(1.0))
                    }
                } else {
                    // 지울 때는 위 별부터 빠르게 줄며 흐려진다
                    let position = state.prev - value;
                    let t = ((elapsed - f32::from(position) * 0.025) / STAR_FADE).clamp(0.0, 1.0);
                    (1.0 - 0.4 * t, 1.0 - t)
                }
            };
            let lift = egui::tv::begin(ui);
            let points = star_points(rect.center(), radius);
            let outline = ui.visuals().weak_text_color();
            ui.painter()
                .add(egui::Shape::closed_line(points, Stroke::new(1.3, outline)));
            if alpha > 0.01 {
                let color = gold.gamma_multiply(alpha);
                let points = star_points(rect.center(), radius * scale);
                for i in 0..10 {
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![rect.center(), points[i], points[(i + 1) % 10]],
                        color,
                        Stroke::new(1.0, color),
                    ));
                }
            }
            if let Some(lift) = lift {
                egui::tv::end_flat(ui, lift, &response);
            }
            if response.on_hover_text(tip(value)).clicked() {
                picked = Some(if rating == Some(value) { 0 } else { value });
            }
        }
    });
    picked
}

/// ✓ 표시를 왼쪽부터 `p`(0~1)만큼 그린다. 짧은 획 다음에 긴 획.
pub fn draw_tick(painter: &egui::Painter, rect: Rect, p: f32, stroke: Stroke) {
    let at = |x: f32, y: f32| rect.min + vec2(x * rect.width(), y * rect.height());
    let (a, b, c) = (at(0.22, 0.54), at(0.42, 0.74), at(0.80, 0.30));
    let (first, second) = ((b - a).length(), (c - b).length());
    let drawn = p.clamp(0.0, 1.0) * (first + second);
    if drawn <= 0.0 {
        return;
    }
    let end = if drawn <= first {
        a + (b - a) * (drawn / first)
    } else {
        b
    };
    painter.line_segment([a, end], stroke);
    if drawn > first {
        painter.line_segment([b, b + (c - b) * ((drawn - first) / second)], stroke);
    }
}

/// 대표 이미지 표시용 압정. 오른쪽으로 기울인 푸시핀이다. `center`는 아이콘 칸의 가운데, `side`는 칸의 한 변.
pub fn paint_pin(painter: &egui::Painter, center: egui::Pos2, side: f32, color: Color32) {
    let (sin, cos) = 38.0_f32.to_radians().sin_cos();
    let k = side / 24.0;
    // 24칸 격자의 점을 기울여 옮긴다
    let at = |x: f32, y: f32| {
        let (dx, dy) = ((x - 12.0) * k, (y - 12.0) * k);
        center + vec2(dx * cos - dy * sin, dx * sin + dy * cos)
    };
    let part = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::convex_polygon(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            color,
            Stroke::NONE,
        ));
    };
    part(&[(7.0, 2.0), (17.0, 2.0), (17.0, 4.0), (7.0, 4.0)]);
    part(&[(8.5, 4.0), (15.5, 4.0), (15.5, 9.0), (8.5, 9.0)]);
    part(&[
        (8.5, 9.0),
        (15.5, 9.0),
        (19.0, 12.0),
        (19.0, 14.0),
        (5.0, 14.0),
        (5.0, 12.0),
    ]);
    painter.line_segment(
        [at(12.0, 14.0), at(12.0, 21.5)],
        Stroke::new(2.0 * k, color),
    );
}

/// 그림 모서리의 압정 표지: 어두운 원 위에 흰 압정. `corner`는 표지의 왼쪽 위.
/// `p`가 0에서 1로 가는 동안 압정이 오른쪽 위에서 내려와 꽂히고, 꽂히는 순간 바탕 원이 퍼진다.
/// `leaving`이면 꽂힌 모습 그대로 `p`만큼 흐려진다.
pub fn pin_badge(painter: &egui::Painter, corner: egui::Pos2, side: f32, p: f32, leaving: bool) {
    if p <= 0.001 {
        return;
    }
    let center = corner + vec2(side, side) / 2.0;
    if leaving {
        painter.circle_filled(
            center,
            side / 2.0,
            Color32::from_rgba_unmultiplied(36, 36, 40, (160.0 * p) as u8),
        );
        paint_pin(
            painter,
            center,
            side * 0.66,
            Color32::WHITE.gamma_multiply(p),
        );
        return;
    }
    let disc = ((p - 0.55) / 0.45).clamp(0.0, 1.0);
    if disc > 0.0 {
        let grow = egui::emath::easing::back_out(disc);
        painter.circle_filled(
            center,
            side / 2.0 * (0.55 + 0.45 * grow),
            Color32::from_rgba_unmultiplied(36, 36, 40, (160.0 * disc) as u8),
        );
    }
    let fall = egui::emath::easing::cubic_out((p / 0.6).min(1.0));
    let left = 1.0 - fall;
    paint_pin(
        painter,
        center + vec2(side * 0.6, -side * 1.1) * left,
        side * 0.66 * (1.0 + 0.5 * left),
        Color32::WHITE.gamma_multiply((p * 3.0).min(1.0)),
    );
}

/// 비교 칸(A·B) 표시: 강조색 원에 흰 글자. 압정과 같은 크기로 그림의 오른쪽 위에 둔다.
pub fn slot_badge(painter: &egui::Painter, corner: egui::Pos2, side: f32, letter: &str) {
    let center = corner + vec2(side, side) / 2.0;
    painter.circle_filled(
        center + vec2(0.0, 1.0),
        side / 2.0 + 1.0,
        Color32::from_black_alpha(50),
    );
    painter.circle_filled(center, side / 2.0, crate::theme::accent());
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        letter,
        crate::look::bold(side * 0.55),
        Color32::WHITE,
    );
}

/// 글 칸 위에 올리는 복사 아이콘. 칸에 마우스를 올리면 오른쪽 위에서 내려오며 나타나고,
/// 누르면 체크 표시가 왼쪽부터 그려진다. 눌렀으면 true.
pub fn copy_icon(ui: &mut egui::Ui, area: Rect, id: Id) -> bool {
    let icon = Rect::from_min_size(area.right_top() + vec2(-30.0, 4.0), vec2(26.0, 26.0));
    // 위젯의 hovered는 다른 곳을 누르는 순간 꺼지므로 포인터 위치로 직접 판단한다
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let near = pointer.is_some_and(|pos| area.contains(pos) || icon.expand(6.0).contains(pos));
    let p = flag(ui.ctx(), id, near, FAST);
    if p <= 0.01 {
        return false;
    }
    let done_id = id.with("done");
    let copied_at: f64 = ui.ctx().data(|d| d.get_temp(done_id)).unwrap_or(-10.0);
    let now = ui.ctx().input(|i| i.time);
    let spot = icon.translate(vec2(0.0, -(1.0 - p) * 10.0));
    let click = ui.interact(spot, id.with("click"), egui::Sense::click());
    let clicked = click.clicked();
    if clicked {
        ui.ctx().data_mut(|d| d.insert_temp(done_id, now));
    }
    let lift = egui::tv::begin(ui);
    let plate = ui.visuals().widgets.hovered.weak_bg_fill;
    ui.painter().rect_filled(
        spot,
        crate::theme::radius(),
        plate.gamma_multiply(if click.hovered() { p } else { p * 0.7 }),
    );
    let base = ui.visuals().text_color();
    let tone = if click.hovered() {
        base
    } else {
        base.gamma_multiply(0.7)
    };
    let stroke = Stroke::new(1.5, tone.gamma_multiply(p));
    let since = (now - copied_at) as f32;
    if since < 1.3 {
        // 복사 직후: 체크 표시가 왼쪽부터 그려지고 잠시 뒤 원래 아이콘으로 돌아간다
        let check = ui
            .visuals()
            .selection
            .stroke
            .color
            .lerp_to_gamma(Color32::WHITE, 0.2)
            .gamma_multiply(p);
        draw_tick(
            ui.painter(),
            spot,
            ease((since / FAST).min(1.0)),
            Stroke::new(1.8, check),
        );
        // 다 그린 뒤에는 되돌아갈 때까지 한 번만 깨운다
        if since < FAST {
            ui.ctx().request_repaint();
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f32(1.3 - since));
        }
    } else {
        // 뒤 문서는 앞 문서와 겹치지 않게 선만 이어 그려, 아이콘 안이 비치게 한다
        let c = spot.center();
        let front = Rect::from_center_size(c + vec2(-2.0, 2.0), vec2(11.0, 12.0));
        ui.painter()
            .rect_stroke(front, 2.0, stroke, egui::StrokeKind::Inside);
        let back = vec![
            c + vec2(-3.0, -4.0),
            c + vec2(-3.0, -8.5),
            c + vec2(8.0, -8.5),
            c + vec2(8.0, 3.5),
            c + vec2(3.5, 3.5),
        ];
        ui.painter().add(egui::Shape::line(back, stroke));
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &click, crate::theme::radius().into());
    }
    clicked
}
