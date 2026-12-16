//! Windows의 폴더·파일 선택 창.

use atelier_core::t;
use std::path::PathBuf;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Clone, Copy)]
pub enum Pick {
    Folder,
    Picture,
    Program,
    /// 태그 모델(ONNX)
    Tagger,
}

/// 창을 닫거나 취소하면 `None`. 창이 떠 있는 동안 부른 스레드는 멈춘다.
fn show(kind: Pick, start: Option<PathBuf>) -> Option<PathBuf> {
    // SAFETY: 이 함수 전용 스레드에서 COM을 초기화하고, 받은 문자열은 바로 해제한다.
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let picked = (|| -> windows::core::Result<PathBuf> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
            match kind {
                Pick::Folder => options |= FOS_PICKFOLDERS,
                Pick::Picture | Pick::Program | Pick::Tagger => {
                    options |= FOS_FILEMUSTEXIST;
                    // 형식 이름은 지금 언어로. 창을 띄우는 동안 문자열이 살아 있어야 한다
                    let label = HSTRING::from(match kind {
                        Pick::Picture => t!("picker.image"),
                        Pick::Tagger => t!("picker.tagger"),
                        _ => t!("picker.program"),
                    });
                    let pattern = match kind {
                        Pick::Picture => w!("*.png;*.jpg;*.jpeg"),
                        Pick::Tagger => w!("*.onnx"),
                        _ => w!("*.exe"),
                    };
                    let filter = COMDLG_FILTERSPEC {
                        pszName: PCWSTR(label.as_ptr()),
                        pszSpec: pattern,
                    };
                    dialog.SetFileTypes(&[filter])?;
                }
            }
            dialog.SetOptions(options)?;
            if let Some(folder) = start.filter(|p| p.is_dir()) {
                let item: windows::core::Result<IShellItem> =
                    SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None);
                if let Ok(item) = item {
                    dialog.SetFolder(&item)?;
                }
            }
            dialog.Show(None)?;
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string().map(PathBuf::from);
            CoTaskMemFree(Some(name.0 as *const _));
            path.map_err(|_| windows::core::Error::empty())
        })();
        if initialized {
            CoUninitialize();
        }
        picked.ok()
    }
}

/// 화면이 멈추지 않도록 따로 스레드에서 창을 띄운다.
pub fn open(kind: Pick, start: Option<PathBuf>) -> std::sync::mpsc::Receiver<Option<PathBuf>> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(show(kind, start));
    });
    receive
}
