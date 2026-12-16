//! 빛 번짐. 넘겨받은 삼각형을 화면 밖 그림(1을 넘는 밝기까지 담는다)에 더해 그린 뒤,
//! 몇 단계로 줄였다 키우며 흐려 창에 겹친다. 그림은 칸 크기가 바뀔 때만 새로 만든다.

use eframe::egui;
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// 흐림 단계 수. 단계마다 해상도가 반이 되고 번짐의 폭은 두 배가 된다
const LEVELS: usize = 5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// 창 안의 자리(점)
    pub at: [f32; 2],
    /// 빛의 세기. 1을 넘으면 그만큼 크게 번진다
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    origin: [f32; 2],
    size: [f32; 2],
    strength: f32,
    dark: f32,
    inner_min: [f32; 2],
    inner_max: [f32; 2],
}

struct Level {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

struct Gpu {
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    sparks: wgpu::RenderPipeline,
    sparks_bind: wgpu::BindGroup,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    present: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    room: usize,
    count: u32,
    size: (u32, u32),
    levels: Vec<Level>,
}

pub fn install(state: &egui_wgpu::RenderState) {
    let gpu = build(&state.device, state.target_format);
    state.renderer.write().callback_resources.insert(gpu);
}

fn vertex_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom"),
        size: (room * size_of::<Vertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn build(device: &wgpu::Device, target: wgpu::TextureFormat) -> Gpu {
    let module = device.create_shader_module(wgpu::include_wgsl!("bloom.wgsl"));
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let add = wgpu::BlendState {
        color: add,
        alpha: add,
    };
    let pipeline = |vertex: &str,
                    fragment: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout>],
                    format,
                    blend| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bloom"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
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
    let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
    let layout = wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    };
    let sparks = pipeline("vs_sparks", "sparks", &[Some(layout)], FORMAT, Some(add));
    let down = pipeline("vs", "down", &[], FORMAT, None);
    let up = pipeline("vs", "up", &[], FORMAT, Some(add));
    let present = pipeline(
        "vs",
        "present",
        &[],
        target,
        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
    );
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom"),
        size: size_of::<Uniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let sparks_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bloom"),
        layout: &sparks.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    Gpu {
        sampler,
        uniform,
        sparks,
        sparks_bind,
        down,
        up,
        present,
        vertices: vertex_buffer(device, 4096),
        room: 4096,
        count: 0,
        size: (0, 0),
        levels: Vec::new(),
    }
}

impl Gpu {
    /// 칸 크기(첫 단계의 화소 수)에 맞는 그림과 묶음을 만든다
    fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.size == size {
            return;
        }
        self.size = size;
        self.levels = (0..LEVELS)
            .map(|i| {
                let view = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("bloom"),
                        size: wgpu::Extent3d {
                            width: (size.0 >> i).max(1),
                            height: (size.1 >> i).max(1),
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
                    .create_view(&Default::default());
                // 셰이더가 쓰는 것만 묶는다: 줄이기·키우기는 1·2번, 올리기는 0번까지
                let entries = [
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                ];
                let (pipeline, used) = if i == 0 {
                    (&self.present, 3)
                } else {
                    (&self.up, 2)
                };
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bloom"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries[..used],
                });
                Level { view, bind }
            })
            .collect();
    }

    /// `level`의 그림을 읽는 묶음을 `pipeline`의 배치로 만든다
    fn reading(
        &self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        level: usize,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.levels[level].view),
                },
            ],
        })
    }
}

fn pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    keep: bool,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bloom"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: if keep {
                    wgpu::LoadOp::Load
                } else {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

struct Draw {
    rect: egui::Rect,
    picture: egui::Rect,
    vertices: Vec<Vertex>,
    strength: f32,
    dark: bool,
}

impl CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let gpu: &mut Gpu = resources.get_mut().expect("bloom::install");
        // 흐릴 그림이므로 화면 화소의 반이면 충분하다
        let half = screen.pixels_per_point / 2.0;
        let size = (
            (self.rect.width() * half).ceil().max(1.0) as u32,
            (self.rect.height() * half).ceil().max(1.0) as u32,
        );
        gpu.resize(device, size);
        if self.vertices.len() > gpu.room {
            gpu.room = self.vertices.len().next_power_of_two();
            gpu.vertices = vertex_buffer(device, gpu.room);
        }
        gpu.count = self.vertices.len() as u32;
        queue.write_buffer(&gpu.vertices, 0, bytemuck::cast_slice(&self.vertices));
        queue.write_buffer(
            &gpu.uniform,
            0,
            bytemuck::bytes_of(&Uniform {
                origin: self.rect.min.into(),
                size: self.rect.size().into(),
                strength: self.strength,
                dark: f32::from(u8::from(self.dark)),
                inner_min: self.picture.min.into(),
                inner_max: self.picture.max.into(),
            }),
        );
        {
            let mut p = pass(encoder, &gpu.levels[0].view, false);
            p.set_pipeline(&gpu.sparks);
            p.set_bind_group(0, &gpu.sparks_bind, &[]);
            p.set_vertex_buffer(0, gpu.vertices.slice(..));
            p.draw(0..gpu.count, 0..1);
        }
        for i in 1..LEVELS {
            let bind = gpu.reading(device, &gpu.down, i - 1);
            let mut p = pass(encoder, &gpu.levels[i].view, false);
            p.set_pipeline(&gpu.down);
            p.set_bind_group(0, &bind, &[]);
            p.draw(0..3, 0..1);
        }
        for i in (1..LEVELS).rev() {
            let mut p = pass(encoder, &gpu.levels[i - 1].view, true);
            p.set_pipeline(&gpu.up);
            p.set_bind_group(0, &gpu.levels[i].bind, &[]);
            p.draw(0..3, 0..1);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let gpu: &Gpu = resources.get().expect("bloom::install");
        pass.set_pipeline(&gpu.present);
        pass.set_bind_group(0, &gpu.levels[0].bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// `rect` 안의 삼각형들(세 점씩)을 번지는 빛으로 그린다. `picture` 안으로 들어온 빛은 옅게 한다
pub fn paint(
    painter: &egui::Painter,
    rect: egui::Rect,
    picture: egui::Rect,
    vertices: Vec<Vertex>,
    strength: f32,
    dark: bool,
) {
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Draw {
            rect,
            picture,
            vertices,
            strength,
            dark,
        },
    ));
}
