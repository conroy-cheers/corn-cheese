use crate::{GpuSimulation, Tool};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct View {
    scale: [f32; 4],
    counts: [u32; 4],
    tool: [f32; 4],
    sizes: [f32; 4],
}
struct Target {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}
fn target(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    storage: bool,
) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | if storage {
                wgpu::TextureUsages::STORAGE_BINDING
            } else {
                wgpu::TextureUsages::empty()
            },
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    Target {
        _texture: texture,
        view,
    }
}
pub struct Renderer {
    width: u32,
    height: u32,
    uniform: wgpu::Buffer,
    scene: wgpu::BindGroup,
    textures: wgpu::BindGroup,
    filter_groups: [wgpu::BindGroup; 2],
    pan: wgpu::RenderPipeline,
    corn: wgpu::RenderPipeline,
    splat: wgpu::RenderPipeline,
    thickness_pipeline: wgpu::RenderPipeline,
    bridge: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    filter: wgpu::ComputePipeline,
    solid: Target,
    solid_depth: Target,
    fluid: Target,
    fluid_depth: Target,
    thickness: Target,
    _filtered: [Target; 2],
    mesh: wgpu::Buffer,
    mesh_vertices: u32,
}
impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        sim: &GpuSimulation,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let fw = width.div_ceil(2);
        let fh = height.div_ceil(2);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera and material view"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for binding in 1..=4 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene layout"),
            entries: &entries,
        });
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("GPU scene"),
            layout: &scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: sim.particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: sim.bodies.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: sim.bonds.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: sim.scratch.as_entire_binding(),
                },
            ],
        });
        let solid = target(
            device,
            "opaque food and pan",
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            false,
        );
        let solid_depth = target(
            device,
            "opaque depth",
            width,
            height,
            wgpu::TextureFormat::Depth32Float,
            false,
        );
        let fluid = target(
            device,
            "cheese surface",
            fw,
            fh,
            wgpu::TextureFormat::Rgba16Float,
            false,
        );
        let fluid_depth = target(
            device,
            "cheese visibility",
            fw,
            fh,
            wgpu::TextureFormat::Depth32Float,
            false,
        );
        let thickness = target(
            device,
            "cheese optical thickness",
            fw,
            fh,
            wgpu::TextureFormat::Rgba16Float,
            false,
        );
        let filtered = [
            target(
                device,
                "filtered cheese A",
                fw,
                fh,
                wgpu::TextureFormat::Rgba16Float,
                true,
            ),
            target(
                device,
                "filtered cheese B",
                fw,
                fh,
                wgpu::TextureFormat::Rgba16Float,
                true,
            ),
        ];
        let texture_entry = |binding, depth| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: if depth {
                    wgpu::TextureSampleType::Depth
                } else {
                    wgpu::TextureSampleType::Float { filterable: false }
                },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surface textures"),
            entries: &[
                texture_entry(0, false),
                texture_entry(1, true),
                texture_entry(2, false),
                texture_entry(3, false),
            ],
        });
        let textures = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composition textures"),
            layout: &texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&solid.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&solid_depth.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&filtered[1].view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&thickness.view),
                },
            ],
        });
        let filter_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bilateral filter"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let filter_groups = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("filter ping pong"),
                layout: &filter_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(if i == 0 {
                            &fluid.view
                        } else {
                            &filtered[0].view
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&filtered[i].view),
                    },
                ],
            })
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("food rendering"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/render.wgsl").into()),
        });
        let base_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("food drawing"),
            bind_group_layouts: &[&scene_layout],
            push_constant_ranges: &[],
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("food composition"),
            bind_group_layouts: &[&scene_layout, &texture_layout],
            push_constant_ranges: &[],
        });
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            }],
        };
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        format,
                        depth: bool,
                        blend,
                        mesh: bool,
                        layout: &wgpu::PipelineLayout| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: vs,
                    buffers: if mesh {
                        std::slice::from_ref(&mesh_layout)
                    } else {
                        &[]
                    },
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: fs,
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: if depth {
                    Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: true,
                        depth_compare: wgpu::CompareFunction::LessEqual,
                        stencil: Default::default(),
                        bias: Default::default(),
                    })
                } else {
                    None
                },
                multisample: Default::default(),
                multiview: None,
            })
        };
        let pan = pipeline(
            "cast iron pan",
            "fullscreen",
            "pan",
            wgpu::TextureFormat::Rgba8Unorm,
            true,
            None,
            false,
            &base_layout,
        );
        let corn = pipeline(
            "instanced corn meshes",
            "kernel",
            "kernel_fragment",
            wgpu::TextureFormat::Rgba8Unorm,
            true,
            None,
            true,
            &base_layout,
        );
        let splat = pipeline(
            "surface splats",
            "splat",
            "surface",
            wgpu::TextureFormat::Rgba16Float,
            true,
            None,
            false,
            &base_layout,
        );
        let bridge = pipeline(
            "stretched bond bridges",
            "bridge",
            "surface",
            wgpu::TextureFormat::Rgba16Float,
            true,
            None,
            false,
            &base_layout,
        );
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let thickness_pipeline = pipeline(
            "optical thickness",
            "splat",
            "thickness",
            wgpu::TextureFormat::Rgba16Float,
            false,
            Some(additive),
            false,
            &base_layout,
        );
        let composite = pipeline(
            "cheese lighting",
            "fullscreen",
            "compose",
            format,
            false,
            None,
            false,
            &composite_layout,
        );
        let filter_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surface filter"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/filter.wgsl").into()),
        });
        let filter = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("edge preserving smoothing"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &[&filter_layout],
                    push_constant_ranges: &[],
                }),
            ),
            module: &filter_shader,
            entry_point: "main",
        });
        let mut vertices = Vec::<[f32; 3]>::new();
        let sphere = |u: u32, v: u32| {
            let phi = u as f32 / 20.0 * std::f32::consts::TAU;
            let theta = v as f32 / 12.0 * std::f32::consts::PI;
            [
                theta.sin() * phi.cos(),
                theta.sin() * phi.sin(),
                theta.cos(),
            ]
        };
        for v in 0..12 {
            for u in 0..20 {
                vertices.extend([
                    sphere(u, v),
                    sphere(u + 1, v),
                    sphere(u, v + 1),
                    sphere(u, v + 1),
                    sphere(u + 1, v),
                    sphere(u + 1, v + 1),
                ]);
            }
        }
        let mesh = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kernel mesh"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self {
            width,
            height,
            uniform,
            scene,
            textures,
            filter_groups,
            pan,
            corn,
            splat,
            thickness_pipeline,
            bridge,
            composite,
            filter,
            solid,
            solid_depth,
            fluid,
            fluid_depth,
            thickness,
            _filtered: filtered,
            mesh,
            mesh_vertices: vertices.len() as u32,
        }
    }
    pub fn world_scale(width: u32, height: u32) -> [f32; 2] {
        let aspect = width as f32 / height.max(1) as f32;
        let extent = 0.96;
        [1.0 / (extent * aspect.max(1.0)), aspect.min(1.0) / extent]
    }
    pub fn encode(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        sim: &GpuSimulation,
        output: &wgpu::TextureView,
        tool: Tool,
    ) {
        let scale = Self::world_scale(self.width, self.height);
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&View {
                scale: [scale[0], scale[1], sim.config.spacing, 0.0],
                counts: [sim.cheese_count, sim.body_count, sim.config.scene as u32, 0],
                tool: tool
                    .position
                    .extend(if tool.active { tool.radius } else { 0.0 })
                    .to_array(),
                sizes: [self.width as f32, self.height as f32, 0.0, 0.0],
            }),
        );
        let color = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let depth = |view| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            })
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pan and rigid food"),
                color_attachments: &[color(&self.solid.view)],
                depth_stencil_attachment: depth(&self.solid_depth.view),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.scene, &[]);
            pass.set_pipeline(&self.pan);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.corn);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.draw(
                0..self.mesh_vertices,
                0..sim.body_count
                    + if matches!(sim.config.scene, crate::Scene::Pull | crate::Scene::Tensile) {
                        2
                    } else {
                        1
                    },
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cheese depth reconstruction"),
                color_attachments: &[color(&self.fluid.view)],
                depth_stencil_attachment: depth(&self.fluid_depth.view),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.scene, &[]);
            pass.set_pipeline(&self.splat);
            pass.draw(0..6, 0..sim.cheese_count);
            pass.set_pipeline(&self.bridge);
            pass.draw(0..6, 0..sim.cheese_count * crate::BONDS_PER_PARTICLE);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cheese thickness"),
                color_attachments: &[color(&self.thickness.view)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.scene, &[]);
            pass.set_pipeline(&self.thickness_pipeline);
            pass.draw(0..6, 0..sim.cheese_count);
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("surface smoothing"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.filter);
            for group in &self.filter_groups {
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(
                    self.width.div_ceil(2).div_ceil(8),
                    self.height.div_ceil(2).div_ceil(8),
                    1,
                );
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("food composition"),
                color_attachments: &[color(output)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.composite);
            pass.set_bind_group(0, &self.scene, &[]);
            pass.set_bind_group(1, &self.textures, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
