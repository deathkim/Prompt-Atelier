//! 고를 수 있는 항목의 공용 키 조작: 방향키·WASD로 옮기고 Enter로 열고 Delete로 지우고 Esc로 물러난다.
//! Home·End는 처음·끝 항목, PgUp·PgDn은 한 화면만큼 옮긴다.
//!
//! 글 칸에서 쓰는 중에는 아무것도 가져가지 않는다. 겹친 화면에서는 위층(확인 창·펼친 목록)이 먼저라
//! 아래층은 부르지 않는다.

use eframe::egui::{self, Key, Modifiers};

#[derive(Default, Clone, Copy)]
pub struct Nav {
    pub dx: isize,
    pub dy: isize,
    pub enter: bool,
    pub space: bool,
    pub delete: bool,
    pub escape: bool,
    pub home: bool,
    pub end: bool,
    /// PgDn이면 +1, PgUp이면 -1(누른 수만큼)
    pub page: isize,
}

impl Nav {
    /// 고른 자리를 옮기는 키가 있었는지
    pub fn moving(&self) -> bool {
        self.dx != 0 || self.dy != 0 || self.home || self.end || self.page != 0
    }
}

/// 한 줄 목록에서 Home·End·PgUp·PgDn을 반영한 자리. 위아래 키는 부른 쪽이 따로 다룬다.
/// `page`는 한 화면에 보이는 줄 수다. 끝에서 멈춘다
pub fn jumped(at: usize, nav: Nav, count: usize, page: usize) -> usize {
    if count == 0 {
        return at;
    }
    let last = count - 1;
    if nav.home {
        0
    } else if nav.end {
        last
    } else {
        (at as isize + nav.page * page.max(1) as isize).clamp(0, last as isize) as usize
    }
}

fn count(input: &mut egui::InputState, arrow: Key, letter: Key) -> isize {
    // Ctrl과 함께 누른 것은 다른 단축키다
    (input.count_and_consume_key(Modifiers::NONE, arrow)
        + input.count_and_consume_key(Modifiers::NONE, letter)) as isize
}

/// 누르고 있어 되풀이되는 입력은 세지 않는다
fn once(input: &mut egui::InputState, wanted: Key) -> bool {
    let first = input.events.iter().any(|event| matches!(event,
        egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if *key == wanted && modifiers.is_none()));
    first && input.consume_key(Modifiers::NONE, wanted)
}

fn typed_id(ctx: &egui::Context) -> egui::Id {
    // 초점은 창마다 따로 있다. 메인 창의 글 칸이 새 창 뷰어의 키를 막지 않게 나눈다
    egui::Id::unique(("keys_were_typing", ctx.viewport_id()))
}

/// 화면을 다 그린 뒤에 부른다. 한 줄 글 칸은 Enter·Esc를 받으면 그 화면에서 바로 초점을 놓으므로,
/// 직전에 글 칸을 쓰고 있었는지 기억해야 그 키가 단축키로 새지 않는다.
pub fn remember(ctx: &egui::Context) {
    let typing = ctx.text_edit_focused();
    let id = typed_id(ctx);
    ctx.data_mut(|d| d.insert_temp(id, typing));
}

fn typing(ctx: &egui::Context) -> bool {
    let id = typed_id(ctx);
    ctx.text_edit_focused() || ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
}

/// 0~5 숫자 키: 보는 결과의 별점(0은 지움). 글 칸에서 쓰는 중에는 받지 않는다
pub fn rating(ctx: &egui::Context) -> Option<u8> {
    if typing(ctx) {
        return None;
    }
    let keys = [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
    ];
    ctx.input_mut(|i| (0..).zip(keys).find(|(_, key)| once(i, *key)))
        .map(|(value, _)| value)
}

/// 글 칸 밖에서 누른 Ctrl+Z
pub fn undo(ctx: &egui::Context) -> bool {
    // `consume_key`는 Shift·Alt가 더 눌린 것도 받아, 「다시 실행」으로 누른 키까지 가져간다
    let plain = |i: &egui::InputState| {
        i.events.iter().any(|event| {
            matches!(event,
                egui::Event::Key { key: Key::Z, pressed: true, repeat: false, modifiers, .. }
                    if modifiers.command && !modifiers.shift && !modifiers.alt)
        })
    };
    !typing(ctx) && ctx.input_mut(|i| plain(i) && i.consume_key(Modifiers::COMMAND, Key::Z))
}

/// 좌우만. 가리키고 있는 부품(세그먼트)이 화면보다 먼저 가져갈 때 쓴다.
pub fn sideways(ctx: &egui::Context) -> isize {
    if typing(ctx) {
        return 0;
    }
    ctx.input_mut(|i| count(i, Key::ArrowRight, Key::D) - count(i, Key::ArrowLeft, Key::A))
}

pub fn read(ctx: &egui::Context) -> Nav {
    if typing(ctx) {
        return Nav::default();
    }
    // 단추에 초점이 있으면 Enter는 그 단추의 것이다
    let focused = ctx.memory(|m| m.focused());
    let nav = ctx.input_mut(|i| Nav {
        dx: count(i, Key::ArrowRight, Key::D) - count(i, Key::ArrowLeft, Key::A),
        dy: count(i, Key::ArrowDown, Key::S) - count(i, Key::ArrowUp, Key::W),
        enter: focused.is_none() && once(i, Key::Enter),
        space: focused.is_none() && once(i, Key::Space),
        delete: once(i, Key::Delete),
        escape: once(i, Key::Escape),
        home: i.consume_key(Modifiers::NONE, Key::Home),
        end: i.consume_key(Modifiers::NONE, Key::End),
        page: i.count_and_consume_key(Modifiers::NONE, Key::PageDown) as isize
            - i.count_and_consume_key(Modifiers::NONE, Key::PageUp) as isize,
    });
    // 항목을 옮기면 남아 있던 단추 초점은 놓는다(방향키가 초점까지 옮기지 않게)
    if let Some(id) = focused.filter(|_| nav.moving()) {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
    nav
}

/// 마우스가 마지막으로 있던 곳과, 키보드를 쓰느라 올림 표시를 거둔 상태인지
#[derive(Clone, Copy, Default)]
struct Point {
    last: Option<egui::Pos2>,
    hidden: bool,
}

/// 강조는 하나만: 옮기는 키를 누르면 마우스의 올림 표시를 거두고(마우스가 나간 것으로 알린다),
/// 마우스를 다시 쓰면 키보드 커서를 감춘다. 목록·판마다 따로 하지 않고 입력이 들어오는 곳에서 한다
pub fn one_point(ctx: &egui::Context, input: &mut egui::RawInput) {
    use egui::Event;
    let id = egui::Id::unique("one_point");
    let mut point: Point = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    // 글을 쓰는 중의 방향키와 끌고 있는 중은 그대로 둔다
    let keep = typing(ctx) || ctx.input(|i| i.pointer.any_down());
    let mut events = Vec::with_capacity(input.events.len() + 1);
    for event in input.events.drain(..) {
        let mut after = None;
        match &event {
            Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => {
                point = Point {
                    last: Some(*pos),
                    hidden: false,
                };
                crate::widgets::mouse_used(ctx);
            }
            Event::PointerGone => point = Point::default(),
            // 휠만 굴리면 마우스가 있는 곳을 다시 알려야 그 목록이 구른다
            Event::MouseWheel { .. } => {
                if let Some(pos) = point.last.filter(|_| point.hidden) {
                    events.push(Event::PointerMoved(pos));
                    point.hidden = false;
                }
                crate::widgets::mouse_used(ctx);
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if !keep
                && !point.hidden
                && modifiers.is_none()
                && moves(*key)
                && point.last.is_some() =>
            {
                after = Some(Event::PointerGone);
                point.hidden = true;
            }
            _ => {}
        }
        events.push(event);
        events.extend(after);
    }
    input.events = events;
    ctx.data_mut(|d| d.insert_temp(id, point));
}

fn moves(key: Key) -> bool {
    matches!(
        key,
        Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::W
            | Key::A
            | Key::S
            | Key::D
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
    )
}

/// 격자에서 옮긴 뒤의 자리. 가리키는 것이 없으면 첫 항목부터. 끝에서는 멈춘다.
/// `rows`는 한 화면에 보이는 줄 수(PgUp·PgDn이 옮기는 만큼)
pub fn in_grid(
    at: Option<usize>,
    nav: Nav,
    columns: usize,
    count: usize,
    rows: usize,
) -> Option<usize> {
    if count == 0 || !nav.moving() {
        return at.filter(|a| *a < count);
    }
    if nav.home || nav.end {
        return Some(jumped(0, nav, count, 1));
    }
    let Some(at) = at.filter(|a| *a < count) else {
        return Some(0);
    };
    if nav.page != 0 {
        // 같은 열을 지키며 한 화면만큼. 끝 줄에서는 마지막 항목에 멈춘다
        return Some(jumped(at, nav, count, rows.max(1) * columns.max(1)));
    }
    Some(crate::widgets::moved(
        at,
        nav.dx + nav.dy * columns.max(1) as isize,
        count,
    ))
}

/// 고른 줄이 보이게 하는 스크롤 위치. 이미 보이면 `None`.
pub fn follow(row: usize, stride: f32, height: f32, offset: f32, view: f32) -> Option<f32> {
    let top = row as f32 * stride;
    if top < offset {
        Some(top)
    } else if top + height > offset + view {
        Some((top + height - view).max(0.0))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(dx: isize, dy: isize) -> Nav {
        Nav {
            dx,
            dy,
            ..Nav::default()
        }
    }

    #[test]
    fn grid_movement_stops_at_the_ends() {
        assert_eq!(in_grid(None, step(0, 1), 3, 7, 2), Some(0));
        assert_eq!(in_grid(Some(1), step(0, 1), 3, 7, 2), Some(4));
        assert_eq!(in_grid(Some(5), step(0, 1), 3, 7, 2), Some(6));
        assert_eq!(in_grid(Some(0), step(-1, 0), 3, 7, 2), Some(0));
        assert_eq!(in_grid(Some(9), step(0, 0), 3, 7, 2), None);
        assert_eq!(in_grid(None, step(1, 0), 3, 0, 2), None);
        assert_eq!(follow(0, 100.0, 90.0, 50.0, 300.0), Some(0.0));
        assert_eq!(follow(3, 100.0, 90.0, 0.0, 300.0), Some(90.0));
        assert_eq!(follow(1, 100.0, 90.0, 0.0, 300.0), None);
    }

    #[test]
    fn home_end_and_page_keys_jump_and_stop_at_the_ends() {
        let key = |home: bool, end: bool, page: isize| Nav {
            home,
            end,
            page,
            ..Nav::default()
        };
        // 격자 3열, 25개, 한 화면 2줄
        assert_eq!(in_grid(Some(10), key(true, false, 0), 3, 25, 2), Some(0));
        assert_eq!(in_grid(None, key(false, true, 0), 3, 25, 2), Some(24));
        assert_eq!(in_grid(Some(4), key(false, false, 1), 3, 25, 2), Some(10));
        assert_eq!(in_grid(Some(22), key(false, false, 1), 3, 25, 2), Some(24));
        assert_eq!(in_grid(Some(4), key(false, false, -1), 3, 25, 2), Some(0));
        // 한 줄 목록
        assert_eq!(jumped(3, key(false, false, 1), 10, 4), 7);
        assert_eq!(jumped(3, key(false, true, 0), 10, 4), 9);
        assert_eq!(jumped(3, key(false, false, -2), 10, 4), 0);
    }
}
