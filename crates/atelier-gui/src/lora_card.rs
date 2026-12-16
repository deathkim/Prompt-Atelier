//! 모델 칸의 LoRA 한 장. 넓이에 따라 썸네일이 커지고, 가장 좁으면 한 줄만 남는다.

use crate::thumbs::Previews;
use crate::widgets;
use atelier_core::model::Lora;
use atelier_core::t;
use eframe::egui;

/// 썸네일의 가장 좁은 너비와 가장 넓은 너비 (세로는 3:4)
const THUMB: egui::Rangef = egui::Rangef {
    min: 42.0,
    max: 58.0,
};
/// 이름 자리를 뺀 나머지 너비. 카드를 아직 그려 보지 못했을 때 쓴다
const AROUND_NAME: f32 = 60.0;
/// 강도 숫자 칸의 너비
const NUMBER: f32 = 60.0;
/// 카드 안 줄 하나의 높이(강도 줄·트리거 줄)
const ROW: f32 = 20.0;
/// 카드 삭제 ×가 구석에서 차지하는 너비. 올린 동안 이름은 이만큼 일찍 잘린다
const CORNER_X: f32 = 22.0;
/// 슬라이더 양쪽 둥근 단추의 지름
const STEP_BUTTON: f32 = ROW;
/// 켜고 끄는 스위치의 너비(`widgets::switch`)
const SWITCH: f32 = 34.0;
/// 끈 카드의 작은 썸네일(3:4)
const SMALL_THUMB: egui::Vec2 = egui::vec2(18.0, 24.0);
/// 알약 오른쪽 × 자리의 너비
const CROSS: f32 = 22.0;
/// 한 줄 카드에서 삭제 ×가 나타날 때 강도 칸이 왼쪽으로 비켜나는 너비
const CROSS_ROOM: f32 = 20.0;

/// 펼친 카드와 한 줄 카드에 함께 있는 것의 자리(카드 안쪽 왼쪽 위 기준)
#[derive(Clone, Copy)]
struct Spots {
    switch: egui::Rect,
    thumb: egui::Rect,
    name: egui::Rect,
    number: egui::Rect,
}

impl Spots {
    /// 한 줄에서 펼친 모양으로 `p`만큼 옮긴 자리
    fn between(&self, full: &Spots, p: f32) -> Spots {
        let at = |a: egui::Rect, b: egui::Rect| {
            egui::Rect::from_min_max(a.min + (b.min - a.min) * p, a.max + (b.max - a.max) * p)
        };
        Spots {
            switch: at(self.switch, full.switch),
            thumb: at(self.thumb, full.thumb),
            name: at(self.name, full.name),
            number: at(self.number, full.number),
        }
    }
}

/// 모델 칸의 너비에 따른 썸네일 너비
pub fn thumb_width(panel: f32) -> f32 {
    THUMB.clamp(THUMB.min + (panel - 310.0) * 0.09)
}

fn around_id() -> egui::Id {
    egui::Id::unique("lora_around_name")
}

/// 가장 긴 이름이 잘리지 않는 모델 칸의 너비
pub fn width_for_names(ctx: &egui::Context, longest: f32, thumbnails: bool) -> f32 {
    let around: f32 = ctx.data(|d| d.get_temp(around_id())).unwrap_or(AROUND_NAME);
    let mut panel = around + longest;
    if thumbnails {
        // 썸네일도 칸을 따라 커지므로 몇 번 맞춰 간다
        for _ in 0..4 {
            panel = around + longest + thumb_width(panel);
        }
    }
    panel.ceil() + 2.0
}

/// 트리거 글을 알약 하나씩으로 나눈다
pub fn words(trigger: &str) -> Vec<String> {
    trigger
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 강도 칸의 범위. 끄는 중이면 정보에 적은 최소·최대(적지 않은 쪽은 ±10), 아니면 ±10
fn drag_range(limit: (Option<f64>, Option<f64>), dragging: bool) -> std::ops::RangeInclusive<f64> {
    let full = -10.0..=10.0;
    if !dragging {
        return full;
    }
    let low = limit.0.unwrap_or(-10.0).clamp(-10.0, 10.0);
    let high = limit.1.unwrap_or(10.0).clamp(-10.0, 10.0);
    if low <= high { low..=high } else { full }
}

pub struct Card<'a> {
    pub lora: &'a mut Lora,
    pub label: &'a str,
    /// 정보에 적어 둔 강도 범위
    pub limit: (Option<f64>, Option<f64>),
    /// 모델 정보의 권장 강도. 없으면 되돌릴 값은 1이다
    pub recommended: Option<f64>,
    /// 모델 칸의 너비
    pub panel: f32,
    /// 한 줄 카드
    pub compact: bool,
    /// 트리거 알약 줄(알약과 「추가」)을 보인다. 모델 칸이 중간 크기이면 접힌다
    pub chips: bool,
    /// 순서를 바꿀 수 있는지(둘 이상)
    pub movable: bool,
    /// 끌려 올라간 카드의 원래 자리. 모양만 투명하게 두어 빈자리로 남긴다
    pub hidden: bool,
    /// 끌고 다니는 사본. 손잡이는 자리만 잡고 누를 수 없다
    pub ghost: bool,
    /// 모델 정보에 적힌 트리거(묶음 하나가 알약 하나). 카드의 트리거 글과 같으면 이 묶음 그대로 알약이 된다
    pub known: Option<&'a [String]>,
}

/// 손잡이: 카드 왼쪽 안쪽 여백에 놓는 가는 세로 막대. 자리를 따로 잡지 않아 보이지 않아도 좌우 여백이 같다
const GRIP_WIDTH: f32 = 4.0;
/// 마우스를 올린 카드만 왼쪽으로 이만큼 길어지며 손잡이 자리가 생긴다
pub const EXT: f32 = 14.0;

pub struct Shown {
    pub response: egui::Response,
    pub remove: bool,
    /// 손잡이를 잡고 끌기 시작했다
    pub lifted: bool,
    /// 이번에 카드에서 트리거를 더하거나 지웠다면 바뀐 알약 전체. 모델 정보에도 적어야 한다
    pub triggers: Option<Vec<String>>,
}

fn edited_id() -> egui::Id {
    egui::Id::unique("lora_trigger_edited")
}

impl Card<'_> {
    /// 카드 안의 글은 다른 곳보다 1pt 작다(`look::smaller_text`)
    pub fn show(self, ui: &mut egui::Ui, previews: &mut Previews) -> Shown {
        ui.scope(|ui| {
            crate::look::smaller_text(ui, 1.0);
            self.show_inner(ui, previews)
        })
        .inner
    }

    fn show_inner(mut self, ui: &mut egui::Ui, previews: &mut Previews) -> Shown {
        let movable = self.movable;
        let ghost = self.ghost;
        let mut remove = false;
        // 지난 프레임의 카드 자리에 마우스가 있으면 손잡이를 보인다
        let rect_id = ui.scope_id().with("last_rect");
        let hot = !ghost
            && !egui::DragAndDrop::has_any_payload(ui.ctx())
            && ui
                .data(|d| d.get_temp::<egui::Rect>(rect_id))
                .is_some_and(|r| {
                    ui.ctx().pointer_hover_pos().is_some_and(|p| {
                        r.expand(4.0).contains(p) && !egui::tv::covered(ui.ctx(), ui.layer_id(), p)
                    })
                });
        // 올린 카드만 서서히 왼쪽이 길어진다. 내용 자리는 그대로라 다른 부품이 밀리지 않는다
        let reach = if ghost {
            1.0
        } else {
            crate::anim::flag(
                ui.ctx(),
                ui.scope_id().with("grip_reach"),
                // 떠 있는(숨은) 동안에도 늘어난 채로 둔다: 떠 있는 모양과 같은 너비로 놓였다가,
                // 자리를 잡은 뒤에야 마우스 위치에 따라 줄어든다 (놓는 순간 너비가 튀지 않게)
                (hot && movable) || self.hidden,
                crate::anim::FAST,
            )
        };
        let ext = (EXT * reach).round();
        let mut grip: Option<egui::Response> = None;
        // 카드 어디든(썸네일·아래쪽 포함) 잡을 수 있다. 다른 부품 아래에 깔려 있어, 슬라이더·숫자·× 위에서는 그쪽이 먼저 받는다
        let body = (movable && !ghost)
            .then(|| ui.data(|d| d.get_temp::<egui::Rect>(rect_id)))
            .flatten()
            // 끌기만 느끼면 그 위의 단추가 눌림을 받지 못한다. 누름과 끌기를 함께 느끼면 egui가 위의 단추를 먼저 눌림으로 쳐 준다
            .map(|rect| {
                ui.interact(
                    rect,
                    ui.scope_id().with("body_grab"),
                    egui::Sense::click_and_drag(),
                )
            });
        // 누른 순간 기본 화살표였던 곳(단추·입력 위)에서 시작한 끌기는 카드를 옮기지 못한다
        let calm_id = ui.scope_id().with("calm_press");
        // 누른 채인 동안만 뜻이 있다. 놓으면 풀어야 다음에 카드 위에서 손 모양이 다시 보인다
        let calm = ui.input(|i| i.pointer.primary_down() && !i.pointer.primary_pressed())
            && ui.data(|d| d.get_temp::<bool>(calm_id)).unwrap_or(false);
        if let Some(body) = &body
            && !calm
            && (hot || body.dragged())
            && (body.hovered() || body.dragged())
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let held = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::hover()), |ui| {
            if self.hidden {
                ui.set_invisible();
            }
            // 카드는 리퀴드 글래스: 표식 색으로 채우면 화면을 내보내기 직전에 유리가 된다
            // 떠 있는 카드(ghost)는 늘어난 모양 그대로 따라다니고, 그림자는 두지 않는다
            let frame = egui::Frame::group(ui.style())
                .inner_margin(egui::Margin {
                    left: 8 + ext as i8,
                    right: 8,
                    top: 8,
                    bottom: 8,
                })
                .outer_margin(egui::Margin {
                    left: if ghost { 0 } else { -(ext as i8) },
                    ..Default::default()
                })
                .fill(crate::glass::SHEET);
            frame
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // 줄 높이 20, 줄 간격 4: 이전 카드(줄 28, 간격 6)보다 낮다
                    ui.spacing_mut().interact_size.y = ROW;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let hand = Grip {
                        hot,
                        movable,
                        ghost,
                        ext,
                        reach,
                    };
                    if self.compact {
                        let card = ui.max_rect();
                        self.line(ui, previews, &hand, &mut grip, false);
                        if !ghost {
                            let bottom = egui::pos2(card.right(), ui.min_rect().bottom());
                            let card = egui::Rect::from_min_max(card.min, bottom);
                            let at = remove_at(card, previews.config.model_thumbnails);
                            remove = remove_button(ui, card, at);
                        }
                    } else {
                        remove = self.folding(ui, previews, &hand, &mut grip);
                    }
                })
                .response
        });
        ui.data_mut(|d| d.insert_temp(rect_id, held.inner.rect));
        // 누른 프레임에 자식들이 정한 커서가 기본 화살표면 기억해 둔다
        if ui.input(|i| i.pointer.primary_pressed())
            && ui
                .ctx()
                .pointer_interact_pos()
                .is_some_and(|p| held.inner.rect.contains(p))
        {
            let plain = ui.ctx().output(|o| o.cursor_icon) == egui::CursorIcon::Default;
            ui.data_mut(|d| d.insert_temp(calm_id, plain));
        }
        let triggers = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Vec<String>>(edited_id()))
            .filter(|_| !ghost);
        Shown {
            lifted: grip.is_some_and(|g| g.drag_started())
                || body.is_some_and(|b| b.drag_started() && !calm),
            triggers,
            response: held.inner,
            remove: remove && !ghost,
        }
    }

    fn outside(&self) -> bool {
        let strength = self.lora.strength_model;
        self.limit.0.is_some_and(|low| strength < low - 1e-9)
            || self.limit.1.is_some_and(|high| strength > high + 1e-9)
    }

    fn red(ui: &egui::Ui) -> egui::Color32 {
        if ui.visuals().dark_mode {
            egui::Color32::from_rgb(255, 110, 110)
        } else {
            egui::Color32::from_rgb(200, 30, 30)
        }
    }

    /// 강도 숫자. 범위를 벗어나면 붉다
    fn number(&mut self, ui: &mut egui::Ui, width: f32) -> egui::Rect {
        let outside = self.outside();
        // 끄는 동안에만 정보에 적은 범위 안에서 움직인다. 직접 입력한 값과 이미 있는 값은 건드리지 않는다
        let range = drag_range(self.limit, ui.input(|i| i.pointer.is_decidedly_dragging()));
        ui.scope(|ui| {
            if outside {
                let red = Self::red(ui);
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [
                    &mut widgets.inactive,
                    &mut widgets.hovered,
                    &mut widgets.active,
                ] {
                    state.fg_stroke.color = red;
                }
            }
            ui.spacing_mut().interact_size.x = width;
            // 두 자리 수와 음수가 와도 칸이 넓어지지 않게 안쪽 여백을 줄인다
            ui.spacing_mut().button_padding.x = 2.0;
            ui.add_sized(
                [width, ui.spacing().interact_size.y],
                egui::DragValue::new(&mut self.lora.strength_model)
                    .range(range)
                    .clamp_existing_to_range(false)
                    .speed(0.05)
                    .max_decimals(2),
            )
            .on_hover_text(t!("editor.lora.strength"))
            .rect
        })
        .inner
    }

    fn name(&self, ui: &mut egui::Ui) -> egui::Response {
        let mut text = egui::RichText::new(self.label);
        if !self.lora.enabled {
            text = text.weak();
        }
        ui.add(
            egui::Label::new(text)
                .truncate()
                .selectable(false)
                .show_tooltip_when_elided(false)
                .sense(egui::Sense::hover()),
        )
    }

    /// 이름이나 썸네일을 가리키면 파일 이름이 뜬다. 끄는 동안에는 띄우지 않는다
    fn tip(&self, ui: &egui::Ui, over: &egui::Response) {
        if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
            over.clone().on_hover_text(&self.lora.name);
        }
    }

    /// 켠 카드는 다 펴고, 끈 카드는 한 줄로 작아진다. 높이는 이어서 바뀐다
    fn folding(
        mut self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        hand: &Grip,
        grip: &mut Option<egui::Response>,
    ) -> bool {
        let id = self.key(ui);
        let p = if self.ghost {
            f32::from(u8::from(self.lora.enabled))
        } else {
            crate::anim::flag(
                ui.ctx(),
                id.with("open"),
                self.lora.enabled,
                crate::anim::MOVE,
            )
        };
        let folded = if previews.config.model_thumbnails {
            SMALL_THUMB.y
        } else {
            ROW
        };
        if p <= 0.0 {
            let card = ui.max_rect();
            self.line(ui, previews, hand, grip, true);
            if self.ghost {
                return false;
            }
            let card = egui::Rect::from_min_max(
                card.min,
                egui::pos2(card.right(), ui.min_rect().bottom()),
            );
            return remove_button(ui, card, remove_at(card, previews.config.model_thumbnails));
        }
        if p >= 1.0 {
            return self.full(ui, previews, hand, grip, id, false);
        }
        let full: f32 = ui.data(|d| d.get_temp(id.with("height"))).unwrap_or(folded);
        let height = egui::lerp(folded..=full, p);
        let area = ui.available_rect_before_wrap();
        let slot = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("folding"));
        child.set_clip_rect(slot.expand2(egui::vec2(8.0, 2.0)).intersect(ui.clip_rect()));
        child.multiply_opacity(p);
        self.full(&mut child, previews, hand, grip, id, true);
        // 스위치·썸네일·이름·강도는 한 줄의 자리와 펼친 자리 사이를 옮겨 다닌다(끝에서 튀지 않게)
        let thumbnails = previews.config.model_thumbnails;
        let room = self.cross_room(ui, hand);
        let line = Self::line_spots(area.width(), ui.spacing().item_spacing.x, thumbnails, room);
        if let Some(open) = ui.data(|d| d.get_temp::<Spots>(id.with("spots"))) {
            let now = line.between(&open, p);
            let at = area.min.to_vec2();
            let mut now = Spots {
                switch: now.switch.translate(at),
                thumb: now.thumb.translate(at),
                name: now.name.translate(at),
                number: now.number.translate(at),
            };
            // 옮겨 가는 중에 강도 칸이 이름 줄을 지나면 이름을 그 앞에서 줄인다
            if now.name.intersects(now.number) {
                now.name.max.x = (now.number.min.x - 4.0).max(now.name.min.x);
            }
            self.pieces(ui, previews, now, thumbnails);
        }
        ui.allocate_rect(slot, egui::Sense::hover());
        // ×는 접고 펴는 내내 같은 진하기로 제자리에 있다
        remove_button(ui, slot, remove_at(slot, thumbnails))
    }

    /// 배치가 바뀌어도 같은 카드의 움직임이 이어지게 하는 이름
    fn key(&self, ui: &egui::Ui) -> egui::Id {
        ui.scope_id().with(("lora_card", &self.lora.name))
    }

    fn switch(&mut self, ui: &mut egui::Ui, key: egui::Id) -> egui::Rect {
        widgets::switch_keyed(ui, &mut self.lora.enabled, key.with("switch"))
            .on_hover_cursor(egui::CursorIcon::Default)
            .rect
    }

    /// 썸네일 한 칸
    fn thumbnail(
        &self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        size: egui::Vec2,
    ) -> egui::Rect {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter().rect_filled(
            rect,
            crate::theme::radius().min(8.0),
            crate::look::palette(ui).line.gamma_multiply(0.5),
        );
        let dim = if self.lora.enabled { 1.0 } else { 0.45 };
        previews.portrait(
            ui,
            &self.lora.name,
            rect,
            egui::Color32::WHITE.gamma_multiply(dim),
        );
        rect
    }

    /// 한 줄 카드의 자리. `room`은 오른쪽의 삭제 × 몫
    fn line_spots(width: f32, gap: f32, thumbnails: bool, room: f32) -> Spots {
        let height = if thumbnails { SMALL_THUMB.y } else { ROW };
        let row = |left: f32, right: f32| {
            egui::Rect::from_min_max(
                egui::pos2(left, (height - ROW) / 2.0),
                egui::pos2(right, (height + ROW) / 2.0),
            )
        };
        let switch = row(0.0, SWITCH);
        let thumb = egui::Rect::from_min_size(egui::pos2(SWITCH + gap, 0.0), SMALL_THUMB);
        let number = row(width - NUMBER - room, width - room);
        let start = if thumbnails { thumb.right() } else { SWITCH };
        let name = row(start + gap, (number.left() - gap).max(start + gap));
        Spots {
            switch,
            thumb,
            name,
            number,
        }
    }

    /// 스위치·(썸네일)·이름·강도를 `spots`(화면 좌표)에 놓는다
    fn pieces(
        &mut self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        spots: Spots,
        thumbnails: bool,
    ) {
        let key = self.key(ui);
        let place = |ui: &mut egui::Ui, rect: egui::Rect, salt: &str| {
            ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .id_salt(("piece", salt)),
            )
        };
        self.switch(&mut place(ui, spots.switch, "switch"), key);
        if thumbnails {
            self.thumbnail(
                &mut place(ui, spots.thumb, "thumb"),
                previews,
                spots.thumb.size(),
            );
        }
        let mut child = place(ui, spots.name, "name");
        let name = self.name(&mut child);
        self.tip(&child, &name);
        self.number(&mut place(ui, spots.number, "number"), spots.number.width());
    }

    /// × 가 나타나는 만큼 강도 칸이 비켜난다
    fn cross_room(&self, ui: &egui::Ui, hand: &Grip) -> f32 {
        let key = self.key(ui);
        CROSS_ROOM * crate::anim::flag(ui.ctx(), key.with("cross"), hand.hot, crate::anim::FAST)
    }

    /// 한 줄: 스위치, (작은 썸네일), 이름, 강도. 스위치는 다 편 카드와 같은 자리다
    fn line(
        &mut self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        hand: &Grip,
        grip: &mut Option<egui::Response>,
        picture: bool,
    ) {
        let card = ui.max_rect();
        let thumbnails = picture && previews.config.model_thumbnails;
        let width = ui.available_width();
        let room = self.cross_room(ui, hand);
        let spots = Self::line_spots(width, ui.spacing().item_spacing.x, thumbnails, room);
        let height = if thumbnails { SMALL_THUMB.y } else { ROW };
        let (row, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let at = row.min.to_vec2();
        let spots = Spots {
            switch: spots.switch.translate(at),
            thumb: spots.thumb.translate(at),
            name: spots.name.translate(at),
            number: spots.number.translate(at),
        };
        self.pieces(ui, previews, spots, thumbnails);
        let card =
            egui::Rect::from_min_max(card.min, egui::pos2(card.right(), ui.min_rect().bottom()));
        *grip = hand.at(ui, card);
    }

    /// 왼쪽에 스위치와 그 아래 썸네일, 오른쪽에 이름·강도·트리거
    fn full(
        &mut self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        hand: &Grip,
        grip: &mut Option<egui::Response>,
        // 옮겨 가는 동안에는 자식 `ui`에 그리므로, 상태를 두는 이름은 바깥에서 받는다
        key: egui::Id,
        moving: bool,
    ) -> bool {
        let thumbnails = previews.config.model_thumbnails;
        let card = ui.max_rect();
        let side = thumb_width(self.panel);
        let column = if thumbnails { side.max(SWITCH) } else { SWITCH };
        // 트리거 알약이 시작하는 자리(강도 줄 아래)와 그 너비
        let mut chips_at = egui::Rect::NOTHING;
        let mut picture_bottom = card.top();
        let none = egui::Rect::from_min_size(card.min, egui::Vec2::ZERO);
        let mut spots = Spots {
            switch: none,
            thumb: none,
            name: none,
            number: none,
        };
        let hide = |ui: &mut egui::Ui| {
            if moving {
                ui.set_invisible();
            }
        };
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(column);
                spots.switch = ui
                    .scope(|ui| {
                        hide(ui);
                        self.switch(ui, key)
                    })
                    .inner;
                if thumbnails {
                    let size = egui::vec2(side, (side * 4.0 / 3.0).round());
                    spots.thumb = ui
                        .scope(|ui| {
                            hide(ui);
                            self.thumbnail(ui, previews, size)
                        })
                        .inner;
                }
                picture_bottom = ui.min_rect().bottom();
            });
            ui.vertical(|ui| {
                let width = ui.available_width();
                // 이름 자리 밖의 너비를 적어 두어, 모델 칸의 가장 넓은 너비를 셈한다
                let around = self.panel - width;
                // 떠 있는 사본은 너비가 달라 셈에 섞지 않는다. 정수로 맞춰 오차가 되먹임되지 않게 한다
                if !self.ghost {
                    let around = if thumbnails { around - side } else { around };
                    ui.data_mut(|d| d.insert_temp(around_id(), around.round()));
                }
                let room = width - CORNER_X * hand.reach;
                let name = ui
                    .scope(|ui| {
                        hide(ui);
                        ui.set_max_width(room);
                        self.name(ui)
                    })
                    .inner;
                spots.name =
                    egui::Rect::from_min_size(name.rect.min, egui::vec2(room, name.rect.height()));
                if !moving {
                    self.tip(ui, &name);
                }
                // 슬라이더는 없다: ‹ 숫자 ›
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let gap = ui.spacing().item_spacing.x;
                    let number = (ui.available_width() - STEP_BUTTON * 2.0 - ROW - gap * 3.0)
                        .clamp(NUMBER, 120.0);
                    self.step_button(ui, false);
                    spots.number = ui
                        .scope(|ui| {
                            hide(ui);
                            self.number(ui, number)
                        })
                        .inner;
                    self.step_button(ui, true);
                    // 권장 강도(없으면 1)로 되돌린다. 메가픽셀 칸의 되돌리기와 같은 아이콘이다
                    let rest = self.recommended.unwrap_or(1.0);
                    let changed = (self.lora.strength_model - rest).abs() > 1e-9;
                    let reset = widgets::reset_icon_response(ui, &t!("editor.lora.reset"), changed);
                    if reset.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
                    }
                    if reset.clicked() && changed {
                        self.lora.strength_model = rest;
                    }
                });
                let left = ui.min_rect().left();
                chips_at = egui::Rect::from_min_size(
                    egui::pos2(left, ui.min_rect().bottom() + ui.spacing().item_spacing.y),
                    egui::vec2(width, 0.0),
                );
            });
        });
        // 트리거 알약: 썸네일 옆에서 시작하고, 썸네일을 지나면 카드 너비를 다 쓴다
        let shown = if self.ghost {
            f32::from(u8::from(self.chips))
        } else {
            crate::anim::flag(ui.ctx(), key.with("chips"), self.chips, crate::anim::MOVE)
        };
        if shown > 0.0 {
            let base = ui.min_rect().bottom();
            let wrap = Wrap {
                first: chips_at.min,
                right: chips_at.right(),
                below: picture_bottom + ui.spacing().item_spacing.y,
                left: card.left(),
            };
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(
                        egui::pos2(card.left(), chips_at.top()),
                        egui::pos2(chips_at.right(), f32::INFINITY),
                    ))
                    .id_salt("trigger_chips"),
            );
            child.multiply_opacity(shown);
            let held: f32 = child
                .data(|d| d.get_temp(key.with("chips_extra")))
                .unwrap_or(0.0);
            if shown < 1.0 {
                child.set_clip_rect(
                    egui::Rect::everything_above(base + held * shown).intersect(ui.clip_rect()),
                );
            }
            let bottom = self.chips(&mut child, wrap);
            let extra = (bottom - base).max(0.0);
            ui.data_mut(|d| d.insert_temp(key.with("chips_extra"), extra));
            if extra > 0.0 {
                ui.allocate_rect(
                    egui::Rect::from_min_size(
                        egui::pos2(card.left(), base),
                        egui::vec2(card.width(), extra * shown),
                    ),
                    egui::Sense::hover(),
                );
            }
        }
        // 실제로 그린 높이까지만 카드로 친다
        let card =
            egui::Rect::from_min_max(card.min, egui::pos2(card.right(), ui.min_rect().bottom()));
        ui.data_mut(|d| d.insert_temp(key.with("height"), card.height()));
        let at = -card.min.to_vec2();
        let spots = Spots {
            switch: spots.switch.translate(at),
            thumb: spots.thumb.translate(at),
            name: spots.name.translate(at),
            number: spots.number.translate(at),
        };
        ui.data_mut(|d| d.insert_temp(key.with("spots"), spots));
        *grip = hand.at(ui, card);
        if self.ghost {
            return false;
        }
        // 접히는 중의 ×는 `folding`이 옅어짐과 자르기 밖에서 그린다
        if moving {
            return false;
        }
        remove_button(ui, card, remove_at(card, previews.config.model_thumbnails))
    }

    /// 슬라이더 옆의 둥근 「‹」「›」. 누르면 0.1씩, Shift는 0.5씩, Ctrl은 0.05씩 바뀐다
    fn step_button(&mut self, ui: &mut egui::Ui, up: bool) {
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(STEP_BUTTON), egui::Sense::click());
        let hovered = response.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        let lift = egui::tv::begin(ui);
        ui.painter()
            .rect_filled(rect, STEP_BUTTON / 2.0, crate::glass::BUTTON);
        let ink = ui.visuals().strong_text_color();
        let c = rect.center();
        let sign = if up { 1.0 } else { -1.0 };
        let stroke = egui::Stroke::new(1.5, ink);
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
        if let Some(lift) = lift {
            egui::tv::end_flat(ui, lift, &response);
        }
        if response.clicked() {
            let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
            let step = if ctrl {
                0.05
            } else if shift {
                0.5
            } else {
                0.1
            };
            let next = self.lora.strength_model + if up { step } else { -step };
            self.lora.strength_model = ((next * 100.0).round() / 100.0).clamp(-10.0, 10.0);
        }
    }

    /// 트리거 알약. 그린 것의 아래 끝을 돌려준다
    fn chips(&mut self, ui: &mut egui::Ui, wrap: Wrap) -> f32 {
        // 알약과 글은 카드의 다른 글보다도 1pt 작다
        crate::look::smaller_text(ui, 1.0);
        ui.spacing_mut().interact_size.y = ROW - 1.0;
        ui.spacing_mut().button_padding.x -= 1.0;
        let id = ui.scope_id().with(("trigger_new", &self.lora.name));
        // 모델 정보의 묶음이 카드의 글과 같으면 쉼표가 들어 있는 트리거도 알약 하나로 남는다
        let mut items = match self.known {
            Some(known) if crate::model_library::joined(known) == self.lora.trigger.trim() => known
                .iter()
                .map(|w| w.trim().trim_end_matches(',').trim_end().to_owned())
                .filter(|w| !w.is_empty())
                .collect(),
            _ => words(&self.lora.trigger),
        };
        let width = wrap.right - wrap.first.x;
        let (changed, bottom) = chip_flow(
            ui,
            id,
            width,
            &mut items,
            &t!("editor.lora.trigger"),
            ChipRow::default(),
            Some(wrap),
        );
        if changed {
            self.lora.trigger = crate::model_library::joined(&items);
            ui.ctx().data_mut(|d| d.insert_temp(edited_id(), items));
        }
        bottom
    }
}

/// 알약 한 줄의 방식
#[derive(Clone, Copy, Default)]
pub struct ChipRow {
    /// 「추가」 칸이 맨 앞이다
    pub add_first: bool,
    /// 태그 입력이다(칩의 ×에 뜨는 설명이 「태그 제거」). 아니면 「트리거 제거」
    pub tags: bool,
}

/// 목록에서 골라 알약으로 늘어놓는 줄: 알약(×로 뺌) 뒤에 「+ 추가」 드롭다운. 고른 순서를 지킨다
pub fn picked_row(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    chosen: &mut Vec<String>,
    options: &[String],
) {
    let rest: Vec<String> = options
        .iter()
        .filter(|o| !chosen.contains(o))
        .cloned()
        .collect();
    let remove_tip = t!("editor.lora.remove");
    let add = t!("editor.lora.add");
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        let round = crate::look::pill_radius(ui.spacing().interact_size.y);
        let mut taken = None;
        for (index, word) in chosen.iter().enumerate() {
            if trigger_chip(ui, word, round.into(), width, &remove_tip).0 {
                taken = Some(index);
            }
        }
        if let Some(index) = taken {
            chosen.remove(index);
        }
        let font = egui::TextStyle::Button.resolve(ui.style());
        let text = ui
            .painter()
            .layout_no_wrap(add.clone(), font, egui::Color32::WHITE)
            .size()
            .x;
        // 글자 양옆 안쪽 여백, 꺾쇠와 그 앞 간격
        let size = text.ceil() + ui.spacing().button_padding.x * 2.0 + 30.0;
        if let Some(index) = crate::widgets::dropdown(ui, id, size, &add, &rest, None) {
            chosen.push(rest[index].clone());
        }
    });
}

/// 늘 보이는 입력 칸과 그 아래 알약. 나누는 법과 지우는 법은 `chip_row`와 같다. 바뀌었으면 true
pub fn chip_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    items: &mut Vec<String>,
    hint: &str,
    remove_tip: &str,
) -> bool {
    let before = items.clone();
    let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.vertical(|ui| {
        let field = ui.add(
            crate::look::singleline(&mut text)
                .id(id.with("field"))
                .hint_text(hint)
                .desired_width(width),
        );
        if field.lost_focus() {
            let more = ui.input(|i| i.key_pressed(egui::Key::Enter)) && !text.trim().is_empty();
            add_words(&text, items);
            text.clear();
            if more {
                field.request_focus();
            }
        }
        if !items.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                let round = crate::look::pill_radius(ui.spacing().interact_size.y);
                let mut taken = None;
                for (index, word) in items.iter().enumerate() {
                    if trigger_chip(ui, word, round.into(), width, remove_tip).0 {
                        taken = Some(index);
                    }
                }
                if let Some(index) = taken {
                    items.remove(index);
                }
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(id, text));
    *items != before
}

/// 알약 한 줄: 글자를 쓰고 엔터를 누르면 쉼표로 나뉜 말마다 알약이 하나씩 생기고, ×로 지운다.
/// 이미 있는 말은 다시 넣지 않는다. 바뀌었으면 true
pub fn chip_row(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    items: &mut Vec<String>,
    add_label: &str,
    way: ChipRow,
) -> bool {
    chip_flow(ui, id, width, items, add_label, way, None).0
}

/// 그림 옆에서 시작해 그림 아래로 넘어가면 왼쪽 끝까지 쓰는 알약 배치
#[derive(Clone, Copy)]
struct Wrap {
    /// 첫 알약의 왼쪽 위
    first: egui::Pos2,
    right: f32,
    /// 줄의 윗변이 여기부터면 `left`에서 시작한다
    below: f32,
    left: f32,
}

/// 흐름 배치의 다음 자리
struct Flow {
    wrap: Wrap,
    at: egui::Pos2,
    line: f32,
}

impl Flow {
    fn start(&self, top: f32) -> f32 {
        if top >= self.wrap.below - 0.5 {
            self.wrap.left
        } else {
            self.wrap.first.x
        }
    }

    /// `size`짜리 알약이 설 자리
    fn take(&mut self, size: egui::Vec2) -> egui::Rect {
        const GAP: f32 = 4.0;
        if self.at.x + size.x > self.wrap.right + 0.5 && self.at.x > self.start(self.at.y) {
            self.at.y += self.line + GAP;
            self.at.x = self.start(self.at.y);
            self.line = 0.0;
        }
        let rect = egui::Rect::from_min_size(self.at, size);
        self.at.x += size.x + GAP;
        self.line = self.line.max(size.y);
        rect
    }
}

/// `rect`에 부품 하나를 그린다
fn placed<R>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    salt: impl egui::AsIdSalt,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Min))
            .id_salt(salt),
    );
    add(&mut child)
}

/// `chip_row`와 같되 `wrap`이 있으면 그 배치를 따른다. (바뀌었는지, 아래 끝)
fn chip_flow(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    items: &mut Vec<String>,
    add_label: &str,
    way: ChipRow,
    wrap: Option<Wrap>,
) -> (bool, f32) {
    let ChipRow { add_first, tags } = way;
    let remove_tip = if tags {
        t!("editor.tag.remove")
    } else {
        t!("editor.trigger.remove")
    };
    let mut typing: Option<String> = ui.data(|d| d.get_temp(id));
    let was_typing = typing.is_some();
    let before = items.clone();
    let round = crate::look::pill_radius(ui.spacing().interact_size.y);
    let add = |ui: &mut egui::Ui, typing: &mut Option<String>, items: &mut Vec<String>| {
        if let Some(text) = typing.as_mut() {
            let field = ui.add(
                crate::look::singleline(text)
                    .id(id.with("field"))
                    .desired_width(110.0_f32.min(width - 12.0)),
            );
            if !was_typing {
                field.request_focus();
            }
            // 쓰는 동안에는 쉼표도 그냥 글자다. Enter를 누르는 순간 "a, b, c"가 알약 셋으로 갈라진다
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if entered || field.lost_focus() {
                add_words(text, items);
                let more = entered && !text.trim().is_empty();
                text.clear();
                if more {
                    field.request_focus();
                } else if field.lost_focus() {
                    *typing = None;
                }
            }
        } else {
            // 다른 알약과 같은 높이·같은 글자 가운데로 직접 그린다
            let pad = ui.spacing().button_padding.x;
            let galley = egui::WidgetText::from(egui::RichText::new(add_label).weak()).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
            let size = egui::vec2(pad * 2.0 + galley.size().x, ui.spacing().interact_size.y);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
            }
            let lift = egui::tv::begin(ui);
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, round, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            dashed_pill(ui, rect);
            ui.painter().galley(
                egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
                galley,
                ui.visuals().weak_text_color(),
            );
            if let Some(lift) = lift {
                egui::tv::end(ui, lift, &response, round.into());
            }
            if response.clicked() {
                *typing = Some(String::new());
                // 다음 화면에서 입력 칸에 초점을 준다
                ui.memory_mut(|m| m.request_focus(id.with("field")));
            }
        }
    };
    let mut taken = None;
    let mut bottom = 0.0;
    let mut chip = |ui: &mut egui::Ui, index: usize, word: &str, max: f32| {
        let (removed, pressed) = trigger_chip(ui, word, round.into(), max, &remove_tip);
        if removed {
            taken = Some(index);
        }
        // 태그 알약의 몸을 누르면 부른 쪽이 `id.with("clicked")`로 받는다
        if tags && pressed {
            ui.data_mut(|d| d.insert_temp(id.with("clicked"), word.to_owned()));
        }
    };
    if let Some(wrap) = wrap {
        let height = ui.spacing().interact_size.y;
        let pad = ui.spacing().button_padding.x;
        let measure = |ui: &mut egui::Ui, text: egui::WidgetText, max: f32| {
            text.into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                max,
                egui::TextStyle::Button,
            )
            .size()
            .x
        };
        let mut flow = Flow {
            wrap,
            at: wrap.first,
            line: 0.0,
        };
        for (index, word) in items.iter().enumerate() {
            let text = measure(ui, word.into(), (width - pad - CROSS).max(24.0));
            let rect = flow.take(egui::vec2(pad + text + CROSS, height));
            placed(ui, rect, ("chip", word), |ui| chip(ui, index, word, width));
            bottom = f32::max(bottom, rect.bottom());
        }
        let size = if typing.is_some() {
            egui::vec2(110.0_f32.min(width - 12.0) + pad * 2.0, height)
        } else {
            let text = measure(ui, add_label.into(), f32::INFINITY);
            egui::vec2(pad * 2.0 + text, height)
        };
        let rect = flow.take(size);
        placed(ui, rect, "chip_add", |ui| add(ui, &mut typing, items));
        bottom = f32::max(bottom, rect.bottom());
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            if add_first {
                add(ui, &mut typing, items);
            }
            for (index, word) in items.iter().enumerate() {
                chip(ui, index, word, width);
            }
            if !add_first {
                add(ui, &mut typing, items);
            }
        });
    }
    if let Some(index) = taken {
        items.remove(index);
    }
    ui.data_mut(|d| match typing {
        Some(text) => {
            d.insert_temp(id, text);
        }
        None => d.remove::<String>(id),
    });
    (*items != before, bottom)
}

/// 입력한 글을 쉼표(전각 포함)로 갈라 알약마다 하나씩 더한다. 빈 조각과 이미 있는 말은 버린다
fn add_words(text: &str, items: &mut Vec<String>) {
    for part in text.split([',', '，']).map(str::trim) {
        if !part.is_empty() && !items.iter().any(|item| item == part) {
            items.push(part.to_owned());
        }
    }
}

/// 「트리거 추가」 알약의 점선 테두리
fn dashed_pill(ui: &egui::Ui, rect: egui::Rect) {
    const STEPS: usize = 8;
    let r = rect.height() / 2.0;
    let inner = rect.shrink2(egui::vec2(r, r));
    let mut path = Vec::new();
    for (center, from) in [
        (inner.right_center(), 270.0_f32),
        (inner.left_center(), 90.0),
    ] {
        for step in 0..=STEPS {
            let angle = (from + 180.0 * step as f32 / STEPS as f32).to_radians();
            path.push(center + egui::vec2(angle.cos(), angle.sin()) * r);
        }
    }
    path.push(path[0]);
    let color = ui
        .visuals()
        .widgets
        .noninteractive
        .fg_stroke
        .color
        .gamma_multiply(0.45);
    ui.painter().extend(egui::Shape::dashed_line(
        &path,
        egui::Stroke::new(1.0, color),
        4.0,
        3.0,
    ));
}

/// 트리거 알약 하나. 지우기는 오른쪽 ×를 눌렀을 때만이고, 설명도 × 위에서만 뜬다. (×를 눌렀는지, 몸을 눌렀는지)
fn trigger_chip(
    ui: &mut egui::Ui,
    word: &str,
    round: egui::CornerRadius,
    width: f32,
    remove_tip: &str,
) -> (bool, bool) {
    let height = ui.spacing().interact_size.y;
    let pad = ui.spacing().button_padding.x;
    let ink = ui.visuals().text_color();
    let galley = egui::WidgetText::from(word).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (width - pad - CROSS).max(24.0),
        egui::TextStyle::Button,
    );
    let size = egui::vec2(pad + galley.size().x + CROSS, height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let cross = egui::Rect::from_min_max(egui::pos2(rect.right() - CROSS, rect.top()), rect.max);
    let target = ui.interact(cross, response.id.with("cross"), egui::Sense::click());
    if response.hovered() || target.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
    }
    let lift = egui::tv::begin(ui);
    let fill = if response.hovered() || target.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        ui.visuals().widgets.inactive.weak_bg_fill
    };
    ui.painter().rect_filled(rect, round, fill);
    ui.painter().galley(
        egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    let center = cross.center();
    if target.hovered() {
        ui.painter()
            .circle_filled(center, 7.0, ui.visuals().widgets.active.weak_bg_fill);
    }
    let stroke = egui::Stroke::new(
        1.4,
        if target.hovered() {
            ui.visuals().strong_text_color()
        } else {
            ink.gamma_multiply(0.75)
        },
    );
    for dx in [-2.6, 2.6] {
        ui.painter().line_segment(
            [center + egui::vec2(-dx, -2.6), center + egui::vec2(dx, 2.6)],
            stroke,
        );
    }
    // 글자와 ×까지 그린 뒤에 불러야 알약과 함께 커진다
    // ×에 올려도 알약 전체가 올라온 채로 있어야 한다(몸에서 ×로 옮길 때 작아지지 않게)
    if let Some(lift) = lift {
        egui::tv::end(ui, lift, &response.union(target.clone()), round);
    }
    let removed = target.on_hover_text(remove_tip).clicked();
    (removed, response.clicked())
}

/// 손잡이를 어떻게 그릴지
struct Grip {
    /// 카드에 마우스가 올라와 있다
    hot: bool,
    movable: bool,
    ghost: bool,
    /// 왼쪽으로 늘어난 길이
    ext: f32,
    /// 늘어남의 진행(0~1)
    reach: f32,
}

impl Grip {
    /// 카드 `card`(틀 안쪽 내용 영역)의 왼쪽 안쪽 여백에 세로로 길게 둔다. 이 위에서만 손가락 커서다
    fn at(&self, ui: &mut egui::Ui, card: egui::Rect) -> Option<egui::Response> {
        if !self.movable {
            return None;
        }
        let sense = if self.ghost {
            egui::Sense::hover()
        } else {
            egui::Sense::drag()
        };
        // 늘어난 왼쪽 띠의 가운데에 짧은 막대를 둔다. 길이는 카드 높이의 4할(14~30)
        let length = (card.height() * 0.4).clamp(14.0, 30.0);
        let center = egui::pos2(card.left() - 8.0 - self.ext / 2.0, card.center().y);
        let bar = egui::Rect::from_center_size(center, egui::vec2(GRIP_WIDTH, length));
        let wide = bar.expand2(egui::vec2(
            (self.ext / 2.0 - GRIP_WIDTH / 2.0).max(0.0) + 2.0,
            6.0,
        ));
        let response = ui.interact(wide, ui.scope_id().with("grip"), sense);
        let held = response.dragged();
        if (response.hovered() || held) && (self.hot || held) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if self.ghost || self.hot || held {
            // 커서가 막대 위에 있어도 색은 그대로다(손가락 커서만 바뀐다)
            let color = ui.visuals().weak_text_color().gamma_multiply(0.7);
            ui.painter()
                .rect_filled(bar, GRIP_WIDTH / 2.0, color.gamma_multiply(self.reach));
        }
        Some(response)
    }
}

/// 빼기 ×의 자리: 오른쪽 끝, 높이는 한 줄 카드의 줄 가운데. 편 카드와 끈 카드도 같은 자리라 접고 펴는 동안 움직이지 않는다
fn remove_at(card: egui::Rect, thumbnails: bool) -> egui::Pos2 {
    let line = if thumbnails { SMALL_THUMB.y } else { ROW };
    egui::pos2(card.right() - 7.0, card.top() + line / 2.0)
}

/// 카드에 마우스를 올렸을 때만 나오는 빼기 단추
fn remove_button(ui: &mut egui::Ui, card: egui::Rect, at: egui::Pos2) -> bool {
    if !ui.rect_contains_pointer(card.expand(8.0)) {
        return false;
    }
    let rect = egui::Rect::from_center_size(at, egui::Vec2::splat(18.0));
    let response = ui.interact(rect, ui.scope_id().with("remove"), egui::Sense::click());
    let line = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    // 그림 위에서도 보이게 불투명한 원에 테두리를 두른다
    let fill = if ui.visuals().dark_mode {
        egui::Color32::from_gray(58)
    } else {
        egui::Color32::WHITE
    };
    ui.painter().circle(
        at,
        9.0,
        fill,
        egui::Stroke::new(1.0, egui::Color32::from_black_alpha(70)),
    );
    let stroke = egui::Stroke::new(1.4, line);
    for dx in [-3.2, 3.2] {
        ui.painter().line_segment(
            [at + egui::vec2(-dx, -3.2), at + egui::vec2(dx, 3.2)],
            stroke,
        );
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
    }
    response.on_hover_text(t!("editor.lora.remove")).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_stays_inside_the_written_range() {
        assert_eq!(drag_range((Some(0.4), Some(0.8)), true), 0.4..=0.8);
        assert_eq!(drag_range((None, Some(0.8)), true), -10.0..=0.8);
        assert_eq!(drag_range((Some(0.4), None), true), 0.4..=10.0);
        assert_eq!(drag_range((None, None), true), -10.0..=10.0);
        // 거꾸로 적힌 범위는 없는 것으로 본다
        assert_eq!(drag_range((Some(1.0), Some(0.5)), true), -10.0..=10.0);
        assert_eq!(drag_range((Some(0.4), Some(0.8)), false), -10.0..=10.0);
    }

    #[test]
    fn enter_splits_comma_text_into_one_chip_per_word() {
        let mut items = vec!["눈".to_owned()];
        add_words(" 고양이 , 눈,, 토끼, 강", &mut items);
        assert_eq!(items, ["눈", "고양이", "토끼", "강"]);
        // 쉼표가 없으면 말 하나, 전각 쉼표와 끝의 쉼표도 같다
        add_words("여우，", &mut items);
        add_words("  ", &mut items);
        assert_eq!(items.last().map(String::as_str), Some("여우"));
        assert_eq!(items.len(), 5);
    }

    #[test]
    fn typed_commas_become_separate_triggers() {
        assert_eq!(
            words(" soft light, , niceday,film grain,"),
            ["soft light", "niceday", "film grain"]
        );
    }
}
