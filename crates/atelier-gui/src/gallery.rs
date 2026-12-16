//! 갤러리: 작품 목록.

use crate::app::{Action, App};
use crate::images::THUMB;
use crate::widgets;
use atelier_core::config::{GallerySort, GalleryView};
use atelier_core::model::{Status, Version, Work};
use atelier_core::t;
use eframe::egui;

/// 도구줄 검색 칸을 펼쳤을 때의 너비(모델 탭도 같다). 평소 접혀 있어 좁은 창에서도 같고, 넘친 항목 메뉴 안에서만 `SEARCH_NARROW`
pub const SEARCH_WIDTH: f32 = 173.0;
pub const SEARCH_NARROW: f32 = 80.0;

/// 검색 칸이 보는 곳. 설정에 저장하지 않는다
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Scope {
    #[default]
    All,
    Name,
    Prompt,
    WorkMemo,
    ImageMemo,
    Tags,
    Models,
}

impl Scope {
    const LIST: [Scope; 7] = [
        Scope::All,
        Scope::Name,
        Scope::Prompt,
        Scope::WorkMemo,
        Scope::ImageMemo,
        Scope::Tags,
        Scope::Models,
    ];

    fn title(self) -> String {
        match self {
            Scope::All => t!("gallery.scope.all"),
            Scope::Name => t!("gallery.col.name"),
            Scope::Prompt => t!("compare.prompt"),
            Scope::WorkMemo => t!("editor.work_memo"),
            Scope::ImageMemo => t!("editor.result.memo"),
            Scope::Tags => t!("gallery.col.tags"),
            Scope::Models => t!("gallery.scope.models"),
        }
    }

    fn sees(self, part: Scope) -> bool {
        self == Scope::All || self == part
    }
}

#[derive(Default)]
pub struct Filter {
    pub query: String,
    pub scope: Scope,
    pub tag: Option<String>,
    pub favorites: bool,
    /// 숨긴 작품도 보인다(선택 모드에서만 켠다)
    pub show_hidden: bool,
}

fn best_rating(work: &Work) -> Option<u8> {
    work.results().filter_map(|r| r.rating).max()
}

/// 저장된 모델 이름(파일 이름)에 딸린 다른 이름 — CivitAI의 모델 이름, 사용자가 붙인 이름.
/// (이름, LoRA인지)를 받아 줄바꿈으로 이은 글을 돌려준다
pub type Aliases<'a> = &'a dyn Fn(&str, bool) -> String;

fn matches(work: &Work, filter: &Filter, aliases: Aliases) -> bool {
    let query = filter.query.trim().to_lowercase();
    if work.hidden && !filter.show_hidden {
        return false;
    }
    if filter.favorites && !work.favorite {
        return false;
    }
    if filter.tag.as_ref().is_some_and(|t| !work.tags.contains(t)) {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    let has = |text: &str| text.to_lowercase().contains(&query);
    matches_work(work, filter.scope, &has)
        || work.versions.iter().any(|v| {
            matches_take(v, filter.scope, &has, aliases)
                || (filter.scope.sees(Scope::ImageMemo) && v.results.iter().any(|r| has(&r.memo)))
        })
}

/// 작품 자체(이름·작품 메모·태그)에 맞는지
fn matches_work(work: &Work, scope: Scope, has: &dyn Fn(&str) -> bool) -> bool {
    (scope.sees(Scope::Name) && has(&work.name))
        || (scope.sees(Scope::WorkMemo) && has(&work.memo))
        || (scope.sees(Scope::Tags) && work.tags.iter().any(|t| has(t)))
}

/// 테이크의 글이나 모델에 맞는지
fn matches_take(
    take: &Version,
    scope: Scope,
    has: &dyn Fn(&str) -> bool,
    aliases: Aliases,
) -> bool {
    (scope.sees(Scope::Prompt) && has(&take.render()))
        || (scope == Scope::All && has(&take.memo))
        || (scope.sees(Scope::Models)
            && take.settings.as_ref().is_some_and(|s| {
                has(&s.model)
                    || has(&aliases(&s.model, false))
                    || s.loras
                        .iter()
                        .any(|l| has(&l.name) || has(&aliases(&l.name, true)))
            }))
}

/// 검색으로 찾은 작품을 열 때 보여 줄 (테이크, 그림). `None`이면 평소처럼 대표를 보인다:
/// 검색어가 없거나, 작품 자체에 맞았거나, 대표의 테이크가 이미 맞는 때다
pub fn found(work: &Work, filter: &Filter, aliases: Aliases) -> Option<(String, Option<String>)> {
    let query = filter.query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let has = |text: &str| text.to_lowercase().contains(&query);
    if matches_work(work, filter.scope, &has) {
        return None;
    }
    let memo_seen = filter.scope.sees(Scope::ImageMemo);
    let cover = work.cover().map(|c| c.id.as_str());
    let holds_cover = |v: &&Version| v.results.iter().any(|r| Some(r.id.as_str()) == cover);
    if let Some(take) = work.versions.iter().find(holds_cover)
        && (matches_take(take, filter.scope, &has, aliases)
            || (memo_seen
                && take
                    .results
                    .iter()
                    .any(|r| Some(r.id.as_str()) == cover && has(&r.memo))))
    {
        return None;
    }
    let mut takes: Vec<&Version> = work.versions.iter().collect();
    takes.sort_by_key(|v| std::cmp::Reverse(atelier_core::history::number_of(&v.id)));
    if memo_seen {
        for take in &takes {
            if let Some(result) = take.results.iter().rev().find(|r| has(&r.memo)) {
                return Some((take.id.clone(), Some(result.id.clone())));
            }
        }
    }
    takes
        .iter()
        .find(|v| matches_take(v, filter.scope, &has, aliases))
        .map(|v| (v.id.clone(), None))
}

fn sort_name(sort: GallerySort) -> String {
    match sort {
        GallerySort::Updated => t!("sort.updated"),
        GallerySort::Created => t!("sort.created"),
        GallerySort::Name => t!("sort.name"),
        GallerySort::Rating => t!("sort.rating"),
    }
}

/// 기본 방향: 날짜는 최근 것, 별점은 높은 것, 이름은 가나다순
fn order(a: &Work, b: &Work, sort: GallerySort) -> std::cmp::Ordering {
    let name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
    match sort {
        GallerySort::Updated => b.updated_at.cmp(&a.updated_at),
        GallerySort::Created => b.created_at.cmp(&a.created_at),
        GallerySort::Name => name(),
        GallerySort::Rating => best_rating(b)
            .cmp(&best_rating(a))
            .then_with(|| b.updated_at.cmp(&a.updated_at)),
    }
}

const SORTS: [GallerySort; 4] = [
    GallerySort::Updated,
    GallerySort::Created,
    GallerySort::Name,
    GallerySort::Rating,
];

/// 거르기 드롭다운의 너비
const FILTER_WIDTH: f32 = 130.0;
/// 카드 그림의 한 변. 「자세히」는 한 줄에 하나라 따로 그린다.
fn card_side(view: GalleryView) -> f32 {
    match view {
        GalleryView::ExtraLarge => 360.0,
        GalleryView::Large => 288.0,
        GalleryView::Medium => 232.0,
        GalleryView::Small => 150.0,
        GalleryView::Details => ROW_PICTURE,
    }
}

/// 이름 두 줄이 차지하는 높이
const CAPTION: f32 = 58.0;
const ROW_PICTURE: f32 = 56.0;

/// 자세히 보기의 열
#[derive(Clone, Copy, PartialEq)]
enum Col {
    Name,
    Day,
    Rating,
    Takes,
    Images,
    Model,
    Tags,
    Memo,
}

impl Col {
    const ALL: [Col; 8] = [
        Col::Name,
        Col::Day,
        Col::Rating,
        Col::Takes,
        Col::Images,
        Col::Model,
        Col::Tags,
        Col::Memo,
    ];

    fn index(self) -> usize {
        Col::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    fn title(self) -> String {
        match self {
            Col::Name => t!("gallery.col.name"),
            Col::Day => t!("gallery.col.day"),
            Col::Rating => t!("gallery.col.rating"),
            Col::Takes => t!("gallery.col.takes"),
            Col::Images => t!("gallery.col.images"),
            Col::Model => t!("gallery.col.model"),
            Col::Tags => t!("gallery.col.tags"),
            Col::Memo => t!("gallery.col.memo"),
        }
    }

    /// 머리를 누르면 그 기준으로 정렬되는 열
    fn sort(self) -> Option<GallerySort> {
        match self {
            Col::Name => Some(GallerySort::Name),
            Col::Rating => Some(GallerySort::Rating),
            _ => None,
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Col::Name => 260.0,
            Col::Day => 84.0,
            Col::Rating => 70.0,
            Col::Takes | Col::Images => 52.0,
            Col::Model => 170.0,
            Col::Tags => 150.0,
            Col::Memo => 220.0,
        }
    }

    /// 줄 안의 글꼴: 머리 글자(위쪽 알약과 같은 크기)보다 한 단계(1pt) 작게
    fn font(self, ui: &egui::Ui) -> egui::FontId {
        let mut font = egui::TextStyle::Button.resolve(ui.style());
        font.size -= 1.0;
        font
    }

    /// 이름·태그·메모는 왼쪽, 나머지는 가운데 맞춤
    fn align(self) -> egui::Align {
        match self {
            Col::Name | Col::Tags | Col::Memo => egui::Align::Min,
            _ => egui::Align::Center,
        }
    }
}

/// 그림 오른쪽에서 글이 시작하는 자리(줄 왼쪽 기준)와 열 사이 간격
const TEXT_LEFT: f32 = ROW_PICTURE + 12.0;
const COL_GAP: f32 = 14.0;
/// 자세히 보기의 선택 모드에서 줄 앞이 벌어지는 너비와 그 자리의 동그라미 반지름
const PICK_GUTTER: f32 = 30.0;
const PICK_DOT: f32 = 9.0;
/// 끌어서 줄일 수 있는 가장 좁은 열
const COL_LEAST: f32 = 36.0;

/// 줄 너비에 들어가는 열과 너비. 직접 맞춘 너비가 우선이고, 모자라면 오른쪽 열부터 빠진다.
/// 메모 열을 맞추지 않았다면 남는 너비는 메모 열이 가져간다.
fn columns(row_width: f32, custom: &[f32]) -> Vec<(Col, f32)> {
    let room = (row_width - TEXT_LEFT - 12.0).max(Col::Name.default_width().min(180.0));
    let width = |col: Col| {
        custom
            .get(col.index())
            .copied()
            .filter(|w| *w > 0.0)
            .unwrap_or_else(|| col.default_width())
    };
    let mut out = vec![(Col::Name, width(Col::Name).min(room))];
    let mut used = out[0].1;
    for col in &Col::ALL[1..] {
        let w = width(*col);
        if used + COL_GAP + w > room {
            break;
        }
        used += COL_GAP + w;
        out.push((*col, w));
    }
    // 마지막 열인 메모는 이름처럼 남는 너비를 채운다
    if let Some((_, w)) = out.iter_mut().find(|(c, _)| *c == Col::Memo) {
        *w += (room - used).max(0.0);
    }
    out
}

/// 줄 안의 한 칸에 들어갈 글
fn cell_text(
    work: &atelier_core::model::Work,
    col: Col,
    sort: GallerySort,
    language: &str,
    models: &crate::model_library::Library,
) -> String {
    match col {
        Col::Name => work.name.clone(),
        Col::Day => table_day(
            match sort {
                GallerySort::Created => &work.created_at,
                _ => &work.updated_at,
            },
            language,
        ),
        // 별은 글자가 아니라 아이콘으로 그린다. 여기서는 개수만 문자로 넘긴다
        Col::Rating => best_rating(work).map(|r| r.to_string()).unwrap_or_default(),
        Col::Takes => work.versions.len().to_string(),
        Col::Images => work
            .results()
            .filter(|r| r.status == Status::Linked)
            .count()
            .to_string(),
        Col::Model => work
            .versions
            .iter()
            .find(|v| v.id == work.current_version_id)
            .and_then(|v| v.settings.as_ref())
            .map(|s| {
                // 사용자 지정 이름 > 모델 정보(시빗 조회 등)의 이름 > 파일명
                crate::model_library::display(
                    models.find(
                        atelier_core::model_info::Kind::Checkpoint.folders(),
                        &s.model,
                    ),
                    &s.model,
                    atelier_core::config::NameStyle::Custom,
                )
            })
            .unwrap_or_default(),
        Col::Tags => work.tags.join(", "),
        Col::Memo => work.memo.lines().next().unwrap_or_default().to_owned(),
    }
}

/// 작은 카드에도 들어가게 올해 날짜는 월-일만 쓴다
fn day_of(time: &str) -> String {
    let this_year = atelier_core::util::now_iso();
    let from = if time.get(..4) == this_year.get(..4) {
        5
    } else {
        0
    };
    time.get(from..10).unwrap_or(time).to_owned()
}

/// 자세히 보기의 날짜: 한·중·일은 연-월-일(yy-mm-dd), 영어는 월/일/연(mm/dd/yy)
fn table_day(time: &str, language: &str) -> String {
    let (Some(year), Some(month), Some(day)) = (time.get(2..4), time.get(5..7), time.get(8..10))
    else {
        return time.to_owned();
    };
    if language.starts_with("en") {
        format!("{month}/{day}/{year}")
    } else {
        format!("{year}-{month}-{day}")
    }
}

/// 한 줄로 줄여 그린다
fn paint_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    align: egui::Align,
) {
    if text.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let x = match align {
        egui::Align::Max => rect.right() - galley.size().x,
        egui::Align::Center => rect.center().x - galley.size().x / 2.0,
        egui::Align::Min => rect.left(),
    };
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}

/// 선택 모드로 드나드는 애니메이션의 이름
/// 카드 사이의 가장 좁은 틈
const GAP: f32 = 16.0;

fn view_name(view: GalleryView) -> String {
    match view {
        GalleryView::ExtraLarge => t!("gallery.view.extra"),
        GalleryView::Large => t!("gallery.view.large"),
        GalleryView::Medium => t!("gallery.view.medium"),
        GalleryView::Small => t!("gallery.view.small"),
        GalleryView::Details => t!("gallery.view.details"),
    }
}

impl App {
    pub fn gallery(&mut self, ui: &mut egui::Ui) {
        // 도구줄과 목록은 한 판이고 가는 선으로 가른다
        let mut board = crate::look::board(
            ui,
            crate::look::EDGE,
            crate::look::EDGE,
            crate::look::GAP,
            crate::look::EDGE,
        );
        // 목록은 판 아래 끝까지 내려가고, 빈 자리는 마지막 줄 뒤에만 둔다
        board.inner_margin.bottom = 0;
        egui::CentralPanel::default().frame(board).show(ui, |ui| {
            crate::look::on_card(ui);
            self.gallery_toolbar(ui);
            crate::look::hairline(ui);
            self.gallery_body(ui);
        });
    }

    /// 한 줄 도구 줄. 좁으면 순위가 큰 것부터 「⋯」에 들어가고 「선택」은 늘 남는다.
    fn gallery_toolbar(&mut self, ui: &mut egui::Ui) {
        let mut tags: Vec<String> = self
            .shelf
            .works
            .iter()
            .flat_map(|w| w.tags.clone())
            .collect();
        tags.sort();
        tags.dedup();
        let narrow = ui.available_width() < 1060.0;
        let filter_width = if narrow { 108.0 } else { FILTER_WIDTH };
        // 새 작품 | 검색·하트·정렬(역순)·태그 · 보기·선택·새로 고침. 별점은 거르지 않고 「별점순」으로 정렬한다
        let mut items = vec![
            ("new", 0),
            ("line", 0),
            ("search", 0),
            ("heart", 0),
            ("sort", 2),
        ];
        if !tags.is_empty() {
            items.push(("tags", 4));
        }
        items.extend([("view", 5), ("select", 0), ("refresh", 6)]);
        widgets::overflow_row(ui, "gallery_toolbar", &items, |ui, key, in_menu| {
            // 메뉴 안에서는 드롭다운 대신 옆으로 펼치는 목록을 쓴다
            let choose =
                |ui: &mut egui::Ui, id: &str, current: String, names: &[String], at: usize| {
                    if in_menu {
                        crate::model_tab::submenu(ui, current, names, at)
                    } else {
                        widgets::dropdown_fit(ui, id, filter_width, &current, names, Some(at))
                    }
                };
            match key {
                "new" => {
                    if ui.button(t!("gallery.new")).clicked() {
                        self.actions.push(Action::NewBlank);
                    }
                }
                "line" if !in_menu => {
                    ui.separator();
                }
                "line" => {}
                "search" => {
                    let scopes: Vec<String> = Scope::LIST.into_iter().map(Scope::title).collect();
                    let mut at = Scope::LIST
                        .iter()
                        .position(|s| *s == self.filter.scope)
                        .unwrap_or(0);
                    let search = crate::look::search(&mut self.filter.query)
                        .desired_width(if in_menu { SEARCH_NARROW } else { SEARCH_WIDTH })
                        .id(egui::Id::unique("gallery_search"));
                    // 넘친 항목 메뉴 안에서는 접지 않고, 범위 메뉴도 두지 않는다(메뉴 위의 메뉴가 된다)
                    ui.add(if in_menu {
                        search
                    } else {
                        search.folding().scoped(&mut at, &scopes)
                    });
                    self.filter.scope = Scope::LIST[at];
                }
                "heart" => {
                    widgets::heart_filter(ui, &mut self.filter.favorites);
                }
                "tags" => {
                    let names: Vec<String> = std::iter::once(t!("gallery.tags.all"))
                        .chain(tags.iter().cloned())
                        .collect();
                    let current = self
                        .filter
                        .tag
                        .clone()
                        .unwrap_or_else(|| t!("gallery.tags.all"));
                    let at = self
                        .filter
                        .tag
                        .as_ref()
                        .and_then(|chosen| tags.iter().position(|tag| tag == chosen))
                        .map_or(0, |i| i + 1);
                    if let Some(index) = choose(ui, "tag_filter", current, &names, at) {
                        self.filter.tag = index.checked_sub(1).map(|i| tags[i].clone());
                    }
                }
                "sort" => {
                    let names: Vec<String> = SORTS.into_iter().map(sort_name).collect();
                    let (sort, reverse) =
                        (self.config.gallery_sort, self.config.gallery_sort_reverse);
                    let at = SORTS.iter().position(|s| *s == sort).unwrap_or(0);
                    let (picked, turned) = if in_menu {
                        let picked = choose(ui, "gallery_sort", sort_name(sort), &names, at);
                        (picked, ui.button(t!("sort.reverse")).clicked())
                    } else {
                        ui.horizontal(|ui| {
                            let picked = choose(ui, "gallery_sort", sort_name(sort), &names, at);
                            (picked, widgets::sort_direction(ui, reverse))
                        })
                        .inner
                    };
                    if picked.is_some() || turned {
                        self.set_gallery_sort(picked.map_or(sort, |i| SORTS[i]), reverse != turned);
                    }
                }
                "view" => {
                    let names: Vec<String> = GalleryView::ALL.into_iter().map(view_name).collect();
                    let view = self.config.gallery_view;
                    let at = GalleryView::ALL
                        .iter()
                        .position(|v| *v == view)
                        .unwrap_or(0);
                    if let Some(index) = choose(ui, "gallery_view", view_name(view), &names, at) {
                        self.set_gallery_view(GalleryView::ALL[index]);
                    }
                }
                "refresh" => {
                    if ui.button(t!("common.refresh")).clicked() {
                        self.actions.push(Action::ReloadList);
                    }
                }
                _ => {
                    // 선택 중에는 감추지 않고 눌리지만 않게 한다. 감추면 툭 사라진다
                    let on = self.selection.is_some();
                    let enabled = on || !self.shelf.works.is_empty();
                    if ui
                        .add_enabled_ui(enabled, |ui| {
                            crate::widgets::toggle_pill(ui, on, t!("gallery.select"))
                        })
                        .inner
                        .clicked()
                    {
                        if on {
                            self.selection = None;
                            // 숨긴 작품은 선택 모드에서만 보인다
                            self.filter.show_hidden = false;
                        } else {
                            self.selection = Some(Default::default());
                        }
                    }
                }
            }
        });
    }

    fn gallery_body(&mut self, ui: &mut egui::Ui) {
        // 읽지 못한 작품은 가리킬 칸이 없어 상태창으로만 알린다
        for (path, reason) in &self.shelf.broken {
            let text = t!("gallery.broken", path = path.display(), reason = reason);
            if self.told_broken.insert(text.clone()) {
                self.problems.push(text);
            }
        }
        let mut shown: Vec<usize> = (0..self.shelf.works.len())
            .filter(|&i| {
                matches(&self.shelf.works[i], &self.filter, &|name, lora| {
                    self.model_library.alias_text(name, lora)
                })
            })
            .collect();
        let (sort, reverse) = (self.config.gallery_sort, self.config.gallery_sort_reverse);
        shown.sort_by(|&a, &b| {
            let found = order(&self.shelf.works[a], &self.shelf.works[b], sort);
            if reverse { found.reverse() } else { found }
        });
        self.selection_bar(ui, &shown);
        if shown.is_empty() {
            // 도구 줄 아래만. 화면 전체를 잡으면 검색 칸의 단추가 눌리지 않는다
            self.background_menu(ui, ui.available_rect_before_wrap());
            crate::widgets::centered_message(
                ui,
                if self.shelf.works.is_empty() {
                    t!("gallery.empty")
                } else {
                    t!("gallery.no_match")
                },
            );
            return;
        }
        self.gallery_wheel(ui);
        let view = self.config.gallery_view;
        let side = card_side(view);
        let details = view == GalleryView::Details;
        // 스크롤 막대가 차지할 자리를 미리 뺀다
        let width = ui.available_width() - ui.spacing().scroll.allocated_width();
        let (columns, gap) = if details {
            (1, 0.0)
        } else {
            crate::widgets::spread(width, side, GAP)
        };
        let rows = shown.len().div_ceil(columns);
        let height = if details {
            ROW_PICTURE + 8.0
        } else {
            side + CAPTION
        };
        if details {
            self.details_header(ui, width, &shown);
        }
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("gallery_scroll", details))
            .auto_shrink(false)
            .content_margin(crate::look::list_foot(
                ui,
                "gallery",
                self.selection.is_some(),
            ));
        let stride = height + ui.spacing().item_spacing.y;
        let page = (self.gallery_view_at.1 / stride).floor().max(1.0) as usize;
        if let Some(at) = self.gallery_keys(ui.ctx(), &shown, columns, page) {
            let (offset, seen) = self.gallery_view_at;
            if let Some(to) = crate::keys::follow(at / columns, stride, height, offset, seen) {
                area = area.vertical_scroll_offset(to);
            }
        }
        self.gallery_rects.clear();
        self.gallery_order = shown
            .iter()
            .map(|&i| self.shelf.works[i].id.clone())
            .collect();
        let output = area.show_rows(ui, height, rows, |ui, range| {
            // 카드보다 먼저 깔아야 카드 위의 클릭은 카드가 가져간다
            self.background_menu(ui, ui.clip_rect());
            for row in range {
                if details {
                    self.card(ui, shown[row]);
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // 카드 바탕이 옆 카드와의 틈을 알도록 남긴다
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("gallery_card_gap"), gap));
                    for &index in shown.iter().skip(row * columns).take(columns) {
                        ui.add_space(gap);
                        self.card(ui, index);
                    }
                });
            }
        });
        self.gallery_view_at = (output.state.clamped_offset().y, output.inner_rect.height());
        // 선택 모드: 빈 곳이나 고르지 않은 카드를 끌어 여러 개를 고른다
        if let Some(selection) = &self.selection
            && self.modal.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let cards = self.gallery_rects.clone();
            let now: Vec<String> = selection.iter().cloned().collect();
            let found = crate::widgets::lasso(
                ui,
                ui.make_persistent_id("gallery_lasso"),
                output.inner_rect,
                &cards,
                &now,
                |_| true,
            );
            if let Some(all) = found {
                self.selection = Some(all.into_iter().collect());
            }
        }
    }

    /// 방향키·WASD로 카드를 옮기고 Enter로 열고(선택 모드에서는 고르고) Delete로 지우기를 묻고 Esc로 물러난다.
    /// 옮겼으면 새 자리를 돌려준다.
    fn gallery_keys(
        &mut self,
        ctx: &egui::Context,
        shown: &[usize],
        columns: usize,
        page: usize,
    ) -> Option<usize> {
        if self.modal.is_some() || self.models.selected.is_some() || egui::Popup::is_any_open(ctx) {
            return None;
        }
        let nav = crate::keys::read(ctx);
        if (nav.moving() || nav.enter || nav.space || nav.delete)
            && let Some(id) = crate::widgets::pointed_item::<String>(ctx)
        {
            self.gallery_cursor = Some(id);
        }
        let at = self
            .gallery_cursor
            .as_ref()
            .and_then(|id| shown.iter().position(|&i| self.shelf.works[i].id == *id));
        if nav.moving() {
            crate::widgets::keyboard_moved(ctx);
        }
        let next = crate::keys::in_grid(at, nav, columns, shown.len(), page);
        self.gallery_cursor = next.map(|n| self.shelf.works[shown[n]].id.clone());
        if nav.escape {
            if self.selection.take().is_none() {
                self.gallery_cursor = None;
            }
        } else if let Some(id) = self
            .gallery_cursor
            .clone()
            .filter(|_| nav.enter || (nav.space && self.selection.is_some()))
        {
            match self.selection.as_mut() {
                Some(selection) => {
                    if !selection.remove(&id) {
                        selection.insert(id);
                    }
                }
                None => self.actions.push(Action::OpenFound(id)),
            }
        } else if nav.delete {
            let ids: Vec<String> = match &self.selection {
                Some(selection) if !selection.is_empty() => selection.iter().cloned().collect(),
                _ => self.gallery_cursor.clone().into_iter().collect(),
            };
            if !ids.is_empty() {
                self.actions.push(Action::AskDeleteWorks(ids));
            }
        }
        next.filter(|_| nav.moving())
    }

    fn set_gallery_view(&mut self, view: GalleryView) {
        if view == self.config.gallery_view {
            return;
        }
        self.config.gallery_view = view;
        if let Some(options) = self.options.as_mut() {
            options.config.gallery_view = view;
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    /// 자세히 보기의 열 머리. 이름·최고 별점 머리를 누르면 그 기준으로 정렬되고, 같은 머리를 다시 누르면 방향이 바뀐다.
    /// 열 사이의 선을 끌면 앞 열의 너비가 바뀌고, 두 번 누르면 그 열에서 가장 긴 글에 맞춰 붙는다.
    fn details_header(&mut self, ui: &mut egui::Ui, width: f32, shown: &[usize]) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(width, ui.spacing().interact_size.y),
            egui::Sense::hover(),
        );
        let (sort, reverse) = (self.config.gallery_sort, self.config.gallery_sort_reverse);
        let line = crate::look::palette(ui).line;
        let mut x = rect.left() + TEXT_LEFT;
        let mut clicked = None;
        let mut resized: Option<(Col, f32, bool)> = None;
        let shown_columns = columns(width, &self.config.gallery_columns);
        let last = shown_columns.len().saturating_sub(1);
        for (at_index, (col, col_width)) in shown_columns.into_iter().enumerate() {
            let area = egui::Rect::from_min_size(
                egui::pos2(x, rect.top()),
                egui::vec2(col_width, rect.height()),
            );
            x += col_width + COL_GAP;
            // 날짜 열은 지금 정렬이 날짜 기준일 때 눌러 방향을 바꾼다
            let target = col.sort().or(match col {
                Col::Day => Some(match sort {
                    GallerySort::Created => GallerySort::Created,
                    _ => GallerySort::Updated,
                }),
                _ => None,
            });
            let active = target == Some(sort);
            // 정렬 기준인 머리는 색이 아니라 굵은 글자로 보인다
            let size = egui::TextStyle::Button.resolve(ui.style()).size;
            let font = if active {
                crate::look::bold(size)
            } else {
                egui::FontId::proportional(size)
            };
            // 머리 글자는 위쪽 알약과 같은 크기로, 열 가운데에 둔다
            paint_cell(
                ui,
                area,
                &col.title(),
                font,
                crate::look::caption(ui),
                egui::Align::Center,
            );
            if let Some(target) = target {
                let hit = ui
                    .interact(
                        area,
                        ui.make_persistent_id(("gallery_col", target as u8, col.index())),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if hit.clicked() {
                    clicked = Some((target, active));
                }
            }
            // 마지막 열은 남는 너비를 채우므로 오른쪽에 선이 없다
            if at_index == last {
                continue;
            }
            // 열 사이의 선. 누르는 자리는 선 양옆으로 넓게 잡되 머리 글을 누르는 자리와 겹치지 않게 선 위에 올린다
            let at = x - COL_GAP / 2.0;
            ui.painter()
                .vline(at, rect.y_range().shrink(6.0), egui::Stroke::new(1.0, line));
            let grip = ui.interact(
                egui::Rect::from_x_y_ranges((at - 5.0)..=(at + 5.0), rect.y_range()),
                ui.make_persistent_id(("gallery_col_grip", col.index())),
                egui::Sense::click_and_drag(),
            );
            let grip = grip.on_hover_cursor(egui::CursorIcon::ResizeColumn);
            if grip.double_clicked() {
                resized = Some((col, self.fitted_width(ui, col, shown), true));
            } else if grip.dragged() {
                resized = Some((col, (col_width + grip.drag_delta().x).max(COL_LEAST), false));
            } else if grip.drag_stopped() {
                resized = Some((col, col_width, true));
            }
            // 선을 끌거나 두 번 눌렀을 때는 머리 누름이 정렬로 새지 않게 한다
            if grip.clicked() || grip.dragged() || grip.drag_stopped() {
                clicked = None;
            }
        }
        if let Some((col, wide, save)) = resized {
            let widths = &mut self.config.gallery_columns;
            if widths.len() < Col::ALL.len() {
                widths.resize(Col::ALL.len(), 0.0);
            }
            widths[col.index()] = wide;
            if save && let Err(error) = self.config.save(&self.library.root) {
                self.problem(error.to_string());
            }
        } else if let Some((target, active)) = clicked {
            self.set_gallery_sort(target, if active { !reverse } else { false });
        }
    }

    /// 열에서 가장 긴 글(머리 포함)에 딱 맞는 너비
    fn fitted_width(&self, ui: &egui::Ui, col: Col, shown: &[usize]) -> f32 {
        let measure = |text: &str, font: egui::FontId| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
                .size()
                .x
        };
        let sort = self.config.gallery_sort;
        let star_cell = egui::TextStyle::Button.resolve(ui.style()).size;
        let body = shown
            .iter()
            .map(|&i| {
                let text = cell_text(
                    &self.shelf.works[i],
                    col,
                    sort,
                    &self.config.language,
                    &self.model_library,
                );
                if col == Col::Rating {
                    let count = text.parse::<u8>().unwrap_or(0);
                    return crate::anim::star_strip_width(count, star_cell);
                }
                measure(&text, col.font(ui))
            })
            .fold(0.0_f32, f32::max);
        let head = measure(&col.title(), egui::TextStyle::Button.resolve(ui.style()));
        (body.max(head) + 2.0).ceil().max(COL_LEAST)
    }

    fn set_gallery_sort(&mut self, sort: GallerySort, reverse: bool) {
        (self.config.gallery_sort, self.config.gallery_sort_reverse) = (sort, reverse);
        if let Some(options) = self.options.as_mut() {
            (
                options.config.gallery_sort,
                options.config.gallery_sort_reverse,
            ) = (sort, reverse);
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    /// Ctrl+휠: 위로 굴리면 한 단계 크게
    fn gallery_wheel(&mut self, ui: &mut egui::Ui) {
        if self.modal.is_some() || !ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
            return;
        }
        let turned: f32 = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::MouseWheel {
                        delta, modifiers, ..
                    } if modifiers.ctrl => Some(delta.y),
                    _ => None,
                })
                .sum()
        });
        if turned != 0.0 {
            let next = self.config.gallery_view.step(turned > 0.0);
            self.set_gallery_view(next);
        }
    }

    /// 갤러리 빈 곳의 오른쪽 클릭 메뉴
    fn background_menu(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let background = ui.interact(
            area,
            ui.scope_id().with("gallery_background"),
            egui::Sense::click(),
        );
        background.context_menu(|ui| {
            if ui.button(t!("gallery.new")).clicked() {
                self.actions.push(Action::NewBlank);
                ui.close();
            }
            if ui
                .add_enabled(
                    self.analyzing.is_none(),
                    egui::Button::new(t!("gallery.paste")),
                )
                .clicked()
            {
                // 클립보드의 이미지는 다음 화면에서 붙여넣기 사건으로 온다
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
        });
    }

    /// 선택 알약. 모델 탭과 같이 아래에서 알약째로 올라오고, 끝내면 같은 길로 내려간다.
    fn selection_bar(&mut self, ui: &mut egui::Ui, shown: &[usize]) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let open = self.selection.is_some();
        // 알림 알약은 동작 알약 위로 뜬다
        self.notices.lift = if open {
            crate::model_manage::BAR + 8.0
        } else {
            0.0
        };
        let id = egui::Id::unique("gallery_select_bar");
        let count_id = id.with("count");
        // 없어진 작품은 선택에서도 뺀다
        if let Some(selection) = self.selection.as_mut() {
            selection.retain(|id| self.shelf.works.iter().any(|w| w.id == *id));
            ctx.data_mut(|d| d.insert_temp(count_id, selection.len()));
        }
        // 내려가는 동안에는 마지막 개수를 그대로 보인다
        let count: usize = ctx.data(|d| d.get_temp(count_id)).unwrap_or(0);
        let chosen: Vec<String> = self
            .selection
            .as_ref()
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        let visible: Vec<String> = shown
            .iter()
            .map(|&i| self.shelf.works[i].id.clone())
            .collect();
        let hidden = chosen.iter().filter(|id| !visible.contains(id)).count();
        // 고른 것이 모두 숨긴 작품이면 다시 보이게 하는 단추가 된다
        let all_hidden = !chosen.is_empty()
            && chosen
                .iter()
                .all(|id| self.shelf.works.iter().any(|w| w.id == *id && w.hidden));
        let (mut all, mut delete, mut hide, mut leave) = (false, false, false, false);
        let mut show_hidden = self.filter.show_hidden;
        // 고른 수가 늘어도 뒤 단추가 옮겨 가지 않게 전부 골랐을 때의 너비를 잡는다
        let most = self.shelf.works.len();
        crate::model_manage::rising_pill(&ctx, id, area, open, |ui| {
            let selected = [t!("gallery.selected", count = most)];
            let width = crate::widgets::steady_text(ui, egui::TextStyle::Body, &selected);
            let label = ui.add_sized(
                [width, ui.spacing().interact_size.y],
                egui::Label::new(
                    egui::RichText::new(t!("gallery.selected", count = count)).strong(),
                )
                .selectable(false),
            );
            // 가려진 것까지 지워지므로 알린다
            if hidden > 0 {
                crate::status::flag(
                    ui,
                    label.rect,
                    &t!("gallery.selected.hidden", count = hidden),
                );
            }
            ui.separator();
            all = ui.button(t!("gallery.select.all")).clicked();
            let button = crate::widgets::steady_button(
                ui,
                &t!("gallery.select.delete", count = count),
                &[t!("gallery.select.delete", count = most)],
            );
            delete = ui.add_enabled(count > 0, button).clicked();
            let hide_text = if all_hidden {
                t!("gallery.select.unhide", count = count)
            } else {
                t!("gallery.select.hide", count = count)
            };
            let both = [
                t!("gallery.select.unhide", count = most),
                t!("gallery.select.hide", count = most),
            ];
            let button = crate::widgets::steady_button(ui, &hide_text, &both);
            hide = ui.add_enabled(count > 0, button).clicked();
            ui.separator();
            crate::anim::checkbox(ui, &mut show_hidden, t!("gallery.select.show_hidden"));
            leave = ui.button(t!("common.cancel")).clicked();
        });
        if !open {
            return;
        }
        self.filter.show_hidden = show_hidden;
        if all && let Some(selection) = self.selection.as_mut() {
            selection.extend(visible);
        }
        if delete {
            self.actions.push(Action::AskDeleteWorks(chosen.clone()));
        }
        if hide {
            self.actions.push(Action::Hide(chosen, !all_hidden));
            if let Some(selection) = self.selection.as_mut() {
                selection.clear();
            }
        }
        if leave {
            self.selection = None;
            // 숨긴 작품은 선택 모드에서만 보인다
            self.filter.show_hidden = false;
        }
    }

    /// 선택 모드에서 작품을 눌렀다: 고르거나 풀고, Shift면 마지막으로 누른 작품까지 모두 고른다
    fn pick_work(&mut self, ui: &egui::Ui, id: &str) {
        let shift = ui.input(|i| i.modifiers.shift);
        let order = &self.gallery_order;
        let range: Vec<String> = match (shift, self.gallery_cursor.as_ref()) {
            (true, Some(anchor)) => {
                let from = order.iter().position(|w| w == anchor);
                let to = order.iter().position(|w| w == id);
                match (from, to) {
                    (Some(a), Some(b)) => order[a.min(b)..=a.max(b)].to_vec(),
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        };
        if let Some(selection) = self.selection.as_mut() {
            if range.is_empty() {
                if !selection.remove(id) {
                    selection.insert(id.to_owned());
                }
            } else {
                selection.extend(range);
            }
        }
        self.gallery_cursor = Some(id.to_owned());
    }

    fn card(&mut self, ui: &mut egui::Ui, index: usize) {
        let work = &self.shelf.works[index];
        let id = work.id.clone();
        let current = work.current_version_id.clone();
        // 대표 결과의 썸네일, 없으면 참고 그림
        let thumbnail = work
            .cover()
            .and_then(|r| r.thumbnail.clone())
            .or_else(|| work.references.iter().find_map(|r| r.thumbnail.clone()))
            .and_then(|name| self.library.thumb_dir(&id).ok().map(|d| d.join(name)));
        let results = work
            .results()
            .filter(|r| r.status == Status::Linked)
            .count();
        let title = work.name.clone();
        let rating = best_rating(work)
            .map(|r| format!(" · ★{r}"))
            .unwrap_or_default();
        // 아랫줄은 정렬 기준을 보인다
        let counts = t!(
            "gallery.card",
            versions = work.versions.len(),
            images = results
        ) + &rating;
        let day = day_of;
        let info = match self.config.gallery_sort {
            GallerySort::Updated => format!("{} · {counts}", day(&work.updated_at)),
            GallerySort::Created => format!("{} · {counts}", day(&work.created_at)),
            GallerySort::Name | GallerySort::Rating => counts,
        };
        let favorite = work.favorite;
        let concealed = work.hidden;
        let details_view = self.config.gallery_view == GalleryView::Details;
        // 자세히 보기의 칸: 이름, 날짜, 최고 별점, 테이크·이미지 수, 모델, 태그, 메모 첫 줄
        let sort = self.config.gallery_sort;
        let language = self.config.language.clone();
        let sheet: Vec<(Col, String)> = if details_view {
            Col::ALL[1..]
                .iter()
                .map(|col| {
                    (
                        *col,
                        cell_text(work, *col, sort, &language, &self.model_library),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let has_picture = work.results().next().is_some();
        let view = self.config.gallery_view;
        let details = view == GalleryView::Details;
        let side = card_side(view);
        // 큰 카드는 더 큰 작은 그림을 읽어야 흐리지 않다
        let read = if side > THUMB as f32 * 0.75 {
            THUMB * 2
        } else {
            THUMB
        };
        let size = if details {
            egui::vec2(ui.available_width(), ROW_PICTURE + 8.0)
        } else {
            egui::vec2(side, side + CAPTION)
        };
        let layout = if details {
            egui::Layout::left_to_right(egui::Align::Center)
        } else {
            egui::Layout::top_down(egui::Align::Min)
        };
        ui.allocate_ui_with_layout(size, layout, |ui| {
            if concealed {
                ui.multiply_opacity(0.45);
            }
            let mut line = None;
            let card_area;
            // 키보드로 옮겨 온 카드는 마우스를 올린 것과 같은 바탕을 받는다
            let pointed = self.gallery_cursor.as_deref() == Some(id.as_str())
                && crate::widgets::kb_cursor_visible(ui.ctx());
            if details {
                ui.set_min_size(size);
                let rect = egui::Rect::from_min_size(ui.min_rect().min, size);
                let row = ui
                    .interact(
                        rect,
                        ui.make_persistent_id(("work_row", &id)),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                card_area = rect;
                crate::widgets::mouse_on(ui.ctx(), &id, row.contains_pointer());
                let glow = crate::anim::flag(
                    ui.ctx(),
                    row.id.with("hover"),
                    row.contains_pointer() || pointed,
                    crate::anim::FAST,
                );
                ui.painter().rect_filled(
                    rect,
                    crate::theme::radius(),
                    ui.visuals()
                        .widgets
                        .hovered
                        .weak_bg_fill
                        .gamma_multiply(glow),
                );
                line = Some(row);
            } else {
                // 칸 전체를 차지해야 바탕이 아래 줄의 그림을 침범하지 않고, 줄 간격이 스크롤 계산과 맞는다
                ui.set_min_size(size);
                let rect = egui::Rect::from_min_size(ui.min_rect().min, size);
                card_area = rect;
                crate::widgets::mouse_on(ui.ctx(), &id, ui.rect_contains_pointer(rect));
                let glow = crate::anim::flag(
                    ui.ctx(),
                    egui::Id::unique(("work_card_glow", &id)),
                    ui.rect_contains_pointer(rect) || pointed,
                    crate::anim::FAST,
                );
                let gap: f32 = ui
                    .data(|d| d.get_temp(egui::Id::unique("gallery_card_gap")))
                    .unwrap_or(GAP);
                ui.painter().rect_filled(
                    crate::widgets::card_back(ui, rect, gap),
                    crate::theme::radius(),
                    ui.visuals()
                        .widgets
                        .hovered
                        .weak_bg_fill
                        .gamma_multiply(glow),
                );
            }
            // 선택 모드의 표시는 모델 탭과 같다: 카드는 오른쪽 위에 동그라미가 나타나고 고르면 색이 찬다.
            // 자세히 보기는 작은 그림을 가리지 않게 줄 앞이 벌어지며 그 자리에 동그라미가 자란다(사용자 확정 시안)
            let selecting = self.selection.is_some();
            let choosing = crate::anim::flag(
                ui.ctx(),
                egui::Id::unique(("work_choosing", &id)),
                selecting,
                if details {
                    crate::anim::MOVE
                } else {
                    crate::anim::FAST
                },
            );
            let gutter = if details {
                PICK_GUTTER * egui::emath::easing::cubic_out(choosing)
            } else {
                0.0
            };
            ui.add_space(gutter);
            // 외곽선이 그림에 붙지 않고 잘리지도 않게 칸 안쪽에 여백을 둔다
            let pad = if details { 4.0 } else { 6.0 };
            let (cell, _) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
            let mut inner = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cell.shrink(pad))
                    .id_salt(("card_picture", &id)),
            );
            // 작은 칸에서는 "이미지 없음" 같은 안내 글이 옆 칸으로 새지 않게 자른다
            if details {
                inner.set_clip_rect(cell.intersect(inner.clip_rect()));
            }
            let response = self
                .images
                .show_card(
                    &mut inner,
                    thumbnail.as_deref(),
                    read,
                    egui::Vec2::splat(side - pad * 2.0),
                    card_area,
                    self.config.model_cover == atelier_core::config::CoverFit::Fill,
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            // 대표 그림이 성인용이면 카드도 흐리고, 카드에 올리면 눈 알약이 나온다
            if let Some(path) = thumbnail.as_deref() {
                let pointed = ui.ctx().rect_contains_pointer(ui.layer_id(), card_area);
                crate::thumbs::adult_veil(
                    &mut inner,
                    &mut self.images,
                    path,
                    response.rect,
                    pointed,
                );
            }
            // 편집 화면의 결과 줄 외곽선과 같은 값(그림 밖 2.5, 두께 2)
            let ring = response.rect.expand(2.5);
            let round = crate::theme::radius();
            let align = if details {
                egui::Align::Min
            } else {
                egui::Align::Center
            };
            let name = if details {
                // 열마다 정해진 자리에 글을 그린다. 이름은 줄 전체를 누르는 것과 같다
                let row = line.clone().expect("자세히 보기의 줄");
                let rect = row.rect;
                let weak = ui.visuals().weak_text_color();
                let mut x = rect.left() + TEXT_LEFT;
                for (col, width) in columns(rect.width(), &self.config.gallery_columns) {
                    // 줄 앞이 벌어진 만큼 이름 열만 좁아진다(다른 열은 머리와 줄이 맞는다)
                    let shift = if col == Col::Name { gutter } else { 0.0 };
                    let area = egui::Rect::from_min_size(
                        egui::pos2(x + shift, rect.top()),
                        egui::vec2((width - shift).max(0.0), rect.height()),
                    );
                    x += width + COL_GAP;
                    if col == Col::Name {
                        paint_cell(
                            ui,
                            area,
                            &title,
                            col.font(ui),
                            ui.visuals().strong_text_color(),
                            col.align(),
                        );
                    } else if let Some((_, text)) = sheet.iter().find(|(c, _)| *c == col) {
                        if col == Col::Rating {
                            if let Ok(count) = text.parse::<u8>() {
                                let cell = egui::TextStyle::Button.resolve(ui.style()).size;
                                crate::anim::paint_stars(
                                    ui.painter(),
                                    area,
                                    col.align(),
                                    count,
                                    cell,
                                );
                            }
                        } else {
                            paint_cell(ui, area, text, col.font(ui), weak, col.align());
                        }
                    }
                }
                row
            } else {
                ui.with_layout(egui::Layout::top_down(align), |ui| {
                    // 그림과 이름 사이를 모델 카드와 맞춘다
                    ui.add_space(-4.0);
                    let name = ui.add(
                        egui::Label::new(egui::RichText::new(title).strong())
                            .truncate()
                            .sense(egui::Sense::click()),
                    );
                    let note = crate::look::note_fit(ui, &info, ui.available_width());
                    ui.add(
                        egui::Label::new(egui::RichText::new(info).weak().font(note)).truncate(),
                    );
                    name
                })
                .inner
            };
            self.gallery_rects.push((id.clone(), response.rect));
            let chosen = self.selection.as_ref().is_some_and(|s| s.contains(&id));
            let pick = crate::anim::flag(
                ui.ctx(),
                egui::Id::unique(("work_pick", &id)),
                chosen,
                crate::anim::FAST,
            );
            let inside = response.rect;
            if let Some(row) = line.as_ref().filter(|_| details) {
                // 동그라미는 벌어진 자리 가운데에서 살짝 넘치게 자랐다 자리를 잡는다
                let grow = egui::emath::easing::back_out(choosing.clamp(0.0, 1.0));
                crate::widgets::pick_circle(
                    ui.painter(),
                    egui::pos2(row.rect.left() + gutter / 2.0 + 3.0, row.rect.center().y),
                    PICK_DOT * grow,
                    choosing,
                    pick,
                );
            } else {
                crate::widgets::pick_circle(
                    ui.painter(),
                    inside.right_top() + egui::vec2(-16.0, 16.0),
                    crate::widgets::PICK_RADIUS,
                    choosing,
                    pick,
                );
            }
            if chosen {
                ui.painter().rect_stroke(
                    ring,
                    round,
                    egui::Stroke::new(2.0, crate::theme::accent()),
                    egui::StrokeKind::Outside,
                );
            }
            if crate::widgets::card_heart(
                ui,
                egui::Id::unique(("work_heart", &id)),
                response.rect,
                response.contains_pointer(),
                favorite,
                details,
            ) {
                self.actions.push(Action::Favorite(id.clone(), !favorite));
            }
            if selecting {
                // 선택 모드에서는 눌러도 열지 않고 고른다. Shift는 마지막으로 누른 작품까지 모두 고른다
                if response.clicked()
                    || name.clicked()
                    || line.as_ref().is_some_and(|l| l.clicked())
                {
                    self.pick_work(ui, &id);
                }
                return;
            }
            if response.clicked() || name.clicked() || line.as_ref().is_some_and(|l| l.clicked()) {
                self.actions.push(Action::OpenFound(id.clone()));
            }
            let shown =
                line.map_or_else(|| response.clone(), |l| l | response.clone() | name.clone());
            shown.context_menu(|ui| {
                if ui.button(t!("gallery.menu.open")).clicked() {
                    self.actions.push(Action::OpenFound(id.clone()));
                    ui.close();
                }
                // 볼 이미지가 없는 작품은 흐리게 둔다
                if ui
                    .add_enabled(has_picture, egui::Button::new(t!("gallery.menu.view")))
                    .clicked()
                {
                    self.actions.push(Action::ViewWork(id.clone()));
                    ui.close();
                }
                ui.separator();
                if ui
                    .button(if favorite {
                        t!("gallery.menu.unfavorite")
                    } else {
                        t!("gallery.menu.favorite")
                    })
                    .clicked()
                {
                    self.actions.push(Action::Favorite(id.clone(), !favorite));
                    ui.close();
                }
                if ui.button(t!("editor.duplicate")).clicked() {
                    self.actions
                        .push(Action::Duplicate(id.clone(), current.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.button(t!("gallery.menu.delete")).clicked() {
                    self.actions.push(Action::AskDeleteWorks(vec![id.clone()]));
                    ui.close();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftover_width_is_shared_between_the_cards() {
        let (columns, gap) = crate::widgets::spread(1000.0, 232.0, GAP);
        assert_eq!(columns, 3);
        assert!((columns as f32 * 232.0 + (columns as f32 + 1.0) * gap - 1000.0).abs() < 0.01);
        assert_eq!(crate::widgets::spread(100.0, 232.0, GAP), (1, 0.0));
        assert_eq!(GalleryView::Medium.step(true), GalleryView::Large);
        assert_eq!(GalleryView::ExtraLarge.step(true), GalleryView::ExtraLarge);
        assert_eq!(GalleryView::Details.step(false), GalleryView::Details);
    }

    fn picture(id: &str, memo: &str) -> atelier_core::model::ResultItem {
        atelier_core::model::ResultItem {
            id: id.into(),
            source: atelier_core::model::ResultSource::GeneratedByTool,
            root: atelier_core::model::Root::ComfyuiOutput,
            path: format!("{id}.png"),
            sha256: String::new(),
            thumbnail: Some(format!("{id}.jpg")),
            width: 8,
            height: 8,
            created_at: String::new(),
            status: Status::Linked,
            snapshot: None,
            rating: None,
            memo: memo.into(),
            adult: false,
            extra: Default::default(),
        }
    }

    fn take(id: &str, text: &str, results: Vec<atelier_core::model::ResultItem>) -> Version {
        let mut take = atelier_core::store::blank_version(
            id,
            None,
            atelier_core::model::VersionOrigin::Manual,
            "",
        );
        take.positive_override = Some(text.into());
        take.results = results;
        take
    }

    fn villa() -> Work {
        Work {
            format: String::new(),
            schema_version: 1,
            id: "w".into(),
            name: "풀빌라".into(),
            tags: vec!["여름".into()],
            favorite: false,
            hidden: false,
            memo: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            references: Vec::new(),
            versions: vec![
                take("v1", "아침 수영장", vec![picture("a", "")]),
                take(
                    "v2",
                    "노을 수영장",
                    vec![picture("b", "마음에 듦"), picture("c", "")],
                ),
                take("v3", "밤 수영장", vec![picture("d", "")]),
            ],
            current_version_id: "v1".into(),
            cover_result_id: Some("a".into()),
            extra: Default::default(),
        }
    }

    fn find(query: &str, scope: Scope) -> (bool, Option<(String, Option<String>)>) {
        let filter = Filter {
            query: query.into(),
            scope,
            ..Default::default()
        };
        let work = villa();
        let none: Aliases = &|_, _| String::new();
        (matches(&work, &filter, none), found(&work, &filter, none))
    }

    #[test]
    fn a_search_opens_the_take_or_picture_that_matched() {
        let at =
            |take: &str, result: Option<&str>| Some((take.to_owned(), result.map(str::to_owned)));
        assert_eq!(find("노을", Scope::All), (true, at("v2", None)));
        // 대표의 테이크도 맞으면 대표를 둔다
        assert_eq!(find("수영장", Scope::All), (true, None));
        // 작품 자체에 맞으면 대표를 둔다
        assert_eq!(find("풀빌라", Scope::All), (true, None));
        assert_eq!(find("마음", Scope::All), (true, at("v2", Some("b"))));
        assert_eq!(find("", Scope::All), (true, None));
        // 범위 밖의 것은 찾지 않는다
        assert_eq!(find("노을", Scope::Name), (false, None));
        assert_eq!(find("마음", Scope::Prompt), (false, None));
        assert_eq!(find("마음", Scope::ImageMemo), (true, at("v2", Some("b"))));
        assert_eq!(find("여름", Scope::Tags), (true, None));
        // 그림이 없는 테이크도 글이 맞으면 그 테이크를 연다
        let mut work = villa();
        work.versions.push(take("v4", "새벽 수영장", Vec::new()));
        let filter = Filter {
            query: "새벽".into(),
            ..Default::default()
        };
        let none: Aliases = &|_, _| String::new();
        assert_eq!(found(&work, &filter, none), at("v4", None));
    }

    #[test]
    fn a_model_search_also_sees_the_names_people_remember() {
        let mut work = villa();
        let mut used = take("v5", "밤", Vec::new());
        used.settings = serde_json::from_value(serde_json::json!({
            "profile": "p", "family": "f", "model": "base.safetensors", "batch_count": 1,
            "loras": [{"name": "Detailer-KREA2.safetensors", "enabled": true,
                       "strength_model": 1.0, "trigger": ""}],
            "width": 1, "height": 1, "seed": 1, "seed_mode": "fixed", "steps": 1, "cfg": 1.0,
            "sampler": "s", "scheduler": "s", "extra": {}
        }))
        .ok();
        assert!(used.settings.is_some());
        work.versions.push(used);
        let filter = |query: &str| Filter {
            query: query.into(),
            scope: Scope::Models,
            ..Default::default()
        };
        let aliases: Aliases = &|name, lora| {
            if lora && name.starts_with("Detailer") {
                "Detail Slider\n디테일 강화".into()
            } else {
                String::new()
            }
        };
        let seen = |query: &str, aliases: Aliases| matches(&work, &filter(query), aliases);
        assert!(seen("detailer-krea2", aliases), "file name");
        assert!(seen("detail slider", aliases), "name on CivitAI");
        assert!(seen("디테일", aliases), "name the user gave");
        assert!(!seen("detail slider", &|_, _| String::new()));
        // 열면 그 LoRA를 쓴 테이크로 간다
        assert_eq!(
            found(&work, &filter("디테일"), aliases),
            Some(("v5".to_owned(), None))
        );
    }
}
