//! 결과를 찾는 출력 폴더에 관한 확인.

use crate::Result;
use crate::comfy::Local;
use crate::model::{Root, Status};
use crate::store::Library;
use std::path::{Path, PathBuf};

/// 실행 중인 ComfyUI가 쓰는 출력 폴더. 시작 옵션에 없으면 `None`.
pub fn from_arguments(argv: &[String]) -> Option<PathBuf> {
    let mut items = argv.iter();
    while let Some(item) = items.next() {
        if item == "--output-directory" {
            return items.next().map(PathBuf::from);
        }
        if let Some(value) = item.strip_prefix("--output-directory=") {
            return Some(PathBuf::from(value));
        }
    }
    None
}

pub fn comfy_output_dir(comfy: &Local) -> Result<Option<PathBuf>> {
    let stats = comfy.get("/system_stats")?;
    let argv: Vec<String> = stats["system"]["argv"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    Ok(from_arguments(&argv))
}

/// junction 같은 링크를 풀어 같은 폴더인지 비교한다.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// 출력 폴더를 바꾸면 찾지 못하게 되는 결과의 수.
pub fn results_lost_by_change(library: &Library, current: &Path, next: &Path) -> Result<usize> {
    if same_folder(current, next) {
        return Ok(0);
    }
    Ok(library
        .list()?
        .works
        .iter()
        .flat_map(|w| w.results())
        .filter(|r| r.root == Root::ComfyuiOutput && r.status == Status::Linked)
        .filter(|r| current.join(&r.path).is_file() && !next.join(&r.path).is_file())
        .count())
}
