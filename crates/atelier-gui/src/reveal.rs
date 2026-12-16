//! 큰 그림 칸의 그림이 바뀔 때의 겹침. 생성 중간 모습에서 결과로 넘어갈 때는 결과가 살짝 커졌다 제자리에 앉는다.

use eframe::egui::{self, Rect, TextureHandle};

/// 생성 완료 전환의 겹침 시간과 별점·정보가 나타나는 구간
const DONE: f32 = 0.35;
const INFO_FROM: f32 = 0.15;
const INFO_LASTS: f32 = 0.30;
/// 결과를 손으로 바꿀 때의 겹침, 중간 모습이 처음 뜨거나 취소로 돌아갈 때의 겹침
const STEP: f32 = crate::anim::MOVE;
const PREVIEW: f32 = 0.25;

#[derive(Clone)]
struct Seen {
    key: String,
    generating: bool,
    now: TextureHandle,
    before: Option<(TextureHandle, Rect)>,
    area: Rect,
    since: f64,
    lasts: f32,
    landing: bool,
    finished: f64,
    work: String,
    /// 중간 모습을 보이기 전에 있던 그림
    base: Option<String>,
    pass: u64,
}

/// 한 번에 한 작품의 것만 쥔다. 다른 작품으로 가면 앞 텍스처는 놓인다
fn id() -> egui::Id {
    egui::Id::unique("reveal")
}

fn ease(t: f32) -> f32 {
    egui::emath::easing::cubic_out(t.clamp(0.0, 1.0))
}

/// 비율을 지키며 칸 안에 맞춘 자리. 가로로는 가운데, 세로로는 위에 붙는다
pub fn fit(texture: &TextureHandle, space: Rect) -> Rect {
    crate::images::fit(space, Some(texture.size_vec2()))
}

/// `key`의 그림을 `space`에 그리고 자리를 돌려준다. 아직 읽는 중(`None`)이면 앞 그림을 그대로 둔다.
/// `generating`은 지금 그리는 것이 생성 중간 모습인지다.
pub fn show(
    ui: &egui::Ui,
    work: &str,
    key: &str,
    texture: Option<TextureHandle>,
    generating: bool,
    space: Rect,
) -> Option<Rect> {
    let now = ui.input(|i| i.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let mut seen: Option<Seen> = ui
        .data(|d| d.get_temp::<Seen>(id()))
        .filter(|s| s.work == work);
    // 안 보이던 동안 바뀐 것은 돌아왔을 때 다시 재생하지 않는다
    let away = seen.as_ref().is_some_and(|s| pass > s.pass + 2);
    if let Some(texture) = texture {
        match seen.as_mut() {
            // 같은 그림이거나 중간 모습의 다음 장면이면 텍스처만 새것으로 둔다
            Some(seen) if seen.key == key => {
                seen.now = texture;
                seen.area = fit(&seen.now, space);
            }
            _ => {
                let old = seen.take();
                let from_preview = !generating && old.as_ref().is_some_and(|o| o.generating);
                let base = if generating {
                    old.as_ref()
                        .map(|o| {
                            if o.generating {
                                o.base.clone()
                            } else {
                                Some(o.key.clone())
                            }
                        })
                        .unwrap_or_default()
                } else {
                    None
                };
                // 취소·실패는 앞 그림이 돌아올 뿐이라 앉는 효과를 쓰지 않는다
                let cancelled =
                    from_preview && old.as_ref().is_some_and(|o| o.base.as_deref() == Some(key));
                let completed = from_preview && !cancelled;
                let lasts = if completed {
                    DONE
                } else if generating || cancelled {
                    PREVIEW
                } else {
                    STEP
                };
                let finished = if completed {
                    now
                } else {
                    old.as_ref().map_or(now - 1000.0, |o| o.finished)
                };
                seen = Some(Seen {
                    key: key.to_owned(),
                    generating,
                    area: fit(&texture, space),
                    now: texture,
                    before: old.map(|o| (o.now, o.area)),
                    since: now,
                    lasts,
                    landing: completed,
                    finished,
                    work: work.to_owned(),
                    base,
                    pass,
                });
            }
        }
    }
    let mut seen = seen?;
    seen.pass = pass;
    if away {
        (seen.before, seen.since, seen.finished) = (None, now - 1000.0, now - 1000.0);
    }
    let t = ((now - seen.since) as f32 / seen.lasts).clamp(0.0, 1.0);
    let p = ease(t);
    let draw = |texture: &TextureHandle, rect: Rect, opacity: f32| {
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(opacity);
        crate::theme::picture(&painter, texture.id(), rect);
    };
    let target = fit(&seen.now, space);
    let corner = crate::theme::radius().min(target.width().min(target.height()) / 4.0);
    let shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: egui::Color32::from_black_alpha(55),
    };
    // 비율이 다른 그림으로 바뀔 때는 그림자도 함께 넘어간다
    match seen
        .before
        .as_ref()
        .filter(|(_, area)| t < 1.0 && (area.size() - target.size()).length() >= 1.0)
    {
        Some((_, area)) => {
            let faded = |by: f32| egui::epaint::Shadow {
                color: shadow.color.gamma_multiply(by),
                ..shadow
            };
            ui.painter().add(faded(1.0 - p * p).as_shape(*area, corner));
            ui.painter().add(faded(p).as_shape(target, corner));
        }
        // 앞 그림이 없으면 고스트(읽는 동안 그 자리에 있던 판) 위로 그림이 겹쳐 나타나고, 그림자도 함께 짙어진다
        None if seen.before.is_none() && t < 1.0 => {
            crate::images::ghost(ui, target, 1.0 - p);
            let faded = egui::epaint::Shadow {
                color: shadow.color.gamma_multiply(p),
                ..shadow
            };
            ui.painter().add(faded.as_shape(target, corner));
        }
        None => {
            ui.painter().add(shadow.as_shape(target, corner));
        }
    }
    if t < 1.0 {
        ui.ctx().request_repaint();
        if let Some((before, area)) = &seen.before {
            // 자리가 같으면 뒤에 두고 새 그림이 덮는다(중간에 어두워지지 않는다). 비율이 다르면 삐져나온
            // 부분이 끝에서 뚝 사라지므로 옅어지며 물러난다
            let same = (area.size() - fit(&seen.now, space).size()).length() < 1.0;
            draw(before, *area, if same { 1.0 } else { 1.0 - p * p });
        }
    } else {
        seen.before = None;
    }
    // 결과 그림 층만 살짝 컸다가 앉는다. 앞 그림이 없으면 겹침만 한다
    let grow = if seen.landing && seen.before.is_some() {
        1.0 + 0.02 * (1.0 - p)
    } else {
        1.0
    };
    draw(
        &seen.now,
        Rect::from_center_size(target.center(), target.size() * grow),
        p,
    );
    ui.data_mut(|d| d.insert_temp(id(), seen));
    Some(target)
}

/// 보일 그림이 없는 화면(결과 없는 테이크)에서 부른다. 방금까지 있던 그림이 서서히 사라진다.
pub fn leave(ui: &egui::Ui, work: &str) {
    let now = ui.input(|i| i.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let Some(mut seen) = ui
        .data(|d| d.get_temp::<Seen>(id()))
        .filter(|s| s.work == work)
    else {
        return;
    };
    if !seen.key.is_empty() {
        // 안 보이던 동안의 것은 다시 보이지 않는다
        if pass > seen.pass + 2 {
            ui.data_mut(|d| d.remove::<Seen>(id()));
            return;
        }
        (
            seen.key,
            seen.since,
            seen.lasts,
            seen.landing,
            seen.generating,
        ) = (String::new(), now, STEP, false, false);
        seen.before = None;
    }
    seen.pass = pass;
    let t = ((now - seen.since) as f32 / seen.lasts).clamp(0.0, 1.0);
    if t >= 1.0 {
        ui.data_mut(|d| d.remove::<Seen>(id()));
        return;
    }
    ui.ctx().request_repaint();
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(1.0 - ease(t));
    crate::theme::picture(&painter, seen.now.id(), seen.area);
    ui.data_mut(|d| d.insert_temp(id(), seen));
}

/// 그림 아래 별점·정보가 보이는 정도. 생성 중에는 감추고 완료 뒤에 옅게 나타난다.
pub fn info(ui: &egui::Ui, work: &str, generating: bool) -> f32 {
    if generating {
        return 0.0;
    }
    let now = ui.input(|i| i.time);
    let seen = ui
        .data(|d| d.get_temp::<Seen>(id()))
        .filter(|s| s.work == work);
    // 결과를 읽는 동안 아직 중간 모습이면 계속 감춘다
    if seen.as_ref().is_some_and(|s| s.generating) {
        return 0.0;
    }
    let finished = seen.map_or(now - 1000.0, |s| s.finished);
    let t = ((now - finished) as f32 - INFO_FROM) / INFO_LASTS;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    ease(t)
}
