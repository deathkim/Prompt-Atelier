//! Windows 창 보이기·숨기기, 트레이 아이콘, 중복 실행 방지.
//!
//! 같은 PC의 ComfyUI 런처에서 동작을 확인한 방식이다. 숨은 창은 화면 갱신이 멈출 수 있어,
//! 트레이 메뉴와 두 번째 실행은 앱에 부탁하지 않고 Windows 기능으로 직접 창을 띄운다.

use atelier_core::t;
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, IsIconic, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Clone, Default)]
pub struct WindowHandle(Arc<AtomicIsize>);

fn show_window(window: HWND) {
    // SAFETY: 이미 닫힌 창이어도 Windows가 실패를 돌려줄 뿐이다.
    unsafe {
        let _ = ShowWindow(
            window,
            if IsIconic(window).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(window);
    }
}

impl WindowHandle {
    pub fn from_creation(cc: &eframe::CreationContext<'_>) -> WindowHandle {
        let handle = WindowHandle::default();
        if let Ok(RawWindowHandle::Win32(window)) = cc.window_handle().map(|h| h.as_raw()) {
            handle.0.store(window.hwnd.get(), Ordering::SeqCst);
        }
        handle
    }

    pub fn get(&self) -> Option<HWND> {
        let raw = self.0.load(Ordering::SeqCst);
        (raw != 0).then_some(HWND(raw as *mut _))
    }

    /// 직접 그린 틀에서도 Windows 11의 둥근 모서리와 그림자를 받는다. 지원하지 않으면 그대로 둔다.
    pub fn round_corners(&self) {
        if let Some(window) = self.get() {
            let round = DWMWCP_ROUND;
            // SAFETY: 이 프로세스의 창이고, 값의 크기를 함께 넘긴다.
            unsafe {
                let _ = DwmSetWindowAttribute(
                    window,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const round).cast(),
                    size_of_val(&round) as u32,
                );
            }
        }
    }

    /// 제목으로 찾은 이 앱의 다른 창(큰 보기)에도 둥근 모서리를 입힌다. 찾았으면 true.
    pub fn round_titled(title: &str) -> bool {
        // SAFETY: 찾지 못하면 Windows가 오류를 돌려줄 뿐이다.
        match unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(title)) } {
            Ok(window) if !window.is_invalid() => {
                WindowHandle(Arc::new(AtomicIsize::new(window.0 as isize))).round_corners();
                true
            }
            _ => false,
        }
    }

    pub fn hide(&self) {
        if let Some(window) = self.get() {
            // SAFETY: 이 프로세스의 창이다.
            unsafe {
                let _ = ShowWindow(window, SW_HIDE);
            }
        }
    }

    pub fn show(&self) {
        if let Some(window) = self.get() {
            show_window(window);
        }
    }

    /// 이 창이 보이고 맨 앞에서 입력을 받고 있다
    pub fn is_foreground(&self) -> bool {
        // SAFETY: 맨 앞 창의 핸들을 묻기만 한다.
        self.get().is_some_and(|window| unsafe {
            IsWindowVisible(window).as_bool()
                && !IsIconic(window).as_bool()
                && GetForegroundWindow() == window
        })
    }

    pub fn is_visible(&self) -> bool {
        // SAFETY: 창 핸들을 묻기만 한다.
        self.get()
            .is_none_or(|window| unsafe { IsWindowVisible(window).as_bool() })
    }
}

/// 두 창이 같은 작품 파일을 동시에 고치지 않도록 하나만 실행한다.
/// 이미 켜져 있으면 (트레이에 숨어 있어도) 그 창을 띄우고 `false`를 돌려준다.
pub fn claim_single_instance(title: &str) -> bool {
    // SAFETY: 이름 있는 뮤텍스를 만들고 프로세스가 끝날 때까지 닫지 않는다.
    unsafe {
        if CreateMutexW(None, false, w!("Local\\PromptAtelier.SingleInstance")).is_err()
            || GetLastError() != ERROR_ALREADY_EXISTS
        {
            return true;
        }
        if let Ok(existing) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) {
            show_window(existing);
        }
    }
    false
}

/// 웹 주소를 기본 브라우저로 연다. 탐색기에 주소를 주면 폴더 창이 열려, Windows의 주소 처리기를 쓴다.
/// http와 https 주소만 열고, 셸을 거치지 않아 주소 안의 `&`가 명령으로 읽히지 않는다.
pub fn open_web_page(url: &str) -> Result<(), atelier_core::Error> {
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || url.chars().any(|c| c.is_control() || c == ' ')
    {
        return atelier_core::fail("error.gui.web_address");
    }
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
        .map_err(|e| atelier_core::Error {
            msg: "error.gui.browser".into(),
            detail: Some(e.to_string()),
        })
}

pub struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    quit: MenuItem,
    /// 트레이 메뉴의 「종료」를 눌렀다
    pub quit_requested: Arc<AtomicBool>,
}

impl Tray {
    /// 메뉴 처리기는 프로세스에 하나만 걸 수 있어, 한 번 만든 뒤에는 보이기만 바꾼다.
    pub fn create(title: &str, window: WindowHandle, ctx: egui::Context) -> Result<Tray, String> {
        let text = |error: &dyn std::fmt::Display| error.to_string();
        let menu = Menu::new();
        let open = MenuItem::with_id("open", t!("tray.open"), true, None);
        let quit = MenuItem::with_id("quit", t!("tray.quit"), true, None);
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit])
            .map_err(|e| text(&e))?;

        let quit_requested = Arc::new(AtomicBool::new(false));
        let (flag, menu_window, menu_ctx) = (quit_requested.clone(), window.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id.0 == "quit" {
                flag.store(true, Ordering::SeqCst);
            }
            // 종료할 때도 확인 창을 보여야 할 수 있어 먼저 창을 띄운다
            menu_window.show();
            menu_ctx.request_repaint();
        })));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window.show();
                ctx.request_repaint();
            }
        }));

        let source = crate::app_icon();
        let picture =
            image::RgbaImage::from_raw(source.width, source.height, source.rgba).ok_or("icon")?;
        let small =
            image::imageops::resize(&picture, 32, 32, image::imageops::FilterType::Lanczos3);
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(title)
            .with_icon(tray_icon::Icon::from_rgba(small.into_raw(), 32, 32).map_err(|e| text(&e))?)
            .build()
            .map_err(|e| text(&e))?;
        Ok(Tray {
            icon,
            open,
            quit,
            quit_requested,
        })
    }

    pub fn set_visible(&self, visible: bool) {
        let _ = self.icon.set_visible(visible);
    }

    /// 언어를 바꾼 뒤에 부른다.
    pub fn retranslate(&self) {
        self.open.set_text(t!("tray.open"));
        self.quit.set_text(t!("tray.quit"));
    }
}
