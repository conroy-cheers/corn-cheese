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
            0,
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
        self.frame.set(temporal::Frame::new());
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
                .chunks_exact(4)
                .map(|w| u32::from_ne_bytes(w.try_into().unwrap()))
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
                b.chunks_exact(4)
                    .all(|s| f32::from_ne_bytes(s.try_into().unwrap()).is_finite()),
                "nonfinite checkpoint data"
            );
        }
        ensure!(
            coating
                .chunks_exact(4)
                .all(|s| (0.0..=1.0).contains(&f32::from_ne_bytes(s.try_into().unwrap()))),
            "invalid kernel coating"
        );
        let mut owners = vec![false; self.cheese as usize];
        let mut count = 0;
        for (k, l) in words(links)
            .chunks_exact(12)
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
    for film in old.chunks_exact(FILM_SITES as usize * 4) {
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
            .chunks_exact(4)
            .map(|b| f32::from_ne_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(new.len(), 2 * FILM_STRIDE as usize);
        let f = &new[FILM_STRIDE as usize..];
        assert_eq!(&f[..6], &[0.125, 0.25, 0.375, 0.5, 0.625, 0.75]);
        assert_eq!(&f[6..f.len() - 1], &old[FILM_SITES as usize..]);
        assert_eq!(f[f.len() - 1], 1.);
    }
}
