//! WD14 태그 모델(SmilingWolf의 ONNX)을 앱 안에서 CPU로 돌려 그림의 태그를 읽는다.
//!
//! 모델 하나는 같은 이름의 `.onnx`와 `.csv`(태그 이름과 분류) 두 파일이다. 한 번 읽고 버리므로
//! 분석하지 않는 동안에는 메모리를 쓰지 않는다.

use crate::config::Config;
use crate::{Context, Result, fail, msg};
use std::path::{Path, PathBuf};
use tract_linalg::multithread::{Executor, multithread_tract_scope};
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::infer::Factoid;

/// ComfyUI-WD14-Tagger 노드의 폴더 이름. 노드가 있으면 같은 파일을 함께 쓴다
const NODE: &str = "ComfyUI-WD14-Tagger";
/// 받기 목록에서 태그 모델의 종류 이름
pub const KIND: &str = "wd14";
/// 일반 태그와 캐릭터 태그를 인정하는 확률(%, 노드의 기본값과 같다)
pub const GENERAL_PERCENT: u32 = 35;
pub const CHARACTER_PERCENT: u32 = 85;
/// 모델이 크기를 알려 주지 않을 때의 입력 한 변
const SIDE: usize = 448;

/// 설치된 태그 노드의 폴더. 빈 폴더나 지우다 남은 폴더는 노드가 아니다
fn node(config: &Config) -> Option<PathBuf> {
    let dir = config.comfy_dir.trim();
    let comfy = if dir.is_empty() {
        config.model_root.parent().map(Path::to_path_buf)
    } else {
        Some(PathBuf::from(dir))
    };
    let node = comfy?.join("custom_nodes").join(NODE);
    node.join("__init__.py").is_file().then_some(node)
}

/// 노드가 없을 때 태그 모델을 두는 폴더
fn spare(config: &Config) -> PathBuf {
    config.model_root.join("wd14_tagger")
}

/// 태그 모델을 두는 폴더. 노드가 없는 ComfyUI에서는 노드 폴더를 만들지 않고 모델 폴더에 둔다
/// (폴더만 있어도 노드 설치 도구가 손상된 설치로 보고 그 안의 파일까지 지운다)
pub fn folder(config: &Config) -> PathBuf {
    match node(config) {
        Some(node) => node.join("models"),
        None => spare(config),
    }
}

/// 노드 없이 받아 둔 파일 하나를 노드 폴더와 합치는 일
#[derive(Debug, PartialEq)]
enum Step {
    Move(PathBuf, PathBuf),
    /// 노드 폴더에 똑같은 파일이 있다
    Discard(PathBuf),
}

/// 두 파일의 내용이 같은가. 읽지 못하면 다르다고 본다
fn same(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let compare = || -> std::io::Result<bool> {
        if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
            return Ok(false);
        }
        let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
        let (mut one, mut two) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        loop {
            let read = a.read(&mut one)?;
            if read == 0 {
                return Ok(true);
            }
            b.read_exact(&mut two[..read])?;
            if one[..read] != two[..read] {
                return Ok(false);
            }
        }
    };
    compare().unwrap_or(false)
}

/// `from`의 태그 모델을 `to`로 모으는 순서. 한쪽이라도 내용이 다른 모델(노드가 받는 중이거나 다른 판)은
/// 건드리지 않는다. 옮기다 끊겨 두 파일이 두 폴더에 나뉘어도 다음에 마저 옮긴다
fn plan(from: &Path, to: &Path) -> Vec<Step> {
    if from == to {
        return Vec::new();
    }
    let names: std::collections::BTreeSet<String> = std::fs::read_dir(from)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("onnx") || e.eq_ignore_ascii_case("csv"))
        })
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .collect();
    let mut steps = Vec::new();
    for name in names {
        let pair = ["csv", "onnx"].map(|e| {
            let file = format!("{name}.{e}");
            (from.join(&file), to.join(&file))
        });
        let whole = pair.iter().all(|(a, b)| a.is_file() || b.is_file());
        let differs = pair
            .iter()
            .any(|(a, b)| a.is_file() && b.exists() && !same(a, b));
        if !whole || differs {
            continue;
        }
        for (a, b) in pair {
            if !a.is_file() {
                continue;
            }
            steps.push(if b.exists() {
                Step::Discard(a)
            } else {
                Step::Move(a, b)
            });
        }
    }
    steps
}

/// 다른 드라이브면 이름 바꾸기가 안 되므로 복사해 확인한 뒤 원본을 지운다
fn relocate(from: &Path, to: &Path) -> Result<()> {
    let write = || msg!("error.download.write", path = to.display());
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).context(write())?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let mut part = to.as_os_str().to_owned();
    // 받기(`.part`)와 같은 파일에 쓰지 않는다
    part.push(".moving");
    let part = PathBuf::from(part);
    std::fs::copy(from, &part).context(write())?;
    if !same(from, &part) {
        return fail(write());
    }
    std::fs::rename(&part, to).context(write())?;
    std::fs::remove_file(from).context(write())
}

/// 태그 노드가 설치됐으면, 노드 없이 받아 둔 모델을 노드 폴더로 옮긴다. 노드가 이미 같은 파일을 받았으면
/// 앞서 받은 쪽을 휴지통으로 보낸다. 큰 파일을 읽을 수 있어 화면 스레드에서 부르지 않는다.
/// 바꾼 것이 있으면 true
pub fn settle(config: &Config) -> Result<bool> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(node) = node(config) else {
        return Ok(false);
    };
    let steps = plan(&spare(config), &node.join("models"));
    let changed = !steps.is_empty();
    for step in steps {
        match step {
            Step::Move(from, to) => relocate(&from, &to)?,
            Step::Discard(file) => {
                let files = [file];
                crate::recycle::check(&files)?;
                trash::delete_all(&files).context("error.tagger.remove")?;
            }
        }
    }
    Ok(changed)
}

/// 폴더에서 쓸 수 있는 태그 모델의 이름(`.onnx`와 `.csv`가 함께 있는 것)
pub fn installed(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("onnx"))
                && path.with_extension("csv").is_file()
        })
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// 가진 태그 모델 파일과 그 태그 파일을 태그 모델 폴더에 복사한다. 태그 파일은 같은 이름의 `.csv`나
/// 옆의 `selected_tags.csv`를 쓴다. 더한 이름을 돌려준다
pub fn add(folder: &Path, model: &Path) -> Result<String> {
    let labels = [
        model.with_extension("csv"),
        model.with_file_name("selected_tags.csv"),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let (Some(labels), Some(name)) = (labels, model.file_stem().and_then(|s| s.to_str())) else {
        return fail("error.tagger.labels");
    };
    read_labels(&labels)?;
    let to = folder.join(format!("{name}.onnx"));
    if to.exists() {
        return fail(msg!("error.download.exists", path = to.display()));
    }
    let write = || msg!("error.download.write", path = to.display());
    std::fs::create_dir_all(folder).context(write())?;
    std::fs::copy(&labels, to.with_extension("csv")).context(write())?;
    // 다 복사하기 전에는 목록에 보이지 않게 다른 이름으로 옮긴 뒤 이름을 바꾼다
    let part = to.with_extension("onnx.part");
    std::fs::copy(model, &part).context(write())?;
    std::fs::rename(&part, &to).context(write())?;
    Ok(name.to_owned())
}

/// 분석에 쓸 태그 모델. 고른 것이 없어졌으면 있는 것 가운데 첫째
pub fn chosen(folder: &Path, wanted: &str) -> Option<String> {
    let names = installed(folder);
    if names.iter().any(|n| n == wanted) {
        Some(wanted.to_owned())
    } else {
        names.into_iter().next()
    }
}

/// 태그 모델의 두 파일을 휴지통으로 보낸다
pub fn remove(folder: &Path, name: &str) -> Result<()> {
    let files: Vec<PathBuf> = ["onnx", "csv"]
        .iter()
        .map(|e| folder.join(format!("{name}.{e}")))
        .filter(|p| p.is_file())
        .collect();
    crate::recycle::check(&files)?;
    trash::delete_all(&files).context("error.tagger.remove")
}

#[derive(Debug, Clone, PartialEq)]
struct Label {
    name: String,
    /// 0 일반, 4 캐릭터, 9 등급
    category: u8,
}

/// `tag_id,name,category,count` 형식. 이름에는 쉼표가 없다
fn read_labels(path: &Path) -> Result<Vec<Label>> {
    let text = std::fs::read_to_string(path).context("error.tagger.labels")?;
    let labels: Option<Vec<Label>> = text
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut cells = line.split(',').skip(1);
            Some(Label {
                name: cells.next()?.to_owned(),
                category: cells.next()?.trim().parse().ok()?,
            })
        })
        .collect();
    match labels {
        Some(labels) if !labels.is_empty() => Ok(labels),
        _ => fail("error.tagger.labels"),
    }
}

/// 모델의 입력: 흰 바탕의 정사각형에 담아 줄인 BGR 0~255 (높이, 너비, 색)
fn input(picture: &image::DynamicImage, side: usize) -> Vec<f32> {
    let rgba = picture.to_rgba8();
    let long = rgba.width().max(rgba.height()).max(1);
    let white = image::Rgba([255, 255, 255, 255]);
    let mut square = image::RgbaImage::from_pixel(long, long, white);
    image::imageops::overlay(
        &mut square,
        &rgba,
        i64::from((long - rgba.width()) / 2),
        i64::from((long - rgba.height()) / 2),
    );
    let side = side as u32;
    let small =
        image::imageops::resize(&square, side, side, image::imageops::FilterType::CatmullRom);
    small
        .pixels()
        .flat_map(|p| [f32::from(p.0[2]), f32::from(p.0[1]), f32::from(p.0[0])])
        .collect()
}

/// 태그를 고르는 기준
pub struct Filter {
    pub general: f32,
    pub character: f32,
    /// 빼는 태그. 밑줄은 빈칸으로 봐도 된다
    pub exclude: Vec<String>,
}

fn plain(name: &str) -> String {
    name.trim().replace('_', " ").to_lowercase()
}

impl Filter {
    pub fn new(general: u32, character: u32, exclude: &str) -> Filter {
        Filter {
            general: general as f32 / 100.0,
            character: character as f32 / 100.0,
            exclude: exclude
                .split(',')
                .map(plain)
                .filter(|t| !t.is_empty())
                .collect(),
        }
    }
}

impl Default for Filter {
    fn default() -> Filter {
        Filter::new(GENERAL_PERCENT, CHARACTER_PERCENT, "")
    }
}

/// 확률이 기준을 넘는 태그. 캐릭터를 앞에, 각각 확률이 높은 것부터
fn pick(labels: &[Label], scores: &[f32], filter: &Filter) -> Vec<String> {
    let mut found: Vec<(u8, f32, &str)> = labels
        .iter()
        .zip(scores)
        .filter(|(label, _)| !filter.exclude.contains(&plain(&label.name)))
        .filter(|(label, score)| match label.category {
            0 => **score > filter.general,
            4 => **score > filter.character,
            _ => false,
        })
        .map(|(label, score)| (label.category, *score, label.name.as_str()))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    found
        .into_iter()
        .map(|(_, _, name)| {
            // `^_^` 같은 표정 태그의 밑줄은 그대로 둔다
            if name.len() > 3 {
                name.replace('_', " ")
            } else {
                name.to_owned()
            }
        })
        .collect()
}

fn run(model: &Path, picture: &image::DynamicImage) -> TractResult<Vec<f32>> {
    let loaded = tract_onnx::onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true)
        .model_for_path(model)?;
    let side = loaded
        .input_fact(0)?
        .shape
        .dim(1)
        .and_then(|d| d.concretize())
        .and_then(|d| d.to_i64().ok())
        .and_then(|d| usize::try_from(d).ok())
        .unwrap_or(SIDE);
    let runnable = loaded
        .with_input_fact(0, f32::fact([1, side, side, 3]).into())?
        .into_optimized()?
        .into_runnable()?;
    let tensor = Tensor::from_shape(&[1, side, side, 3], &input(picture, side))?;
    let out = runnable.run(tvec!(tensor.into()))?;
    Ok(out[0]
        .to_plain_array_view::<f32>()?
        .iter()
        .copied()
        .collect())
}

/// 그림의 태그를 읽는다. 큰 모델은 몇 초가 걸리므로 화면 스레드에서 부르지 않는다
pub fn tags(
    folder: &Path,
    name: &str,
    picture: &image::DynamicImage,
    filter: &Filter,
) -> Result<Vec<String>> {
    let model = folder.join(format!("{name}.onnx"));
    if !model.is_file() {
        return fail(msg!("error.tagger.missing", model = name));
    }
    let labels = read_labels(&model.with_extension("csv"))?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let scores = multithread_tract_scope(Executor::multithread(threads), || run(&model, picture))
        .map_err(|error| crate::Error {
        msg: msg!("error.tagger.run", model = name),
        detail: Some(format!("{error:#}")),
    })?;
    if scores.len() != labels.len() {
        return fail("error.tagger.labels");
    }
    Ok(pick(&labels, &scores, filter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_pass_their_own_threshold_and_characters_come_first() {
        let label = |name: &str, category| Label {
            name: name.to_owned(),
            category,
        };
        let labels = [
            label("general", 9),
            label("long_hair", 0),
            label("^_^", 0),
            label("sky", 0),
            label("hatsune_miku", 4),
            label("other_one", 4),
        ];
        let scores = [0.99, 0.5, 0.9, 0.2, 0.9, 0.8];
        assert_eq!(
            pick(&labels, &scores, &Filter::default()),
            ["hatsune miku", "^_^", "long hair"]
        );
        let filter = Filter::new(60, 75, "Hatsune_Miku, ^_^");
        assert_eq!(pick(&labels, &scores, &filter), ["other one"]);
    }

    #[test]
    fn input_is_a_white_square_in_bgr() {
        let mut picture = image::RgbImage::from_pixel(4, 2, image::Rgb([10, 20, 30]));
        picture.put_pixel(0, 0, image::Rgb([10, 20, 30]));
        let values = input(&image::DynamicImage::ImageRgb8(picture), 4);
        assert_eq!(values.len(), 4 * 4 * 3);
        assert_eq!(values[..3], [255.0, 255.0, 255.0], "위아래는 흰 여백");
        assert_eq!(values[4 * 3..4 * 3 + 3], [30.0, 20.0, 10.0]);
    }

    #[test]
    fn an_added_model_needs_its_tag_list_and_is_not_overwritten() {
        let root = std::env::temp_dir().join(format!("pa-tagger-{}", std::process::id()));
        let (from, to) = (root.join("from"), root.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        let model = from.join("mine.onnx");
        std::fs::write(&model, b"model").unwrap();
        assert!(add(&to, &model).is_err(), "태그 파일이 없다");
        std::fs::write(
            from.join("selected_tags.csv"),
            "tag_id,name,category,count\n1,sky,0,5\n",
        )
        .unwrap();
        assert_eq!(add(&to, &model).unwrap(), "mine");
        assert_eq!(installed(&to), ["mine"]);
        assert_eq!(chosen(&to, "gone"), Some("mine".to_owned()));
        assert!(add(&to, &model).is_err(), "같은 이름은 덮어쓰지 않는다");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn models_join_the_node_only_once_it_is_installed() {
        let root = std::env::temp_dir().join(format!("pa-settle-{}", std::process::id()));
        let config = Config {
            comfy_dir: root.display().to_string(),
            model_root: root.join("models"),
            ..Config::default()
        };
        let old = spare(&config);
        let node = root.join("custom_nodes").join(NODE);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(node.join("models")).unwrap();
        for name in ["a.onnx", "a.csv", "b.onnx", "b.csv", "c.onnx", "c.csv"] {
            std::fs::write(old.join(name), name).unwrap();
        }
        assert_eq!(folder(&config), old, "빈 노드 폴더는 노드가 아니다");
        settle(&config).unwrap();
        assert_eq!(installed(&old), ["a", "b", "c"]);

        std::fs::write(node.join("__init__.py"), "").unwrap();
        let models = folder(&config);
        assert_eq!(models, node.join("models"));
        // b는 노드가 같은 것을 받았고, c는 받는 중이다
        std::fs::write(models.join("b.onnx"), "b.onnx").unwrap();
        std::fs::write(models.join("c.onnx"), "c.on").unwrap();
        let steps = plan(&old, &models);
        assert!(steps.contains(&Step::Discard(old.join("b.onnx"))));
        assert!(steps.contains(&Step::Move(old.join("b.csv"), models.join("b.csv"))));
        assert_eq!(steps.len(), 4, "c는 건드리지 않는다: {steps:?}");

        // 휴지통을 쓰지 않는 a만 실제로 옮긴다
        std::fs::remove_file(old.join("b.onnx")).unwrap();
        std::fs::remove_file(old.join("b.csv")).unwrap();
        settle(&config).unwrap();
        assert_eq!(installed(&models), ["a"]);
        assert_eq!(installed(&old), ["c"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 실제 모델로 읽는다: `PA_TAGGER=<폴더>\<이름> PA_TAG_IMAGE=<그림>`
    #[test]
    #[ignore]
    fn reads_a_real_picture() {
        let model = PathBuf::from(std::env::var("PA_TAGGER").unwrap());
        let picture = image::open(std::env::var("PA_TAG_IMAGE").unwrap()).unwrap();
        let name = model.file_name().unwrap().to_str().unwrap();
        let start = std::time::Instant::now();
        let found = tags(model.parent().unwrap(), name, &picture, &Filter::default()).unwrap();
        println!(
            "{:.2}s {}: {}",
            start.elapsed().as_secs_f32(),
            found.len(),
            found.join(", ")
        );
    }
}
