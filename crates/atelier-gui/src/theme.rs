//! 화면의 모양: 색 테마, 모서리 곡률, 휠 속도.

use atelier_core::color_theme::{self, ColorTheme};
use atelier_core::config::{Background, Config, Theme};
use eframe::egui::{self, Color32};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

static RADIUS: AtomicU32 = AtomicU32::new(6);
static ACCENT: AtomicU32 = AtomicU32::new(0x3468c4);

/// 옵션에서 고른 모서리 곡률. 그림, 카드, 단추, 입력 칸, 창이 함께 쓴다.
pub fn radius() -> f32 {
    RADIUS.load(Ordering::Relaxed) as f32
}

/// 선택 표시에 쓰는 하나의 강조색.
pub fn accent() -> Color32 {
    let [_, r, g, b] = ACCENT.load(Ordering::Relaxed).to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// 둥근 모서리의 그림. 작은 그림은 모양이 뭉개지지 않게 곡률을 줄인다.
pub fn picture(painter: &egui::Painter, texture: egui::TextureId, rect: egui::Rect) {
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    picture_part(painter, texture, rect, uv);
}

/// `picture`와 같되 그림의 일부(`uv`, 0~1)만 그린다
pub fn picture_part(
    painter: &egui::Painter,
    texture: egui::TextureId,
    rect: egui::Rect,
    uv: egui::Rect,
) {
    let corner = radius().min(rect.width().min(rect.height()) / 4.0).max(0.0);
    painter.add(
        egui::epaint::RectShape::filled(rect, corner, Color32::WHITE).with_texture(texture, uv),
    );
}

/// 고른 색 테마. 지워졌거나 고르지 않았으면 `None`.
pub fn chosen(root: &Path, id: &str) -> Option<ColorTheme> {
    if id.is_empty() {
        return None;
    }
    color_theme::builtin()
        .into_iter()
        .find(|(name, _)| *name == id)
        .map(|(_, theme)| theme)
        .or_else(|| {
            color_theme::user(root)
                .into_iter()
                .find(|(name, _)| name == id)
                .map(|(_, theme)| theme)
        })
}

/// 지금 화면에 적용한 모양. 달라졌을 때만 다시 적용한다.
#[derive(Clone, PartialEq)]
pub struct Look {
    theme: Theme,
    scale: f32,
    radius: u32,
    clarity: u32,
    fluid: Option<crate::fluid::Settings>,
    water: Option<crate::water::Settings>,
    system_frame: bool,
    colors: Option<ColorTheme>,
}

impl Look {
    pub fn new(config: &Config, colors: Option<ColorTheme>) -> Look {
        Look {
            theme: config.theme,
            scale: config.ui_scale.clamp(0.8, 1.8),
            radius: config.corner_radius.min(24),
            clarity: config.glass_clarity.min(100),
            fluid: (config.background == Background::Fluid).then(|| crate::fluid::Settings {
                tone: config.fluid_tone,
                speed: config.fluid_speed.min(300) as f32 / 100.0,
                size: config.fluid_size.min(200) as f32 / 100.0,
                color: config.fluid_color.min(200) as f32 / 100.0,
                light: config.fluid_light.min(200) as f32 / 100.0,
                dark: config.fluid_dark.min(200) as f32 / 100.0,
                blur: config.fluid_blur.min(100) as f32 / 100.0,
                mouse: config.fluid_mouse.min(200) as f32 / 100.0,
            }),
            water: (config.background == Background::Water).then(|| crate::water::Settings {
                tone: config.water_tone,
                speed: config.water_speed.min(300) as f32 / 100.0,
                size: config.water_size.min(200) as f32 / 100.0,
                light: config.water_light.min(200) as f32 / 100.0,
            }),
            system_frame: config.system_frame,
            colors,
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        RADIUS.store(self.radius, Ordering::Relaxed);
        crate::glass::set_strength(self.clarity);
        crate::look::set_fluid(self.fluid);
        crate::look::set_water(self.water);
        // 시험 때는 첫 적용이 창을 만든 직후라 바로 반영된다
        crate::chrome::set_own(!self.system_frame);
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::Decorations(self.system_frame),
        );
        let accent = self
            .colors
            .as_ref()
            .and_then(|c| color_theme::rgb(&c.accent))
            .unwrap_or([52, 104, 196]);
        ACCENT.store(
            u32::from_be_bytes([0, accent[0], accent[1], accent[2]]),
            Ordering::Relaxed,
        );
        for (which, mut visuals) in [
            (egui::Theme::Dark, egui::Visuals::dark()),
            (egui::Theme::Light, egui::Visuals::light()),
        ] {
            let dark = which == egui::Theme::Dark;
            // 흐린 글(안내·보조 글)이 라이트·다크 모두에서 또렷이 읽히게 한다(기본 0.6, 0.9로 올림)
            visuals.weak_text_alpha = 0.9;
            visuals.warn_fg_color = color(&color_theme::base(dark).warning, visuals.warn_fg_color);
            if let Some(colors) = self.colors.as_ref().filter(|c| c.dark == dark) {
                paint(&mut visuals, colors);
            }
            RADIUS.store(self.radius, Ordering::Relaxed);
            let round = egui::CornerRadius::same(crate::look::control_radius() as u8);
            let widgets = &mut visuals.widgets;
            for state in [
                &mut widgets.noninteractive,
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                state.corner_radius = round;
            }
            let group = egui::CornerRadius::same(crate::look::group_radius() as u8);
            visuals.window_corner_radius = group;
            visuals.menu_corner_radius = group;
            // 테두리 없는 알약 단추와 입력 칸. 가리키면 살짝 커지며 밝아진다
            let ink = visuals.widgets.active.fg_stroke.color;
            let mut palette = crate::look::palette_of(dark, visuals.panel_fill, ink);
            let own = self.colors.as_ref().is_some_and(|c| c.dark == dark);
            let mut button = palette.field;
            // 라이트는 판이 밝아 옅게 칠하면 가리킨 항목이 구분되지 않는다
            let mut hover = palette
                .field
                .lerp_to_gamma(ink, if dark { 0.08 } else { 0.17 });
            if own {
                button = visuals.widgets.inactive.weak_bg_fill;
                hover = visuals.widgets.hovered.weak_bg_fill;
                palette.field = visuals.extreme_bg_color;
                palette.line = visuals.widgets.noninteractive.bg_stroke.color;
            }
            visuals.text_edit_bg_color = Some(palette.field);
            visuals.faint_bg_color = palette.field;
            visuals.widgets.noninteractive.bg_stroke.color = palette.line;
            for (state, fill, grow) in [
                (&mut visuals.widgets.inactive, button, 0.0),
                (&mut visuals.widgets.hovered, hover, 0.0),
                (&mut visuals.widgets.active, hover, 0.0),
                (&mut visuals.widgets.open, hover, 0.0),
            ] {
                state.weak_bg_fill = fill;
                state.bg_fill = fill;
                state.bg_stroke = egui::Stroke::NONE;
                state.expansion = grow;
            }
            visuals.slider_trailing_fill = true;
            visuals.selection.bg_fill = visuals.panel_fill.lerp_to_gamma(self::accent(), 0.5);
            if !own {
                // 어두운 바탕에서는 밝혀야 읽힌다
                visuals.hyperlink_color = if dark {
                    self::accent().lerp_to_gamma(Color32::WHITE, 0.4)
                } else {
                    self::accent()
                };
            }
            // 유리: 실제 색은 적어 두고, 팝업의 채움에는 표식 색을 쓴다
            crate::glass::set_colors(
                dark,
                crate::glass::Colors {
                    window: visuals.window_fill,
                },
            );
            visuals.window_fill = crate::glass::SHEET;
            ctx.set_visuals_of(which, visuals);
        }
        let preference = match &self.colors {
            Some(colors) if colors.dark => egui::ThemePreference::Dark,
            Some(_) => egui::ThemePreference::Light,
            None => match self.theme {
                Theme::System => egui::ThemePreference::System,
                Theme::Light => egui::ThemePreference::Light,
                Theme::Dark => egui::ThemePreference::Dark,
            },
        };
        ctx.set_theme(preference);
        // 스크롤 끝의 흐림은 바탕색을 덧칠하는데, 유리 바탕은 표식 색이라 엉뚱한 띠가 생긴다
        ctx.all_styles_mut(|style| style.spacing.scroll.fade.strength = 0.0);
        ctx.set_zoom_factor(self.scale);
        // 단추의 초점 효과는 egui 사본이 맡는다. 가리킬 때의 크기 변화도 거기서만 한다
        egui::tv::enable(ctx);
        // 화면 위 회색 바탕 단추는 유리 표식으로 칠해 두고, 내보내기 직전에 유리로 바꾼다
        egui::tv::set_button_fill(ctx, Some(crate::glass::BUTTON));
        egui::tv::set_tip_lines(ctx, crate::widgets::sentence_lines);
        ctx.all_styles_mut(|style| {
            // 오른쪽에 자리가 있는데 짧게 접히지 않게 넓힌다. 창보다 넓어지지는 않는다
            style.spacing.tooltip_width = crate::widgets::HELP_WIDTH;
            style.spacing.interact_size.y = 28.0;
            style.spacing.button_padding = egui::vec2(11.0, 4.0);
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            // 둥근 팝업의 모서리에 항목이 걸리지 않게 안으로 들인다
            style.spacing.menu_margin = egui::Margin::same(8);
            style.spacing.window_margin = egui::Margin::same(14);
            // 접었다 펴는 칸의 왼쪽 세로선은 두지 않는다
            style.visuals.indent_has_left_vline = false;
        });
    }
}

fn color(text: &str, otherwise: Color32) -> Color32 {
    color_theme::rgb(text).map_or(otherwise, |[r, g, b]| Color32::from_rgb(r, g, b))
}

fn paint(visuals: &mut egui::Visuals, theme: &ColorTheme) {
    let panel = color(&theme.panel, visuals.panel_fill);
    let window = color(&theme.window, visuals.window_fill);
    let input = color(&theme.input, visuals.extreme_bg_color);
    let button = color(&theme.button, visuals.widgets.inactive.weak_bg_fill);
    let hover = color(&theme.hover, visuals.widgets.hovered.weak_bg_fill);
    let text = color(&theme.text, visuals.widgets.noninteractive.fg_stroke.color);
    let strong = color(&theme.strong, visuals.widgets.active.fg_stroke.color);
    let border = color(
        &theme.border,
        visuals.widgets.noninteractive.bg_stroke.color,
    );
    let accent = color(&theme.accent, self::accent());
    visuals.panel_fill = panel;
    visuals.window_fill = window;
    visuals.extreme_bg_color = input;
    visuals.text_edit_bg_color = Some(input);
    visuals.faint_bg_color = panel.lerp_to_gamma(button, 0.4);
    visuals.code_bg_color = button;
    visuals.window_stroke.color = border;
    visuals.warn_fg_color = color(&theme.warning, visuals.warn_fg_color);
    visuals.hyperlink_color = accent;
    visuals.selection.bg_fill = panel.lerp_to_gamma(accent, 0.55);
    visuals.selection.stroke.color = strong;
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = panel;
    widgets.noninteractive.weak_bg_fill = panel;
    widgets.noninteractive.bg_stroke.color = border;
    widgets.noninteractive.fg_stroke.color = text;
    for (state, fill, front) in [
        (&mut widgets.inactive, button, text),
        (&mut widgets.hovered, hover, strong),
        (&mut widgets.active, hover, strong),
        (&mut widgets.open, button, strong),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.fg_stroke.color = front;
    }
}

/// Windows의 「한 번에 스크롤할 줄 수」. 한 화면씩이면 `None`.
fn system_wheel_lines() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut lines: u32 = 3;
    // SAFETY: 이 항목은 u32 하나를 써 넣는다.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if read.is_err() {
        return Some(3);
    }
    (lines != u32::MAX).then_some(lines)
}

/// 휠 한 칸의 거리. 기본값 3줄이면 브라우저처럼 100점이다.
pub fn notch_distance(lines: Option<u32>) -> f32 {
    match lines {
        Some(lines) => lines as f32 * 100.0 / 3.0,
        None => 600.0,
    }
}

/// Windows의 휠 설정을 따른다. 실행 중에 바꾼 것도 따라가게 1초마다 읽는다.
pub fn follow_wheel(ctx: &egui::Context) {
    let key = egui::Id::unique("wheel_read_at");
    let now = ctx.input(|i| i.time);
    if ctx
        .data(|d| d.get_temp::<f64>(key))
        .is_some_and(|at| now - at < 1.0)
    {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, now));
    let distance = notch_distance(system_wheel_lines());
    ctx.options_mut(|o| o.input_options.line_scroll_speed = distance);
}

#[cfg(test)]
mod tests {
    #[test]
    fn wheel_distance_follows_the_line_setting() {
        assert_eq!(super::notch_distance(Some(3)), 100.0);
        assert_eq!(super::notch_distance(Some(6)), 200.0);
        assert_eq!(super::notch_distance(None), 600.0);
    }
}
