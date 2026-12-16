//! 모든 알림·경고·오류가 지나가는 곳: 아래 상태창의 한 줄과, 위로 펼치는 기록.

use crate::anim;
use atelier_core::t;
use atelier_core::util::now_iso;
use eframe::egui::{self, Color32, Id, Rect, Stroke, pos2, vec2};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Info,
    Warn,
    Error,
}

struct Entry {
    time: String,
    kind: Kind,
    text: String,
}

const KEPT: usize = 200;
const FADE: f64 = 0.45;
pub(crate) const TOAST_RISE: f64 = 0.2;
pub(crate) const TOAST_SPREAD: f64 = 0.28;
/// 같은 경고가 화면을 오갈 때마다 기록에 쌓이지 않게 살피는 최근 줄 수
const RECENT: usize = 20;
const LOG_SHORTEST: f32 = 120.0;
pub const LOG_HEIGHT: f32 = 280.0;

#[derive(Default)]
pub struct Notices {
    /// (글, 종류, 나타난 때)
    current: Option<(String, Kind, f64)>,
    /// 떠 있는 알약의 글이 바뀔 때의 (앞 글, 앞 종류, 바뀐 때)
    swapped: Option<(String, Kind, f64)>,
    log: VecDeque<Entry>,
    unseen: usize,
    pub open: bool,
    opened_at: f64,
    /// 아래 가운데에 다른 알약이 있을 때 알림을 올리는 높이
    pub lift: f32,
}

/// 알림 글을 한 줄로 모으고, 글 맨 끝의 마침표(`.`·`。`) 하나만 지운다. 문장 사이의 마침표, 숫자·파일 이름 속 점, 말줄임표는 그대로 둔다.
fn tidy(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined
        .strip_suffix('.')
        .or_else(|| joined.strip_suffix('。'))
    {
        Some(rest) if !rest.ends_with('.') => rest.to_owned(),
        _ => joined,
    }
}

/// 읽을 시간: 글이 길수록 오래 두되 4~12초
fn shown_for(text: &str) -> f64 {
    (text.chars().count() as f64 * 0.13).clamp(4.0, 12.0)
}

fn color(ui: &egui::Ui, kind: Kind) -> Color32 {
    match kind {
        Kind::Info => ui.visuals().text_color(),
        Kind::Warn => ui.visuals().warn_fg_color,
        Kind::Error => ui.visuals().error_fg_color,
    }
}

impl Notices {
    /// `record`가 아니면 상태창에 다시 보이기만 하고 기록에는 더하지 않는다.
    pub fn post(&mut self, text: &str, kind: Kind, record: bool, now: f64) {
        let line = tidy(text);
        if line.is_empty() {
            return;
        }
        if record {
            match kind {
                Kind::Info => {}
                Kind::Warn => crate::applog::write("warn", &line),
                Kind::Error => crate::applog::write("error", &line),
            }
            self.log.push_front(Entry {
                time: now_iso().chars().skip(11).take(8).collect(),
                kind,
                text: line.clone(),
            });
            self.log.truncate(KEPT);
            if kind != Kind::Info && !self.open {
                self.unseen += 1;
            }
        }
        let mut start = now;
        self.swapped = None;
        if let Some((old, old_kind, since)) = &self.current
            && !self.open
            && now - since < shown_for(old)
        {
            // 이미 펼쳐진 알약은 그대로 두고 읽을 시간만 다시 잰다
            start = now - (now - since).min(TOAST_RISE + TOAST_SPREAD);
            self.swapped = Some((old.clone(), *old_kind, now));
        }
        self.current = Some((line, kind, start));
    }

    pub fn recently(&self, text: &str) -> bool {
        let line = tidy(text);
        self.log.iter().take(RECENT).any(|entry| entry.text == line)
    }

    pub fn toggle(&mut self, now: f64) {
        self.open = !self.open;
        if self.open {
            self.opened_at = now;
            self.unseen = 0;
        }
    }

    /// 아래에서 알약이 올라온 뒤 좌우로 펼쳐지며 글이 나타난다. 올리면 머물고, 누르면 복사한다.
    pub fn toast(&mut self, ctx: &egui::Context) {
        const HEIGHT: f32 = 36.0;
        const RISE: f64 = TOAST_RISE;
        const SPREAD: f64 = TOAST_SPREAD;
        let Some((text, kind, start)) = self.current.clone() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let age = now - start;
        let stays = shown_for(&text);
        if age > stays + FADE || self.open {
            self.current = None;
            return;
        }
        let left = stays + FADE - age;
        let ease = |v: f64| egui::emath::easing::cubic_out(v.clamp(0.0, 1.0) as f32);
        // 나갈 때는 거꾸로: 먼저 접히고 내려간다
        let rise = ease(age / RISE).min(ease(left / (FADE * 0.45)));
        let spread =
            ease((age - RISE * 0.7) / SPREAD).min(ease((left - FADE * 0.4) / (FADE * 0.6)));
        let screen = ctx.content_rect();
        let visuals = ctx.global_style().visuals.clone();
        let ink_of = |kind: Kind| match kind {
            Kind::Info => visuals.text_color(),
            Kind::Warn => visuals.warn_fg_color,
            Kind::Error => visuals.error_fg_color,
        };
        let ink = ink_of(kind);
        let font = egui::TextStyle::Body.resolve(&ctx.global_style());
        let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((screen.width() - 160.0).max(120.0));
        let galley = ctx.fonts_mut(|f| f.layout_job(job));
        let old = self
            .swapped
            .as_ref()
            .filter(|s| now - s.2 < f64::from(anim::FAST))
            .map(|(text, kind, at)| {
                // 글꼴 잠금 안에서 ctx를 다시 부르면 교착한다. 값을 먼저 꺼낸다
                let (font, color) = (
                    egui::TextStyle::Body.resolve(&ctx.global_style()),
                    ink_of(*kind),
                );
                let galley = ctx.fonts_mut(|f| f.layout_no_wrap(text.clone(), font, color));
                (
                    galley,
                    ((now - at) as f32 / anim::FAST).clamp(0.0, 1.0),
                    ink_of(*kind),
                )
            });
        if old.is_some() {
            ctx.request_repaint();
        }
        // 글 길이가 바뀌면 너비가 이어서 따라간다
        let full = anim::tween(
            ctx,
            Id::unique("toast_width"),
            (galley.size().x + HEIGHT)
                .max(HEIGHT)
                .min(screen.width() - 120.0),
            anim::FAST,
        );
        let width = egui::lerp(HEIGHT..=full, spread);
        let lift = anim::tween(ctx, Id::unique("toast_lift"), self.lift, anim::MOVE);
        let away = crate::look::FLOAT_BOTTOM;
        let bottom = screen.bottom() - away - lift + (1.0 - rise) * (HEIGHT + away + 4.0 + lift);
        let rect = Rect::from_min_size(
            pos2(screen.center().x - width / 2.0, bottom - HEIGHT),
            vec2(width, HEIGHT),
        );
        let palette = crate::look::palette_of(
            visuals.dark_mode,
            visuals.panel_fill,
            visuals.widgets.active.fg_stroke.color,
        );
        // 동그라미가 아래에서 올라오고(`rise`) 몸이 좌우로 펴진다(`spread`). 생성 중 알약도 이와 같다
        let bubble = rect;
        // 다른 어느 층에도 가리지 않도록 가장 위 층에 둔다
        let response = egui::Area::new(Id::unique("toast"))
            .order(egui::Order::Debug)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(rect.size(), egui::Sense::click());
                let radius = crate::look::pill_radius(bubble.height().max(1.0));
                let shadow = egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(60),
                };
                let painter = ui.painter().clone().with_clip_rect(screen);
                painter.add(shadow.as_shape(bubble, radius));
                painter.rect(
                    bubble,
                    radius,
                    palette.card,
                    Stroke::new(1.0, palette.line),
                    egui::StrokeKind::Inside,
                );
                let alpha = ((spread - 0.5) * 2.0).clamp(0.0, 1.0);
                let at = pos2(
                    rect.center().x - galley.size().x / 2.0,
                    rect.center().y - galley.size().y / 2.0,
                );
                let mut inner = painter.with_clip_rect(bubble.shrink2(vec2(8.0, 0.0)));
                inner.multiply_opacity(alpha);
                if let Some((before, q, color)) = old {
                    let mut leaving = inner.clone();
                    leaving.multiply_opacity(1.0 - q);
                    leaving.galley(
                        pos2(rect.center().x - before.size().x / 2.0, at.y),
                        before,
                        color,
                    );
                    inner.multiply_opacity(q);
                }
                inner.galley(at, galley, ink);
                response
            })
            .inner
            .on_hover_text(&text);
        if response.hovered() {
            // 읽고 있는 동안에는 사라지지 않는다
            self.current = Some((text.clone(), kind, start.max(now - RISE - SPREAD)));
        }
        if response.clicked() {
            ctx.copy_text(text);
        }
        if age < RISE + SPREAD || age > stays {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((stays - age).max(0.01)));
        }
    }

    /// 위 줄 ComfyUI·Ollama 캡슐 맨 왼쪽의 기록 아이콘과, 안 본 경고·오류 수.
    pub fn button(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(
            vec2(28.0, ui.spacing().interact_size.y),
            egui::Sense::click(),
        );
        // 올림은 위에 뜬 기록 층과 상관없이 점 위치로 판단하고, 색은 보간해 한 프레임의 어긋남이 깜빡임으로 보이지 않게 한다
        let lit = self.open || ui.rect_contains_pointer(rect);
        let glow = anim::tween(
            ui.ctx(),
            Id::unique("message_log_button"),
            if lit { 1.0 } else { 0.0 },
            anim::FAST,
        );
        // 캡슐 안이라 평소에는 바탕이 없고, 올리면 두 알약과 같은 바탕이 켜진다
        let fill = ui
            .visuals()
            .widgets
            .hovered
            .weak_bg_fill
            .gamma_multiply(glow);
        let lift = egui::tv::begin(ui);
        ui.painter()
            .rect_filled(rect, crate::look::pill_radius(rect.height()), fill);
        let stroke = Stroke::new(1.8, ui.visuals().text_color());
        for step in [-5.0, 0.0, 5.0] {
            let y = rect.center().y + step;
            ui.painter()
                .circle_filled(pos2(rect.center().x - 7.0, y), 1.2, stroke.color);
            ui.painter()
                .hline((rect.center().x - 3.0)..=(rect.center().x + 8.0), y, stroke);
        }
        if let Some(lift) = lift {
            egui::tv::end(
                ui,
                lift,
                &response,
                crate::look::pill_radius(rect.height()).into(),
            );
        }
        if response.on_hover_text(t!("status.log")).clicked() {
            self.toggle(ui.input(|i| i.time));
        }
        // 안 본 수는 단추 모서리의 배지로: 바탕 그림 위에서도 읽힌다
        if self.unseen > 0 {
            let galley = ui.painter().layout_no_wrap(
                self.unseen.to_string(),
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
            let size = vec2((galley.size().x + 7.0).max(14.0), 14.0);
            let badge = Rect::from_center_size(rect.left_top() + vec2(3.0, 7.0), size);
            ui.painter()
                .rect_filled(badge, 7.0, Color32::from_rgb(214, 55, 55));
            ui.painter()
                .galley(badge.center() - galley.size() / 2.0, galley, Color32::WHITE);
        }
    }

    /// 화면을 덮으며 위로 펼치는 기록. 위 모서리를 끌어 높이를 바꾼다. 크기를 바꾸고 손을 뗐으면 true.
    pub fn panel(&mut self, ctx: &egui::Context, height: &mut f32) -> bool {
        let grown = anim::flag(ctx, Id::unique("message_log"), self.open, 0.3);
        if grown <= 0.001 {
            return false;
        }
        let screen = ctx.content_rect();
        // 다른 칸처럼 가장자리에서 떨어진 둥근 카드로 화면 아래에서 떠오른다
        // 다른 판과 같은 바깥 여백
        const AWAY: f32 = crate::look::EDGE as f32;
        const TOP: f32 = 18.0;
        let bottom = screen.bottom() - AWAY;
        // 목록의 좌우·아래 여백은 모두 같다
        let side = (crate::look::card_radius() * 0.6).max(12.0);
        let foot = side;
        let tallest = (bottom - screen.top() - 48.0).max(LOG_SHORTEST);
        let dragging_key = Id::unique("message_log_sizing");
        let dragging = ctx
            .data(|d| d.get_temp::<bool>(dragging_key))
            .unwrap_or(false);
        let wanted = height.clamp(LOG_SHORTEST, tallest);
        let eased = anim::tween(ctx, Id::unique("message_log_height"), wanted, anim::FAST);
        let full = if dragging { wanted } else { eased };
        let window = Rect::from_min_max(
            pos2(screen.left(), screen.top()),
            pos2(screen.right(), screen.bottom()),
        );
        let area = Rect::from_min_size(
            // 다 올라오면 아래 면이 `bottom`에 닿는다(좌우와 같은 AWAY). 들어갈 때만 AWAY만큼 더 내려간다
            pos2(
                screen.left() + AWAY,
                bottom - full + (1.0 - grown) * (full + AWAY),
            ),
            vec2(screen.width() - AWAY * 2.0, full),
        );
        let mut resized = false;
        egui::Area::new(Id::unique("message_log_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(window);
                // 아래 화면이 누름을 받지 않게 자리를 모두 차지한다
                ui.allocate_rect(area.intersect(window), egui::Sense::click_and_drag());
                let round = crate::look::card_radius();
                let shadow = egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(55),
                };
                ui.painter().add(shadow.as_shape(area, round));
                ui.painter()
                    .rect_filled(area, round, ui.visuals().window_fill);
                let edge = Rect::from_min_size(area.min, vec2(area.width(), TOP));
                let grip = ui.interact(edge, Id::unique("message_log_grip"), egui::Sense::drag());
                if grip.hovered() || grip.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                }
                if grip.dragged() {
                    *height = (wanted - grip.drag_delta().y).clamp(LOG_SHORTEST, tallest);
                }
                resized = grip.drag_stopped();
                let held = grip.dragged();
                ui.data_mut(|d| d.insert_temp(dragging_key, held));
                // 선 대신 가운데의 작은 손잡이
                let color = if grip.hovered() || held {
                    ui.visuals().text_color()
                } else {
                    ui.visuals().weak_text_color().gamma_multiply(0.6)
                };
                let handle = Rect::from_center_size(
                    pos2(area.center().x, area.top() + 9.0),
                    vec2(40.0, 4.0),
                );
                ui.painter().rect_filled(handle, 2.0, color);
                // 펼치는 동안에도 목록의 크기는 같게 두어 줄이 흔들리지 않는다
                let inner = Rect::from_min_size(
                    area.min + vec2(side, TOP),
                    vec2(area.width() - side * 2.0, full - TOP - foot),
                );
                let mut list = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                list.set_clip_rect(inner.intersect(window));
                let mut ends = Vec::new();
                egui::ScrollArea::vertical()
                    .id_salt("message_log_list")
                    .auto_shrink(false)
                    .show(&mut list, |ui| {
                        if self.log.is_empty() {
                            crate::widgets::centered_message(ui, t!("dialog.log.empty"));
                        }
                        for entry in &self.log {
                            row(ui, entry);
                            ends.push(ui.min_rect().bottom() - inner.top());
                        }
                    });
                // 손을 놓으면 가장 가까운 줄 끝에 딱 맞춰 붙는다
                if resized {
                    let list_height = *height - TOP - foot;
                    let nearest = ends
                        .iter()
                        .map(|end| end + TOP + foot)
                        .filter(|h| (LOG_SHORTEST..=tallest).contains(h))
                        .min_by(|a, b| {
                            (a - TOP - foot - list_height)
                                .abs()
                                .total_cmp(&(b - TOP - foot - list_height).abs())
                        });
                    // 줄이 모자라 빈 곳이 크면 그대로 둔다
                    if let Some(h) = nearest.filter(|h| (h - *height).abs() < 40.0) {
                        *height = h;
                    }
                }
            });
        resized
    }
}

fn row(ui: &mut egui::Ui, entry: &Entry) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let time_color = ui.visuals().weak_text_color();
    let time = ui
        .painter()
        .layout_no_wrap(entry.time.clone(), font.clone(), time_color);
    let left = time.size().x + 12.0;
    let width = ui.available_width();
    let text = ui.painter().layout(
        entry.text.clone(),
        font,
        color(ui, entry.kind),
        (width - left).max(60.0),
    );
    let height = text.size().y.max(time.size().y) + 6.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    let at = rect.min + vec2(0.0, 3.0);
    ui.painter().galley(at, time, time_color);
    ui.painter().galley(at + vec2(left, 0.0), text, time_color);
    if response.clicked() {
        ui.ctx().copy_text(entry.text.clone());
    }
}

// ───────────── 항목 경고: 주황 테두리만 남기고 글은 상태창으로 ─────────────

fn inbox() -> Id {
    Id::unique("status_inbox")
}

/// 이번에 새로 생긴 항목 경고. (글, 기록할지)
pub fn take(ctx: &egui::Context) -> Vec<(String, bool)> {
    ctx.data_mut(|d| d.remove_temp::<Vec<(String, bool)>>(inbox()))
        .unwrap_or_default()
}

/// 화면에 계속 있는 상태의 경고. 생겼을 때 한 번 알리고, 테두리에 올리면 다시 보인다.
pub fn flag(ui: &egui::Ui, rect: Rect, text: &str) {
    // 줄 사이(약 3점)를 넘지 않게 얇게 붙여 그린다. 넘으면 위아래 입력 칸과 선이 섞인다
    ui.painter().rect_stroke(
        rect.expand(1.0),
        crate::look::pill_radius(rect.height() + 2.0).min(crate::look::control_radius()),
        Stroke::new(1.5, ui.visuals().warn_fg_color),
        egui::StrokeKind::Outside,
    );
    let key = Id::unique(("status_flag", text));
    let pass = ui.ctx().cumulative_pass_nr();
    let before = ui.ctx().data(|d| d.get_temp::<(u64, bool)>(key));
    let fresh = before.is_none_or(|(seen, _)| pass > seen + 2);
    let hovered = ui.rect_contains_pointer(rect.expand(4.0));
    let entered = hovered && !before.is_some_and(|(_, was)| was);
    // 같은 경고가 여러 곳(LoRA 둘)에 있으면 어느 하나에라도 올려 두었는지를 기억한다
    let same_pass = before.is_some_and(|(seen, _)| seen == pass);
    let kept = hovered || (same_pass && before.is_some_and(|(_, was)| was));
    ui.ctx().data_mut(|d| d.insert_temp(key, (pass, kept)));
    if fresh || entered {
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<(String, bool)>>(inbox())
                .push((text.to_owned(), fresh))
        });
        ui.ctx().request_repaint();
    }
}

// ───────────── 위쪽 탭 줄의 알약 ─────────────

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Comfy,
    Ollama,
}

/// 상태 아이콘. 남의 로고를 쓰지 않고 직접 그린다: 생성은 이어진 노드, 분석은 눈
fn paint_icon(painter: &egui::Painter, icon: Icon, center: egui::Pos2, color: Color32) {
    let at = |x: f32, y: f32| center + vec2(x, y);
    let stroke = Stroke::new(1.6, color);
    match icon {
        Icon::Comfy => {
            painter.circle_stroke(at(-4.5, -4.0), 2.2, stroke);
            painter.circle_stroke(at(-4.5, 4.0), 2.2, stroke);
            painter.circle_stroke(at(4.5, 0.0), 2.4, stroke);
            painter.line_segment([at(-2.4, -3.3), at(2.3, -1.1)], stroke);
            painter.line_segment([at(-2.4, 3.3), at(2.3, 1.1)], stroke);
        }
        Icon::Ollama => {
            // 위아래 눈꺼풀을 한 번에 잇는다
            let lid = |i: i32, side: f32| {
                let x = i as f32 / 12.0;
                at(x * 7.0, side * 4.8 * (1.0 - x * x).max(0.0).powf(0.85))
            };
            let points = (-12..=12)
                .map(|i| lid(i, -1.0))
                .chain((-11..12).rev().map(|i| lid(i, 1.0)))
                .collect();
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.circle_filled(center, 2.3, color);
        }
    }
}

fn compact_key() -> egui::Id {
    egui::Id::unique("status_pill_compact")
}

/// 이름까지 보일 때 알약 하나의 너비
pub fn pill_width(ui: &egui::Ui, name: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, Color32::PLACEHOLDER);
    galley.size().x + 14.0 + 6.0 + 22.0
}

/// 이번 프레임의 알약을 색 아이콘만으로 그릴지 정한다(위 막대가 남은 자리를 보고 정한다)
pub fn set_compact(ctx: &egui::Context, compact: bool) {
    ctx.data_mut(|d| d.insert_temp(compact_key(), compact));
}

/// 이름과 아이콘의 색만으로 상태를 보이는 알약. 켜거나 끄는 중이면 아이콘이 돈다.
pub fn pill(
    ui: &mut egui::Ui,
    name: &str,
    icon: Icon,
    color: Color32,
    changing: bool,
) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let ink = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, ink);
    // 이름이 들어갈 자리가 없으면 색 아이콘만 남긴다
    let compact = ui.data(|d| d.get_temp(compact_key())).unwrap_or(false);
    let size = vec2(
        if compact {
            30.0
        } else {
            galley.size().x + 14.0 + 6.0 + 22.0
        },
        ui.spacing().interact_size.y,
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    // 상태가 바뀌면 색이 서서히 옮겨 간다
    let [r, g, b, _] = color.to_array();
    let part = |name: &str, value: u8| {
        anim::tween(
            ui.ctx(),
            response.id.with(name),
            f32::from(value),
            anim::MOVE,
        )
        .round() as u8
    };
    let color = Color32::from_rgb(part("red", r), part("green", g), part("blue", b));
    let radius = rect.height() / 2.0;
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let hover = anim::flag(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered() || open,
        anim::FAST,
    );
    let lift = egui::tv::begin(ui);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        radius,
        ui.visuals()
            .widgets
            .hovered
            .weak_bg_fill
            .gamma_multiply(hover),
    );
    let center = pos2(
        rect.left() + if compact { 15.0 } else { 11.0 + 7.0 },
        rect.center().y,
    );
    let at = |x: f32, y: f32| center + vec2(x, y);
    if changing {
        let time = ui.input(|i| i.time) as f32 * 6.0;
        let points = (0..=18)
            .map(|i| {
                let angle = time + i as f32 / 18.0 * 4.6;
                at(angle.cos() * 6.0, angle.sin() * 6.0)
            })
            .collect();
        painter.add(egui::Shape::line(points, Stroke::new(2.0, color)));
        crate::anim::keep_alive(ui.ctx());
    } else {
        paint_icon(painter, icon, center, color);
    }
    if !compact {
        painter.galley(
            pos2(
                center.x + 7.0 + 6.0,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
    }
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response, radius.into());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_counts_unseen_problems_and_hover_adds_nothing() {
        let mut notices = Notices::default();
        notices.post("a", Kind::Info, true, 0.0);
        notices.post("b\nc", Kind::Error, true, 0.0);
        notices.post("d", Kind::Warn, true, 0.0);
        notices.post("d", Kind::Warn, false, 1.0);
        assert_eq!((notices.log.len(), notices.unseen), (3, 2));
        assert_eq!(
            tidy("Saved. Next 1.5 a.png... done."),
            "Saved. Next 1.5 a.png... done"
        );
        assert_eq!(tidy("one. two. three."), "one. two. three");
        assert_eq!(tidy("waiting..."), "waiting...");
        assert!(notices.recently("b c"));
        notices.toggle(2.0);
        notices.post("e", Kind::Error, true, 2.0);
        assert_eq!(notices.unseen, 0);
        assert!(shown_for("short") == 4.0 && shown_for(&"x".repeat(500)) == 12.0);
    }
}
