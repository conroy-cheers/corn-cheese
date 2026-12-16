//! Measure completed work with bounded CPU lead. Resolve one query set
//! repeatedly in submission order, then do one readback after the run.
use anyhow::{Result, ensure};
use std::{collections::VecDeque, time::Instant};
use wgpu::{Device, Maintain, Queue};

pub struct GpuTimes {
    set: wgpu::QuerySet,
    out: wgpu::Buffer,
}

impl GpuTimes {
    const STRIDE: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;

    pub fn new(d: &Device, steps: u32) -> Result<Self> {
        let size = Self::STRIDE * u64::from(steps);
        ensure!(
            size <= d.limits().max_buffer_size,
            "too many steps for GPU timing"
        );
        Ok(Self {
            set: d.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("bowl timing"),
                ty: wgpu::QueryType::Timestamp,
                count: 4,
            }),
            out: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bowl timings"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
        })
    }

    pub fn mark(&self, e: &mut wgpu::CommandEncoder, i: u32) {
        e.write_timestamp(&self.set, i);
    }

    pub fn resolve(&self, e: &mut wgpu::CommandEncoder, tick: u32) {
        e.resolve_query_set(&self.set, 0..4, &self.out, u64::from(tick) * Self::STRIDE);
    }

    pub fn report(&self, d: &Device, q: &Queue, warmup: u32, physics_only: bool) -> Result<()> {
        let data = sim_core::read_buffer(d, q, &self.out, self.out.size())?;
        let period = f64::from(q.get_timestamp_period()) * 1e-6;
        let mut gpu = [vec![], vec![], vec![], vec![]];
        for row in data
            .as_chunks::<{ Self::STRIDE as usize }>()
            .0
            .iter()
            .skip(warmup as usize)
        {
            let stamps: [u64; 4] = std::array::from_fn(|i| {
                u64::from_ne_bytes(row[i * 8..(i + 1) * 8].try_into().unwrap())
            });
            for (idx, pair) in stamps.windows(2).enumerate() {
                let delta = pair[1]
                    .checked_sub(pair[0])
                    .ok_or_else(|| anyhow::anyhow!("invalid GPU timestamps"))?;
                gpu[idx].push(delta as f64 * period);
            }
            gpu[3].push((stamps[3] - stamps[0]) as f64 * period);
        }
        for (label, t) in ["physics", "reconstruction", "shadow + draw", "total"]
            .into_iter()
            .zip(&mut gpu)
        {
            if physics_only && label != "physics" {
                continue;
            }
            t.sort_by(f64::total_cmp);
            println!(
                "{label} GPU mean {:.3} p50 {:.3} p95 {:.3} p99 {:.3} ms",
                t.iter().sum::<f64>() / t.len() as f64,
                t[t.len() / 2],
                t[t.len() * 95 / 100],
                t[t.len() * 99 / 100]
            );
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Throughput {
    pending: VecDeque<wgpu::SubmissionIndex>,
    start: Option<Instant>,
}

impl Throughput {
    pub const WARMUP: u32 = 30;

    pub fn submitted(&mut self, d: &Device, id: wgpu::SubmissionIndex, tick: u32) {
        self.pending.push_back(id);
        if tick + 1 == Self::WARMUP {
            d.poll(Maintain::Wait);
            self.pending.clear();
            self.start = Some(Instant::now());
        } else if self.pending.len() == 4 {
            d.poll(Maintain::WaitForSubmissionIndex(
                self.pending.pop_front().unwrap(),
            ));
        }
    }

    pub fn finish(self, d: &Device, steps: u32, render_size: Option<(u32, u32)>) {
        d.poll(Maintain::Wait);
        let seconds = self.start.unwrap().elapsed().as_secs_f64();
        let samples = steps - Self::WARMUP;
        let rate = f64::from(samples) / seconds;
        let workload = match render_size {
            Some((w, h)) => format!("one frame per tick, {w}x{h} offscreen"),
            None => "physics only".to_owned(),
        };
        println!(
            "{samples} measured ticks in {seconds:.3} s ({workload}), {rate:.2} ticks/s, {:.3} ms/tick",
            1000. / rate
        );
    }
}
