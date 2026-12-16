//! 화면 글꼴. 설치된 글꼴 가운데 화면 언어의 글자를 갖춘 것만 고를 수 있다.
//! 고른 글꼴은 맨 앞에 두고, 없는 글자는 egui 기본 글꼴과 맑은 고딕이 채운다.

use eframe::egui;
use memmap2::Mmap;
use skrifa::raw::FileRef;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider, Tag};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
struct Face {
    path: PathBuf,
    index: u32,
    weight: f32,
    /// 가변 글꼴의 굵기 축 범위
    axis: Option<(f32, f32)>,
}

pub struct Family {
    /// 설정에 저장하는 영어 이름
    pub name: String,
    /// 언어 태그별 현지 이름
    local: Vec<(String, String)>,
    faces: Vec<Face>,
}

impl Family {
    pub fn shown(&self, language: &str) -> &str {
        let primary = language.split('-').next().unwrap_or(language);
        self.local
            .iter()
            .find(|(tag, _)| tag.split('-').next() == Some(primary))
            .map_or(&self.name, |(_, name)| name)
    }

    /// 원하는 굵기에 가장 가까운 얼굴. 가변 글꼴은 범위 안이면 거리가 0이다.
    fn face(&self, weight: f32) -> &Face {
        let distance = |f: &Face| match f.axis {
            Some((low, high)) => (weight.clamp(low, high) - weight).abs(),
            None => (f.weight - weight).abs(),
        };
        self.faces
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .expect("a family has a face")
    }

    /// 그 언어의 글자를 실제로 그릴 수 있는지
    pub fn supports(&self, sample: &str) -> bool {
        let face = self.face(400.0);
        let Some(data) = map(&face.path) else {
            return false;
        };
        let Ok(font) = FontRef::from_index(&data, face.index) else {
            return false;
        };
        let (charmap, outlines) = (font.charmap(), font.outline_glyphs());
        sample.chars().all(|c| {
            charmap
                .map(c)
                .is_some_and(|glyph| outlines.get(glyph).is_some())
        })
    }
}

/// 언어의 글자를 갖췄는지 볼 견본. 모르는 언어는 라틴 글자와 언어 이름의 글자를 본다.
pub fn sample(language: &str, language_name: &str) -> String {
    let own = match language.split('-').next().unwrap_or(language) {
        // 한글 견본(가·나·다·한·글·힣). 화면 문구가 아니라 부호값으로 적는다
        "ko" => "\u{ac00}\u{b098}\u{b2e4}\u{d55c}\u{ae00}\u{d7a3}",
        "ja" => "あいうアイウ日本語",
        "zh" if traditional(language) => "體國語麵",
        "zh" => "汉语简体",
        "ru" | "uk" | "bg" => "АБВабв",
        "el" => "ΑΒΓαβγ",
        "th" => "กขคง",
        "ar" => "ابتج",
        "he" => "אבגד",
        "hi" => "कखगघ",
        _ => "",
    };
    let named: String = if own.is_empty() {
        language_name
            .chars()
            .filter(|c| c.is_alphabetic())
            .collect()
    } else {
        String::new()
    };
    format!("{own}{named}AaBbZz09")
}

fn map(path: &Path) -> Option<Mmap> {
    let file = std::fs::File::open(path).ok()?;
    // 설치된 글꼴 파일은 쓰는 동안 바뀌지 않는다
    unsafe { Mmap::map(&file) }.ok()
}

fn text(font: &FontRef, id: StringId) -> Option<String> {
    font.localized_strings(id)
        .english_or_first()
        .map(|s| s.chars().collect::<String>())
        .filter(|s| !s.is_empty())
}

fn read(path: &Path, found: &mut BTreeMap<String, Family>) {
    let Some(data) = map(path) else { return };
    let count = match FileRef::new(&data) {
        Ok(FileRef::Font(_)) => 1,
        Ok(FileRef::Collection(c)) => c.len(),
        Err(_) => return,
    };
    for index in 0..count {
        let Ok(font) = FontRef::from_index(&data, index) else {
            continue;
        };
        let attributes = font.attributes();
        // 기울임꼴과 좁은·넓은 꼴은 화면 글꼴로 쓰지 않는다
        if attributes.style != skrifa::attribute::Style::Normal
            || (attributes.stretch.ratio() - 1.0).abs() > 0.01
        {
            continue;
        }
        let id = if text(&font, StringId::TYPOGRAPHIC_FAMILY_NAME).is_some() {
            StringId::TYPOGRAPHIC_FAMILY_NAME
        } else {
            StringId::FAMILY_NAME
        };
        let Some(name) = text(&font, id) else {
            continue;
        };
        if name.starts_with(['.', '@']) {
            continue;
        }
        let family = found.entry(name.clone()).or_insert_with(|| Family {
            name,
            local: Vec::new(),
            faces: Vec::new(),
        });
        for string in font.localized_strings(id) {
            let Some(tag) = string.language() else {
                continue;
            };
            // 현지 이름이 빈 글꼴이 있다. 영어 이름을 쓴다
            let shown: String = string.chars().filter(|c| !c.is_control()).collect();
            if !shown.trim().is_empty() && !family.local.iter().any(|(t, _)| t == tag) {
                family.local.push((tag.to_owned(), shown));
            }
        }
        let axis = font
            .axes()
            .iter()
            .find(|a| a.tag() == Tag::new(b"wght"))
            .map(|a| (a.min_value(), a.max_value()));
        family.faces.push(Face {
            path: path.to_owned(),
            index,
            weight: attributes.weight.value(),
            axis,
        });
    }
}

static INSTALLED: OnceLock<Vec<Family>> = OnceLock::new();

fn windows_fonts() -> PathBuf {
    PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts")
}

fn scan() -> Vec<Family> {
    let mut folders = vec![windows_fonts()];
    // 「나만 설치」한 글꼴
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        folders.push(Path::new(&local).join(r"Microsoft\Windows\Fonts"));
    }
    let mut found = BTreeMap::new();
    for entry in folders
        .iter()
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let kind = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if matches!(kind.as_deref(), Some("ttf" | "otf" | "ttc" | "otc")) {
            read(&path, &mut found);
        }
    }
    found.into_values().collect()
}

pub fn installed() -> &'static [Family] {
    INSTALLED.get_or_init(scan)
}

/// 아직 다 읽지 않았으면 뒤에서 읽기 시작하고 `None`
pub fn ready(ctx: &egui::Context) -> Option<&'static [Family]> {
    static STARTED: OnceLock<()> = OnceLock::new();
    if let Some(list) = INSTALLED.get() {
        return Some(list);
    }
    let ctx = ctx.clone();
    STARTED.get_or_init(|| {
        std::thread::spawn(move || {
            installed();
            ctx.request_repaint();
        });
    });
    None
}

fn data(face: &Face, weight: f32) -> Option<egui::FontData> {
    let bytes = map(&face.path)?;
    let weight = face.axis.map(|(low, high)| weight.clamp(low, high));
    let mut tweak_shift = centering(&bytes, face.index, weight);
    if !tweak_shift.is_finite() {
        tweak_shift = 0.0;
    }
    let mut data = egui::FontData::from_blob(Arc::new(bytes), face.index);
    if let Some(weight) = weight {
        data.tweak.coords.push(b"wght", weight);
    }
    data.tweak.y_offset_factor = tweak_shift;
    Some(data)
}

/// 글꼴마다 줄 높이(위쪽 여백·아래쪽 여백)와 글자 먹이 놓이는 높이가 달라, 같은 칸 안에서도 글자가 위나 아래로 쏠린다.
/// 글자 먹(한글 「가한」과 영문·숫자 「H0」)의 세로 한가운데를 줄의 한가운데로 옮기는 값을 글자 크기의 비율로 돌려준다.
fn centering(bytes: &[u8], index: u32, weight: Option<f32>) -> f32 {
    use skrifa::instance::{LocationRef, Size};
    let Ok(font) = FontRef::from_index(bytes, index) else {
        return 0.0;
    };
    let location = weight.map(|w| font.axes().location([("wght", w)]));
    let at = location
        .as_ref()
        .map_or(LocationRef::default(), LocationRef::from);
    let metrics = font.metrics(Size::new(1.0), at);
    let row_center = (metrics.ascent + metrics.descent) / 2.0;
    let glyphs = font.glyph_metrics(Size::new(1.0), at);
    let charmap = font.charmap();
    let centers: Vec<f32> = ['가', '한', 'H', '0']
        .iter()
        .filter_map(|c| charmap.map(*c))
        .filter_map(|g| glyphs.bounds(g))
        .map(|b| (b.y_min + b.y_max) / 2.0)
        .collect();
    if centers.is_empty() {
        return 0.0;
    }
    let ink = centers.iter().sum::<f32>() / centers.len() as f32;
    (ink - row_center).clamp(-0.15, 0.15)
}

fn traditional(language: &str) -> bool {
    ["zh-TW", "zh-HK", "zh-Hant"]
        .iter()
        .any(|t| language.starts_with(t))
}

/// 고르지 않았을 때의 글꼴 이름과 파일. Windows가 그 언어의 화면에 쓰는 글꼴이고, 한국어만 사용자가 정한 Noto Sans이다
fn default_font(language: &str) -> (&'static str, &'static [&'static str]) {
    match language.split('-').next().unwrap_or(language) {
        "ko" => ("Noto Sans KR", &["NotoSansKR-VF.ttf"]),
        "ja" => ("Yu Gothic UI", &["YuGothM.ttc", "YuGothB.ttc"]),
        "zh" if traditional(language) => ("Microsoft JhengHei UI", &["msjh.ttc", "msjhbd.ttc"]),
        "zh" => ("Microsoft YaHei UI", &["msyh.ttc", "msyhbd.ttc"]),
        _ => ("Segoe UI", &["segoeui.ttf", "segoeuib.ttf"]),
    }
}

pub fn default_name(language: &str) -> &'static str {
    default_font(language).0
}

/// 고른 글꼴이 바뀌었을 때만 다시 적용한다
pub fn sync(ctx: &egui::Context, language: &str, chosen: Option<&str>) {
    let key = egui::Id::unique("applied_font");
    let wanted = chosen.unwrap_or(default_name(language)).to_owned();
    if ctx.data(|d| d.get_temp::<String>(key)).as_ref() != Some(&wanted) {
        apply(ctx, language, chosen);
        ctx.request_repaint();
    }
}

/// `chosen`은 글꼴의 영어 이름. 비었거나 지워진 글꼴이면 기본 글꼴이다.
pub fn apply(ctx: &egui::Context, language: &str, chosen: Option<&str>) {
    let windows = windows_fonts();
    let mut fonts = egui::FontDefinitions::default();
    // egui 기본 글꼴에는 한글과 한자가 없어서 맑은 고딕과 YaHei(중국어·일본어)를 뒤에 덧붙인다
    for (name, file) in [("malgun", "malgun.ttf"), ("yahei", "msyh.ttc")] {
        let face = Face {
            path: windows.join(file),
            index: 0,
            weight: 400.0,
            axis: None,
        };
        let Some(data) = data(&face, 400.0) else {
            continue;
        };
        fonts.font_data.insert(name.into(), Arc::new(data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.into());
        }
    }
    // 굵은 글꼴이 없는 PC에서도 "bold" 이름은 있어야 한다(없으면 보통 굵기)
    let mut heavy = fonts.families[&egui::FontFamily::Proportional].clone();
    if let Ok(bytes) = std::fs::read(windows.join("malgunbd.ttf")) {
        let mut bold = egui::FontData::from_owned(bytes.clone());
        bold.tweak.y_offset_factor = centering(&bytes, 0, None);
        fonts.font_data.insert("malgunbd".into(), Arc::new(bold));
        heavy.insert(0, "malgunbd".into());
    }
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique("applied_font"),
            chosen.unwrap_or(default_name(language)).to_owned(),
        )
    });
    let family = chosen
        .filter(|name| !name.is_empty())
        .and_then(|name| installed().iter().find(|f| f.name == name));
    // 기본 글꼴은 그 파일만 읽는다. 전체 조사는 글꼴을 고른 경우에만 한다
    let mut defaults = BTreeMap::new();
    if family.is_none() {
        default_font(language)
            .1
            .iter()
            .for_each(|file| read(&windows.join(file), &mut defaults));
    }
    let faces = family
        .or_else(|| defaults.get(default_name(language)))
        .and_then(|family| data(family.face(400.0), 400.0).zip(data(family.face(700.0), 700.0)));
    {
        if let Some((regular, bold)) = faces {
            fonts.font_data.insert("chosen".into(), Arc::new(regular));
            fonts.font_data.insert("chosen_bold".into(), Arc::new(bold));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "chosen".into());
            heavy.insert(0, "chosen_bold".into());
        }
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("bold".into()), heavy);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centering_shift_stays_small_for_installed_fonts() {
        let windows = windows_fonts();
        for file in ["malgun.ttf", "segoeui.ttf", "NotoSansKR-VF.ttf", "msyh.ttc"] {
            let Ok(bytes) = std::fs::read(windows.join(file)) else {
                continue;
            };
            let shift = centering(&bytes, 0, None);
            println!("{file}: {shift:.3}");
            assert!(shift.abs() <= 0.15);
        }
    }

    #[test]
    fn korean_list_keeps_hangul_fonts_only() {
        let korean = sample("ko", "한국어");
        let names: Vec<&str> = installed()
            .iter()
            .filter(|f| f.supports(&korean))
            .map(|f| f.shown("ko"))
            .collect();
        println!("{} fonts: {names:?}", names.len());
        assert!(names.contains(&"맑은 고딕"));
        assert!(names.iter().all(|n| !n.trim().is_empty()));
        assert!(
            !installed()
                .iter()
                .find(|f| f.name == "Arial")
                .is_some_and(|f| f.supports(&korean))
        );
    }

    #[test]
    fn default_fonts_have_every_letter() {
        for entry in
            std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/lang")).unwrap()
        {
            let path = entry.unwrap().path();
            let language = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let texts: BTreeMap<String, String> =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let letters: String = texts
                .values()
                .flat_map(|t| t.chars())
                .filter(|c| c.is_alphanumeric())
                .collect();
            let font = installed()
                .iter()
                .find(|f| f.name == default_name(&language))
                .unwrap();
            assert!(font.supports(&letters), "{language}: {}", font.name);
        }
    }
}
