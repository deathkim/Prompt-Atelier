//! 실사용 폴더 안의 자리. 프로그램에 딸려 읽기만 하는 것은 `resources`, 앱이 쓰는 것은 `data` 아래에 둔다.

use std::path::{Path, PathBuf};

/// 배포에 담는 자원(문구, 프리셋, 지시문, 모델 목록, 기본 스타일)
pub fn resources(root: &Path) -> PathBuf {
    root.join("resources")
}

/// 사용자 설정
pub fn config(root: &Path) -> PathBuf {
    root.join("data").join("config")
}

/// 사용자가 만들거나 고친 스타일
pub fn styles(root: &Path) -> PathBuf {
    root.join("data").join("styles")
}

/// 결과 출력 폴더와 ComfyUI 입력 폴더 아래에 이 프로그램의 파일을 두는 폴더 이름
pub const OUTPUT_FOLDER: &str = "Atelier";
