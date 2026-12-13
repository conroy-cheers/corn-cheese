//! A history of shaded bowl pixels, separate from the solver and the UI.
use super::Controls;
use crate::continuum::render::RenderSettings;
use glam::Mat4;
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use wgpu::{Device, TextureFormat, TextureView};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Frame {
    epoch: u32,
    tick: u64,
}

impl Frame {
    // A renderer can outlive a bowl, a reset and a checkpoint restore.
    pub(super) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Self {
            epoch: NEXT.fetch_add(1, Ordering::Relaxed),
            tick: 0,
        }
    }

    pub(super) fn next(self) -> Self {
        Self {
            tick: self.tick + 1,
            ..self
        }
    }
}

#[derive(Clone, Copy)]
struct View {
    frame: Frame,
    camera: Mat4,
    material: (super::Coating, bool, f32),
    strand_motion: bool,
    fluid_motion: bool,
}

#[derive(Default, Clone, Copy)]
struct History {
    current: Option<View>,
    previous: Option<View>,
    write: usize,
}

impl History {
    // Redrawing the same tick always reads the same previous image. Orbiting
    // while paused can change the camera, but never accumulates extra samples.
    fn advance(&mut self, view: View) -> (Mat4, f32) {
        if self.current.is_none_or(|last| last.frame != view.frame) {
            self.previous = self.current;
            self.write ^= 1;
        }
        self.current = Some(view);
        if let Some(last) = self.previous
            && last.frame.epoch == view.frame.epoch
            && last.material == view.material
            && last.strand_motion == view.strand_motion
            && last.fluid_motion == view.fluid_motion
            && let Some(ticks @ 1..=2) = view.frame.tick.checked_sub(last.frame.tick)
        {
            let reprojection = if last.camera == view.camera {
                Mat4::IDENTITY
            } else {
                last.camera * view.camera.inverse()
            };
            return (reprojection, 0.86_f32.powi(ticks as i32));
        }
        (Mat4::IDENTITY, 0.)
    }
}

pub(crate) const MOTION_FORMAT: TextureFormat = TextureFormat::Rgba16Uint;

pub(crate) struct Resolve {
    pub(crate) motion: TextureView,
    owners: [TextureView; 2],
    pub(super) scene: TextureView,
    images: [TextureView; 2],
    groups: [wgpu::BindGroup; 2],
    params: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    history: Cell<History>,
}

impl Resolve {
    pub(crate) fn new(
        device: &Device,
        width: u32,
        height: u32,
        format: TextureFormat,
        samples: u32,
        depth: &TextureView,
    ) -> Self {
        let texture = |label, format, sample_count| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let scene = texture("current bowl", format, 1);
        let motion = texture("surface motion", MOTION_FORMAT, samples);
        let owner_format = TextureFormat::R32Uint;
        let owners = std::array::from_fn(|_| texture("previous surface ID", owner_format, 1));
        let history_format = TextureFormat::Rgba16Float;
        let images = std::array::from_fn(|_| texture("previous bowl and depth", history_format, 1));
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bowl reprojection"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let depth_type = if samples == 1 {
            "texture_depth_2d"
        } else {
            "texture_depth_multisampled_2d"
        };
        let motion_type = if samples == 1 {
            "texture_2d<u32>"
        } else {
            "texture_multisampled_2d<u32>"
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bowl temporal filter"),
            source: wgpu::ShaderSource::Wgsl(format!(
                "@group(0) @binding(2) var depth: {depth_type};\n@group(0) @binding(4) var vectors: {motion_type};\nconst SAMPLES = {samples};\n{}",
                include_str!("temporal.wgsl")
            ).into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bowl temporal filter"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "fullscreen",
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "resolve",
                targets: &[
                    Some(format.into()),
                    Some(history_format.into()),
                    Some(owner_format.into()),
                ],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let groups = std::array::from_fn(|write| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("read previous bowl"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&scene),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&images[1 - write]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&motion),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&owners[1 - write]),
                    },
                ],
            })
        });
        Self {
            scene,
            motion,
            owners,
            images,
            groups,
            params,
            pipeline,
            history: Cell::default(),
        }
    }

    pub(super) fn resolve(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &TextureView,
        settings: RenderSettings,
        frame: Frame,
        u: Controls,
    ) {
        let mut history = self.history.get();
        let (matrix, weight) = history.advance(View {
            frame,
            camera: settings.camera.matrix(settings.aspect),
            material: (u.coating, u.show_coating, u.wetting),
            strand_motion: u.strand_motion,
            fluid_motion: u.fluid_motion,
        });
        self.history.set(history);
        let mut data = [0f32; 36];
        data[..16].copy_from_slice(&matrix.to_cols_array());
        if let Some(prev) = history.previous {
            data[16..32].copy_from_slice(&prev.camera.to_cols_array());
            data[33] = frame.tick.saturating_sub(prev.frame.tick) as f32;
        }
        data[32] = weight;
        data[34] = u.strand_motion as u8 as f32;
        data[35] = u.fluid_motion as u8 as f32;
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        let attachments = [
            target,
            &self.images[history.write],
            &self.owners[history.write],
        ]
        .map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stabilize bowl shading"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[history.write], &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuum::render::Camera;

    #[test]
    fn history_reprojects_the_last_distinct_tick_and_rejects_cuts() {
        let mut history = History::default();
        let mut v = View {
            frame: Frame::new(),
            camera: Camera::default().matrix(1.5),
            material: (super::super::Coating::Hybrid, true, 1.),
            strand_motion: true,
            fluid_motion: true,
        };
        let old = v.camera;
        assert_eq!(history.advance(v).1, 0.);
        v.frame = v.frame.next();
        v.camera = Camera {
            yaw: 0.2,
            tilt: 0.4,
            zoom: 2.,
        }
        .matrix(1.5);
        let (transform, weight) = history.advance(v);
        assert!(weight > 0.);
        let world = glam::Vec4::new(0.02, 0.01, 0.07, 1.);
        assert!((transform * (v.camera * world) - old * world).length() < 1e-5);
        let index = history.write;
        assert_eq!(history.advance(v), (transform, weight));
        assert_eq!(history.write, index);
        v.fluid_motion = false;
        assert_eq!(history.advance(v).1, 0.);
        v.fluid_motion = true;
        assert_eq!(history.advance(v).1, weight);
        v.material.1 = false;
        assert_eq!(history.advance(v).1, 0.);
        v.frame = v.frame.next().next();
        let after_two = history.advance(v).1;
        assert!(after_two > 0. && after_two < weight);
        v.frame = v.frame.next().next().next();
        assert_eq!(history.advance(v).1, 0.);
        v.frame = Frame::new();
        assert_eq!(history.advance(v).1, 0.);
    }

    #[test]
    #[ignore = "native GPU"]
    fn temporal_resolve_damps_small_changes_but_releases_occlusions() {
        use wgpu::{LoadOp::Clear, Operations, StoreOp::Store, TextureUsages as Usage};
        let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
        let format = TextureFormat::Rgba8Unorm;
        let texture = |format, extra| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: Usage::RENDER_ATTACHMENT | extra,
                view_formats: &[],
            })
        };
        // Single-sample fallback. The desktop and bench use multisampled depth.
        let depth = texture(TextureFormat::Depth32Float, Usage::TEXTURE_BINDING)
            .create_view(&Default::default());
        let output = texture(format, Usage::COPY_SRC);
        let filter = Resolve::new(&d, 8, 8, format, 1, &depth);
        let pixel = super::super::storage(&d, 4, "filtered pixel", wgpu::BufferUsages::empty());
        let sample = |frame, red: u8, z, vector: [u16; 4]| {
            let mut encoder = d.create_command_encoder(&Default::default());
            let color = wgpu::Color {
                r: f64::from(red) / 255.,
                ..wgpu::Color::BLACK
            };
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &filter.motion,
                        resolve_target: None,
                        ops: Operations {
                            load: Clear(wgpu::Color {
                                r: vector[0].into(),
                                g: vector[1].into(),
                                b: vector[2].into(),
                                a: vector[3].into(),
                            }),
                            store: Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &filter.scene,
                        resolve_target: None,
                        ops: Operations {
                            load: Clear(color),
                            store: Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(Operations {
                        load: Clear(z),
                        store: Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            filter.resolve(
                &q,
                &mut encoder,
                &output.create_view(&Default::default()),
                RenderSettings {
                    camera: Camera::default(),
                    aspect: 1.,
                    temperature: false,
                },
                frame,
                Controls::default(),
            );
            encoder.copy_texture_to_buffer(
                wgpu::ImageCopyTexture {
                    origin: wgpu::Origin3d { x: 4, y: 4, z: 0 },
                    ..output.as_image_copy()
                },
                wgpu::ImageCopyBuffer {
                    buffer: &pixel,
                    layout: Default::default(),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            q.submit(Some(encoder.finish()));
            crate::read_buffer(&d, &q, &pixel, 4).unwrap()[0]
        };
        let render = |frame, red, z| sample(frame, red, z, [0; 4]);
        let start = Frame::new();
        assert_eq!(render(start, 120, 0.46), 120);
        let held = start.next();
        let stable = render(held, 126, 0.46);
        assert!((120..=122).contains(&stable));
        assert_eq!(render(held, 126, 0.46), stable);
        let revealed = held.next();
        assert_eq!(render(revealed, 126, 0.47), 126);
        assert_eq!(render(revealed.next(), 12, 0.47), 12);
        assert_eq!(render(Frame::new(), 18, 0.47), 18);

        // Same color and depth, different branch or reconstruction interval.
        let start = Frame::new();
        let still = [16384, 16384, 16384, 7];
        assert_eq!(sample(start, 120, 0.46, still), 120);
        let next = start.next();
        assert!(sample(next, 126, 0.46, still) <= 122);
        assert_eq!(sample(next, 126, 0.46, [16384, 16384, 16384, 8]), 126);
        assert_eq!(sample(next, 126, 0.46, [0, 0, 0, 7]), 126);
        assert_eq!(sample(next, 126, 0.46, [49152, 16384, 16384, 7]), 126);
        assert_eq!(render(next, 126, 0.46), 126);
        // Align an earlier surface through a real nonzero depth change.
        let camera = Camera::default().matrix(1.);
        let delta = camera.inverse() * glam::Vec4::new(0., 0., -0.01, 0.);
        let mut back = (delta * 500000. + glam::Vec4::splat(16384.))
            .round()
            .to_array()
            .map(|x| x as u16);
        back[3] = 7;
        assert_eq!(sample(next, 126, 0.47, still), 126);
        assert!(sample(next, 126, 0.47, back) <= 122);

        // Confidence is independent of the owner. A prior low-confidence
        // surface is still fluid, but it must never bleed onto revealed steel.
        let fluid = Frame::new();
        let low = [16384, 16384, 16384, 0xff00];
        let high = [16384, 16384, 16384, 0xffff];
        assert_eq!(sample(fluid, 120, 0.46, low), 120);
        let later = fluid.next();
        assert_eq!(sample(later, 126, 0.46, low), 126);
        assert!(sample(later, 126, 0.46, high) <= 122);
        assert_eq!(sample(later, 126, 0.46, still), 126);
        assert_eq!(render(later, 126, 0.46), 126);
        let mut two = (delta * 250000. + glam::Vec4::splat(16384.))
            .round()
            .to_array()
            .map(|x| x as u16);
        two[0] |= 32768;
        two[3] = 0xffff;
        assert_eq!(sample(fluid, 120, 0.46, high), 120);
        assert!(sample(fluid.next().next(), 126, 0.47, two) <= 123);
    }
}
