//! Camera-independent physical geometry. No bonds or proximity-generated bridges.
use super::{Simulation, contact::Spoon, mesh::Dimension};
use crate::bowl::{
    Effect, Visuals,
    culling::{KernelDraw, Visibility},
};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub tilt: f32,
    pub yaw: f32,
    pub zoom: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            tilt: 0.,
            yaw: 0.,
            zoom: 1.,
        }
    }
}
impl Camera {
    pub fn eye(&self) -> Vec3 {
        Vec3::new(
            self.tilt.sin() * self.yaw.sin(),
            -self.tilt.sin() * self.yaw.cos(),
            self.tilt.cos(),
        ) * 0.55
            + Vec3::new(0., 0., 0.035)
    }
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let h = 0.165 / self.zoom;
        let view = Mat4::look_at_rh(
            self.eye(),
            Vec3::new(0., 0., 0.035),
            Vec3::new(
                -self.yaw.sin() * self.tilt.cos(),
                self.yaw.cos() * self.tilt.cos(),
                self.tilt.sin(),
            ),
        );
        Mat4::orthographic_rh(-h * aspect, h * aspect, -h, h, 0.01, 1.2) * view
    }
    pub fn pick(&self, ndc: [f32; 2], aspect: f32, height: f64) -> Option<DVec3> {
        let inv = self.matrix(aspect).inverse();
        let a = inv.project_point3(Vec3::new(ndc[0], ndc[1], 0.));
        let b = inv.project_point3(Vec3::new(ndc[0], ndc[1], 1.));
        let d = b - a;
        if d.z.abs() < 1e-5 {
            return None;
        }
        Some((a + d * ((height as f32 - a.z) / d.z)).as_dvec3())
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    thickness: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    camera: [[f32; 4]; 4],
    light: [[f32; 4]; 4],
    eye: [f32; 4],
    disabled: [u32; 4],
    corn: [u32; 4],
    reveal: Reveal,
}

// Linear-light material weights. Ease in perceptual space so bright surfaces
// don't jump out of black at the start of each overlapping dissolve.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Reveal {
    cork: f32,
    iron: f32,
    corn: f32,
    cheese: f32,
    spoon: f32,
    table: f32,
    _padding: [f32; 2],
}

impl Reveal {
    fn at(seconds: f32) -> Self {
        let fade = |start: f32, end: f32| {
            let t = ((seconds - start) / (end - start)).clamp(0_f32, 1.);
            (t * t * (3. - 2. * t)).powi(2)
        };
        Self {
            cork: fade(0.3, 1.55),
            iron: fade(0.95, 2.3),
            corn: fade(1.65, 2.95),
            cheese: fade(2.3, 3.8),
            spoon: fade(3.05, 4.4),
            table: fade(3.6, 5.),
            _padding: [0.; 2],
        }
    }
}
fn triangle(out: &mut Vec<Vertex>, p: [DVec3; 3], color: [f32; 4]) {
    let normal = (p[1] - p[0])
        .cross(p[2] - p[0])
        .normalize_or_zero()
        .as_vec3()
        .to_array();
    for p in p {
        out.push(Vertex {
            position: p.as_vec3().to_array(),
            normal,
            color,
            thickness: 0.,
        });
    }
}
fn tube(out: &mut Vec<Vertex>, a: DVec3, b: DVec3, radius: f64, color: [f32; 4]) {
    let axis = (b - a).normalize_or_zero();
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    for j in 0..10 {
        let t = j as f64 * std::f64::consts::TAU / 10.;
        let t1 = (j + 1) as f64 * std::f64::consts::TAU / 10.;
        let d = (u * t.cos() + v * t.sin()) * radius;
        let e = (u * t1.cos() + v * t1.sin()) * radius;
        triangle(out, [a + d, b + d, b + e], color);
        triangle(out, [a + d, b + e, a + e], color);
        triangle(out, [a, a + e, a + d], color);
        triangle(out, [b, b + d, b + e], color);
    }
}
fn sphere(
    out: &mut Vec<Vertex>,
    center: DVec3,
    radii: DVec3,
    rotation: glam::DQuat,
    color: [f32; 4],
) {
    let start = out.len();
    for y in 0..8 {
        for x in 0..16 {
            let point = |x: usize, y: usize| {
                let a = x as f64 * std::f64::consts::TAU / 16.;
                let b = y as f64 * std::f64::consts::PI / 8.;
                center
                    + rotation * (radii * DVec3::new(a.cos() * b.sin(), a.sin() * b.sin(), b.cos()))
            };
            triangle(
                out,
                [point(x, y), point(x, y + 1), point(x + 1, y + 1)],
                color,
            );
            triangle(
                out,
                [point(x, y), point(x + 1, y + 1), point(x + 1, y)],
                color,
            );
        }
    }
    for vertex in &mut out[start..] {
        let local =
            rotation.conjugate() * (DVec3::from_array(vertex.position.map(f64::from)) - center);
        vertex.normal = (rotation * (local / (radii * radii)).normalize_or_zero())
            .as_vec3()
            .to_array();
    }
}
fn vertices(sim: &Simulation, temperature: bool) -> Vec<Vertex> {
    let mut out = Vec::new();
    let cheese = |ids: &[usize]| {
        if temperature {
            let t = (ids
                .iter()
                .map(|&i| sim.mesh.nodes[i].temperature)
                .sum::<f64>()
                / ids.len() as f64
                - 20.)
                / 65.;
            [t as f32, 0.2, (1. - t) as f32, 0.35]
        } else {
            [0.95, 0.83, 0.58, 0.25]
        }
    };
    // Smooth normals across only the connected volume boundary.
    let mut normals = vec![DVec3::ZERO; sim.mesh.nodes.len()];
    let mut surface_area = vec![0.; sim.mesh.nodes.len()];
    for f in sim.boundary() {
        let p = f.map(|i| sim.mesh.nodes[i].position);
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        for &i in f {
            normals[i] += n;
            surface_area[i] += n.length() / 6.;
        }
    }
    for f in sim.boundary() {
        for &i in f {
            out.push(Vertex {
                position: sim.mesh.nodes[i].position.as_vec3().to_array(),
                normal: normals[i].normalize_or_zero().as_vec3().to_array(),
                color: cheese(f),
                thickness: if temperature {
                    0.
                } else {
                    (2. * sim.mesh.nodes[i].mass
                        / sim.material.density
                        / surface_area[i].max(1e-12)) as f32
                },
            });
        }
    }
    for e in &sim.mesh.elements {
        let Some(g) = e.geometry(&sim.mesh.nodes) else {
            continue;
        };
        let p = e.nodes.map(|i| sim.mesh.nodes[i].position);
        let start = out.len();
        match e.dimension {
            Dimension::Sheet => {
                let h = (e.volume / g.measure) * 0.5;
                triangle(
                    &mut out,
                    [
                        p[0] + g.normal * h,
                        p[1] + g.normal * h,
                        p[2] + g.normal * h,
                    ],
                    cheese(e.ids()),
                );
                for a in 0..3 {
                    let b = (a + 1) % 3;
                    triangle(
                        &mut out,
                        [
                            p[a] - g.normal * h,
                            p[b] - g.normal * h,
                            p[b] + g.normal * h,
                        ],
                        cheese(e.ids()),
                    );
                    triangle(
                        &mut out,
                        [
                            p[a] - g.normal * h,
                            p[b] + g.normal * h,
                            p[a] + g.normal * h,
                        ],
                        cheese(e.ids()),
                    );
                }
                triangle(
                    &mut out,
                    [
                        p[2] - g.normal * h,
                        p[1] - g.normal * h,
                        p[0] - g.normal * h,
                    ],
                    cheese(e.ids()),
                );
            }
            Dimension::Filament => tube(
                &mut out,
                p[0],
                p[1],
                (e.volume / (std::f64::consts::PI * g.measure)).sqrt(),
                cheese(e.ids()),
            ),
            Dimension::Droplet => sphere(
                &mut out,
                p[0],
                DVec3::splat((e.volume * 3. / (4. * std::f64::consts::PI)).cbrt()),
                glam::DQuat::IDENTITY,
                cheese(e.ids()),
            ),
            _ => {}
        }
        let thickness = match e.dimension {
            Dimension::Sheet => e.volume / g.measure,
            Dimension::Filament => 2. * (e.volume / (std::f64::consts::PI * g.measure)).sqrt(),
            Dimension::Droplet => 2. * (e.volume * 3. / (4. * std::f64::consts::PI)).cbrt(),
            Dimension::Volume => 0.008,
        };
        for v in &mut out[start..] {
            v.thickness = if temperature { 0. } else { thickness as f32 };
        }
    }
    for k in &sim.kernels {
        sphere(
            &mut out,
            k.position,
            k.radii,
            k.rotation,
            [0.95, 0.53, 0.065, 0.4],
        );
    }
    let iron = [0.045, 0.053, 0.06, 0.85];
    for j in 0..96 {
        let a = j as f64 * std::f64::consts::TAU / 96.;
        let b = (j + 1) as f64 * std::f64::consts::TAU / 96.;
        let p = |r: f64, t: f64, z: f64| DVec3::new(r * t.cos(), r * t.sin(), z);
        triangle(
            &mut out,
            [
                DVec3::new(0., 0., -0.0005),
                p(0.12, a, -0.0005),
                p(0.12, b, -0.0005),
            ],
            iron,
        );
        for (r1, z1, r2, z2) in [
            (0.12, -0.0005, 0.12, 0.019),
            (0.12, 0.019, 0.127, 0.019),
            (0.127, 0.019, 0.128, -0.003),
        ] {
            triangle(&mut out, [p(r1, a, z1), p(r2, a, z2), p(r2, b, z2)], iron);
            triangle(&mut out, [p(r1, a, z1), p(r2, b, z2), p(r1, b, z1)], iron);
        }
    }
    tube(
        &mut out,
        DVec3::new(-0.12, 0., 0.008),
        DVec3::new(-0.17, 0., 0.008),
        0.009,
        iron,
    );
    tube(
        &mut out,
        DVec3::new(0.12, 0., 0.008),
        DVec3::new(0.17, 0., 0.008),
        0.009,
        iron,
    );
    if !sim.tensile {
        let metal = [0.38, 0.43, 0.47, 0.22];
        for ring in 0..8 {
            for j in 0..48 {
                let a = j as f64 * std::f64::consts::TAU / 48.;
                let b = (j + 1) as f64 * std::f64::consts::TAU / 48.;
                let r = ring as f64 / 8.;
                let s = (ring + 1) as f64 / 8.;
                let p = |r, a| sim.spoon.bowl_point(r, a);
                triangle(&mut out, [p(r, a), p(s, a), p(s, b)], metal);
                triangle(&mut out, [p(r, a), p(s, b), p(r, b)], metal);
            }
        }
        tube(
            &mut out,
            sim.spoon.bowl_point(1., std::f64::consts::FRAC_PI_2),
            sim.spoon.position + sim.spoon.rotation() * DVec3::new(0., 0.09, Spoon::DEPTH + 0.006),
            0.0035,
            metal,
        );
        let target = sim.spoon.target;
        tube(
            &mut out,
            DVec3::new(target.x, target.y, 0.0001),
            DVec3::new(target.x + 0.003, target.y, 0.0001),
            0.0005,
            [0.8, 0.5, 0.2, 0.8],
        );
    }
    out
}
#[derive(Clone, Copy, Debug)]
pub struct RenderSettings {
    pub camera: Camera,
    pub aspect: f32,
    pub temperature: bool,
}
struct ContactPass {
    pipeline: wgpu::RenderPipeline,
    geometry: wgpu::TextureView,
    multisampled: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    group: wgpu::BindGroup,
}
pub struct Renderer {
    reveal: Reveal,
    contacts: Option<ContactPass>,
    visibility: Option<Visibility>,
    pub(crate) temporal: Option<crate::bowl::temporal::Resolve>,
    pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    particle_shadow: Option<wgpu::RenderPipeline>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    shadow_group: wgpu::BindGroup,
    depth: wgpu::TextureView,
    multisampled: Option<wgpu::TextureView>,
    shadow: wgpu::TextureView,
    vertices: wgpu::Buffer,
    capacity: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BowlQuality {
    Multisample,
    SingleSample,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BowlSampling {
    pub msaa: bool,
    pub contact_msaa: bool,
    pub fast: bool,
}

impl From<BowlQuality> for BowlSampling {
    fn from(quality: BowlQuality) -> Self {
        Self {
            msaa: quality == BowlQuality::Multisample,
            contact_msaa: true,
            fast: quality == BowlQuality::Fast,
        }
    }
}

impl BowlSampling {
    /// The extra depth prepass pays off most on close single-sample views.
    /// Keep this a launch default so toggling MSAA can isolate just MSAA.
    pub fn initial_visuals(self) -> Visuals {
        let mut visuals = Visuals::default();
        visuals.set(Effect::KernelCulling, !self.msaa);
        visuals
    }

    pub fn supported(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let supports = |f: wgpu::TextureFormat| {
            let flags = f.guaranteed_format_features(device.features()).flags;
            flags.sample_count_supported(4)
                && flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
        };
        Self {
            msaa: supports(format),
            contact_msaa: supports(wgpu::TextureFormat::Rgba16Float),
            fast: true,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BowlDraw<'a> {
    pub bulk: Option<&'a crate::bowl::screen::Surface>,
    pub kernels: Option<KernelDraw<'a>>,
    pub spoon: Option<&'a crate::bowl::spoon::Spoon>,
    pub skillet: Option<&'a crate::bowl::skillet::Skillet>,
    pub vertices: &'a wgpu::Buffer,
    pub args: &'a wgpu::Buffer,
    pub wetting: f32,
    pub visuals: Visuals,
}

impl<'a> BowlDraw<'a> {
    fn geometry(self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw_indirect(self.args, 0);
        if let Some(skillet) = self.skillet {
            skillet.render(pass, self.visuals);
        }
        if let Some(spoon) = self.spoon {
            spoon.render(pass);
        }
    }
}

impl BowlQuality {
    pub fn for_rate(hz: u32, single_sample: bool) -> Self {
        if hz == 1000 {
            Self::Fast
        } else if single_sample {
            Self::SingleSample
        } else {
            Self::Multisample
        }
    }
}

impl Renderer {
    /// Opt in to the skillet opening animation. Offscreen draws default to full color.
    pub fn set_intro_time(&mut self, seconds: f32) {
        self.reveal = Reveal::at(seconds);
    }

    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::with_lighting(device, width, height, format, None)
    }
    pub fn bowl(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::bowl_with_quality(device, width, height, format, BowlQuality::Multisample)
    }

    /// Select coverage sampling for color, depth and motion together.
    /// The lower-resolution contact mask keeps its own coverage samples.
    pub fn bowl_with_quality(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        quality: impl Into<BowlSampling>,
    ) -> Self {
        Self::with_lighting(device, width, height, format, Some(quality.into()))
    }
    fn with_lighting(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        quality: Option<BowlSampling>,
    ) -> Self {
        let bowl = quality.is_some();
        let supported = BowlSampling::supported(device, format);
        let fast = quality.is_some_and(|q| q.fast);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("continuum camera"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Subpixel strands need coverage samples. Keep the shadow map and
        // continuum path single-sampled and resolve before the UI pass.
        let samples = if supported.msaa && quality.is_some_and(|q| q.msaa) {
            4
        } else {
            1
        };
        let texture = |label, w, h, format, sample_count, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let depth_format = wgpu::TextureFormat::Depth32Float;
        let depth = texture(
            "continuum depth",
            width,
            height,
            depth_format,
            samples,
            if bowl {
                attachment | wgpu::TextureUsages::TEXTURE_BINDING
            } else {
                attachment
            },
        );
        let temporal = bowl.then(|| {
            crate::bowl::temporal::Resolve::new(device, width, height, format, samples, &depth)
        });
        let multisampled = (samples > 1)
            .then(|| texture("bowl color", width, height, format, samples, attachment));
        let shadow = texture(
            "continuum shadows",
            1024,
            1024,
            depth_format,
            1,
            attachment | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let sl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &sl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("physical cheese surface"),
            source: wgpu::ShaderSource::Wgsl(
                if bowl {
                    format!(
                        "const FAST = {fast};\nconst TARGET_HEIGHT = {height}.;\nconst SHEET_SIDE = {}u;\n{}\n{}\n{}\n{}",
                        crate::bowl::screen::SIDE,
                        include_str!("surface.wgsl"),
                        crate::bowl::visuals::WGSL,
                        include_str!("../bowl/coating.wgsl"),
                        concat!(
                            include_str!("../bowl/wire.wgsl"),
                            include_str!("../bowl/lighting.wgsl"),
                            "\n",
                            include_str!("../bowl/cast_iron.wgsl")
                        )
                    )
                } else {
                    include_str!("surface.wgsl").to_owned()
                }
                .into(),
            ),
        });
        let attributes =
            wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32,4=>Uint16x4];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: if bowl {
                crate::bowl::BOWL_VERTEX_BYTES
            } else {
                std::mem::size_of::<Vertex>() as u64
            },
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: if bowl { &attributes } else { &attributes[..4] },
        };
        let contact_layout = bowl.then(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("visible cheese"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            })
        });
        let sphere_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 4]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0=>Float32x4],
        };
        let make = |entry,
                    layouts: &[&wgpu::BindGroupLayout],
                    fragment: Option<&str>,
                    format: wgpu::TextureFormat,
                    count| {
            let targets = [
                Some(format.into()),
                Some(crate::bowl::temporal::MOTION_FORMAT.into()),
            ];
            let targets = if entry == "sphereShadow" {
                &targets[..0]
            } else if fragment == Some("bowl_light") {
                &targets[..]
            } else {
                &targets[..1]
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: layouts,
                        push_constant_ranges: &[],
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: entry,
                    buffers: std::slice::from_ref(if entry == "sphereShadow" {
                        &sphere_layout
                    } else {
                        &vertex_layout
                    }),
                },
                fragment: fragment.map(|entry_point| wgpu::FragmentState {
                    module: &shader,
                    entry_point,
                    targets,
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: if entry != "shadow_vertex" {
                        Default::default()
                    } else {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 2.,
                            clamp: 0.,
                        }
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count,
                    ..Default::default()
                },
                multiview: None,
            })
        };
        let pipeline = if let Some(cl) = &contact_layout {
            make(
                "movingVertex",
                &[&layout, cl],
                Some("bowl_light"),
                format,
                samples,
            )
        } else {
            make("vertex", &[&layout], Some("fragment"), format, samples)
        };
        let visibility = bowl.then(|| {
            Visibility::new(
                device,
                [width, height],
                samples,
                &uniform,
                &depth,
                make("movingVertex", &[&sl], None, format, samples),
            )
        });
        let shadow_pipeline = make("shadow_vertex", &[&sl], None, format, 1);
        let contacts = contact_layout.map(|layout| {
            let format = wgpu::TextureFormat::Rgba16Float;
            // The footprint spans millimetres. Resolve subpixel coverage
            // before filtering this lower-frequency field in the corn shader.
            let width = width.div_ceil(3);
            let height = height.div_ceil(3);
            let count = if supported.contact_msaa && quality.is_some_and(|q| q.contact_msaa) {
                4
            } else {
                1
            };
            let multisampled = (count > 1)
                .then(|| texture("coating samples", width, height, format, count, attachment));
            let geometry = texture(
                "visible cheese",
                width,
                height,
                format,
                1,
                attachment | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let depth = texture(
                "coating occluders",
                width,
                height,
                depth_format,
                count,
                attachment,
            );
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("screen-space coating"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&geometry),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            });
            ContactPass {
                pipeline: make("vertex", &[&sl], Some("contact_surface"), format, count),
                geometry,
                multisampled,
                depth,
                group,
            }
        });
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 40,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            reveal: Reveal::at(5.),
            contacts,
            visibility,
            temporal,
            pipeline,
            shadow_pipeline,
            particle_shadow: bowl
                .then(|| make("sphereShadow", &[&sl], Some("sphereDepth"), format, 1)),
            uniform,
            group,
            shadow_group,
            depth,
            multisampled,
            shadow,
            vertices,
            capacity: 40,
        }
    }
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        sim: &Simulation,
        settings: RenderSettings,
    ) {
        let RenderSettings { temperature, .. } = settings;
        let data = vertices(sim, temperature);
        let bytes = bytemuck::cast_slice(&data);
        if bytes.len() as u64 > self.capacity {
            self.vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("continuum surface vertices"),
                contents: bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
            self.capacity = bytes.len() as u64;
        } else {
            queue.write_buffer(&self.vertices, 0, bytes);
        }
        self.draw(queue, encoder, target, settings, None, data.len() as u32);
    }
    pub(crate) fn draw_indirect(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        settings: RenderSettings,
        scene: BowlDraw<'_>,
    ) {
        self.draw(queue, encoder, target, settings, Some(scene), 0);
    }
    fn draw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        settings: RenderSettings,
        indirect: Option<BowlDraw<'_>>,
        count: u32,
    ) {
        let RenderSettings { camera, aspect, .. } = settings;
        // The spare camera component carries the corn wetting strength.
        let wetting = indirect.map_or(0., |scene| scene.wetting);
        let visuals = indirect.map_or_else(Visuals::default, |scene| scene.visuals);
        let kernels = indirect.and_then(|scene| scene.kernels);
        let bulk = indirect.and_then(|scene| scene.bulk);
        let light = Mat4::orthographic_rh(-0.23, 0.23, -0.23, 0.23, 0.01, 1.5)
            * Mat4::look_at_rh(Vec3::new(-0.3, -0.2, 0.6), Vec3::ZERO, Vec3::Y);
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Uniform {
                camera: camera.matrix(aspect).to_cols_array_2d(),
                light: light.to_cols_array_2d(),
                eye: Vec4::from((camera.eye(), wetting)).to_array(),
                disabled: visuals.uniform(),
                reveal: self.reveal,
                corn: kernels.map_or([0; 4], KernelDraw::params),
            }),
        );
        if visuals.enabled(Effect::Shadows) && visuals.enabled(Effect::Lighting) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("physical shadows"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            if let Some(scene) = indirect {
                scene.geometry(&mut pass);
                if let Some(mesh) = kernels {
                    mesh.render(&mut pass, false);
                }
                if let (Some(bulk), Some(shadow)) = (bulk, &self.particle_shadow) {
                    pass.set_pipeline(shadow);
                    bulk.shadows(&mut pass);
                }
            } else {
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.draw(0..count, 0..1);
            }
        }
        if let (Some(contact), Some(scene)) = (&self.contacts, indirect)
            && wetting > 0.
        {
            // Rasterize all occluders with this camera, also on paused redraws.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visible cheese contacts"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: contact.multisampled.as_ref().unwrap_or(&contact.geometry),
                    resolve_target: contact.multisampled.as_ref().map(|_| &contact.geometry),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: if contact.multisampled.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &contact.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&contact.pipeline);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            scene.geometry(&mut pass);
            if let Some(sheet) = bulk {
                sheet.render(&mut pass);
            }
            if let Some(mesh) = kernels {
                mesh.render(&mut pass, false);
            }
        }

        let cull = if visuals.enabled(Effect::KernelCulling)
            && let (Some(test), Some(scene), Some(mesh)) = (&self.visibility, indirect, kernels)
        {
            // The camera depth and color draws use identical clip positions,
            // including the optional minimum width of thin strands.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("camera occluders"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&test.depth_pipeline);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            scene.geometry(&mut pass);
            if let Some(sheet) = bulk {
                sheet.render(&mut pass);
            }
            mesh.render(&mut pass, false);
            drop(pass);
            test.cull(encoder, mesh);
            true
        } else {
            false
        };
        let background = f64::from(self.reveal.table);
        let color = Some(wgpu::RenderPassColorAttachment {
            view: self.multisampled.as_ref().unwrap_or(target),
            resolve_target: self.multisampled.as_ref().map(|_| target),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.018 * background,
                    g: 0.025 * background,
                    b: 0.032 * background,
                    a: 1.,
                }),
                store: if self.multisampled.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        });
        // Keep each motion sample separate at thin silhouettes. The temporal
        // pass selects the sample that supplied the closest visible depth.
        let motion = self
            .temporal
            .as_ref()
            .map(|f| wgpu::RenderPassColorAttachment {
                view: &f.motion,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            });
        let attachments = [color, motion];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("physical material surfaces"),
            color_attachments: if self.temporal.is_some() {
                &attachments
            } else {
                &attachments[..1]
            },
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if cull {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.)
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        if let Some(contact) = &self.contacts {
            pass.set_bind_group(1, &contact.group, &[]);
        }
        if let Some(scene) = indirect {
            scene.geometry(&mut pass);
            if let Some(sheet) = bulk {
                sheet.render(&mut pass);
            }
            if let Some(mesh) = kernels {
                mesh.render(&mut pass, cull);
            }
        } else {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.draw(0..count, 0..1);
        }
    }
}
