//! 모델 폴더에서 모델·LoRA의 미리보기를 찾는다. 파일은 읽기만 한다.

use std::path::{Component, Path, PathBuf};

/// ComfyUI 노드가 목록을 읽는 폴더 (모델 폴더 아래)
pub fn folders_for(node: &str) -> &'static [&'static str] {
    match node {
        "CheckpointLoaderSimple" => &["checkpoints"],
        "UNETLoader" => &["diffusion_models", "unet"],
        "LoraLoader" | "LoraLoaderModelOnly" => &["loras"],
        _ => &[],
    }
}

/// 모델과 이름이 같은 `.webp`. `name`은 ComfyUI 목록의 상대 경로다.
pub fn thumbnail(model_root: &Path, node: &str, name: &str) -> Option<PathBuf> {
    let relative = Path::new(name);
    if name.is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let preview = relative.with_extension("webp");
    folders_for(node)
        .iter()
        .map(|folder| model_root.join(folder).join(&preview))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_same_name_webp_only_inside_the_model_folder() {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-thumbs-{tail:08x}"));
        let folder = root.join("diffusion_models").join("Anima");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("model.v1.0.webp"), b"x").unwrap();
        let found = thumbnail(&root, "UNETLoader", r"Anima\model.v1.0.safetensors");
        assert_eq!(found, Some(folder.join("model.v1.0.webp")));
        assert!(
            thumbnail(
                &root,
                "LoraLoaderModelOnly",
                r"Anima\model.v1.0.safetensors"
            )
            .is_none()
        );
        assert!(thumbnail(&root, "UNETLoader", r"..\x.safetensors").is_none());
        // 이 시험이 방금 만든 임시 폴더만 정리한다
        let _ = std::fs::remove_dir_all(&root);
    }
}
