//! 창의 놓기 받개. 창 라이브러리(winit)의 받개는 파일 목록만 받아 웹 브라우저의 그림이 오지 않으므로 바꿔 건다.

use atelier_core::webdrop;
use eframe::egui;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{PCWSTR, w};

pub enum Dropped {
    Files(Vec<PathBuf>),
    /// 브라우저가 넘긴 파일 데이터와 주소
    Web {
        bytes: Option<Vec<u8>>,
        urls: Vec<String>,
    },
}

#[derive(Default)]
struct Shared {
    hovering: bool,
    dropped: Vec<Dropped>,
}

#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<Shared>>);

impl Inbox {
    /// 창을 만든 스레드에서 부른다(창 라이브러리가 OLE를 이미 시작했다).
    /// 실패하면 창에 받개가 없으므로 알려야 한다.
    pub fn register(&self, window: HWND, ctx: egui::Context) -> windows_core::Result<()> {
        let target: IDropTarget = Target {
            inbox: self.clone(),
            ctx,
            accepts: Default::default(),
        }
        .into();
        // SAFETY: 이 프로세스의 창이고, 받개는 Windows가 참조를 잡고 있다.
        unsafe {
            let _ = RevokeDragDrop(window);
            RegisterDragDrop(window, &target)
        }
    }

    /// (끌어오는 중인가, 새로 놓인 것)
    pub fn take(&self) -> (bool, Vec<Dropped>) {
        let Ok(mut shared) = self.0.lock() else {
            return (false, Vec::new());
        };
        (shared.hovering, std::mem::take(&mut shared.dropped))
    }
}

#[windows_core::implement(IDropTarget)]
struct Target {
    inbox: Inbox,
    ctx: egui::Context,
    accepts: std::cell::Cell<bool>,
}

impl Target {
    fn note(&self, hovering: bool, dropped: Option<Dropped>) {
        if let Ok(mut shared) = self.inbox.0.lock() {
            shared.hovering = hovering;
            shared.dropped.extend(dropped);
        }
        self.ctx.request_repaint();
    }

    fn answer(&self, effect: *mut DROPEFFECT) {
        // SAFETY: Windows가 넘긴 값 자리다.
        unsafe {
            if let Some(effect) = effect.as_mut() {
                let allowed = *effect;
                *effect = if !self.accepts.get() {
                    DROPEFFECT_NONE
                } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_LINK
                };
            }
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: windows_core::Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let formats = Formats::new();
        let accepts = data.as_ref().is_some_and(|d| {
            [CF_HDROP.0, formats.contents_list, formats.html, formats.url]
                .into_iter()
                // SAFETY: 형식이 있는지 묻기만 한다.
                .any(|format| {
                    unsafe { d.QueryGetData(&wanted(format, -1, TYMED_HGLOBAL.0 as u32)) }.is_ok()
                })
        });
        self.accepts.set(accepts);
        self.answer(effect);
        self.note(accepts, None);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        self.answer(effect);
        self.ctx.request_repaint();
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        self.note(false, None);
        Ok(())
    }

    fn Drop(
        &self,
        data: windows_core::Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        self.answer(effect);
        let dropped = data.as_ref().and_then(read);
        self.note(false, dropped);
        Ok(())
    }
}

struct Formats {
    contents_list: u16,
    contents: u16,
    html: u16,
    url: u16,
}

impl Formats {
    fn new() -> Formats {
        // SAFETY: 이름으로 형식 번호를 받는다.
        let id = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) } as u16;
        Formats {
            contents_list: id(w!("FileGroupDescriptorW")),
            contents: id(w!("FileContents")),
            html: id(w!("HTML Format")),
            url: id(w!("UniformResourceLocatorW")),
        }
    }
}

fn wanted(format: u16, index: i32, tymed: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed,
    }
}

/// 파일 목록이 있으면 그것을, 없으면 브라우저가 넘긴 파일 데이터와 주소를 읽는다.
fn read(data: &IDataObject) -> Option<Dropped> {
    let formats = Formats::new();
    let files = with_medium(
        data,
        wanted(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32),
        |medium| {
            // SAFETY: CF_HDROP의 내용은 HDROP이다.
            unsafe {
                let drop = HDROP(medium.u.hGlobal.0);
                let count = DragQueryFileW(drop, u32::MAX, None);
                Some(
                    (0..count)
                        .map(|index| {
                            let mut name =
                                vec![0u16; DragQueryFileW(drop, index, None) as usize + 1];
                            let length = DragQueryFileW(drop, index, Some(&mut name)) as usize;
                            PathBuf::from(std::ffi::OsString::from_wide(&name[..length]))
                        })
                        .collect::<Vec<_>>(),
                )
            }
        },
    );
    if let Some(files) = files.filter(|f| !f.is_empty()) {
        return Some(Dropped::Files(files));
    }
    let bytes = with_medium(
        data,
        wanted(
            formats.contents,
            0,
            (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
        ),
        |medium| {
            if medium.tymed == TYMED_ISTREAM.0 as u32 {
                // SAFETY: tymed가 알려 준 칸이다.
                unsafe { (*medium.u.pstm).as_ref().and_then(read_stream) }
            } else {
                // SAFETY: tymed가 알려 준 칸이다.
                global_bytes(unsafe { medium.u.hGlobal })
            }
        },
    );
    let text = |format: u16| {
        with_medium(data, wanted(format, -1, TYMED_HGLOBAL.0 as u32), |medium| {
            // SAFETY: HGLOBAL만 달라고 했다.
            global_bytes(unsafe { medium.u.hGlobal })
        })
    };
    let mut urls = Vec::new();
    // HTML Format은 UTF-8이다
    urls.extend(text(formats.html).and_then(|b| webdrop::html_image(&String::from_utf8_lossy(&b))));
    if let Some(wide) = text(formats.url) {
        let units: Vec<u16> = wide
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        let url = String::from_utf16_lossy(&units);
        if webdrop::is_web_address(&url) && !urls.contains(&url) {
            urls.push(url);
        }
    }
    (bytes.is_some() || !urls.is_empty()).then_some(Dropped::Web { bytes, urls })
}

fn with_medium<T>(
    data: &IDataObject,
    format: FORMATETC,
    take: impl FnOnce(&STGMEDIUM) -> Option<T>,
) -> Option<T> {
    // SAFETY: 받은 자료는 읽은 뒤 한 번 풀어 준다.
    unsafe {
        let mut medium = data.GetData(&format).ok()?;
        let result = take(&medium);
        ReleaseStgMedium(&mut medium);
        result
    }
}

fn global_bytes(global: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: 잠근 동안 알려 준 크기만 읽는다.
    unsafe {
        let size = GlobalSize(global);
        if size == 0 || size as u64 > webdrop::LIMIT {
            return None;
        }
        let start = GlobalLock(global);
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start as *const u8, size).to_vec();
        let _ = GlobalUnlock(global);
        Some(bytes)
    }
}

fn read_stream(stream: &IStream) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let mut read = 0u32;
        // SAFETY: 넘긴 크기만큼의 자리가 있다.
        let result = unsafe {
            stream.Read(
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                Some(&mut read),
            )
        };
        if result.is_err() || bytes.len() as u64 > webdrop::LIMIT {
            return None;
        }
        if read == 0 {
            return (!bytes.is_empty()).then_some(bytes);
        }
        bytes.extend_from_slice(&chunk[..read as usize]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    /// 보이지 않는 창에 받개가 실제로 걸리는지
    #[test]
    fn registers_on_a_window() {
        // SAFETY: 이 시험이 만든 창만 쓰고 닫는다.
        unsafe {
            OleInitialize(None).unwrap();
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            Inbox::default()
                .register(window, egui::Context::default())
                .unwrap();
            RevokeDragDrop(window).unwrap();
            DestroyWindow(window).unwrap();
        }
    }
}
