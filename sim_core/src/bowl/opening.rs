//! Bake the lightweight web preview from the same meshes used for a live draw.
use super::{
    BOWL_VERTEX_BYTES, Bowl, Config, Controls, Effect, Pose, RenderSettings, screen, skillet,
    skillet_camera, spoon,
};
use crate::read_buffer;
use anyhow::{Result, ensure};
use glam::Vec3;

#[derive(Default)]
struct Mesh {
    vertices: Vec<[i16; 4]>,
    indices: Vec<u16>,
}

impl Mesh {
    // Keep just the referenced vertices, especially for the sparse pool sheet.
    fn append(&mut self, indices: &[u32], vertex: impl Fn(usize) -> (Vec3, u32)) -> Result<()> {
        // The mesh pass emits a triangle list. Weld identical packed
        // corners so the complete scene still fits 16-bit indices.
        let mut remap = std::collections::HashMap::new();
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            if a == b || b == c || c == a {
                continue; // collapsed pole triangles
            }
            let mut used = 0u32;
            for i in [a, b, c].map(|v| v as usize) {
                let (p, slot) = vertex(i);
                ensure!(
                    slot < 4 && p.abs().max_element() <= 0.25,
                    "bad opening vertex {p:?} slot {slot}"
                );
                let [x, y, z] = p.to_array().map(|x| (x * 4. * 32767.).round() as i16);
                let packed = [x, y, z, slot as i16];
                let index = *remap.entry(packed).or_insert_with(|| {
                    self.vertices.push(packed);
                    self.vertices.len() - 1
                });
                used |= 1 << slot;
                // WebGL2 reserves 0xffff for primitive restart.
                ensure!(
                    index < u16::MAX as usize,
                    "opening mesh exceeds 16-bit indices"
                );
                self.indices.push(index as u16);
            }
            ensure!(
                used.count_ones() == 3,
                "repeated wire corner on triangle {a} {b} {c}"
            );
        }
        Ok(())
    }

    fn cookware(&mut self) -> Result<()> {
        let pan = skillet::Model::build();
        let widen = |indices: &[u16]| indices.iter().copied().map(u32::from).collect::<Vec<_>>();
        self.append(&widen(&pan.indices), |i| {
            let v = pan.vertices[i];
            (v.position.into(), v.corner - 1)
        })?;
        let spoon = spoon::Model::build();
        let pose = Pose::default();
        self.append(&widen(&spoon.indices), |i| {
            let v = spoon.vertices[i];
            (
                pose.center + pose.rotation() * Vec3::from_slice(&v),
                v[3] as u32 - 1,
            )
        })
    }

    fn encode(self) -> Vec<u8> {
        // Opening camera, vertex count, snorm16x4 positions + corner slots,
        // then triangle indices. The WebGL orbit replaces only the camera.
        let mut data = Vec::new();
        for x in skillet_camera().matrix(1.).to_cols_array() {
            data.extend(x.to_le_bytes());
        }
        data.extend((self.vertices.len() as u32).to_le_bytes());
        // Delta-code each coordinate separately so HTTP compression can
        // exploit the regular rows, repeated corner IDs and index patterns.
        for lane in 0..4 {
            let mut prev = 0i16;
            for v in &self.vertices {
                data.extend(v[lane].wrapping_sub(prev).to_le_bytes());
                prev = v[lane];
            }
        }
        let mut prev = 0u16;
        for i in self.indices {
            data.extend(i.wrapping_sub(prev).to_le_bytes());
            prev = i;
        }
        data
    }
}

fn fluid_corner(i: usize) -> u32 {
    let i = i as u32;
    (i + 2 * (i / screen::SIDE)) & 3
}

pub fn opening_mesh() -> Result<Vec<u8>> {
    let mut mesh = Mesh::default();
    mesh.cookware()?;
    let (_, d, q) = pollster::block_on(crate::headless_device())?;
    let mut sim = Bowl::new(&d, Config::mobile());
    sim.set_screen_fluid(&d, &q, true);
    let mut u = Controls::default();
    u.visuals.set(Effect::Table, false);
    sim.controls(&q, u);
    let mut e = d.create_command_encoder(&Default::default());
    sim.tick(&mut e);
    sim.reconstruct(&mut e);
    let sheet = sim.screen_surface().unwrap();
    sheet.project(
        &q,
        &mut e,
        RenderSettings {
            camera: skillet_camera(),
            aspect: 1.,
            temperature: false,
        },
        sim.frame.get(),
        u,
    );
    q.submit(Some(e.finish()));

    let read = |buf: &wgpu::Buffer| read_buffer(&d, &q, buf, buf.size());
    let indices = read(&sheet.indices)?;
    let words: &[u32] = bytemuck::cast_slice(&indices);
    // Skip DrawIndexedIndirectArgs. Sort the GPU's atomic appends by cell
    // to keep adjacent triangles together in the packed buffer.
    let mut triangles = words[5..5 + words[0] as usize].as_chunks::<3>().0.to_vec();
    triangles.sort_unstable();
    ensure!(!triangles.is_empty(), "empty opening pool");
    let data = read(&sheet.vertices)?;
    let vertices: &[skillet::Vertex] = bytemuck::cast_slice(&data);
    mesh.append(triangles.as_flattened(), |i| {
        (vertices[i].position.into(), fluid_corner(i))
    })?;

    // Capture complete kernel skins, including the backs for the rotating view.
    let [first, per, sites, count] = sim.kernel_draw().unwrap().params();
    let indices = read(&sim.kernels.indices)?;
    let words: &[u32] = bytemuck::cast_slice(&indices);
    let data = read_buffer(
        &d,
        &q,
        &sim.kernels.vertices,
        u64::from(sites * count) * BOWL_VERTEX_BYTES,
    )?;
    let vertices: &[skillet::Vertex] = bytemuck::cast_slice(&data);
    mesh.append(
        &words[first as usize..(first + per * count) as usize],
        |i| {
            let v = vertices[i];
            (v.position.into(), v.corner - 1)
        },
    )?;

    // Any cheese above the sheet comes from the unindexed mesh pass.
    let args = read(&sim.args)?;
    let count = bytemuck::pod_read_unaligned::<u32>(&args[..4]);
    if count != 0 {
        let data = read_buffer(&d, &q, &sim.vertices, u64::from(count) * BOWL_VERTEX_BYTES)?;
        let vertices: &[skillet::Vertex] = bytemuck::cast_slice(&data);
        mesh.append(&(0..count).collect::<Vec<_>>(), |i| {
            (vertices[i].position.into(), fluid_corner(i))
        })?;
    }
    Ok(mesh.encode())
}

#[test]
fn indexed_cookware_has_unique_wire_corners() {
    Mesh::default().cookware().unwrap();
}

#[test]
#[ignore = "requires a GPU"]
fn reconstructed_opening_has_unique_wire_corners() {
    opening_mesh().unwrap();
}
