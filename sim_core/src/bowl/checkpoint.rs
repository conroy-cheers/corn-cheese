//! Versioned GPU snapshots for repeated benchmark runs with the same initial bed.
//! Only persistent state is saved. The grid, contact workspace and render data
//! are rebuilt from the saved particles. Never load a partial snapshot.
use super::*;
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

impl Bowl {
    /// Mirror an accepted tick into a separate render reference. Reconstruct
    /// separately so neither view overwrites the other's cached motion.
    pub fn mirror_for_render(&self, e: &mut wgpu::CommandEncoder, source: &Self) {
        assert_eq!(self.header(), source.header());
        for (a, b) in source.persistent().into_iter().zip(self.persistent()) {
            e.copy_buffer_to_buffer(a, 0, b, 0, a.size());
        }
        self.frame.set(source.frame.get());
    }

    fn persistent(&self) -> [&Buffer; 5] {
        [
            &self.particles,
            &self.links,
            &self.threads,
            &self.motor,
            &self.coating,
        ]
    }
    fn header(&self) -> [u32; 12] {
        let c = self.config;
        [
            u32::from_le_bytes(*b"BOWL"),
            5, // directional wetness plus the optional mesh comparison history
            c.seed,
            c.spacing.to_bits(),
            c.kernels,
            c.dry as u32,
            c.tensile as u32,
            c.iterations,
            c.substeps,
            self.len,
            self.cheese,
            if c.hz == 60 { 0 } else { c.hz }, // zero in earlier 60 Hz snapshots
        ]
    }
    pub fn save_start(&self, d: &Device, q: &Queue, path: &Path) -> Result<()> {
        let mut blocks = vec![];
        for b in self.persistent() {
            blocks.push(crate::read_buffer(d, q, b, b.size())?);
        }
        self.validate_blocks(&blocks)?;
        let mut file = File::create_new(path)?;
        file.write_all(bytemuck::cast_slice(&self.header()))?;
        for block in blocks {
            file.write_all(&block)?;
        }
        Ok(())
    }
    pub fn load_start(&self, q: &Queue, path: &Path) -> Result<()> {
        let mut file = File::open(path)?;
        let mut header = [0u32; 12];
        file.read_exact(bytemuck::cast_slice_mut(&mut header))?;
        let mut expected = self.header();
        let legacy = header[1] == 4;
        if legacy {
            expected[1] = 4;
        }
        ensure!(
            header == expected,
            "checkpoint version or configuration does not match this bowl"
        );
        let mut blocks = vec![];
        let buffers = self.persistent();
        for (index, b) in buffers.iter().enumerate() {
            let old_film = legacy && index == buffers.len() - 1;
            let kernels = (self.len - self.cheese) as usize / 2;
            let size = if old_film {
                (kernels * FILM_SITES as usize * 4).max(256)
            } else {
                b.size() as usize
            };
            let mut bytes = vec![0; size];
            file.read_exact(&mut bytes)?;
            if old_film && kernels > 0 {
                bytes = upgrade_film(&bytes);
            }
            blocks.push(bytes);
        }
        ensure!(file.read(&mut [0])? == 0, "trailing checkpoint data");
        self.validate_blocks(&blocks)?;
        // A frame-timed replay needs the saved time and substep origin,
        // while its render history starts fresh.
        let motor: [f32; 32] = bytemuck::pod_read_unaligned(&blocks[3]);
        let mut frame = temporal::Frame::new(self.config);
        frame.elapsed = std::time::Duration::try_from_secs_f32(motor[20])?;
        frame.steps = motor[21] as u64;
        self.frame.set(frame);
        self.mesh_tick.set(None);
        self.spoon.clear_film(q);
        // The high-rate solver may reuse its neighbor list across ticks.
        q.write_buffer(&self.candidates, 0, &1u32.to_ne_bytes());
        for (b, data) in self.persistent().into_iter().zip(blocks) {
            q.write_buffer(b, 0, &data);
        }
        Ok(())
    }
    fn validate_blocks(&self, blocks: &[Vec<u8>]) -> Result<()> {
        let [particles, links, threads, motor, coating] = blocks else {
            anyhow::bail!("missing checkpoint blocks")
        };
        let words = |bytes: &[u8]| {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|w| u32::from_ne_bytes(*w))
                .collect::<Vec<_>>()
        };
        let m = words(motor);
        ensure!(
            m[27] == 0
                && m[..24]
                    .iter()
                    .chain(&m[28..])
                    .all(|x| f32::from_bits(*x).is_finite()),
            "invalid motor state"
        );
        for b in [particles, threads] {
            ensure!(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|s| f32::from_ne_bytes(*s).is_finite()),
                "nonfinite checkpoint data"
            );
        }
        ensure!(
            coating
                .as_chunks::<4>()
                .0
                .iter()
                .all(|s| (0.0..=1.0).contains(&f32::from_ne_bytes(*s))),
            "invalid kernel coating"
        );
        let mut owners = vec![false; self.cheese as usize];
        let mut count = 0;
        for (k, l) in words(links)
            .as_chunks::<12>()
            .0
            .iter()
            .take(self.cheese as usize * 3)
            .enumerate()
        {
            if l[0] == 0 {
                continue;
            }
            let i = k / 3;
            let j = (l[0] - 1) as usize;
            ensure!(
                j != i && j < owners.len() && l[2..].iter().all(|x| f32::from_bits(*x).is_finite()),
                "invalid edge {k}"
            );
            if f32::from_bits(l[6]) != 0. {
                ensure!(!owners[i] && !owners[j], "duplicate thread endpoint");
                owners[i] = true;
                owners[j] = true;
                count += 1;
            }
        }
        ensure!(
            m[24].checked_sub(m[26]) == Some(count),
            "inconsistent strand count"
        );
        Ok(())
    }
}

// Preserve the exact v4 mesh and sample its poles and equator along the
// same six material axes used by wetKernel. No camera or redraw required.
fn upgrade_film(old: &[u8]) -> Vec<u8> {
    let equator = 1 + (RINGS / 2 - 1) * SECTORS;
    let axes = [
        0,
        FILM_SITES - 1,
        equator,
        equator + SECTORS / 2,
        equator + SECTORS / 4,
        equator + 3 * SECTORS / 4,
    ];
    let mut out = Vec::new();
    for film in old.as_chunks::<{ FILM_SITES as usize * 4 }>().0 {
        for i in axes {
            let start = i as usize * 4;
            out.extend_from_slice(&film[start..start + 4]);
        }
        out.extend_from_slice(film);
        out.extend_from_slice(&1f32.to_ne_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v4_migration_preserves_mesh_and_samples_each_material_axis() {
        let mut old = vec![0f32; 2 * FILM_SITES as usize];
        let mesh = &mut old[FILM_SITES as usize..];
        for (i, v) in [0, 313, 145, 157, 151, 163].into_iter().zip(1..=6) {
            mesh[i] = v as f32 / 8.;
        }
        let bytes = upgrade_film(bytemuck::cast_slice(&old));
        let new: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_ne_bytes(*b))
            .collect();
        assert_eq!(new.len(), 2 * FILM_STRIDE as usize);
        let f = &new[FILM_STRIDE as usize..];
        assert_eq!(&f[..6], &[0.125, 0.25, 0.375, 0.5, 0.625, 0.75]);
        assert_eq!(&f[6..f.len() - 1], &old[FILM_SITES as usize..]);
        assert_eq!(f[f.len() - 1], 1.);
    }
}
