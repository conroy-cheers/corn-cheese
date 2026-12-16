//! Indexed kernel skins and current-view occlusion. The light and coating
//! passes always use the complete mesh. Only the camera's color draw is compacted.
use super::{BOWL_VERTEX_BYTES, FILM_SITES, RINGS, SECTORS, storage};
use wgpu::{BufferUsages as Usage, util::DeviceExt, *};

const WORDS: u64 = super::Config::MAX_KERNELS.div_ceil(32) as u64;
// Five DrawIndexedIndirectArgs words followed by the visibility bit set.
const HEADER: u64 = (5 + WORDS) * 4;

pub(crate) struct Kernels {
    pub vertices: Buffer,
    pub visible: Buffer,
    pub(super) indices: Buffer,
    group: BindGroup,
    count: u32,
}

fn mesh_layout(d: &Device) -> BindGroupLayout {
    d.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("corn visibility mesh"),
        entries: &[
            buffer_entry(0, true),
            buffer_entry(1, true),
            buffer_entry(2, false),
        ],
    })
}
fn buffer_entry(binding: u32, read_only: bool) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Kernels {
    pub fn new(d: &Device, count: u32) -> Self {
        let vertices = storage(
            d,
            u64::from(count) * FILM_SITES * BOWL_VERTEX_BYTES,
            "indexed corn",
            Usage::VERTEX,
        );
        let mut data = Vec::new();
        for step in [1, 2] {
            let bands = RINGS as u32 / step;
            let sectors = SECTORS as u32 / step;
            let stride = (bands - 1) * sectors + 2;
            for body in 0..count {
                let site = |r: u32, a: u32| {
                    body * stride
                        + match r {
                            0 => 0,
                            _ if r == bands => stride - 1,
                            _ => 1 + (r - 1) * sectors + a % sectors,
                        }
                };
                for r in 0..bands {
                    for a in 0..sectors {
                        let p = site(r, a);
                        let q = site(r + 1, a + 1);
                        data.extend([p, site(r + 1, a), q, q, site(r, a + 1), p]);
                    }
                }
            }
        }
        if data.is_empty() {
            data.push(0);
        }
        let indices = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("corn topology"),
            contents: bytemuck::cast_slice(&data),
            usage: Usage::INDEX | Usage::STORAGE | Usage::COPY_SRC,
        });
        let visible = storage(
            d,
            HEADER + u64::from(count) * RINGS * SECTORS * 6 * 4,
            "visible corn indices",
            Usage::INDEX | Usage::INDIRECT,
        );
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: Some("corn visibility mesh"),
            layout: &mesh_layout(d),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: vertices.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: indices.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: visible.as_entire_binding(),
                },
            ],
        });
        Self {
            vertices,
            indices,
            visible,
            group,
            count,
        }
    }

    pub fn draw(&self, coarse: bool) -> KernelDraw<'_> {
        let step = if coarse { 2 } else { 1 };
        let first = if coarse {
            self.count * (RINGS * SECTORS * 6) as u32
        } else {
            0
        };
        KernelDraw {
            mesh: self,
            first,
            per_kernel: (RINGS * SECTORS * 6) as u32 / (step * step),
            sites: (RINGS as u32 / step - 1) * (SECTORS as u32 / step) + 2,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct KernelDraw<'a> {
    mesh: &'a Kernels,
    first: u32,
    pub per_kernel: u32,
    sites: u32,
}

impl<'a> KernelDraw<'a> {
    pub fn index_count(self) -> u32 {
        self.per_kernel * self.mesh.count
    }

    pub fn params(self) -> [u32; 4] {
        [self.first, self.per_kernel, self.sites, self.mesh.count]
    }

    pub fn render(self, pass: &mut RenderPass<'a>, culled: bool) {
        pass.set_vertex_buffer(0, self.mesh.vertices.slice(..));
        if culled {
            pass.set_index_buffer(self.mesh.visible.slice(HEADER..), IndexFormat::Uint32);
            pass.draw_indexed_indirect(&self.mesh.visible, 0);
        } else {
            pass.set_index_buffer(self.mesh.indices.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(self.first..self.first + self.index_count(), 0, 0..1);
        }
    }
}

pub(crate) struct Visibility {
    pub depth_pipeline: RenderPipeline,
    group: BindGroup,
    reduce: ComputePipeline,
    test: ComputePipeline,
    compact: ComputePipeline,
    tiles: [u32; 2],
}

impl Visibility {
    pub fn new(
        d: &Device,
        size: [u32; 2],
        samples: u32,
        camera: &Buffer,
        depth: &TextureView,
        depth_pipeline: RenderPipeline,
    ) -> Self {
        let tiles = size.map(|v| v.div_ceil(8));
        let levels = storage(
            d,
            u64::from(tiles[0]) * u64::from(tiles[1]) * 4,
            "camera tile depth",
            Usage::empty(),
        );
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("camera visibility"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        view_dimension: TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    count: None,
                },
                buffer_entry(2, false),
            ],
        });
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: Some("camera visibility"),
            layout: &layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(depth),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: levels.as_entire_binding(),
                },
            ],
        });
        let ms = if samples > 1 { "multisampled_" } else { "" };
        let source = format!(
            "const SAMPLES={samples}; const WORDS={WORDS}u; const STRIDE={}u;\n\
             @group(0) @binding(1) var depth: texture_depth_{ms}2d;\n{}",
            BOWL_VERTEX_BYTES / 4,
            include_str!("culling.wgsl")
        );
        let shader = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("kernel visibility"),
            source: ShaderSource::Wgsl(source.into()),
        });
        let make = |entry_point, groups: &[&BindGroupLayout]| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry_point),
                module: &shader,
                entry_point,
                layout: Some(&d.create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: groups,
                    push_constant_ranges: &[],
                })),
            })
        };
        let mesh = mesh_layout(d);
        Self {
            depth_pipeline,
            group,
            tiles,
            reduce: make("reduceDepth", &[&layout]),
            test: make("testCorn", &[&layout, &mesh]),
            compact: make("compactCorn", &[&layout, &mesh]),
        }
    }

    pub fn cull(&self, encoder: &mut CommandEncoder, kernels: KernelDraw<'_>) {
        encoder.clear_buffer(&kernels.mesh.visible, 0, Some(HEADER));
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("kernel occlusion"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.reduce);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(self.tiles[0].div_ceil(8), self.tiles[1].div_ceil(8), 1);
        pass.set_pipeline(&self.test);
        pass.set_bind_group(1, &kernels.mesh.group, &[]);
        pass.dispatch_workgroups(kernels.mesh.count, 1, 1);
        pass.set_pipeline(&self.compact);
        pass.dispatch_workgroups(kernels.mesh.count, 1, 1);
    }
}
