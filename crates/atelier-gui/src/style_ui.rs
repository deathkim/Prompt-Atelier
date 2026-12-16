//! 스타일 프리셋: 고르는 목록, 「불러오기」 창, 「관리」 창.

use crate::app::App;
use crate::dialog_window;
use crate::images;
use crate::thumbs;
use crate::widgets;
use atelier_core::styles::{self, BLOCKS, CATEGORIES, Entry, MINE, Style, StyleText};
use atelier_core::t;
use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;

/// 목록과 내용 칸의 높이. 낮은 화면에서는 줄인다
const PANE: f32 = 500.0;
const PANE_SHORTEST: f32 = 180.0;
/// 창의 제목, 단추 줄, 여백이 차지하는 대략의 높이
const AROUND: f32 = 170.0;
const COLUMN_GAP: f32 = 12.0;
const LIST_SHARE: f32 = 0.38;
const LIST_WIDTHS: std::ops::RangeInclusive<f32> = 180.0..=320.0;
const ROW_PICTURE: f32 = 36.0;
const ROW: f32 = 44.0;
/// 내용 칸에서 그림을 뺀 나머지(입력 묶음 둘과 단추)의 높이
const FIELDS: f32 = 336.0;
const PICTURES: std::ops::RangeInclusive<f32> = 72.0..=170.0;

pub fn category_name(category: &str) -> String {
    match category {
        "photo" => t!("style.category.photo"),
        "anime" => t!("style.category.anime"),
        "illust" => t!("style.category.illust"),
        "art" => t!("style.category.art"),
        "3d" => t!("style.category.3d"),
        _ => t!("style.category.mine"),
    }
}

fn block_name(key: &str) -> String {
    match key {
        "style" => t!("block.style"),
        _ => t!("block.lighting"),
    }
}

/// 목록의 거르기와 고른 항목
#[derive(Default)]
pub struct Browser {
    category: Option<&'static str>,
    search: String,
    pub selected: Option<String>,
    /// 고른 항목이 보이게 목록을 옮긴다
    follow: bool,
    /// 숨긴 프리셋도 목록에 보인다
    show_hidden: bool,
}

impl Browser {
    pub fn at(selected: Option<String>) -> Browser {
        Browser {
            follow: selected.is_some(),
            selected,
            ..Default::default()
        }
    }

    fn shown<'a>(&self, entries: &'a [Entry], hidden: &[String], all: bool) -> Vec<&'a Entry> {
        let query = self.search.trim().to_lowercase();
        entries
            .iter()
            .filter(|e| all || self.show_hidden || !hidden.contains(&e.style.id))
            .filter(|e| self.category.is_none_or(|c| e.style.category() == c))
            .filter(|e| {
                query.is_empty()
                    || e.style.name.to_lowercase().contains(&query)
                    || e.style
                        .blocks
                        .values()
                        .any(|b| b.text.to_lowercase().contains(&query))
            })
            .collect()
    }
}

#[derive(Default)]
struct Clicked {
    /// 눈 아이콘을 눌러 (프리셋, 숨김 여부)를 바꾸려 한다
    eye: Option<(String, bool)>,
    id: Option<String>,
    /// 두 번 누르거나 Enter: 바로 쓰겠다는 뜻
    confirm: bool,
}

/// 분류, 검색, 그림이 있는 목록. 검색 칸에서는 방향키로 옮기고 Enter로 고른다.
/// 고른 값은 돌려주기만 하고, 선택을 바꾸는 일은 부른 쪽이 한다.
/// `hidden`은 목록에서 숨긴 프리셋. `manage`는 관리 창이라 숨긴 것도 모두 보이는 경우다.
#[allow(clippy::too_many_arguments)]
fn browse(
    ui: &mut egui::Ui,
    browser: &mut Browser,
    entries: &[Entry],
    hidden: &[String],
    manage: bool,
    images: &mut images::Cache,
    width: f32,
    height: f32,
) -> Clicked {
    let mut clicked = Clicked::default();
    let top = ui.cursor().top();
    let names: Vec<String> = std::iter::once(t!("style.category.all"))
        .chain(CATEGORIES.iter().map(|c| category_name(c)))
        .collect();
    let at = browser
        .category
        .and_then(|c| CATEGORIES.iter().position(|x| *x == c))
        .map_or(0, |i| i + 1);
    let side = ui.spacing().interact_size.y;
    let narrowed = if manage {
        width
    } else {
        width - side - ui.spacing().item_spacing.x
    };
    ui.horizontal(|ui| {
        if let Some(index) =
            widgets::dropdown(ui, "style_category", narrowed, &names[at], &names, Some(at))
        {
            browser.category = index.checked_sub(1).map(|i| CATEGORIES[i]);
            browser.follow = true;
        }
        if !manage {
            // 숨긴 프리셋을 목록에 다시 보이거나 가린다. 숨긴 것이 없으면 누를 일이 없어 흐리게 둔다
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
            let any = !hidden.is_empty();
            let color = if any && (response.hovered() || browser.show_hidden) {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let lift = egui::tv::begin(ui);
            widgets::paint_eye(ui.painter(), rect, !browser.show_hidden, color);
            if let Some(lift) = lift {
                egui::tv::end_flat(ui, lift, &response);
            }
            let hint = if browser.show_hidden {
                t!("style.hidden.hide")
            } else {
                t!("style.hidden.show")
            };
            if response.on_hover_text(hint).clicked() && any {
                browser.show_hidden = !browser.show_hidden;
                browser.follow = true;
            }
        }
    });
    let search_id = ui.make_persistent_id("style_search");
    let keys = ui
        .memory(|m| m.has_focus(search_id))
        .then(|| widgets::list_keys(ui.ctx()));
    let search = crate::look::search(&mut browser.search)
        .id(search_id)
        .desired_width(width);
    ui.add(search);
    let shown = browser.shown(entries, hidden, manage);
    if let Some(keys) = keys {
        let at = shown
            .iter()
            .position(|e| Some(&e.style.id) == browser.selected.as_ref());
        if keys.step != 0 && !shown.is_empty() {
            let next = at.map_or(0, |at| widgets::moved(at, keys.step, shown.len()));
            clicked.id = Some(shown[next].style.id.clone());
            browser.follow = true;
        }
        if keys.enter && at.is_some() {
            clicked.confirm = true;
        }
    }
    let used = ui.cursor().top() - top;
    let follow = std::mem::take(&mut browser.follow);
    let list = (height - used).max(80.0);
    egui::ScrollArea::vertical()
        .id_salt("style_list")
        .max_height(list)
        .min_scrolled_height(list)
        .auto_shrink(false)
        .show(ui, |ui| {
            if shown.is_empty() {
                ui.label(egui::RichText::new(t!("widgets.list.none")).weak());
            }
            for entry in &shown {
                let selected = browser.selected.as_ref() == Some(&entry.style.id);
                let is_hidden = hidden.contains(&entry.style.id);
                let (response, eye) = entry_row(ui, entry, selected, is_hidden, images);
                if eye {
                    clicked.eye = Some((entry.style.id.clone(), !is_hidden));
                }
                // 방향키로 옮긴 때에는 선택이 다음 화면에 바뀌므로 그때 옮긴다
                if selected && follow && clicked.id.is_none() {
                    response.scroll_to_me(None);
                }
                if response.clicked() && !eye {
                    clicked.id = Some(entry.style.id.clone());
                }
                if response.double_clicked() && !eye {
                    clicked.confirm = true;
                }
            }
        });
    if clicked.id.is_some() && follow {
        browser.follow = true;
    }
    clicked
}

/// 목록의 한 줄. 두 번째 값은 오른쪽 눈 아이콘을 눌렀는지.
fn entry_row(
    ui: &mut egui::Ui,
    entry: &Entry,
    selected: bool,
    hidden: bool,
    images: &mut images::Cache,
) -> (egui::Response, bool) {
    let width = ui.available_width() - 8.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return (response, false);
    }
    let eye_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 16.0, rect.center().y),
        egui::vec2(24.0, 24.0),
    );
    let eye = ui.interact(eye_rect, response.id.with("eye"), egui::Sense::click());
    let visuals = ui.visuals().clone();
    if selected {
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            visuals.selection.bg_fill.gamma_multiply(0.35),
        );
    } else if response.hovered() {
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            visuals.widgets.hovered.weak_bg_fill,
        );
    }
    let picture = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, rect.center().y - ROW_PICTURE / 2.0),
        egui::vec2(ROW_PICTURE, ROW_PICTURE),
    );
    match &entry.picture {
        Some(path) => thumbs::paint(ui, images, path, 128, picture),
        None => {
            // 빈 칸만 두면 그림을 못 읽은 것처럼 보인다
            ui.painter()
                .rect_filled(picture, crate::theme::radius(), visuals.extreme_bg_color);
            ui.painter().text(
                picture.center(),
                egui::Align2::CENTER_CENTER,
                "–",
                egui::TextStyle::Body.resolve(ui.style()),
                visuals.weak_text_color(),
            );
        }
    }
    let left = picture.right() + 8.0;
    let line = |text: &str, style: egui::TextStyle, color: egui::Color32, top: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            style.resolve(ui.style()),
            color,
        );
        job.wrap =
            egui::text::TextWrapping::truncate_at_width((eye_rect.left() - left - 2.0).max(20.0));
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(left, top), galley, color);
    };
    let body = ui.text_style_height(&egui::TextStyle::Body);
    let small = ui.text_style_height(&egui::TextStyle::Small);
    let top = rect.center().y - (body + small) / 2.0;
    let body_color = if hidden {
        visuals.weak_text_color()
    } else {
        visuals.text_color()
    };
    line(&entry.style.name, egui::TextStyle::Body, body_color, top);
    let kind = match (entry.builtin, entry.modified) {
        (true, true) => t!("style.kind.modified"),
        (true, false) => t!("style.kind.builtin"),
        (false, _) => t!("style.kind.own"),
    };
    let detail = format!("{} · {kind}", category_name(entry.style.category()));
    line(
        &detail,
        egui::TextStyle::Small,
        visuals.weak_text_color(),
        top + body,
    );
    // 숨긴 프리셋은 감은 눈이 늘 보이고, 나머지는 마우스를 올렸을 때만 뜬다
    if hidden || response.hovered() || eye.hovered() {
        let color = if eye.hovered() {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color()
        };
        widgets::paint_eye(ui.painter(), eye_rect, hidden, color);
    }
    let eye = eye.on_hover_text(if hidden {
        t!("style.unhide")
    } else {
        t!("style.hide")
    });
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, entry.style.name.clone())
    });
    let pressed = eye.clicked();
    (response, pressed)
}

/// 고른 프리셋의 그림. 그림이 없어도 자리를 지킨다
fn picture(ui: &mut egui::Ui, images: &mut images::Cache, path: Option<&Path>, side: f32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), side), egui::Sense::hover());
    match path {
        Some(path) => thumbs::paint(ui, images, path, images::THUMB, rect),
        None => {
            let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
            ui.painter().rect_filled(
                square,
                crate::theme::radius(),
                crate::look::palette(ui).field,
            );
        }
    }
}

/// 왼쪽 목록과 오른쪽 내용
fn two_panes(
    ui: &mut egui::Ui,
    left: impl FnOnce(&mut egui::Ui, f32, f32),
    right: impl FnOnce(&mut egui::Ui, f32),
) {
    let height = (ui.ctx().content_rect().height() - AROUND).clamp(PANE_SHORTEST, PANE);
    let total = ui.available_width();
    let narrow = (total * LIST_SHARE).clamp(*LIST_WIDTHS.start(), *LIST_WIDTHS.end());
    let wide = (total - narrow - COLUMN_GAP).max(180.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let down = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(narrow, height), down, |ui| {
            ui.set_width(narrow);
            let inside = f32::from(dialog_window::CARD_MARGIN) * 2.0;
            dialog_window::card(ui, |ui| {
                ui.set_height(height - inside);
                left(ui, narrow - inside, height - inside);
            });
        });
        ui.add_space(COLUMN_GAP);
        ui.allocate_ui_with_layout(egui::vec2(wide, height), down, |ui| {
            ui.set_width(wide);
            ui.spacing_mut().item_spacing.x = 6.0;
            egui::ScrollArea::vertical()
                .id_salt("style_content")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink(false)
                .show(ui, |ui| right(ui, height));
        });
    });
}

// ───────────── 관리 창 ─────────────

/// 편집 칸의 값
#[derive(Debug, Clone, Default, PartialEq)]
struct Fields {
    name: String,
    category: String,
    /// `BLOCKS` 순서
    texts: [String; BLOCKS.len()],
}

impl Fields {
    fn of(style: &Style) -> Fields {
        Fields {
            name: style.name.clone(),
            category: style.category().to_owned(),
            texts: BLOCKS.map(|key| {
                style
                    .blocks
                    .get(key)
                    .map_or_else(String::new, |b| b.text.clone())
            }),
        }
    }

    /// 편집 칸의 값을 넣은 프리셋. 켜고 끔은 전의 값을 지키고, 새 블록은 켠다
    fn apply(&self, base: &Style) -> Style {
        let blocks: BTreeMap<String, StyleText> = BLOCKS
            .iter()
            .zip(&self.texts)
            .filter(|(key, text)| **key == "style" || !text.trim().is_empty())
            .map(|(key, text)| {
                let enabled = base.blocks.get(*key).is_none_or(|b| b.enabled);
                (
                    (*key).to_owned(),
                    StyleText {
                        text: text.clone(),
                        enabled,
                    },
                )
            })
            .collect();
        Style {
            name: self.name.clone(),
            category: self.category.clone(),
            blocks,
            ..base.clone()
        }
    }
}

struct Draft {
    base: Style,
    fields: Fields,
    /// 아직 저장한 적이 없다
    new: bool,
}

impl Draft {
    fn dirty(&self) -> bool {
        if self.new {
            !self.fields.name.trim().is_empty()
                || self.fields.texts.iter().any(|t| !t.trim().is_empty())
        } else {
            self.fields != Fields::of(&self.base)
        }
    }
}

/// 저장하지 않은 값을 두고 하려던 일
#[derive(Clone)]
enum Next {
    Select(String),
    New,
    Close,
}

/// 하기 전에 확인하는 일
#[derive(Clone)]
enum Ask {
    Discard(Next),
    Delete,
    Restore,
}

/// 관리 창의 상태. 다른 확인 창이 잠깐 덮어도 고치던 값이 남도록 창과 따로 둔다
#[derive(Default)]
pub struct Manager {
    entries: Vec<Entry>,
    browser: Browser,
    draft: Option<Draft>,
    ask: Option<Ask>,
    /// 창을 닫는다
    done: bool,
}

impl Manager {
    pub fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::dirty)
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.style.id == id)
    }

    fn select(&mut self, id: Option<String>) {
        self.draft = id.as_deref().and_then(|id| self.entry(id)).map(|e| Draft {
            base: e.style.clone(),
            fields: Fields::of(&e.style),
            new: false,
        });
        self.browser.selected = id.filter(|_| self.draft.is_some());
        self.ask = None;
    }

    /// 파일을 다시 읽는다. 고치던 값은 남긴다
    pub fn reload(&mut self, root: &Path) {
        self.entries = styles::library(root);
        if !self.dirty() {
            let selected = self.browser.selected.clone();
            self.select(selected);
            // 빈 화면 대신 첫 프리셋을 보인다
            if self.draft.is_none() {
                let first = self.entries.first().map(|e| e.style.id.clone());
                self.select(first);
            }
        }
    }

    /// 처음 열 때. `wanted`가 있으면 그 항목을 고른다
    pub fn open(&mut self, root: &Path, wanted: Option<String>) {
        self.done = false;
        self.ask = None;
        self.reload(root);
        if let Some(id) = wanted.filter(|_| !self.dirty()) {
            self.browser = Browser::at(Some(id.clone()));
            self.select(Some(id));
        }
    }

    fn go(&mut self, next: Next) {
        match next {
            Next::Select(id) => self.select(Some(id)),
            Next::New => match Style::new("", MINE, BTreeMap::new()) {
                Ok(base) => {
                    self.draft = Some(Draft {
                        fields: Fields::of(&base),
                        base,
                        new: true,
                    });
                    self.browser.selected = None;
                    self.ask = None;
                }
                Err(_) => self.ask = None,
            },
            Next::Close => {
                self.draft = None;
                self.ask = None;
                self.done = true;
            }
        }
    }

    /// 바뀐 값이 있으면 먼저 저장하고 넘어간다. 저장할 수 없는 값(이름이 없는 경우 등)일 때만 버릴지 묻는다.
    fn request(&mut self, next: Next, root: &Path) {
        if !self.dirty() {
            self.go(next);
            return;
        }
        let saved = self
            .draft
            .as_ref()
            .is_some_and(|d| styles::store(root, &d.fields.apply(&d.base)).is_ok());
        if saved {
            self.draft = None;
            self.reload(root);
            self.go(next);
        } else {
            self.ask = Some(Ask::Discard(next));
        }
    }

    /// Esc를 눌렀다. 지금 닫아도 되면 `true`
    pub fn try_close(&mut self, root: &Path) -> bool {
        self.request(Next::Close, root);
        self.done
    }
}

impl App {
    pub fn manage_styles_body(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let mut manager = std::mem::take(&mut self.style_manager);
        self.manager_ui(ui, &mut manager);
        if manager.done {
            *keep = false;
        }
        self.style_manager = manager;
    }

    fn manager_ui(&mut self, ui: &mut egui::Ui, manager: &mut Manager) {
        let hidden_now = self.config.hidden_styles.clone();
        let images = std::cell::RefCell::new(&mut self.images);
        let mut clicked = Clicked::default();
        let mut new = false;
        let mut wanted = None;
        let current = manager
            .draft
            .as_ref()
            .and_then(|d| manager.entry(&d.base.id))
            .map(|e| (e.builtin, e.modified));
        let Manager {
            entries,
            browser,
            draft,
            ..
        } = manager;
        let shown_picture = draft
            .as_ref()
            .and_then(|d| entries.iter().find(|e| e.style.id == d.base.id))
            .and_then(|e| e.picture.clone());
        two_panes(
            ui,
            |ui, width, height| {
                let below = ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2.0;
                clicked = browse(
                    ui,
                    browser,
                    entries,
                    &hidden_now,
                    true,
                    &mut images.borrow_mut(),
                    width,
                    height - below,
                );
                new = ui
                    .add_sized(
                        [width, ui.spacing().interact_size.y],
                        egui::Button::new(t!("style.new")),
                    )
                    .clicked();
            },
            |ui, height| {
                let Some(draft) = draft.as_mut() else { return };
                widgets::form(ui, "style_edit", |ui| {
                    let fields = &mut draft.fields;
                    dialog_window::card(ui, |ui| {
                        picture(
                            ui,
                            &mut images.borrow_mut(),
                            shown_picture.as_deref(),
                            (height - FIELDS).clamp(*PICTURES.start(), *PICTURES.end()),
                        );
                        ui.add_space(4.0);
                        widgets::field(ui, &t!("style.field.name"), |ui, width| {
                            ui.add(
                                crate::look::singleline(&mut fields.name)
                                    .desired_width(width)
                                    .char_limit(120),
                            );
                        });
                        let names: Vec<String> =
                            CATEGORIES.iter().map(|c| category_name(c)).collect();
                        let at = CATEGORIES.iter().position(|c| *c == fields.category);
                        if let Some(index) =
                            widgets::field(ui, &t!("style.field.category"), |ui, width| {
                                widgets::dropdown(
                                    ui,
                                    "style_edit_category",
                                    width,
                                    &category_name(&fields.category),
                                    &names,
                                    at,
                                )
                            })
                        {
                            fields.category = CATEGORIES[index].to_owned();
                        }
                    });
                    dialog_window::card(ui, |ui| {
                        for (index, key) in BLOCKS.into_iter().enumerate() {
                            let (rows, hint) = if index == 0 {
                                (5, String::new())
                            } else {
                                (3, t!("style.field.optional"))
                            };
                            widgets::field(ui, &block_name(key), |ui, width| {
                                let id = format!("{key}{}", draft.base.id);
                                dialog_window::text_area(
                                    ui,
                                    &id,
                                    &mut fields.texts[index],
                                    width,
                                    rows,
                                    &hint,
                                );
                            });
                        }
                    });
                });
                // 기본 프리셋은 되돌리고, 직접 만든 것은 지운다. 단추의 자리는 같다
                let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                let place = |ui: &mut egui::Ui, on: bool, text: String| {
                    ui.add_enabled_ui(on, |ui| ui.add_sized(size, egui::Button::new(text)))
                        .inner
                };
                match current {
                    Some((true, modified)) => {
                        if place(ui, modified, t!("style.restore"))
                            .on_disabled_hover_text(t!("style.restore.none"))
                            .on_hover_text(t!("style.builtin.hint"))
                            .clicked()
                        {
                            wanted = Some(Ask::Restore);
                        }
                    }
                    _ => {
                        if place(ui, current.is_some(), t!("style.delete")).clicked() {
                            wanted = Some(Ask::Delete);
                        }
                    }
                }
            },
        );
        if wanted.is_some() {
            manager.ask = wanted;
        }
        if clicked
            .id
            .as_ref()
            .is_some_and(|id| manager.browser.selected.as_ref() != Some(id))
            && let Some(id) = clicked.id
        {
            manager.request(Next::Select(id), &self.library.root);
        }
        if new {
            manager.request(Next::New, &self.library.root);
        }
        if let Some((id, hide)) = clicked.eye {
            self.set_style_hidden(&id, hide);
        }
        // 바뀐 값은 다른 프리셋을 고르거나 창을 닫을 때 저장된다. 묻는 말도 단추 줄 자리에 놓아 창 크기가 그대로다
        dialog_window::footer(ui, |ui| match manager.ask.clone() {
            Some(ask) => self.manager_question(ui, manager, ask),
            None => {
                if ui.button(t!("common.close")).clicked() {
                    manager.request(Next::Close, &self.library.root);
                }
            }
        });
    }

    /// 스타일 프리셋을 목록에서 숨기거나 다시 보인다. 옵션 화면에 고치던 값이 있어도 이 값은 지켜 준다.
    pub(crate) fn set_style_hidden(&mut self, id: &str, hidden: bool) {
        self.config.set_style_hidden(id, hidden);
        if let Some(options) = self.options.as_mut() {
            options.config.hidden_styles = self.config.hidden_styles.clone();
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    fn manager_question(&mut self, ui: &mut egui::Ui, manager: &mut Manager, ask: Ask) {
        let (text, confirm) = match ask {
            Ask::Discard(_) => (t!("style.ask.discard"), t!("style.discard")),
            Ask::Delete => (t!("style.ask.delete"), t!("dialog.trash")),
            Ask::Restore => (t!("style.ask.restore"), t!("style.restore.confirm")),
        };
        ui.add(
            egui::Label::new(egui::RichText::new(text).color(widgets::warning_color(ui))).extend(),
        );
        if ui.button(confirm).clicked() {
            let id = manager
                .draft
                .as_ref()
                .map(|d| d.base.id.clone())
                .unwrap_or_default();
            let root = self.library.root.clone();
            let outcome = match &ask {
                Ask::Discard(next) => {
                    manager.draft = None;
                    manager.go(next.clone());
                    Ok(())
                }
                Ask::Delete => styles::delete(&root, &id).map(|()| {
                    manager.select(None);
                    manager.reload(&root);
                    self.say(&t!("style.deleted"));
                }),
                Ask::Restore => styles::restore(&root, &id).map(|()| {
                    manager.draft = None;
                    manager.reload(&root);
                    manager.select(Some(id.clone()));
                    self.say(&t!("style.restored"));
                }),
            };
            if let Err(error) = outcome {
                self.problem(error.to_string());
            }
            manager.ask = None;
        }
        if ui.button(t!("common.cancel")).clicked() {
            manager.ask = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        let blocks = BTreeMap::from([
            (
                "style".to_owned(),
                StyleText {
                    text: "ink".into(),
                    enabled: true,
                },
            ),
            (
                "lighting".to_owned(),
                StyleText {
                    text: "soft".into(),
                    enabled: false,
                },
            ),
        ]);
        Style::new("a", MINE, blocks).unwrap()
    }

    #[test]
    fn unsaved_values_are_kept_until_the_user_decides() {
        let base = style();
        let fields = Fields::of(&base);
        let same = fields.apply(&base);
        assert_eq!(same.blocks, base.blocks, "그대로면 켜고 끔도 그대로");
        let mut manager = Manager {
            draft: Some(Draft {
                base: base.clone(),
                fields,
                new: false,
            }),
            ..Default::default()
        };
        assert!(!manager.dirty() && manager.try_close(Path::new(".")));

        let mut manager = Manager {
            draft: Some(Draft {
                fields: Fields {
                    name: String::new(),
                    ..Fields::of(&base)
                },
                base,
                new: false,
            }),
            ..Default::default()
        };
        assert!(manager.dirty());
        assert!(
            !manager.try_close(Path::new(".")),
            "저장할 수 없는 값이면 먼저 묻는다"
        );
        assert!(manager.dirty() && matches!(manager.ask, Some(Ask::Discard(Next::Close))));
    }

    #[test]
    fn an_empty_new_preset_is_not_a_change_and_emptied_blocks_are_dropped() {
        let mut manager = Manager::default();
        manager.go(Next::New);
        assert!(!manager.dirty());
        manager.draft.as_mut().unwrap().fields.texts[0] = "ink".into();
        assert!(manager.dirty());
        let base = style();
        let mut fields = Fields::of(&base);
        fields.texts[1] = " ".into();
        let changed = fields.apply(&base);
        assert_eq!(
            changed
                .blocks
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["style"],
            "비운 조명은 담지 않는다"
        );
    }
}
