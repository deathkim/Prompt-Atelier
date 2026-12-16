//! 물결 바탕. 흰 모래와 바닷물, 수면이 모은 빛줄기를 화면 크기 그대로 그린다(`water.wgsl`).

use atelier_core::config::WaterTone;
use eframe::egui;
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};

/// 옵션에서 고른 값. 슬라이더의 %를 1.0 = 100%로 바꿔 담는다
#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub tone: WaterTone,
    pub speed: f32,
    pub size: f32,
    pub light: f32,
}

/// 100%일 때의 빠르기와 빛무늬 세기(고른 시안의 처음 값)
const PACE: f32 = 0.6;
const LIGHT: f32 = 0.9;
/// 처음 그릴 때의 시간. 0에서는 무늬가 겹쳐 보인다
const START: f32 = 20.0;
/// 한 번에 흐르는 시간의 상한(초). 멈췄다 다시 흐를 때 튀지 않는다
const STEP: f32 = 1.0 / 30.0;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    area: [f32; 2],
    time: f32,
    size: f32,
    light: f32,
    dim: f32,
    tone: f32,
    opacity: f32,
}

struct Gpu {
    uniform: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    time: f32,
}

struct Draw {
    value: Uniform,
    advance: f32,
}

/// `rect`에 물결을 그린다. `flowing`이 거짓이면 멈춘 그림을 그린다
pub fn paint(ui: &egui::Ui, rect: egui::Rect, settings: Settings, opacity: f32, flowing: bool) {
    let advance = if flowing {
        ui.input(|i| i.unstable_dt).min(STEP) * settings.speed * PACE
    } else {
        0.0
    };
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Draw {
            value: Uniform {
                area: [rect.width().max(1.0), rect.height().max(1.0)],
                time: 0.0,
                size: settings.size.max(0.25),
                light: settings.light * LIGHT,
                dim: f32::from(u8::from(ui.visuals().dark_mode)),
                tone: match settings.tone {
                    WaterTone::Shallow => 0.0,
                    WaterTone::Emerald => 1.0,
                    WaterTone::Soft => 2.0,
                },
                opacity,
            },
            advance,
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
    let module = device.create_shader_module(wgpu::include_wgsl!("water.wgsl"));
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("water"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("present"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: target,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("water"),
        size: size_of::<Uniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    Gpu {
        uniform,
        pipeline,
        bind,
        time: START,
    }
}

impl CallbackTrait for Draw {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let gpu: &mut Gpu = resources.get_mut().expect("water::install");
        gpu.time += self.advance;
        let value = Uniform {
            time: gpu.time,
            ..self.value
        };
        queue.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&value));
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let gpu: &Gpu = resources.get().expect("water::install");
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, &gpu.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait<F: std::future::Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
                return value;
            }
            std::thread::yield_now();
        }
    }

    /// 물결 한 장을 그리는 데 걸리는 GPU 시간을 잰다(결과는 화면에 찍는다)
    #[test]
    #[ignore]
    fn frame_cost() {
        let instance = wgpu::Instance::default();
        let adapter = wait(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) = wait(adapter.request_device(&Default::default())).expect("device");
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let gpu = build(&device, format);
        println!("{}", adapter.get_info().name);
        for (width, height) in [(1286, 852), (1920, 1080), (2560, 1440)] {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let value = Uniform {
                area: [width as f32, height as f32],
                time: START,
                size: 1.0,
                light: LIGHT,
                dim: 0.0,
                tone: 0.0,
                opacity: 1.0,
            };
            queue.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&value));
            let run = |count: u32| {
                for _ in 0..count {
                    let mut encoder = device.create_command_encoder(&Default::default());
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: None,
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &view,
                                resolve_target: None,
                                depth_slice: None,
                                ops: wgpu::Operations::default(),
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        pass.set_pipeline(&gpu.pipeline);
                        pass.set_bind_group(0, &gpu.bind, &[]);
                        pass.draw(0..3, 0..1);
                    }
                    queue.submit([encoder.finish()]);
                }
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("poll");
            };
            // 클럭이 오른 뒤의 값을 잰다
            run(200);
            let at = std::time::Instant::now();
            run(400);
            let ms = at.elapsed().as_secs_f64() * 1000.0 / 400.0;
            println!(
                "{width}x{height}: {ms:.2} ms/장, 60장/초면 GPU의 {:.0}%",
                ms * 6.0
            );
        }
    }
}
