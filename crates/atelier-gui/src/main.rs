// 릴리스 빌드에서는 콘솔 창 없이 실행한다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod app;
mod app_update_ui;
mod applog;
mod bloom;
mod chrome;
mod comfy_ui;
mod compare;
mod dialog_window;
mod dialogs;
mod dropping;
mod droptarget;
mod editor;
mod engine_ui;
mod fluid;
mod fonts;
mod gallery;
mod glass;
mod images;
mod jobs;
mod keys;
mod link_ui;
mod look;
mod lora_card;
mod missing_loras;
mod model_folders;
mod model_library;
mod model_manage;
mod model_sheet;
mod model_tab;
mod models_ui;
mod notice;
mod ollama_ui;
mod options;
mod pace;
mod queue_ui;
mod recipes_ui;
mod resolution_ui;
mod reveal;
mod sheet_frame;
mod shell;
mod spark;
mod splitter;
mod status;
mod style_ui;
mod theme;
mod theme_ui;
mod thumbs;
mod toast;
#[cfg(feature = "tour")]
mod tour;
mod translate_ui;
mod updates_ui;
mod upscale_ui;
mod video_player;
mod viewer;
mod water;
mod widgets;

use eframe::egui;
use std::path::PathBuf;

/// 번역하지 않는다. 두 번째 실행이 이 제목으로 기존 창을 찾는다.
const TITLE: &str = "Prompt Atelier";

/// 빌드에 포함한 파일이라 실패할 수 없다.
pub fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/app-256.png"))
        .expect("embedded icon")
}

/// `--root 폴더`가 있으면 그곳, 없으면 실행 파일에서 위로 올라가며 찾는다.
fn find_app_root() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--root" {
            return args.next().map(PathBuf::from);
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| atelier_core::store::find_root(&exe))
}

fn main() -> eframe::Result {
    // 화면 시험 빌드는 따로 둔 시험 폴더만 쓰므로 실사용 프로그램이 켜져 있어도 실행한다
    if !cfg!(feature = "tour") && !shell::claim_single_instance(TITLE) {
        return Ok(());
    }
    let root = find_app_root().unwrap_or_else(|| PathBuf::from("."));
    applog::init(&root);
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1400.0, 900.0])
        .with_min_inner_size([900.0, 600.0])
        .with_icon(app_icon());
    // 시험 빌드는 크기를 시험 도구가 정한다
    let viewport = if cfg!(feature = "tour") {
        viewport
    } else {
        viewer::MainPlace::restore(viewport, &root)
    };
    let mut options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };
    // OpenGL: on the user's machine DirectX 12 (both presentation systems) and Vulkan left black areas while the
    // window was being resized. WGPU_BACKEND overrides.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        use eframe::egui_wgpu::wgpu::Backends;
        setup.instance_descriptor.backends = Backends::from_env().unwrap_or(Backends::GL);
    }
    let ended = eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            glass::install(cc.wgpu_render_state.as_ref().expect("wgpu"));
            fluid::install(cc.wgpu_render_state.as_ref().expect("wgpu"));
            water::install(cc.wgpu_render_state.as_ref().expect("wgpu"));
            bloom::install(cc.wgpu_render_state.as_ref().expect("wgpu"));
            cc.egui_ctx.add_plugin(glass::Layer::default());
            theme::follow_wheel(&cc.egui_ctx);
            // 입력창 너비 맞춤은 표의 이름 칸 너비를 배운 뒤 한 번 더 고칠 수 있다(옮기기 창).
            // 두 번째로 고치는 화면도 보이지 않고 다시 그리도록 한 화면에 세 번까지 계산한다
            cc.egui_ctx.options_mut(|o| {
                o.max_passes = std::num::NonZeroUsize::new(3).unwrap_or(o.max_passes)
            });
            // 입력 칸이 아닌 글이 끌려 선택되지 않게 한다. 복사할 곳만 따로 켠다
            cc.egui_ctx.all_styles_mut(|style| {
                style.interaction.selectable_labels = false;
                // 단추·입력 칸의 색 바뀜은 0.14초
                style.animation_time = anim::MICRO;
                // 가로 스크롤만 있는 곳은 Shift 없이 휠로 좌우로 움직인다
                style.always_scroll_the_only_direction = true;
            });
            #[allow(unused_mut)]
            let mut app = app::App::new(&cc.egui_ctx, root);
            let window = shell::WindowHandle::from_creation(cc);
            window.round_corners();
            app.attach_window(window, &cc.egui_ctx);
            app.start_app_update(&cc.egui_ctx);
            #[cfg(feature = "tour")]
            {
                app.tour = std::env::args_os()
                    .skip_while(|a| a != "--tour")
                    .nth(1)
                    .map(|f| tour::Tour::new(f.into(), cc.egui_ctx.clone()));
            }
            Ok(Box::new(app))
        }),
    );
    match &ended {
        Ok(()) => applog::write("exit", "normal"),
        Err(error) => applog::write("error", &error.to_string()),
    }
    ended
}
