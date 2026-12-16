//! 작업 화면의 이미지를 크게 보는 별도 창. 하나만 열리고, 화면에서 고른 이미지를 따라 바뀐다.

use crate::app::{Action, App, Leave};
use crate::images::Picture;
use atelier_core::config::ImageView;
use atelier_core::model::ResultItem;
use atelier_core::t;
use eframe::egui;
use serde_json::json;
use std::path::{Path, PathBuf};

/// 원본을 그대로 보되, 이보다 큰 변은 줄여 읽는다. 그래픽 장치의 한계가 더 작으면 그 값을 쓴다.
const LARGEST_SIDE: usize = 8192;
/// 마지막으로 그린 그림과 자리
const LAST: &str = "viewer_last";

#[derive(Default)]
pub struct Viewer {
    window: SideWindow,
    /// 켜 있으면 창에 맞추고, 끄면 `zoom` 배율(1.0 = 원본 크기)
    actual: bool,
    zoom: f32,
    offset: egui::Vec2,
    /// 화면에 그려진 배율과 자리. 목표를 부드럽게 따라간다
    drawn: Option<(f32, egui::Vec2)>,
    /// 넘기기 전의 그림, 그 자리, 넘긴 시각. 새 그림이 다 읽힌 뒤에 겹쳐 바꾼다
    previous: Option<(egui::TextureHandle, egui::Rect, f64)>,
    /// 지금 화면에 있는 그림과 자리
    last: Option<(PathBuf, egui::TextureHandle, egui::Rect)>,
    shown: Option<PathBuf>,
    /// 큰 보기에서 보는 결과의 번호. 없으면 작업 화면에서 고른 결과. 작품 전체의 결과를 넘겨 본다
    pub cursor: Option<String>,
    /// 저장하지 않은 편집 때문에 편집 화면이 따라가지 못한 그림. 저장한 뒤 뒤늦게 옮기지 않는다
    pub refused: Option<String>,
    /// 직접 그린 틀의 새 창에 Windows 11의 둥근 모서리를 입혔는지
    rounded: bool,
    /// 새 창 뷰어에서 시작한 제거 확인. 확인 창을 뷰어 창 위에 그린다
    pub asking: bool,
    /// 갤러리에서 연 것. 닫으면 갤러리로 돌아간다
    pub from_gallery: bool,
    /// 이번 화면에 그림이 놓인 자리. 그 위에 놓이는 글자는 흰 글자와 그림자로 그린다
    pub covered: Option<egui::Rect>,
    /// 창 안 전체 보기에서 바탕에 깐 그림. 위 줄의 글자색을 고를 때 본다
    pub behind: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// 최대화하지 않았을 때의 위치와 크기 (x, y, 너비, 높이)
    rect: [f32; 4],
    maximized: bool,
}

/// 창에서 읽은 값으로 저장할 상태를 정한다. 최대화·최소화·전체 화면의 크기는 원래 크기로 삼지 않는다.
fn track(previous: Option<Place>, now: [f32; 4], maximized: bool, hidden: bool) -> Option<Place> {
    if hidden {
        previous
    } else if maximized {
        Some(Place {
            rect: previous.map_or(DEFAULT_RECT, |p| p.rect),
            maximized: true,
        })
    } else {
        Some(Place {
            rect: now,
            maximized: false,
        })
    }
}

const DEFAULT_RECT: [f32; 4] = [100.0, 60.0, 900.0, 900.0];

fn place_file(root: &Path) -> PathBuf {
    atelier_core::paths::config(root).join("window.json")
}

/// `config\window.json`의 한 칸. 창 위치와 목록 크기처럼 잃어도 되는 화면 상태를 둔다.
pub fn load_state(root: &Path, key: &str) -> Option<serde_json::Value> {
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(place_file(root)).ok()?).ok()?;
    value.get(key).cloned()
}

pub fn save_state(root: &Path, key: &str, content: serde_json::Value) {
    let mut all = std::fs::read(place_file(root))
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| json!({}));
    all[key] = content;
    // 못 적어도 작업에는 지장이 없다
    if let Ok(data) = serde_json::to_vec_pretty(&all) {
        let _ = atelier_core::util::atomic_write(&place_file(root), &data);
    }
}

/// 예전 형식(숫자 네 개)은 최대화한 크기가 섞여 저장됐을 수 있어 읽지 않는다.
fn load_place(root: &Path, key: &str) -> Option<Place> {
    let value = load_state(root, key)?;
    let list = value["rect"].as_array()?;
    let numbers: Vec<f32> = list
        .iter()
        .filter_map(|v| v.as_f64().map(|n| n as f32))
        .collect();
    Some(Place {
        rect: numbers.try_into().ok()?,
        maximized: value["maximized"].as_bool().unwrap_or(false),
    })
}

fn save_place(root: &Path, key: &str, place: Place) {
    save_state(
        root,
        key,
        json!({"rect": place.rect, "maximized": place.maximized}),
    );
}

/// 본 창의 위치와 크기를 `config\window.json`의 "main"에 적는다. 바뀌었고 마우스를 놓은 때만 적어, 끌며 늘이는 동안은 쓰지 않는다
#[derive(Default)]
pub struct MainPlace {
    now: Option<Place>,
    saved: Option<Place>,
}

impl MainPlace {
    /// 처음 창을 만들 때: 저장한 위치와 크기를 넣는다. 화면 밖으로 나간 위치는 크기만 쓴다
    pub fn restore(builder: egui::ViewportBuilder, root: &Path) -> egui::ViewportBuilder {
        let Some(Place {
            rect: [x, y, w, h],
            maximized,
        }) = load_place(root, "main")
        else {
            return builder;
        };
        let sized = builder
            .with_inner_size([w.max(900.0), h.max(600.0)])
            .with_maximized(maximized);
        if x > -8000.0 && x < 8000.0 && y > -100.0 && y < 4000.0 {
            sized.with_position([x, y])
        } else {
            sized
        }
    }

    /// 프레임마다 부른다
    pub fn observe(&mut self, ctx: &egui::Context, root: &Path) {
        let info = ctx.input(|i| i.viewport().clone());
        if let (Some(outer), Some(inner)) = (info.outer_rect, info.inner_rect) {
            let hidden = info.minimized == Some(true) || info.fullscreen == Some(true);
            self.now = track(
                self.now,
                [outer.min.x, outer.min.y, inner.width(), inner.height()],
                info.maximized == Some(true),
                hidden,
            );
        }
        let held = ctx.input(|i| i.pointer.any_down());
        if !held && self.now.is_some() && self.now != self.saved && !cfg!(feature = "tour") {
            save_place(
                root,
                "main",
                self.now.unwrap_or(Place {
                    rect: DEFAULT_RECT,
                    maximized: false,
                }),
            );
            self.saved = self.now;
        }
    }
}

/// 본 창과 따로 여는 창의 열림 상태와 위치
#[derive(Default)]
pub struct SideWindow {
    open: bool,
    /// 지금 창의 상태. 닫을 때 저장한다
    place: Option<Place>,
    loaded_place: bool,
    /// 창을 열 때의 상태. 열려 있는 동안 바꾸지 않는다. egui는 창 설정의 값이 달라지면 창에 다시
    /// 적용하므로, 읽은 크기를 되돌려 넣으면 최대화와 '원래 크기로'가 깨진다
    start: Option<Place>,
}

impl SideWindow {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 창을 연다. 이미 열려 있으면 앞으로 가져온다.
    pub fn open(&mut self, ctx: &egui::Context, root: &Path, id: egui::ViewportId, key: &str) {
        if self.open {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        }
        if !self.loaded_place {
            self.place = load_place(root, key);
            self.loaded_place = true;
        }
        if !self.open {
            self.start = self.place;
        }
        self.open = true;
    }

    pub fn close(&mut self, root: &Path, key: &str) {
        if std::mem::take(&mut self.open)
            && let Some(place) = self.place
        {
            save_place(root, key, place);
        }
    }

    /// 저장한 위치와 크기를 넣은 창 설정
    pub fn builder(
        &self,
        ctx: &egui::Context,
        title: String,
        initial: [f32; 2],
    ) -> egui::ViewportBuilder {
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_min_inner_size([320.0, 240.0])
            .with_icon(crate::app_icon());
        let monitor = ctx
            .input(|i| i.viewport().monitor_size)
            .unwrap_or(egui::vec2(1920.0, 1080.0));
        match self.start {
            // 저장한 위치가 지금 화면에서 너무 벗어나 있으면 크기만 쓴다
            Some(Place {
                rect: [x, y, w, h],
                maximized,
            }) => {
                let sized = builder
                    .with_inner_size([w.max(320.0), h.max(240.0)])
                    .with_maximized(maximized);
                if x > -monitor.x * 2.0
                    && x < monitor.x * 3.0
                    && y > -monitor.y
                    && y < monitor.y * 2.0
                {
                    sized.with_position([x, y])
                } else {
                    sized
                }
            }
            None => builder.with_inner_size(initial),
        }
    }

    /// 그 창을 그리는 동안 부른다. 닫기를 눌렀으면 `true`.
    pub fn watch(&mut self, ui: &egui::Ui) -> bool {
        let (closing, info) = ui
            .ctx()
            .input(|i| (i.viewport().close_requested(), i.viewport().clone()));
        if let (Some(outer), Some(inner)) = (info.outer_rect, info.inner_rect) {
            let hidden = info.minimized == Some(true) || info.fullscreen == Some(true);
            self.place = track(
                self.place,
                [outer.min.x, outer.min.y, inner.width(), inner.height()],
                info.maximized == Some(true),
                hidden,
            );
        }
        closing
    }
}

impl Viewer {
    pub fn is_open(&self) -> bool {
        self.window.is_open()
    }

    /// 창을 연다. 이미 열려 있으면 앞으로 가져온다.
    pub fn open(&mut self, ctx: &egui::Context, root: &Path) {
        if !self.is_open() {
            crate::anim::restart_appear(ctx, egui::Id::unique(ARRIVED));
            self.rounded = false;
        }
        self.window.open(ctx, root, id(), "viewer");
    }

    /// 보여 줄 그림이 바뀌면 앞의 그림을 기억해 겹쳐 넘긴다
    fn turn_to(&mut self, ctx: &egui::Context, path: &Path) {
        if self.shown.as_deref() != Some(path) {
            ctx.request_repaint();
            self.shown = Some(path.to_path_buf());
            self.drawn = None;
            self.reset_view();
        }
    }

    /// 지운 이미지가 겹쳐 넘기기에 남지 않게 한다
    pub fn forget_picture(&mut self) {
        (self.previous, self.last) = (None, None);
    }

    fn reset_view(&mut self) {
        self.actual = false;
        self.zoom = 1.0;
        self.offset = egui::Vec2::ZERO;
    }
}

/// 창 안 전체 보기가 나타나고 사라지는 애니메이션의 이름
const INSIDE: &str = "viewer_inside";
/// 새 창 바탕의 겹침 상태 이름
const WINDOW_BACK: &str = "viewer_backdrop";
/// 새 창이 열린 시각. 그림이 떠오르는 데 쓴다
const ARRIVED: &str = "viewer_window_arrived";
/// 열릴 때 그림이 이 크기에서 떠오르고, 닫힐 때 이 크기로 가라앉는다
const RISE_FROM: f32 = 0.92;
/// 전체 보기가 열리는 동안 뒤의 편집 화면이 물러나는 정도
const RECEDE: f32 = 0.05;
/// 새 창의 위 줄(제목과 창 단추) 높이
const TITLE_ROW: f32 = 60.0;
/// 큰 보기 별점의 별 한 칸
const STAR_CELL: f32 = 20.0;
/// 아래 띠의 썸네일 높이와 한 번에 보이는 수
pub(crate) const STRIP_HEIGHT: f32 = 48.0;
/// 가운데에서 한쪽으로 보이는 썸네일의 최대 수(양쪽 합쳐 아홉)
pub(crate) const FAN_REACH: usize = 4;
/// 부채꼴: 첫 이웃의 기울기와 가장 먼 것의 기울기(도), 원근 거리
const FAN_FIRST: f32 = 24.75;
const FAN_LAST: f32 = 45.0;
const FAN_DEPTH: f32 = 260.0;
/// 첫 이웃까지의 거리와 그다음부터의 간격
const FAN_NEAR: f32 = 52.0;
const FAN_PITCH: f32 = 30.0;
/// 아래 띠와 바닥 사이(사용자 지시 2026-12-07: 하단 20), 그림과 띠(위 알약) 사이의 틈
const STRIP_FLOAT: f32 = 20.0;
const STRIP_GAP: f32 = 8.0;

/// 부채꼴의 짜임: 가운데에 선 그림의 번호, 양쪽에 보일 수, 가운데 그림의 높이, 움직임 기억의 이름
#[derive(Clone, Copy)]
pub(crate) struct FanLayout<'a> {
    pub current: usize,
    pub left: usize,
    pub right: usize,
    pub window: f32,
    pub height: f32,
    pub salt: &'a str,
    /// 끝에서 끝으로 이어 돈다(뷰어). 아니면 양 끝에서 멈추고 이웃만 보인다(편집 화면)
    pub looped: bool,
    /// 번호마다 흐리게 보일 것(성인용 그림). 비어 있으면 모두 또렷하다
    pub veiled: &'a [bool],
}

/// 부채꼴에 그려진 썸네일 하나: 누름을 받는 응답과, 돌리기 전의 자리·기울기
pub(crate) struct FanItem {
    pub index: usize,
    pub response: egui::Response,
    pub rect: egui::Rect,
    pub turn: f32,
    pub depth: f32,
    pub visible: f32,
}

/// 가운데에서 `a`칸 떨어진 썸네일의 가로 자리
pub(crate) fn fan_x(a: f32) -> f32 {
    if a <= 1.0 {
        FAN_NEAR * a
    } else {
        FAN_NEAR + (a - 1.0) * FAN_PITCH
    }
}

fn strip_height(thumbs: bool) -> f32 {
    if thumbs { STRIP_HEIGHT + 18.0 } else { 44.0 }
}

/// 맞춤 상태 그림의 위쪽 한계와 아래 띠의 바닥
#[derive(Clone, Copy)]
struct Edges {
    top: f32,
    floor: f32,
}

/// 확대한 그림의 자리(`center`에서 벗어난 만큼)를 창 밖으로 벌어지지 않게 묶는다. 창보다 작으면
/// 가운데에 두고, 창보다 커지는 순간에도 범위가 0에서부터 넓어져 튀지 않는다.
fn keep_inside(
    offset: egui::Vec2,
    picture: egui::Vec2,
    center: egui::Pos2,
    window: egui::Rect,
) -> egui::Vec2 {
    let half = picture / 2.0;
    let one = |offset: f32, half: f32, center: f32, near: f32, far: f32| {
        let low = (far - half - center).min(0.0);
        let high = (near + half - center).max(0.0);
        // 창보다 작은 쪽은 움직이지 않는다
        if half * 2.0 <= far - near {
            0.0
        } else {
            offset.clamp(low, high)
        }
    };
    egui::vec2(
        one(offset.x, half.x, center.x, window.left(), window.right()),
        one(offset.y, half.y, center.y, window.top(), window.bottom()),
    )
}

/// 아래 띠에서 묶음 사이를 가르는 세로선
fn divider(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (line, _) = ui.allocate_exact_size(egui::vec2(1.0, 30.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(line, 0.0, crate::look::palette(ui).line);
    ui.add_space(4.0);
}

fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("image-viewer")
}

impl App {
    pub fn viewer_window(&mut self, ctx: &egui::Context) {
        if !self.viewer.is_open() || self.config.image_view != ImageView::NewWindow {
            if !self.viewer.is_open() {
                (self.viewer.previous, self.viewer.last) = (None, None);
            }
            return;
        }
        // 보여 줄 것이 없어지면(작품을 닫음, 결과 없는 버전) 창을 닫는다
        let Some((path, caption, _)) = self.viewed_image() else {
            self.close_viewer();
            return;
        };
        self.viewer.turn_to(ctx, &path);
        // 앱의 창처럼 Windows 테두리 대신 직접 그린 위 줄을 쓴다(옵션에서 Windows 제목 표시줄을 고르지 않았으면)
        let own = crate::chrome::own();
        let builder = self
            .viewer
            .window
            .builder(ctx, t!("viewer.title"), [900.0, 900.0])
            .with_decorations(!own);
        let mut close = false;
        ctx.show_viewport_immediate(id(), builder, |ui, _class| {
            crate::chrome::resize_edges(ui.ctx());
            if own && !self.viewer.rounded {
                self.viewer.rounded = crate::shell::WindowHandle::round_titled(&t!("viewer.title"));
            }
            let closing = self.viewer.window.watch(ui);
            if self.global_keys(ui.ctx()) {
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            let (escape, left, right) = ui.ctx().input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::A),
                    i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::D),
                )
            });
            // 확인 창이나 메뉴가 떠 있으면 방향 키와 Esc는 그쪽의 것이다
            let free = self.modal.is_none() && !egui::Popup::is_any_open(ui.ctx());
            close = closing || (free && escape);
            if free && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                self.actions.push(Action::AskRemoveViewed);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            if free && self.rate_viewed(ui.ctx()) {
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            if free && (left || right) {
                self.actions
                    .push(Action::StepViewer(if left { -1 } else { 1 }));
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            let arrive =
                crate::anim::appear(ui.ctx(), egui::Id::unique(ARRIVED), crate::anim::MOVE);
            let rect = ui.available_rect_before_wrap();
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            self.viewer.covered = None;
            let edges = Edges {
                // 위 줄의 창 단추 아래에 아래 띠와 같은 틈을 둔다
                top: rect.top() + TITLE_ROW - 16.0,
                floor: rect.bottom(),
            };
            self.viewer_contents(&mut child, &path, &caption, false, edges, arrive);
            ui.allocate_rect(rect, egui::Sense::hover());
            if self.viewer.asking && self.modal.is_some() {
                let ctx = ui.ctx().clone();
                self.modal_ui(&ctx);
                if self.modal.is_none() {
                    self.viewer.asking = false;
                    // 닫힌 확인 창의 잔상이 본 창에 다시 그려지지 않게 한다
                    crate::app::forget_modal_trace(&ctx);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }
        });
        if close {
            self.close_viewer();
        }
    }

    /// (새 창이면) 바탕, 창 전체의 그림, 제목 줄, 왼쪽 아래 설명, 아래 띠. 창 안 보기의 바탕과 제목은 앱의
    /// 것을 그대로 쓴다. `arrive`는 그림이 떠오른 정도(0~1).
    fn viewer_contents(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        caption: &str,
        inside: bool,
        edges: Edges,
        arrive: f32,
    ) {
        let full = ui.max_rect();
        if !inside {
            crate::look::backdrop_keyed(ui, &mut self.images, Some(path), WINDOW_BACK);
        }
        let many = self
            .editor
            .as_ref()
            .is_some_and(|e| e.all_results().len() > 1);
        let strip_top = edges.floor - STRIP_FLOAT - strip_height(many);
        if inside {
            let below = ui.ctx().content_rect().bottom() - strip_top;
            self.notices.lift = (below + 8.0 - crate::look::FLOAT_BOTTOM).max(0.0);
        }
        // 맞춤 상태의 그림은 위 알약과 아래 띠에서 같은 틈을 둔다. 확대하면 창 전체에 그린다
        let room = egui::Rect::from_min_max(
            egui::pos2(full.left() + 24.0, edges.top),
            egui::pos2(full.right() - 24.0, strip_top - STRIP_GAP),
        );
        self.draw_viewed(ui, full, room, path, arrive, !inside);
        if !inside {
            let name = self
                .editor
                .as_ref()
                .map(|e| e.work.name.clone())
                .unwrap_or_default();
            let row = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), TITLE_ROW));
            let mut bar = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row.shrink2(egui::vec2(10.0, 8.0)))
                    .layout(egui::Layout::right_to_left(egui::Align::Min))
                    .id_salt("viewer_title"),
            );
            crate::chrome::drag_area(&mut bar);
            let covered = self.viewer.covered;
            let under = |area: egui::Rect| covered.is_some_and(|c| c.intersects(area));
            let mark = crate::look::mark(&bar);
            crate::chrome::buttons(&mut bar);
            let area = bar.min_rect();
            crate::look::readable_over(
                &bar,
                &self.images,
                Some(path),
                mark,
                area,
                under(area),
                "viewer_buttons",
            );
            let ink = ui.visuals().strong_text_color();
            let mark = crate::look::mark(ui);
            let area = ui.painter().text(
                row.left_top() + egui::vec2(22.0, 14.0),
                egui::Align2::LEFT_TOP,
                name,
                crate::look::bold(22.0),
                ink,
            );
            crate::look::readable_over(
                ui,
                &self.images,
                Some(path),
                mark,
                area,
                under(area),
                "viewer_title",
            );
        }
        // 설명은 왼쪽 아래. 아래 띠에 밀려 자리가 좁으면 글자가 작아진다
        let width = self.viewer_strip(ui, full, edges.floor);
        let left = full.left() + 20.0;
        let space = (full.center().x - width / 2.0 - 10.0 - left).max(1.0);
        // 바탕 위의 가는 글이라 옅은 덧글 색이 아니라 제목과 같은 진한 색을 쓴다
        let shade = ui.visuals().strong_text_color();
        let measure = |size: f32| {
            ui.painter()
                .layout_no_wrap(caption.to_owned(), egui::FontId::proportional(size), shade)
        };
        let natural = measure(13.0).size().x;
        let size = ((13.0 * space / natural).min(13.0) * 2.0).floor() / 2.0;
        // 너무 작아질 만큼 좁으면 「·」에서 줄을 나눠 띠와 겹치지 않게 한다
        let galley = if size >= 8.0 {
            measure(size)
        } else {
            ui.painter().layout(
                caption.replace(
                    " · ", "
",
                ),
                egui::FontId::proportional(8.5),
                shade,
                space.max(40.0),
            )
        };
        // 글자 아랫선은 오른쪽 알약(아래 띠)의 아랫선에 맞춘다
        let ground = edges.floor - STRIP_FLOAT;
        let at = egui::pos2(left, ground - galley.size().y);
        let mut area = egui::Rect::from_min_size(at, galley.size());
        let mark = crate::look::mark(ui);
        ui.painter().galley(at, galley, shade);
        if let Some(stars) = self.viewer_stars(ui, at, space) {
            area = area.union(stars);
        }
        let covered = self.viewer.covered.is_some_and(|c| c.intersects(area));
        crate::look::readable_over(
            ui,
            &self.images,
            Some(path),
            mark,
            area,
            covered,
            "viewer_caption",
        );
    }

    /// 설명 위의 별점. `below`는 설명 글의 왼쪽 위. 결과가 아닌 그림에는 없다
    fn viewer_stars(
        &mut self,
        ui: &mut egui::Ui,
        below: egui::Pos2,
        space: f32,
    ) -> Option<egui::Rect> {
        let editor = self.editor.as_ref()?;
        let id = self
            .viewer
            .cursor
            .as_deref()
            .or(editor.result_id.as_deref())?;
        let (_, result) = editor.all_results().into_iter().find(|(_, r)| r.id == id)?;
        let (id, rating) = (result.id.clone(), result.rating);
        let cell = (space / 5.0).min(STAR_CELL);
        let area = egui::Rect::from_min_size(
            egui::pos2(below.x, below.y - cell - 2.0),
            egui::vec2(cell * 5.0, cell),
        );
        // 별 사이의 눌림이 그림 끌기로 새지 않게 먼저 막는다
        ui.interact(
            area,
            egui::Id::unique("viewer_stars_block"),
            egui::Sense::click(),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .id_salt("viewer_stars"),
        );
        if let Some(value) = crate::widgets::stars_sized(&mut child, &id, rating, cell) {
            self.actions.push(Action::Rate(id, Some(value), None));
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        Some(area)
    }

    /// 숫자 키를 눌렀으면 보고 있는 결과에 별점을 매긴다. 누르지 않았으면 `false`
    fn rate_viewed(&mut self, ctx: &egui::Context) -> bool {
        let Some(editor) = &self.editor else {
            return false;
        };
        let viewed = self
            .viewer
            .cursor
            .as_deref()
            .or(editor.result_id.as_deref());
        let Some(id) = viewed.filter(|id| editor.all_results().iter().any(|(_, r)| r.id == *id))
        else {
            return false;
        };
        let id = id.to_owned();
        let Some(value) = crate::keys::rating(ctx) else {
            return false;
        };
        self.actions.push(Action::Rate(id, Some(value), None));
        true
    }

    /// 아래 가운데의 유리 띠: 이 작품의 결과 썸네일(부채꼴)과 맞춤·100%.
    /// 띠의 너비를 돌려준다
    fn viewer_strip(&mut self, ui: &mut egui::Ui, full: egui::Rect, floor: f32) -> f32 {
        // (결과 번호, 썸네일 경로, 원래 비율의 너비, 큰 그림 경로)
        let mut thumbs: Vec<(String, Option<PathBuf>, f32, Option<PathBuf>)> = Vec::new();
        let mut current = None;
        if let Some(state) = self.editor.as_ref() {
            let folder = self.library.thumb_dir(&state.work.id).ok();
            let chosen = self.viewer.cursor.as_deref().or(state.result_id.as_deref());
            for (_, result) in state.all_results() {
                if Some(result.id.as_str()) == chosen {
                    current = Some(thumbs.len());
                }
                let path = result
                    .thumbnail
                    .as_ref()
                    .and_then(|name| folder.as_ref().map(|f| f.join(name)));
                let width = if result.height > 0 {
                    STRIP_HEIGHT * result.width as f32 / result.height as f32
                } else {
                    STRIP_HEIGHT
                };
                let large = matches!(result.status, atelier_core::model::Status::Linked)
                    .then(|| atelier_core::results::result_path(&self.config.output_root, result));
                thumbs.push((result.id.clone(), path, width.clamp(28.0, 72.0), large));
            }
        }
        // 한 장뿐이면 넘길 것이 없다
        if thumbs.len() < 2 {
            thumbs.clear();
        }
        let count = thumbs.len();
        let current = current.unwrap_or(0);

        // 미리 읽어 둔다: 썸네일 전부(캐시에 머물게 매 화면 쓴다)와 앞뒤 큰 그림
        let side = ui.ctx().input(|i| i.max_texture_side).min(LARGEST_SIDE) as u32;
        for (_, path, _, _) in &thumbs {
            if let Some(path) = path {
                let _ = self.images.get(path, crate::images::THUMB);
            }
        }
        if count > 2 {
            for step in [1, count - 1] {
                if let Some(path) = &thumbs[(current + step) % count].3 {
                    let _ = self.images.get(path, side);
                }
            }
        }

        // 고른 것이 가운데에 고정이고 좌우 개수는 같다. 홀수가 아니면 남는 한 장은 왼쪽(오래된 쪽)
        let left = count.saturating_sub(1).div_ceil(2);
        let right = count.saturating_sub(1) / 2;
        let window = left.max(right).min(FAN_REACH) as f32;
        let key = egui::Id::unique("viewer_strip_width");
        let width: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(260.0);
        let height = strip_height(count > 0);
        let capsule = egui::Rect::from_center_size(
            egui::pos2(full.center().x, floor - STRIP_FLOAT - height / 2.0),
            egui::vec2(width, height),
        );
        // 띠 위의 눌림이 그림 끌기로 새지 않게 막는다. 썸네일보다 먼저 두어야 썸네일이 눌림을 받는다
        ui.interact(
            capsule,
            egui::Id::unique("viewer_strip_block"),
            egui::Sense::click(),
        );
        let behind = ui.painter().add(egui::Shape::Noop);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(capsule.shrink2(egui::vec2(14.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt("viewer_strip"),
        );
        child.spacing_mut().item_spacing.x = 8.0;
        let mut picked = None;
        if count > 0 {
            let fan_width = 2.0 * (fan_x(window) + 30.0);
            let (fan, _) = child
                .allocate_exact_size(egui::vec2(fan_width, STRIP_HEIGHT), egui::Sense::hover());
            picked = self
                .draw_fan(
                    &mut child,
                    fan,
                    &thumbs,
                    &FanLayout {
                        current,
                        left,
                        right,
                        window,
                        height: STRIP_HEIGHT,
                        salt: "viewer",
                        looped: true,
                        veiled: &[],
                    },
                )
                .into_iter()
                .find(|item| item.response.clicked() && item.index != current && item.visible > 0.5)
                .map(|item| thumbs[item.index].0.clone());
        }
        if count > 0 {
            divider(&mut child);
        }
        child.spacing_mut().item_spacing.x = 2.0;
        let mut modes = crate::anim::Tabs::begin(&mut child, "viewer_zoom");
        if modes.tab(&mut child, !self.viewer.actual, &t!("viewer.fit")) {
            self.viewer.reset_view();
        }
        if modes.tab(
            &mut child,
            self.viewer.actual && self.viewer.zoom == 1.0,
            &t!("viewer.actual"),
        ) {
            self.viewer.actual = true;
            self.viewer.zoom = 1.0;
            self.viewer.offset = egui::Vec2::ZERO;
        }
        modes.finish(&mut child);
        self.viewer_strip_actions(&mut child);
        let used = child.min_rect().width() + 28.0;
        if (used - width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, used));
            ui.ctx().request_repaint();
        }
        ui.painter().set(
            behind,
            crate::look::glass_shape(capsule, ui.visuals().dark_mode),
        );
        if let Some(result) = picked {
            self.viewer.cursor = Some(result);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        used
    }

    /// 띠의 오른쪽 끝: 보고 있는 결과의 폴더 열기와 삭제. 결과가 아닌 그림(분석에 쓴 이미지)에는 흐리게 둔다
    fn viewer_strip_actions(&mut self, ui: &mut egui::Ui) {
        let viewed = self.editor.as_ref().and_then(|state| {
            let id = self
                .viewer
                .cursor
                .as_deref()
                .or(state.result_id.as_deref())?;
            let (_, result) = state.all_results().into_iter().find(|(_, r)| r.id == id)?;
            matches!(result.status, atelier_core::model::Status::Linked)
                .then(|| atelier_core::results::result_path(&self.config.output_root, result))
        });
        let linked = viewed.is_some();
        divider(ui);
        let button = |text: String| {
            egui::Button::new(text)
                .frame_when_inactive(false)
                .corner_radius(crate::look::pill_radius(30.0))
        };
        ui.spacing_mut().interact_size.y = 30.0;
        if ui
            .add_enabled(linked, button(t!("editor.result.folder_short")))
            .on_hover_text(t!("editor.result.reveal"))
            .clicked()
            && let Some(path) = viewed
        {
            self.actions.push(Action::Reveal(path));
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        if ui
            .add_enabled(linked, button(t!("viewer.delete")))
            .clicked()
        {
            self.actions.push(Action::AskRemoveViewed);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    /// 부채꼴 썸네일. 고른 그림은 가운데에 정면으로 서고, 나머지는 그것을 바라보며 멀수록 더 기운다.
    /// 끝에서 끝으로 돌아가는 그림은 바깥에서 옅어지고 반대쪽 바깥에서 나타난다.
    ///
    /// 뷰어의 아래 띠와 편집 화면의 결과 줄이 함께 쓴다. `height`는 가운데 그림의 높이(뷰어는 `STRIP_HEIGHT`)이고
    /// 간격·원근은 그에 비례한다. `salt`는 줄마다 움직임 기억을 따로 두는 이름이다.
    /// 그린 썸네일마다 눌림을 받을 응답과 자리를 돌려주니, 호출한 쪽이 클릭·메뉴·표식을 붙인다
    pub(crate) fn draw_fan(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        thumbs: &[(String, Option<PathBuf>, f32, Option<PathBuf>)],
        layout: &FanLayout,
    ) -> Vec<FanItem> {
        let FanLayout {
            current,
            left,
            right,
            window,
            height,
            salt,
            looped,
            veiled,
        } = *layout;
        let scale = height / STRIP_HEIGHT;
        #[derive(Clone)]
        struct Slot {
            from: f32,
            to: i32,
            /// 끝에서 끝으로 돌아가는 중이면 (나가는 곳, 들어오는 곳)
            wrap: Option<(f32, f32)>,
            since: f64,
        }
        let count = thumbs.len();
        let now = ui.input(|i| i.time);
        let memory = egui::Id::unique(("viewer_fan", salt));
        let mut slots: std::collections::HashMap<String, Slot> =
            ui.data(|d| d.get_temp(memory)).unwrap_or_default();
        let hidden = window as i32 + 1;
        let at = |slot: &Slot| -> f32 {
            let t = ((now - slot.since) as f32 / crate::anim::MOVE).clamp(0.0, 1.0);
            let ease = |t: f32| t * t * (3.0 - 2.0 * t);
            match slot.wrap {
                Some((out, _)) if t < 0.5 => slot.from + (out - slot.from) * ease(t * 2.0),
                Some((_, entry)) => entry + (slot.to as f32 - entry) * ease((t - 0.5) * 2.0),
                None => slot.from + (slot.to as f32 - slot.from) * ease(t),
            }
        };
        let mut items: Vec<(usize, f32)> = Vec::new();
        let mut moving = false;
        for (index, (id, ..)) in thumbs.iter().enumerate() {
            // 고른 것에서 얼마나 떨어져 있는지: 왼쪽 -left ..= 오른쪽 right
            let d = if looped {
                ((index + count - current + left) % count) as i32 - left as i32
            } else {
                index as i32 - current as i32
            };
            let to = if d.unsigned_abs() as f32 <= window {
                d
            } else {
                hidden * d.signum()
            };
            let slot = match slots.get(id) {
                None => Slot {
                    from: to as f32,
                    to,
                    wrap: None,
                    since: now - 10.0,
                },
                Some(old) if old.to == to => old.clone(),
                Some(old) => {
                    let here = at(old);
                    let wrap = looped && (to - old.to).abs() > 1;
                    Slot {
                        from: here,
                        to,
                        wrap: wrap.then(|| {
                            (
                                hidden as f32 * here.signum(),
                                hidden as f32 * (to.signum() as f32),
                            )
                        }),
                        since: now,
                    }
                }
            };
            let pos = at(&slot);
            if (now - slot.since) < f64::from(crate::anim::MOVE) {
                moving = true;
            }
            slots.insert(id.clone(), slot);
            items.push((index, pos));
        }
        if moving {
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(memory, slots));
        let _ = right;
        // 보이는 썸네일이 모두 읽힐 때까지는 부채꼴 전체가 고스트로 서 있고, 다 읽히면 한꺼번에 그림으로 바뀐다.
        // 하나씩 읽히는 대로 바뀌면 캐시가 없을 때 부채꼴이 한 장씩 생기며 움직이는 것처럼 보인다
        let together = items
            .iter()
            .filter(|(_, pos)| window + 1.0 - pos.abs() > 0.002)
            .filter_map(|(index, _)| {
                let side = if veiled.get(*index).copied().unwrap_or(false) {
                    crate::thumbs::BLUR
                } else {
                    crate::images::THUMB
                };
                thumbs[*index].1.as_deref().map(|path| (path, side))
            })
            .fold(1.0_f32, |least, (path, side)| {
                match self.images.get(path, side) {
                    Picture::Ready(_) => least.min(self.images.arrived(ui.ctx(), path, side)),
                    Picture::Loading => 0.0,
                    Picture::Failed => least,
                }
            });
        // 먼 것부터 그려야 가까운 것이 위에 놓인다
        items.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        let mut drawn = Vec::new();
        for (index, pos) in items {
            let (id, path, wide, _) = &thumbs[index];
            let visible = (window + 1.0 - pos.abs()).clamp(0.0, 1.0);
            if visible <= 0.002 {
                continue;
            }
            let a = pos.abs();
            let degrees = if a <= 1.0 {
                FAN_FIRST * a
            } else {
                (FAN_FIRST + (a - 1.0) * (FAN_LAST - FAN_FIRST) / 3.0).min(FAN_LAST)
            };
            let turn = -pos.signum() * degrees.to_radians();
            let grow = if a < 1.0 {
                1.1 - 0.1 * a
            } else {
                (1.0 - (a - 1.0) * 0.035).max(0.8)
            };
            let center = egui::pos2(
                area.center().x + pos.signum() * fan_x(a) * scale,
                area.center().y,
            );
            let rect =
                egui::Rect::from_center_size(center, egui::vec2(*wide * grow, height * grow));
            let hit = egui::Rect::from_center_size(
                center,
                egui::vec2(rect.width() * turn.cos().max(0.4), rect.height()),
            );
            let response = ui.interact(
                hit,
                egui::Id::unique(("viewer_fan_thumb", salt, id)),
                egui::Sense::click(),
            );
            let lit = crate::anim::flag(
                ui.ctx(),
                response.id.with("lit"),
                response.hovered(),
                crate::anim::FAST,
            );
            let dim = if index == current {
                1.0
            } else {
                ((1.0 - 0.07 * a.min(4.0)).max(0.6) + 0.2 * lit).min(1.0)
            };
            let tint = egui::Color32::WHITE.gamma_multiply(dim * visible);
            let side = if veiled.get(index).copied().unwrap_or(false) {
                crate::thumbs::BLUR
            } else {
                crate::images::THUMB
            };
            let texture = match path.as_deref().map(|p| self.images.get(p, side)) {
                Some(Picture::Ready(texture)) => Some(texture.id()),
                _ => None,
            };
            // 읽는 동안은 고스트, 다 읽으면 고스트 위로 그림이 겹쳐 나타난다(둘 다 없는 순간이 없다)
            let arrived = if texture.is_some() { together } else { 0.0 };
            let depth = FAN_DEPTH * scale;
            if arrived < 1.0 {
                let ghost = crate::look::palette(ui)
                    .field
                    .gamma_multiply(visible * (1.0 - arrived));
                crate::look::turned_picture(ui.painter(), rect, None, ghost, turn, depth);
            }
            if texture.is_some() {
                let tint = tint.gamma_multiply(arrived);
                crate::look::turned_picture(ui.painter(), rect, texture, tint, turn, depth);
            }
            drawn.push(FanItem {
                index,
                response,
                rect,
                turn,
                depth: FAN_DEPTH * scale,
                visible,
            });
        }
        drawn
    }

    /// 옵션에서 '창 안 전체 보기'를 골랐고 열려 있으면 보여 줄 그림. 편집 화면을 떠나면 닫는다.
    pub fn viewer_inside_target(&mut self) -> Option<crate::editor::ViewedImage> {
        if !self.viewer.is_open() || self.config.image_view != ImageView::InWindow {
            return None;
        }
        let shown = self
            .viewed_image()
            .filter(|_| self.screen == crate::app::Screen::Editor || self.viewer.from_gallery);
        if shown.is_none() {
            self.viewer.window.open = false;
        }
        shown
    }

    /// 창 안 전체 보기가 열린 정도(0~1). 화면마다 한 번 부른다.
    pub fn viewer_inside_progress(&self, ctx: &egui::Context, open: bool) -> f32 {
        crate::anim::flag(ctx, egui::Id::unique(INSIDE), open, crate::anim::MOVE)
    }

    /// 뒤의 화면이 물러나는 배율
    pub fn viewer_recede(p: f32) -> f32 {
        1.0 - RECEDE * p
    }

    /// 창 안 전체 보기. 그림은 창 전체를 쓰고, 위 줄(제목과 탭)은 이 뒤에 그려 그림 위에 놓인다.
    pub fn viewer_inside(
        &mut self,
        ui: &mut egui::Ui,
        shown: crate::editor::ViewedImage,
        p: f32,
        floor: f32,
    ) {
        let (path, caption, _) = shown;
        self.viewer.turn_to(ui.ctx(), &path);
        ui.multiply_opacity(p);
        // 확인 창이나 메뉴가 떠 있으면 방향 키와 Esc는 그쪽의 것이다
        let (escape, left, right) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::D),
            )
        });
        let free =
            self.modal.is_none() && !self.notices.open && !egui::Popup::is_any_open(ui.ctx());
        if free && (left || right) {
            self.actions
                .push(Action::StepViewer(if left { -1 } else { 1 }));
        }
        if free && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            self.actions.push(Action::AskRemoveViewed);
        }
        if free {
            self.rate_viewed(ui.ctx());
        }
        // 위 알약(위 여백 8 + 높이 42) 아래에 아래 띠와 같은 틈
        let edges = Edges {
            top: ui.max_rect().top() + 50.0 + STRIP_GAP,
            floor,
        };
        self.viewer_contents(ui, &path, &caption, true, edges, p);
        if free && escape {
            self.close_inside();
        }
    }

    /// 창 안 전체 보기를 닫는다(편집 탭을 다시 눌렀을 때도).
    pub fn close_inside(&mut self) {
        if self.config.image_view == ImageView::InWindow && self.viewer.is_open() {
            self.viewer.window.open = false;
            self.viewer.shown = None;
        }
    }

    /// 닫은 직후에는 마지막 그림을 가라앉히며 지운다
    pub fn viewer_leaving(&mut self, ui: &egui::Ui, rect: egui::Rect, p: f32) {
        if p <= 0.001 {
            return;
        }
        let kept: Option<(egui::TextureId, egui::Rect)> =
            ui.data(|d| d.get_temp(egui::Id::unique(LAST)));
        if let Some((texture, target)) = kept {
            let mut painter = ui.painter().with_clip_rect(rect);
            painter.multiply_opacity(p);
            let scale = RISE_FROM + (1.0 - RISE_FROM) * p;
            crate::theme::picture(
                &painter,
                texture,
                egui::Rect::from_center_size(target.center(), target.size() * scale),
            );
        }
    }

    pub fn close_viewer(&mut self) {
        if self.viewer.is_open() {
            self.viewer.shown = None;
            self.viewer.window.close(&self.library.root, "viewer");
        }
    }

    /// 보고 있는 결과와 그 테이크 id. 분석에 쓴 이미지처럼 결과가 아니면 없다
    fn viewed_item(&self) -> Option<(String, ResultItem)> {
        let state = self.editor.as_ref()?;
        let id = self
            .viewer
            .cursor
            .as_deref()
            .or(state.result_id.as_deref())?;
        state
            .all_results()
            .into_iter()
            .find(|(_, r)| r.id == id)
            .map(|(version, result)| (version.to_owned(), result.clone()))
    }

    /// 편집 화면의 큰 그림과 같은 메뉴. 뷰어에 가려 결과가 보이지 않는 일(메모, 설정 가져오기,
    /// 프롬프트 추출)은 뷰어를 닫고 편집 화면에서 보인다
    fn viewer_menu(&mut self, ui: &mut egui::Ui) {
        let Some((version, result)) = self.viewed_item() else {
            return;
        };
        let Some(mut state) = self.editor.take() else {
            return;
        };
        let before = self.actions.len();
        let had_modal = self.modal.is_some();
        let settings = state.draft.settings.clone();
        let work = state.work.id.clone();
        self.result_menu(ui, &work, &result, &mut state.draft);
        let used = settings != state.draft.settings;
        self.editor = Some(state);
        // 메모 칸은 그 결과를 고른 뒤에야 있으므로, 커서는 화면을 옮긴 다음에 보낸다
        let memo = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("focus_result_memo")))
            .unwrap_or(false);
        let mut leave = used || memo;
        let mut asks = !had_modal && self.modal.is_some();
        for action in self.actions.iter_mut().skip(before) {
            match action {
                // 새 창이면 확인 창이 뷰어 안에 뜨게 하는 쪽으로 보낸다
                Action::AskRemoveResult(_) => *action = Action::AskRemoveViewed,
                Action::AskUpscale(_) => asks = true,
                Action::ExtractPrompt(..) => leave = true,
                _ => {}
            }
        }
        if asks && self.config.image_view == ImageView::NewWindow {
            self.viewer.asking = true;
        }
        if leave {
            if self.config.image_view == ImageView::NewWindow {
                self.close_viewer();
            }
            self.go_editor();
        }
        if memo {
            self.actions
                .push(Action::Go(Leave::Result(version, result.id)));
        }
        if self.actions.len() > before {
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    /// `input`에서 끌기·휠·두 번 누르기를 받고, `room` 안에 맞춰 그린다. `fade`면 떠오르며 나타나기도 한다.
    fn draw_viewed(
        &mut self,
        ui: &mut egui::Ui,
        input: egui::Rect,
        room: egui::Rect,
        path: &Path,
        arrive: f32,
        fade: bool,
    ) {
        let side = ui.ctx().input(|i| i.max_texture_side).min(LARGEST_SIDE) as u32;
        let pixels = ui.ctx().pixels_per_point();
        let response = ui.interact(
            input,
            egui::Id::unique("viewer_picture"),
            egui::Sense::click_and_drag(),
        );
        let (texture, size) = match self.images.get(path, side) {
            Picture::Ready(texture) => (texture.clone(), texture.size_vec2()),
            Picture::Loading if self.viewer.last.is_some() => {
                if let Some((_, old, area)) = &self.viewer.last {
                    crate::theme::picture(&ui.painter().with_clip_rect(input), old.id(), *area);
                    self.viewer.covered = Some(*area);
                }
                ui.ctx().request_repaint();
                return;
            }
            // 앞 그림이 없으면 읽는 동안 그림이 설 자리에 고스트를 둔다(파일 머리의 크기로 비율을 안다)
            Picture::Loading => {
                let rising = RISE_FROM + (1.0 - RISE_FROM) * arrive;
                let at = crate::images::fit(room, self.images.size_hint(path));
                let at = egui::Rect::from_center_size(at.center(), at.size() * rising);
                crate::images::ghost(ui, at, if fade { arrive } else { 1.0 });
                ui.ctx().request_repaint();
                return;
            }
            Picture::Failed => {
                let text = t!("image.failed");
                ui.painter().text(
                    room.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(14.0),
                    ui.visuals().weak_text_color(),
                );
                return;
            }
        };
        let fit = (room.width() / size.x).min(room.height() / size.y);
        // 흐리게 읽은 성인용 그림은 아주 작아서 원본 크기가 뜻이 없다. 늘 맞춤으로 보인다
        let veiled = self.images.veiled(path).is_some();
        // 원본 크기는 그림의 한 점이 화면의 한 점
        let mut scale = if self.viewer.actual && !veiled {
            self.viewer.zoom / pixels
        } else {
            fit
        };
        let notch = ui
            .ctx()
            .options(|o| o.input_options.line_scroll_speed)
            .max(1.0);
        let wheel = ui.input(|i| i.smooth_scroll_delta.y) * 40.0 / notch;
        if wheel != 0.0 && response.hovered() {
            let before = scale;
            scale =
                (scale * (wheel * 0.0025).exp()).clamp(fit.min(1.0 / pixels) * 0.5, 16.0 / pixels);
            // 마우스가 가리키는 점이 제자리에 남게 한다
            if let Some(pointer) = response.hover_pos() {
                let from_center = pointer - room.center() - self.viewer.offset;
                self.viewer.offset -= from_center * (scale / before - 1.0);
            }
            self.viewer.actual = true;
            self.viewer.zoom = scale * pixels;
        }
        if response.dragged() {
            self.viewer.offset += response.drag_delta();
        }
        if response.double_clicked() {
            self.viewer.reset_view();
            scale = fit;
        }
        let held = response.dragged() || wheel != 0.0;
        // 맞춤과 확대가 같은 자리를 중심으로 삼아, 확대를 시작하거나 줄일 때 그림이 튀지 않는다
        self.viewer.offset = if self.viewer.actual {
            keep_inside(self.viewer.offset, size * scale, room.center(), input)
        } else {
            egui::Vec2::ZERO
        };
        // 맞춤·원본·두 번 누르기는 목표까지 미끄러지고, 끌기와 휠은 바로 따른다
        let aim = (scale, self.viewer.offset);
        let (mut shown_scale, mut shown_offset) =
            self.viewer.drawn.filter(|_| !held).unwrap_or(aim);
        let step = 1.0 - (-ui.input(|i| i.stable_dt).min(0.05) * 16.0).exp();
        shown_scale += (aim.0 - shown_scale) * step;
        shown_offset += (aim.1 - shown_offset) * step;
        if (aim.0 - shown_scale).abs() > aim.0 * 0.002 || (aim.1 - shown_offset).length() > 0.5 {
            ui.ctx().request_repaint();
        } else {
            (shown_scale, shown_offset) = aim;
        }
        self.viewer.drawn = Some((shown_scale, shown_offset));
        let target = egui::Rect::from_center_size(room.center() + shown_offset, size * shown_scale);
        let rising = RISE_FROM + (1.0 - RISE_FROM) * arrive;
        let lifted = egui::Rect::from_center_size(target.center(), target.size() * rising);
        // 오른쪽 클릭 메뉴는 그림 위에서만 연다. 그림 밖을 누르면 부르지 않아 열려 있던 메뉴가 닫힌다
        let outside = response.secondary_clicked()
            && response
                .interact_pointer_pos()
                .is_some_and(|at| !lifted.contains(at));
        if !outside && self.viewed_item().is_some() {
            response.context_menu(|ui| self.viewer_menu(ui));
        }
        let painter = ui.painter().with_clip_rect(input);
        let now = ui.input(|i| i.time);
        if self
            .viewer
            .last
            .as_ref()
            .is_some_and(|(was, ..)| was != path)
        {
            self.viewer.previous = self
                .viewer
                .last
                .take()
                .map(|(_, old, area)| (old, area, now));
        }
        // 크로스 디졸브: 새 그림이 같은 시간에 같은 양만큼 짙어지고 앞 그림은 옅어진다.
        // 겹치는 곳은 앞 그림을 그대로 두고 그 위에 새 그림을 번지게 하면 중간에 어두워지지 않고,
        // 겹치지 않는 곳(비율이 다를 때)은 앞 그림만 같은 비율로 옅어진다
        let mut arrived = 1.0;
        if let Some((before, area, at)) = &self.viewer.previous {
            let t = ((now - at) as f32 / crate::anim::MOVE).clamp(0.0, 1.0);
            arrived = t * t * (3.0 - 2.0 * t);
            if t < 1.0 {
                let mut outside = painter.clone();
                outside.multiply_opacity(1.0 - arrived);
                crate::theme::picture(&outside, before.id(), *area);
                let inside = painter
                    .clone()
                    .with_clip_rect(painter.clip_rect().intersect(lifted));
                crate::theme::picture(&inside, before.id(), *area);
                ui.ctx().request_repaint();
            } else {
                self.viewer.previous = None;
            }
        }
        // 앞 그림 없이 처음 읽힌 그림은 고스트 위로 겹쳐 나타난다
        if self.viewer.previous.is_none() {
            let landed = self.images.arrived(ui.ctx(), path, side);
            if landed < 1.0 {
                crate::images::ghost(ui, lifted, (1.0 - landed) * if fade { arrive } else { 1.0 });
            }
            arrived *= landed;
        }
        let mut over = painter;
        over.multiply_opacity(if fade { arrived * arrive } else { arrived });
        // 맞춤 상태의 그림은 어두운 바탕에서 떠 보이게 그림자를 깐다
        if !self.viewer.actual {
            let shadow = egui::epaint::Shadow {
                offset: [0, 14],
                blur: 44,
                spread: 0,
                color: egui::Color32::from_black_alpha(if ui.visuals().dark_mode {
                    120
                } else {
                    60
                }),
            };
            over.add(shadow.as_shape(lifted, crate::theme::radius()));
        }
        crate::theme::picture(&over, texture.id(), lifted);
        self.viewer.covered = Some(lifted);
        let pointed = ui.rect_contains_pointer(lifted);
        crate::thumbs::adult_veil(ui, &mut self.images, path, lifted, pointed);
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(LAST), (texture.id(), target)));
        self.viewer.last = Some((path.to_path_buf(), texture, target));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_past_the_window_never_makes_the_picture_jump() {
        let window = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1400.0, 936.0));
        let center = egui::pos2(700.0, 430.0);
        let at = |height: f32, offset: f32| {
            keep_inside(
                egui::vec2(0.0, offset),
                egui::vec2(height * 0.7, height),
                center,
                window,
            )
            .y
        };
        // 창보다 작으면 맞춤과 같은 자리
        assert_eq!(at(900.0, 200.0), 0.0);
        // 창 높이를 막 넘어도 자리는 그대로
        assert_eq!(at(937.0, 0.0), 0.0);
        // 크게 확대하면 창을 덮는 범위에서 끌린다
        assert_eq!(at(3000.0, 5000.0), 1070.0);
        assert_eq!(at(3000.0, -5000.0), -994.0);
    }

    #[test]
    fn maximized_or_minimized_size_never_replaces_the_normal_size() {
        let normal = track(None, [10.0, 20.0, 800.0, 600.0], false, false);
        let maximized = track(normal, [-7.0, -7.0, 2327.0, 1245.0], true, false);
        assert_eq!(
            maximized,
            Some(Place {
                rect: [10.0, 20.0, 800.0, 600.0],
                maximized: true
            })
        );
        assert_eq!(
            track(maximized, [-32000.0, -32000.0, 0.0, 0.0], false, true),
            maximized
        );
        assert_eq!(
            track(maximized, [30.0, 40.0, 700.0, 500.0], false, false)
                .unwrap()
                .rect,
            [30.0, 40.0, 700.0, 500.0]
        );
        assert_eq!(
            track(None, [0.0, 0.0, 2000.0, 1000.0], true, false)
                .unwrap()
                .rect,
            DEFAULT_RECT
        );
    }
}
