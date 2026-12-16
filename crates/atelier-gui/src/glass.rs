//! 리퀴드 글래스. 팝업·메뉴·확인창·위아래 막대·그림 위 단추처럼 「조작하는 층」만 유리로 그린다.
//!
//! 부르는 곳마다 고치지 않는다. 채움색에 표식 색을 써 두면, 화면을 내보내기 직전에 그 사각형을 유리로 바꾼다.
//! 표식은 투명도(애니메이션의 흐려짐)를 곱해도 알아볼 수 있는 비율로 정했다.
//! 뒤 화면을 복사해 흐리고, 둥근 사각형 가장자리에서 굴절시킨다.
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::epaint::{ClippedShape, RectShape, Shape};
use eframe::egui::{self, Color32};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};

/// 팝업·메뉴·확인창의 채움 (`visuals.window_fill`)
pub const SHEET: Color32 = Color32::from_rgba_premultiplied(8, 0, 16, 16);
/// 그림 위에 얹는 어두운 유리
pub const DARK: Color32 = Color32::from_rgba_premultiplied(0, 8, 16, 16);
/// 위쪽 줄에 떠 있는 탭·상태 캡슐. 팝업보다 훨씬 투명하다
pub const CAPSULE: Color32 = Color32::from_rgba_premultiplied(16, 8, 0, 16);
/// 단추·드롭다운·분할 선택의 바탕. 뒤가 단색 판이면 흐림 없이 같은 색·빛·그림자만 그리고(가벼운 유리),
/// 그림이나 다른 유리 위면 캡슐과 같은 진짜 유리가 된다. 어느 쪽이든 쉬고 있을 때도 그림자가 있다
pub const BUTTON: Color32 = Color32::from_rgba_premultiplied(16, 0, 8, 16);

/// 화면의 판. 캡슐과 같은 유리이고, 그 위의 단추는 흐림 없이 반투명하게만 덮는다
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(8, 16, 0, 16);
/// 뒤가 아주 희미하게 비치는 강조색(파랑) 유리(생성·취소 단추와 진행 판)
pub const CLEAR: Color32 = Color32::from_rgba_premultiplied(0, 16, 8, 16);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Sheet,
    Dark,
    Capsule,
    Button,
    Panel,
    Clear,
}

/// 표식 불투명도가 끊기는 단위(1/16). 옅어지는 판과 견줄 때 봐주는 폭(반올림·버림 어느 쪽이든 덮는다)
const STEP_SLACK: f32 = 1.0 / 16.0;

/// 표식 색이면 종류와 불투명도(0~1).
fn mark(c: Color32) -> Option<(Kind, f32)> {
    let [r, g, b, a] = c.to_array();
    if !(3..=16).contains(&a) {
        return None;
    }
    let half = |v: u8| (i16::from(v) * 2 - i16::from(a)).abs() <= 2;
    let kind = if g == 0 && b == a && half(r) {
        Kind::Sheet
    } else if r == 0 && b == a && half(g) {
        Kind::Dark
    } else if b == 0 && r == a && half(g) {
        Kind::Capsule
    } else if g == 0 && r == a && half(b) {
        Kind::Button
    } else if b == 0 && g == a && half(r) {
        Kind::Panel
    } else if r == 0 && g == a && half(b) {
        Kind::Clear
    } else {
        return None;
    };
    Some((kind, f32::from(a) / 16.0))
}

/// 테마의 실제 색. 표식으로 바꾸기 전에 `theme`이 적어 둔다.
#[derive(Clone, Copy)]
pub struct Colors {
    pub window: Color32,
}

static CLARITY: AtomicU32 = AtomicU32::new(50);

/// 옵션의 유리 투명도(0~100).
pub fn set_strength(clarity: u32) {
    CLARITY.store(clarity, Ordering::Relaxed);
}

/// 생성 유리의 색. 파란 계열 강조색은 하늘빛 쪽으로 옮기고, 다른 색은 그대로 쓴다
fn clear_color(accent: Color32) -> Color32 {
    if accent.b() > accent.r() && accent.b() > accent.g() {
        accent.lerp_to_gamma(CLEAR_AZURE, 0.5)
    } else {
        accent
    }
}

/// 투명도에 따른 색 덮기. 0%는 완전 불투명이고, 가장 투명해도 글이 읽히는 하한(`least`)을 남긴다.
fn cover(least: f32) -> f32 {
    egui::lerp(1.0..=least, CLARITY.load(Ordering::Relaxed) as f32 / 100.0)
}

static COLORS: Mutex<[Option<Colors>; 2]> = Mutex::new([None, None]);

pub fn set_colors(dark: bool, colors: Colors) {
    COLORS.lock().unwrap()[usize::from(dark)] = Some(colors);
}

fn colors(dark: bool) -> Option<Colors> {
    COLORS.lock().unwrap()[usize::from(dark)]
}

/// 판의 왼쪽에 붙는 손잡이 모양 조각(고른 테이크). 판과 한 장의 유리로 그린다
#[derive(Clone, Copy)]
struct Tab {
    rect: egui::Rect,
    /// 조각의 둥근 모서리와, 판과 만나는 오목한 곡선
    corner: f32,
    fillet: f32,
}

/// 왼쪽 끝이 `rect.right() - 2 * corner`인 판에 붙일 조각. 매 화면 다시 알린다
static TAB: Mutex<Option<Tab>> = Mutex::new(None);

pub fn join_tab(rect: egui::Rect, corner: f32, fillet: f32) {
    *TAB.lock().unwrap() = Some(Tab {
        rect,
        corner,
        fillet,
    });
}

/// 지금까지 그린 큰 판의 바탕
#[derive(Clone, Copy)]
enum Back {
    Solid(Color32),
    Panel,
    /// 그림이나 뜬 유리
    Busy,
}

/// 화면을 내보내기 직전에 표식 사각형을 유리로 바꾼다..
#[derive(Default)]
pub struct Layer {
    slots: Vec<Arc<Slot>>,
    used: usize,
    moved: eframe::egui::emath::TSTransform,
    /// 지금까지 그린 큰 판. 단추 뒤를 알아보는 데 쓴다
    behind: Vec<(egui::Rect, Back)>,
    tab: Option<Tab>,
}

impl Layer {
    fn rewrite(&mut self, shape: &mut Shape, colors: &Colors, dark: bool) {
        match shape {
            Shape::Vec(list) => {
                for inner in list {
                    self.rewrite(inner, colors, dark);
                }
            }
            Shape::Rect(rect) => match mark(rect.fill) {
                Some((Kind::Button, opacity)) => {
                    *shape = self.button(rect.clone(), opacity, colors, dark);
                }
                Some((kind, opacity)) => {
                    let back = if kind == Kind::Panel {
                        Back::Panel
                    } else {
                        Back::Busy
                    };
                    self.behind.push((rect.rect, back));
                    *shape = self.glass(rect.clone(), kind, opacity, colors, dark);
                }
                None => {
                    // 흐린 그림자는 판이 아니다
                    let big = rect.blur_width == 0.0
                        && rect.rect.width() >= 40.0
                        && rect.rect.height() >= 24.0;
                    if big && rect.brush.is_some() {
                        self.behind.push((rect.rect, Back::Busy));
                    } else if big && rect.fill.a() > 16 {
                        // 옅어지는 화면의 판도 적어 둔다. 단추가 같은 만큼 옅어졌으면 여전히 단색 판 위다
                        self.behind.push((rect.rect, Back::Solid(rect.fill)));
                    }
                }
            },
            Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                self.behind.push((mesh.calc_bounds(), Back::Busy));
            }
            _ => {}
        }
    }

    /// 단추 바탕: 뒤가 단색 판이면 가벼운 유리, 아니면 진짜 유리. 둘 다 쉬고 있을 때의 그림자를 단다
    fn button(&mut self, rect: RectShape, opacity: f32, colors: &Colors, dark: bool) -> Shape {
        let inside = rect.rect.shrink(1.0);
        let back = self
            .behind
            .iter()
            .rev()
            // 단추와 함께 옅어진 판만 단색으로 본다. 원래 반투명한 판은 건너뛰어 그 아래를 본다.
            // 표식의 불투명도는 1/16 단위로 끊기고 판은 연속으로 옅어지므로, 한 단계(`STEP_SLACK`)를 봐준다.
            // 봐주지 않으면 화면이 닫히며 옅어지는 동안 판정이 프레임마다 뒤집혀 단추가 번쩍인다
            .find(|(area, back)| {
                area.contains_rect(inside)
                    && match back {
                        Back::Solid(c) => f32::from(c.a()) >= (opacity - STEP_SLACK) * 255.0 - 3.0,
                        Back::Panel | Back::Busy => true,
                    }
            })
            .map_or(Back::Busy, |(_, back)| *back);
        let small = rect.rect.height() < 30.0;
        let shadow = egui::epaint::Shadow {
            offset: [0, if small { 2 } else { 6 }],
            blur: if small { 8 } else { 20 },
            spread: 0,
            color: Color32::from_black_alpha(if dark { 80 } else { 32 }).gamma_multiply(opacity),
        }
        .as_shape(
            rect.rect.shrink(if small { 1.0 } else { 3.0 }),
            rect.corner_radius,
        )
        .into();
        let thin = cover(0.30);
        let flat = match back {
            // 단색 위의 유리는 흐려도 같은 색이라, 캡슐과 같은 비율로 색만 덮는다
            Back::Solid(c) => Some(
                c.to_opaque()
                    .lerp_to_gamma(colors.window, thin)
                    .gamma_multiply(opacity),
            ),
            // 판 유리 위는 같은 색을 한 겹 더 덮는다(단추마다 흐리지 않는다)
            Back::Panel => Some(colors.window.gamma_multiply(thin * opacity)),
            Back::Busy => None,
        };
        let body = match flat {
            Some(fill) => {
                let rim =
                    Color32::from_white_alpha(if dark { 36 } else { 66 }).gamma_multiply(opacity);
                Shape::Rect(RectShape::new(
                    rect.rect,
                    rect.corner_radius,
                    fill,
                    egui::Stroke::new(1.0, rim),
                    egui::StrokeKind::Inside,
                ))
            }
            None => self.glass(rect, Kind::Capsule, opacity, colors, dark),
        };
        Shape::Vec(vec![shadow, body])
    }

    fn glass(
        &mut self,
        rect: RectShape,
        kind: Kind,
        opacity: f32,
        colors: &Colors,
        dark: bool,
    ) -> Shape {
        if self.used == self.slots.len() {
            self.slots.push(Arc::default());
        }
        let slot = self.slots[self.used].clone();
        self.used += 1;
        let tint = |c: Color32, a: f32| {
            [
                f32::from(c.r()) / 255.0,
                f32::from(c.g()) / 255.0,
                f32::from(c.b()) / 255.0,
                a,
            ]
        };
        let radius = f32::from(rect.corner_radius.nw);
        // 글을 읽는 판은 흐림과 색 덮기를 넉넉히, 막대는 옅게, 그림 위 단추는 어둡게
        let style = match kind {
            Kind::Sheet => Style {
                tab: None,
                radius,
                bezel: 16.0,
                thickness: 22.0,
                dispersion: 0.04,
                rim: 0.28,
                tint: tint(colors.window, cover(if dark { 0.84 } else { 0.82 })),
                circle: false,
                gloss: false,
                blur_levels: MAX_LEVELS,
                opacity,
            },
            // 다른 유리 판과 같은 모양(띠·두께·테두리 빛)에 파란 색만 다르다
            Kind::Clear => Style {
                tab: None,
                radius,
                bezel: (rect.rect.height() * 0.42).min(22.0),
                thickness: 26.0,
                dispersion: 0.05,
                rim: if dark { 0.30 } else { 0.55 },
                // 색은 테마를 따르고 덮는 정도는 어느 테마에서나 같다. 유리 투명도 설정을 따르지 않는다
                tint: tint(
                    clear_color(crate::theme::accent())
                        .lerp_to_gamma(Color32::BLACK, if dark { CLEAR_SHADE_DARK } else { 0.0 }),
                    CLEAR_COVER,
                ),
                circle: false,
                gloss: true,
                blur_levels: 3,
                opacity,
            },
            Kind::Capsule | Kind::Button | Kind::Panel => Style {
                tab: None,
                radius,
                bezel: (rect.rect.height() * 0.42).min(22.0),
                thickness: 26.0,
                dispersion: 0.05,
                rim: if dark { 0.30 } else { 0.55 },
                tint: tint(colors.window, cover(0.30)),
                circle: false,
                gloss: false,
                blur_levels: 3,
                opacity,
            },
            Kind::Dark => Style {
                tab: None,
                radius,
                bezel: 9.0,
                thickness: 12.0,
                dispersion: 0.05,
                rim: 0.30,
                tint: [0.0, 0.0, 0.0, 0.48],
                circle: false,
                gloss: false,
                blur_levels: 2,
                opacity,
            },
        };
        // 조각의 오른쪽 끝이 판 안으로 들어가 있는 판에만 붙인다
        let tab = self
            .tab
            .filter(|t| {
                kind == Kind::Panel
                    && (rect.rect.left() - (t.rect.right() - 2.0 * t.corner)).abs() < 1.5
            })
            .map(|t| Tab {
                rect: self.moved * t.rect,
                ..t
            });
        let style = Style { tab, ..style };
        Shape::Vec(vec![
            Shape::Callback(egui_wgpu::Callback::new_paint_callback(
                rect.rect,
                Glass::new(slot, self.moved * rect.rect, style),
            )),
            Shape::Rect(RectShape {
                fill: Color32::TRANSPARENT,
                ..rect
            }),
        ])
    }
}

impl egui::Plugin for Layer {
    fn debug_name(&self) -> &'static str {
        "glass"
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        let dark = ctx.theme() == egui::Theme::Dark;
        let Some(colors) = colors(dark) else { return };
        self.used = 0;
        self.behind.clear();
        self.tab = TAB.lock().unwrap().take();
        let shapes: &mut Vec<ClippedShape> = &mut output.shapes;
        for clipped in shapes {
            // 떠오르는 단추처럼 나중에 옮겨지는 모양은 유리도 같은 자리를 본다
            self.moved = clipped.transform_after_tessellation;
            self.rewrite(&mut clipped.shape, &colors, dark);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    rect: [f32; 4],
    region: [f32; 4],
    shape: [f32; 4],
    tint: [f32; 4],
    extra: [f32; 4],
    /// 붙는 조각의 왼쪽 위·오른쪽 아래, (오목한 곡선, 조각 모서리)
    tab: [f32; 4],
    join: [f32; 4],
}

#[derive(Clone, Copy)]
struct Style {
    tab: Option<Tab>,
    radius: f32,
    bezel: f32,
    thickness: f32,
    dispersion: f32,
    tint: [f32; 4],
    rim: f32,
    circle: bool,
    /// 평평한 면에 광택만 얹는다(모양은 다른 유리 판과 같다)
    gloss: bool,
    blur_levels: usize,
    opacity: f32,
}

struct Pipelines {
    format: wgpu::TextureFormat,
    glass: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

const MAX_LEVELS: usize = 4;
/// 다크에서 생성 막대의 강조색을 검정 쪽으로 누르는 몫과, 뒤를 덮는 정도. 뒤는 아주 희미하게만 비친다
const CLEAR_SHADE_DARK: f32 = 0.15;
const CLEAR_COVER: f32 = 0.80;
const CLEAR_AZURE: Color32 = Color32::from_rgb(0, 150, 235);

struct Buffers {
    size: (u32, u32),
    levels: usize,
    copy: wgpu::Texture,
    views: Vec<wgpu::TextureView>, // 0 = 복사본, 1.. = 절반씩
    soft: wgpu::TextureView,       // 흐린 결과(절반 크기)
    down: Vec<wgpu::BindGroup>,
    up: Vec<wgpu::BindGroup>,
    uniform: wgpu::Buffer,
    glass: wgpu::BindGroup,
}

#[derive(Default)]
struct Slot(Mutex<Option<Buffers>>);

struct Glass {
    slot: Arc<Slot>,
    rect: eframe::egui::Rect,
    style: Style,
    region: Mutex<[u32; 4]>,
}

impl Glass {
    fn new(slot: Arc<Slot>, rect: eframe::egui::Rect, style: Style) -> Self {
        Glass {
            slot,
            rect,
            style,
            region: Mutex::new([0; 4]),
        }
    }
}

pub fn install(state: &egui_wgpu::RenderState) {
    let device = &state.device;
    let format = state.target_format;
    let pipeline = |source: wgpu::ShaderModuleDescriptor, vs: &str, fs: &str, blend| {
        let module = device.create_shader_module(source);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let pipelines = Pipelines {
        format,
        glass: pipeline(
            wgpu::include_wgsl!("glass.wgsl"),
            "vs",
            "fs",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        ),
        down: pipeline(wgpu::include_wgsl!("blur.wgsl"), "vs", "down", None),
        up: pipeline(wgpu::include_wgsl!("blur.wgsl"), "vs", "up", None),
        sampler: device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        }),
    };
    state.renderer.write().callback_resources.insert(pipelines);
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, w: u32, h: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glass"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn build(device: &wgpu::Device, p: &Pipelines, size: (u32, u32), levels: usize) -> Buffers {
    let (w, h) = size;
    let copy = texture(device, p.format, w, h);
    let mut views = vec![copy.create_view(&Default::default())];
    for level in 1..=levels {
        views.push(
            texture(device, p.format, w >> level, h >> level).create_view(&Default::default()),
        );
    }
    let soft = texture(device, p.format, w >> 1, h >> 1).create_view(&Default::default());
    let bind = |pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&p.sampler),
                },
            ],
        })
    };
    // down[i]: views[i] → views[i+1].  up[i]: views[i+1] → views[i] (i >= 2), 마지막은 views[1] → soft
    let down = (0..levels).map(|i| bind(&p.down, &views[i])).collect();
    let up = (1..=levels).map(|i| bind(&p.up, &views[i])).collect();
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<Uniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let glass = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &p.glass.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&soft),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&p.sampler),
            },
        ],
    });
    Buffers {
        size,
        levels,
        copy,
        views,
        soft,
        down,
        up,
        uniform,
        glass,
    }
}

/// 흐림용 텍스처 크기의 계단(화소)
const SIZE_STEP: u32 = 64;

/// `start..end`를 `SIZE_STEP`의 배수 길이로 늘린다. 화면 끝을 넘으면 안쪽으로 민다
fn snap_span(start: u32, end: u32, screen: u32) -> (u32, u32) {
    let screen = screen.max(1);
    let wanted = end.saturating_sub(start).max(1);
    let length = wanted
        .div_ceil(SIZE_STEP)
        .saturating_mul(SIZE_STEP)
        .min(screen);
    let start = start.min(screen - length);
    (start, length)
}

impl CallbackTrait for Glass {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let p: &Pipelines = resources.get().expect("glass::install");
        let ppp = screen.pixels_per_point;
        let [sw, sh] = screen.size_in_pixels;
        let s = self.style;
        let rect = [
            self.rect.min.x * ppp,
            self.rect.min.y * ppp,
            self.rect.width() * ppp,
            self.rect.height() * ppp,
        ];
        // 가장자리 굴절과 흐림이 바깥 화소를 읽으므로 둘레를 더 복사한다
        let margin = 48.0 * ppp;
        let left = s.tab.map_or(rect[0], |t| rect[0].min(t.rect.min.x * ppp));
        let x0 = (left - margin).max(0.0).floor() as u32;
        let y0 = (rect[1] - margin).max(0.0).floor() as u32;
        let x1 = ((rect[0] + rect[2] + margin).ceil() as u32).min(sw);
        let y1 = ((rect[1] + rect[3] + margin).ceil() as u32).min(sh);
        // 크기를 계단으로 올려 잡는다. 화면이 물러나거나 다가오는 동안 판 크기가 프레임마다 바뀌어도
        // 흐림용 텍스처를 매번 새로 만들지 않는다(새로 만들면 한 프레임이 수십 ms 걸려 끊겨 보인다)
        let (x0, w) = snap_span(x0, x1, sw);
        let (y0, h) = snap_span(y0, y1, sh);
        let region = [x0, y0, w, h];
        *self.region.lock().unwrap() = region;
        let levels = s.blur_levels.min(MAX_LEVELS);
        let size = (region[2], region[3]);
        let mut slot = self.slot.0.lock().unwrap();
        if slot
            .as_ref()
            .is_none_or(|b| b.size != size || b.levels != levels.max(1))
        {
            *slot = Some(build(device, p, size, levels.max(1)));
        }
        let uniforms = Uniforms {
            rect,
            region: region.map(|v| v as f32),
            shape: [
                s.radius * ppp,
                s.bezel * ppp,
                s.thickness * ppp,
                s.dispersion,
            ],
            tint: s.tint,
            extra: [
                s.rim,
                f32::from(u8::from(s.circle)),
                if levels == 0 { 0.0 } else { 1.0 },
                s.opacity,
            ],
            tab: s.tab.map_or([0.0; 4], |t| {
                [
                    t.rect.min.x * ppp,
                    t.rect.min.y * ppp,
                    t.rect.max.x * ppp,
                    t.rect.max.y * ppp,
                ]
            }),
            join: s
                .tab
                .map_or([0.0, 0.0, f32::from(u8::from(s.gloss)), 0.0], |t| {
                    [t.fillet * ppp, t.corner * ppp, 0.0, 0.0]
                }),
        };
        queue.write_buffer(
            &slot.as_ref().unwrap().uniform,
            0,
            bytemuck::bytes_of(&uniforms),
        );
        Vec::new()
    }

    fn reads_backdrop(&self) -> bool {
        true
    }

    fn backdrop(
        &self,
        _device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        resources: &CallbackResources,
    ) {
        let p: &Pipelines = resources.get().expect("glass::install");
        let slot = self.slot.0.lock().unwrap();
        let Some(b) = slot.as_ref() else { return };
        let [x, y, w, h] = *self.region.lock().unwrap();
        let mut source = frame.as_image_copy();
        source.origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            source,
            b.copy.as_image_copy(),
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if self.style.blur_levels == 0 {
            return;
        }
        let mut blit = |pipeline: &wgpu::RenderPipeline,
                        bind: &wgpu::BindGroup,
                        target: &wgpu::TextureView| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glass_blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        for i in 0..b.levels {
            blit(&p.down, &b.down[i], &b.views[i + 1]);
        }
        for i in (1..b.levels).rev() {
            blit(&p.up, &b.up[i], &b.views[i]);
        }
        blit(&p.up, &b.up[0], &b.soft);
    }

    fn paint(
        &self,
        info: eframe::egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let p: &Pipelines = resources.get().expect("glass::install");
        let slot = self.slot.0.lock().unwrap();
        let Some(b) = slot.as_ref() else { return };
        let _ = (&b.views, &b.soft);
        // 셰이더가 화면 좌표를 쓰므로 화면 전체를 시야로 두고 가위로 자른다
        let [w, h] = info.screen_size_px;
        pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        pass.set_pipeline(&p.glass);
        pass.set_bind_group(0, &b.glass, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_grow_in_steps_and_stay_on_screen() {
        assert_eq!(snap_span(10, 75, 1000), (10, 128));
        assert_eq!(snap_span(10, 74, 1000), (10, 64));
        assert_eq!(snap_span(950, 1000, 1000), (936, 64));
        assert_eq!(snap_span(0, 1000, 1000), (0, 1000));
        assert_eq!(snap_span(5, 5, 1000), (5, 64));
    }

    #[test]
    fn marks_survive_fading() {
        for (color, kind) in [
            (SHEET, Kind::Sheet),
            (DARK, Kind::Dark),
            (CAPSULE, Kind::Capsule),
            (BUTTON, Kind::Button),
        ] {
            for step in 3..=10 {
                let faded = color.gamma_multiply(step as f32 / 10.0);
                assert_eq!(mark(faded).map(|m| m.0), Some(kind), "{faded:?}");
            }
        }
        assert_eq!(mark(Color32::from_black_alpha(16)), None);
        assert_eq!(mark(Color32::from_rgb(248, 248, 248)), None);
    }
}
