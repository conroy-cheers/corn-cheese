# Legacy GPU validation — 2026-09-05

These results apply to the legacy backend. See [continuum.md](continuum.md) for the new implementation and its separate validation boundary.

The corrected solver uses consistent XPBD multiplier/position relaxation, hashed bond ownership, consecutive-contact maturation, birth-length-based rupture, rigid effective contact mass, and additional contact polishing. The controlled tensile fixture measures thinning and connectivity independently of the renderer.

## Environment and timing

AMD Radeon RX 9070, Vulkan / RADV GFX1201, Mesa 26.2.1; Rust release build with `wgpu` 0.19.4. Output is 960×960, with cheese reconstruction at 480×480. Each 60 Hz tick uses three substeps and five position iterations, plus two contact-polishing iterations where corn is present.

The current benchmark covers 180 ticks per scenario. Timing includes submission, simulation, rendering, and a GPU completion wait. Initialization, diagnostic readbacks, and captures are excluded. These are synchronized frame latencies, not isolated shader timings.

| Scene | Median | 95th percentile |
| --- | ---: | ---: |
| Pan, circular stirring | 9.44 ms | 16.40 ms |
| Clamped cheese pull/lift | 6.87 ms | 7.50 ms |
| Dense kernel pile, stirring | 10.67 ms | 11.83 ms |
| Channel scrape, then release | 7.99 ms | 8.44 ms |
| Controlled tensile specimen | 6.74 ms | 7.20 ms |

All five runs passed finite-state and containment checks. These measurements supersede the earlier four-scene timing snapshot. The added work costs frame time; pan p95 is close to the 16.67 ms budget on this desktop GPU. No integrated-GPU, mobile, or browser performance claim is established.

## Residuals and material diagnostics

Compression is positive density error relative to the solver target. It uses the solver's approximate solid boundary-volume model, so it is not an independent measurement of physical volume conservation. Contact penetration is normalized by particle spacing; percentiles include overlapping pairs only.

| 180-tick final-state metric | Before corrections | Current |
| --- | ---: | ---: |
| Pile compression p95 | 0.288% | 0.522% |
| Pile contact penetration p95 | 3.79% of spacing | 2.56% of spacing |
| Pile maximum contact penetration | 39.80% of spacing | 29.35% of spacing |
| Pan compression p95 | 0.427% | 0.584% |
| Pan maximum contact penetration | 10.70% of spacing | 15.23% of spacing |

The pile contact tail improved, but errors did not improve uniformly. Trajectories changed, and these are final-state samples rather than worst-over-time bounds. Current maximum density errors are about 15% in both pan and pile, despite sub-1% p95 errors. Maximum spoon penetration is 0.00089 in pan and 0.00073 in pile, in simulation length units.

The dog-bone tensile test remains connected while its central neck thins, then ruptures. With three and six substeps, rupture occurred at 2.20 and 2.00 seconds respectively; the minimum connected neck-area estimates were 7.5% and 12.5% of their initial values. This is a qualitative consistency check, not timestep convergence or experimental calibration. Snapback is allowed; tests bound bulk kinetic activity and height rather than forbidding all high individual velocities.

The neck estimate is particle volume per gauge-bin width. Reported grip reaction includes bond forces only, with normalized simulation mass; it is not a calibrated force in newtons. See [the physical interpretation](mozzarella-physics.md).

## Checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
cargo test -p sim_core --release -- --ignored --test-threads=1
cargo run -p sim_bench --release -- --steps 180
cargo run -p sim_bench --release -- --scene tensile --steps 210 --capture /tmp/tensile --sequence
cargo run -p sim_app --release -- --smoke-frames 12
```

The ordinary test checks deterministic scene initialization. Six opt-in GPU regressions cover an analytic isolated XPBD constraint, contact/compression and rigid geometry, persistent bonds, consecutive-contact maturation, directional bias, spoon lifting/release, and tensile necking/rupture at two substep counts. Captured tensile sequences were visually inspected. The native smoke test exercises rendering, window resizing, and switching to the tensile fixture.

## Remaining boundaries

- No calibrated temperature, moisture, fat-phase, or strain-hardening model.
- Density regularization, finite iterations, velocity limiting, and approximate boundary volumes remain numerical compromises.
- Corn has four collision proxies per body; residual interpenetration remains, and rendered geometry is more detailed.
- Narrow rendered bridges follow existing bonds; no independent adaptive strand mass or physical strand chains.
- Screen-space reconstruction can show particle-scale artifacts. Scattering and contact shadows are approximate.
- Numerical success does not establish predictive mozzarella rheology or 60 fps across commodity devices.
