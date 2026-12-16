//! 흐르는 바탕. 작은 격자에서 유체를 풀어 물감을 옮기고, 그 결과를 유리 뒤에 편다.
//! 색은 시안 A(중성 안개 + 그림 기운)·B(그림의 색)·C(회색) 가운데 하나다.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use atelier_core::config::FluidTone;
use eframe::egui;
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};

/// 옵션에서 고른 값. 슬라이더의 %를 1.0 = 100%로 바꿔 담는다
#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub tone: FluidTone,
    pub speed: f32,
    pub size: f32,
    pub color: f32,
    pub light: f32,
    pub dark: f32,
    pub blur: f32,
    pub mouse: f32,
}

/// 속도 격자와 물감 격자의 크기. 유리가 크게 흐리므로 창 크기와 상관없이 작게 둔다
const GRID: (u32, u32) = (128, 80);
const DYE: (u32, u32) = (320, 200);
const PRESSURE_STEPS: usize = 18;
/// 한 번에 계산하는 시간의 상한(초). 멈췄다 다시 흐를 때 튀지 않는다
const STEP: f32 = 1.0 / 30.0;
/// 처음 켰을 때 빈 화면이 보이지 않게 미리 돌리는 횟수와 한 화면에 도는 양
const WARMUP: u32 = 240;
const WARMUP_PER_FRAME: u32 = 8;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SimUniform {
    texel: [f32; 2],
    dt: f32,
    swirl: f32,
    splat: [[f32; 4]; 4],
    color: [[f32; 4]; 4],
    mouse: [f32; 4],
    trail: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ShowUniform {
    top: [f32; 4],
    bottom: [f32; 4],
    blur: [f32; 2],
    opacity: f32,
    edge: f32,
}

struct Pass {
    pipeline: wgpu::RenderPipeline,
    /// 지금 앞면(0·1)마다의 묶음
    bind: [wgpu::BindGroup; 2],
}

struct Gpu {
    sim: wgpu::Buffer,
    show: wgpu::Buffer,
    velocity: [wgpu::TextureView; 2],
    pressure: [wgpu::TextureView; 2],
    dye: [wgpu::TextureView; 2],
    scratch: wgpu::TextureView,
    spread: wgpu::TextureView,
    advect_velocity: Pass,
    vorticity: Pass,
    divergence: Pass,
    pressure_step: [Pass; 2],
    gradient: Pass,
    advect_dye: Pass,
    present: wgpu::RenderPipeline,
    present_bind: [wgpu::BindGroup; 2],
    /// 속도와 물감의 앞면
    front: usize,
    time: f32,
    steps: u32,
}

/// 그림에서 뽑은 대표색 넷(왼쪽 위, 오른쪽 위, 왼쪽 아래, 오른쪽 아래)
type Colors = [[f32; 3]; 4];

struct Source {
    path: Option<PathBuf>,
    colors: Option<Colors>,
}

static SOURCE: Mutex<Source> = Mutex::new(Source {
    path: None,
    colors: None,
});

/// 색을 빌릴 그림. 바뀌면 뒤에서 읽고, 물감이 새 색으로 서서히 물든다
pub fn set_source(ctx: &egui::Context, picture: Option<&Path>) {
    let Some(picture) = picture else { return };
    let mut source = SOURCE.lock().unwrap();
    if source.path.as_deref() == Some(picture) {
        return;
    }
    source.path = Some(picture.to_owned());
    let (path, ctx) = (picture.to_owned(), ctx.clone());
    std::thread::spawn(move || {
        let Ok(picture) = image::open(&path) else {
            return;
        };
        let small = picture.thumbnail(32, 32).to_rgb8();
        let (w, h) = small.dimensions();
        let colors = std::array::from_fn(|i| {
            let (left, top) = (i % 2 == 0, i < 2);
            let mut sum = [0.0f32; 3];
            let mut count = 0.0;
            for (x, y, p) in small.enumerate_pixels() {
                if (x * 2 < w) == left && (y * 2 < h) == top {
                    let c = p.0.map(|v| f32::from(v) / 255.0);
                    let spread = c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
                    let weight = spread * spread + 0.01;
                    for i in 0..3 {
                        sum[i] += c[i] * weight;
                    }
                    count += weight;
                }
            }
            sum.map(|v| v / f32::max(count, 0.001))
        });
        let mut source = SOURCE.lock().unwrap();
        if source.path.as_deref() == Some(path.as_path()) {
            source.colors = Some(colors);
            ctx.request_repaint();
        }
    });
}

pub fn has_source() -> bool {
    SOURCE.lock().unwrap().path.is_some()
}

fn linear(c: f32) -> f32 {
    if c > 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

fn encoded(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c > 0.003_130_8 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

/// sRGB → CIELAB (D65)
fn lab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(linear);
    let f = |t: f32| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn rgb(lab: [f32; 3]) -> [f32; 3] {
    let y = (lab[0].clamp(0.0, 100.0) + 16.0) / 116.0;
    let f = |t: f32| {
        if t * t * t > 0.008856 {
            t * t * t
        } else {
            (t - 16.0 / 116.0) / 7.787
        }
    };
    let (x, z) = (
        f(y + lab[1] / 500.0) * 0.95047,
        f(y - lab[2] / 200.0) * 1.08883,
    );
    let y = f(y);
    [
        encoded(3.2406 * x - 1.5372 * y - 0.4986 * z),
        encoded(-0.9689 * x + 1.8758 * y + 0.0415 * z),
        encoded(0.0557 * x - 0.2040 * y + 1.0570 * z),
    ]
}

fn hex(v: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((v >> s) & 0xff) as f32 / 255.0)
}

/// 바탕 위·아래 색, 물감 넷, 가장자리 어둡힘
fn tones(set: &Settings, dark: bool, picture: Option<Colors>) -> ([f32; 3], [f32; 3], Colors, f32) {
    // 100%에서 시안의 밝기 그대로
    let lift = ((if dark { set.dark } else { set.light }) - 1.0) * if dark { 20.0 } else { 12.0 };
    let shade = |c: [f32; 3]| {
        let mut l = lab(c);
        l[0] += lift;
        rgb(l)
    };
    let (top, bottom) = match (set.tone, dark) {
        (FluidTone::Mist, false) => (0xEFEFF1, 0xE2E2E5),
        (FluidTone::Mist, true) => (0x1E1E21, 0x141416),
        (FluidTone::Picture, false) => (0xDDDAD2, 0xE4E1E2),
        (FluidTone::Picture, true) => (0x25231D, 0x2B292A),
        (FluidTone::Gray, false) => (0xE6E6E8, 0xD7D7DA),
        (FluidTone::Gray, true) => (0x222225, 0x161618),
    };
    let (top, bottom) = (hex(top), hex(bottom));
    let middle = lab(std::array::from_fn(|c| (top[c] + bottom[c]) / 2.0));
    let gray: Colors = [0.0; 4].map(|_| [0.5; 3]);
    let picture = picture.unwrap_or(gray);
    let dyes = std::array::from_fn(|i| {
        let p = lab(picture[i]);
        // 회색 안에서도 흐름이 보이게 번갈아 밝고 어둡게 둔다
        let wave = if i % 2 == 0 { 1.0 } else { -1.0 } * set.color;
        let dye = match set.tone {
            FluidTone::Mist => {
                let k = if dark { 0.14 } else { 0.18 } * set.color;
                [middle[0] + wave * 3.0, p[1] * k, p[2] * k]
            }
            FluidTone::Picture => {
                // 100%에서 라이트 80~93, 다크 12~30. 진할수록 밝기 차이도 벌어져 흐름이 보인다
                let (low, high, sat) = if dark {
                    (12.0, 12.0 + 18.0 * set.color, 0.60)
                } else {
                    (93.0 - 13.0 * set.color, 93.0, 0.65)
                };
                [
                    low + p[0] / 100.0 * (high - low) + wave * 4.0,
                    p[1] * sat * set.color,
                    p[2] * sat * set.color,
                ]
            }
            FluidTone::Gray => [middle[0] + wave * if i < 2 { 9.0 } else { 5.0 }, 0.0, 0.0],
        };
        rgb([dye[0] + lift, dye[1], dye[2]])
    });
    let edge = match set.tone {
        FluidTone::Gray if dark => 0.30,
        FluidTone::Gray => 0.06,
        _ => 0.0,
    };
    (shade(top), shade(bottom), dyes, edge)
}

/// 물감을 넣는 자리와 힘. 서로 다른 빠르기의 원을 그리며 돈다
fn splats(time: f32, strength: f32) -> [[f32; 4]; 4] {
    std::array::from_fn(|i| {
        let k = i as f32;
        let (fx, fy) = (0.21 + 0.05 * k, 0.17 + 0.04 * ((k + 2.0) % 4.0));
        let (px, py) = (time * fx + k * 1.7, time * fy + k * 2.9);
        let at = [
            0.5 + 0.38 * px.cos() * if i % 2 == 0 { 1.0 } else { -1.0 },
            0.5 + 0.36 * py.sin(),
        ];
        let turn = time * 0.6 + k * 1.57;
        [at[0], at[1], turn.cos() * strength, turn.sin() * strength]
    })
}

/// 흐르는 바탕을 그리는 한 번. `advance`가 0이면 지금 모습 그대로 둔다
struct Draw {
    settings: Settings,
    dark: bool,
    opacity: f32,
    advance: f32,
    /// 마우스 자리(uv)와 빠르기(uv/초). 창 밖이거나 멈췄으면 0
    mouse: [f32; 4],
    ctx: egui::Context,
}

/// 흐름 시간(1.0 = 100%에서의 1초)은 화면 시간의 이 배수다
const PACE: f32 = 1.6;

/// `rect`에 흐르는 바탕을 그린다. `flowing`이 거짓이면 멈춘 그림을 그린다
pub fn paint(ui: &egui::Ui, rect: egui::Rect, settings: Settings, opacity: f32, flowing: bool) {
    let mouse = if flowing && settings.mouse > 0.0 {
        ui.input(|i| {
            let at = i.pointer.latest_pos().filter(|p| rect.contains(*p))?;
            let size = rect.size();
            let at = (at - rect.min) / size;
            let moved = i.pointer.velocity() / size * settings.mouse * 0.6;
            let moved = moved.clamp(egui::Vec2::splat(-1.0), egui::Vec2::splat(1.0));
            (moved != egui::Vec2::ZERO).then_some([at.x, at.y, moved.x, moved.y])
        })
    } else {
        None
    };
    // 흐름을 멈춰 두었어도(속도 0) 휘젓는 동안은 계산한다
    let pace = if mouse.is_some() {
        settings.speed.max(0.5)
    } else {
        settings.speed
    };
    let advance = if flowing {
        ui.input(|i| i.unstable_dt).min(STEP) * pace * PACE
    } else {
        0.0
    };
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Draw {
            settings,
            dark: ui.visuals().dark_mode,
            opacity,
            advance,
            mouse: mouse.unwrap_or_default(),
            ctx: ui.ctx().clone(),
        },
    ));
    if flowing && settings.speed > 0.0 {
        crate::anim::keep_alive(ui.ctx());
    }
}

pub fn install(state: &egui_wgpu::RenderState) {
    let gpu = build(&state.device, state.target_format);
    state.renderer.write().callback_resources.insert(gpu);
}

fn build(device: &wgpu::Device, target: wgpu::TextureFormat) -> Gpu {
    let module = device.create_shader_module(wgpu::include_wgsl!("fluid.wgsl"));
    let pipeline = |entry: &str, format, blend| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluid"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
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
    let view = |(width, height): (u32, u32)| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fluid"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let uniform = |size: usize| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid"),
            size: size as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let sim = uniform(size_of::<SimUniform>());
    let show = uniform(size_of::<ShowUniform>());
    let velocity = [view(GRID), view(GRID)];
    let pressure = [view(GRID), view(GRID)];
    let dye = [view(DYE), view(DYE)];
    let scratch = view(GRID);
    let spread = view(GRID);

    // 셰이더가 실제로 쓰는 것만 묶는다. 쓰지 않는 자리를 넣으면 자동 배치와 어긋난다
    let bind = |pipeline: &wgpu::RenderPipeline, entries: &[(u32, wgpu::BindingResource)]| {
        let entries: Vec<_> = entries
            .iter()
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        })
    };
    let buffer = || sim.as_entire_binding();
    let sample = || wgpu::BindingResource::Sampler(&sampler);

    // 화소 셰이더 하나와, 앞면 0·1에 묶을 텍스처들(2번 자리부터)
    let step = |entry: &str, textures: [&[&wgpu::TextureView]; 2]| {
        let pipeline = pipeline(entry, FORMAT, None);
        let bind = textures.map(|textures| {
            let mut entries = vec![(0, buffer()), (1, sample())];
            entries.extend(
                (2..).zip(
                    textures
                        .iter()
                        .map(|v| wgpu::BindingResource::TextureView(v)),
                ),
            );
            bind(&pipeline, &entries)
        });
        Pass { pipeline, bind }
    };
    let same = |entry: &str, textures: &[&wgpu::TextureView]| step(entry, [textures, textures]);
    // 앞면의 속도 → scratch → spread → (압력) → 뒷면의 속도
    let advect_velocity = step("advect_velocity", [&[&velocity[0]], &[&velocity[1]]]);
    let vorticity = same("vorticity", &[&scratch]);
    let divergence = same("divergence", &[&spread]);
    let pressure_step = [0, 1].map(|from| same("pressure", &[&pressure[from], &scratch]));
    let gradient = same("gradient", &[&pressure[0], &spread]);
    let advect_dye = step(
        "advect_dye",
        [&[&velocity[1], &dye[0]], &[&velocity[0], &dye[1]]],
    );
    let present = pipeline(
        "present",
        target,
        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
    );
    let present_bind = [0, 1].map(|f| {
        bind(
            &present,
            &[
                (0, show.as_entire_binding()),
                (1, sample()),
                (2, wgpu::BindingResource::TextureView(&dye[f])),
            ],
        )
    });
    Gpu {
        sim,
        show,
        velocity,
        pressure,
        dye,
        scratch,
        spread,
        advect_velocity,
        vorticity,
        divergence,
        pressure_step,
        gradient,
        advect_dye,
        present,
        present_bind,
        front: 0,
        time: 0.0,
        steps: 0,
    }
}

fn draw(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    target: &wgpu::TextureView,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fluid"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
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
}

impl Gpu {
    /// 한 걸음. 물감 색은 `uniform`에 이미 들어 있다
    fn step(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let f = self.front;
        let run = |encoder: &mut wgpu::CommandEncoder, pass: &Pass, target: &wgpu::TextureView| {
            draw(encoder, &pass.pipeline, &pass.bind[f], target);
        };
        run(encoder, &self.advect_velocity, &self.scratch);
        run(encoder, &self.vorticity, &self.spread);
        run(encoder, &self.divergence, &self.scratch);
        // 앞 걸음의 압력에서 이어 풀어 반복 수를 줄인다. 짝수 번이라 끝은 늘 pressure[0]이다
        for i in 0..PRESSURE_STEPS {
            run(
                encoder,
                &self.pressure_step[i % 2],
                &self.pressure[(i + 1) % 2],
            );
        }
        run(encoder, &self.gradient, &self.velocity[1 - f]);
        run(encoder, &self.advect_dye, &self.dye[1 - f]);
        self.front = 1 - f;
    }
}

impl CallbackTrait for Draw {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let gpu: &mut Gpu = resources.get_mut().expect("fluid::install");
        let set = &self.settings;
        let picture = SOURCE.lock().unwrap().colors;
        let (top, bottom, dyes, edge) = tones(set, self.dark, picture);
        let warming = gpu.steps < WARMUP;
        // 미리 돌릴 때는 고른 빠르기와 상관없이 한 걸음을 다 간다
        let (dt, count) = if warming {
            (STEP * PACE, WARMUP_PER_FRAME)
        } else {
            (self.advance, u32::from(self.advance > 0.0))
        };
        let radius = 0.06 + 0.12 * set.size;
        // 쓰기는 한 번의 제출에 마지막 값만 남으므로 미리 돌리는 동안 자리는 화면마다 옮긴다
        if count > 0 {
            queue.write_buffer(
                &gpu.sim,
                0,
                bytemuck::bytes_of(&SimUniform {
                    texel: [1.0 / GRID.0 as f32, 1.0 / GRID.1 as f32],
                    dt,
                    swirl: 0.02 + 0.06 * set.size,
                    splat: splats(gpu.time, 0.10 + 0.22 * set.size),
                    color: dyes.map(|c| [c[0], c[1], c[2], radius]),
                    mouse: self.mouse,
                    trail: {
                        // 지나간 자리가 보이게 물감 넷을 차례로 남긴다
                        let c = dyes[(gpu.time * 0.7) as usize % 4];
                        let speed = self.mouse[2].hypot(self.mouse[3]);
                        [c[0], c[1], c[2], speed.min(1.0) * set.mouse]
                    },
                }),
            );
            for _ in 0..count {
                gpu.step(encoder);
            }
            gpu.time += dt * count as f32;
            gpu.steps = gpu.steps.saturating_add(count);
        }
        let blur = 0.004 + 0.05 * set.blur;
        let v4 = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        queue.write_buffer(
            &gpu.show,
            0,
            bytemuck::bytes_of(&ShowUniform {
                top: v4(top),
                bottom: v4(bottom),
                blur: [blur * DYE.1 as f32 / DYE.0 as f32, blur],
                opacity: self.opacity,
                edge,
            }),
        );
        if gpu.steps < WARMUP {
            // 미리 돌리는 중에는 멈춰 있어도 다음 화면을 부른다
            self.ctx.request_repaint();
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let gpu: &Gpu = resources.get().expect("fluid::install");
        pass.set_pipeline(&gpu.present);
        pass.set_bind_group(0, &gpu.present_bind[gpu.front], &[]);
        pass.draw(0..3, 0..1);
    }
}
