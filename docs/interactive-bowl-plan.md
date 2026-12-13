# A real-time bowl of corn cheese

**Proposed design, December 2026.** Build a new GPU solver inside the Rust/wgpu workspace. Use a bed of individually moving kernels, a viscous particle phase that can flow between them, and explicit, mass-bearing threads where cheese pulls thin. Keep the existing backends available for comparison until the new one earns the default.

The first deliverable is one convincing spoonful. Slide the spoon under a cluster, lift it 8–10 cm, hold for a second, tip the spoon and drag it back through the food. Kernels should roll into the spoon, leave a local furrow and tumble off. Cheese should cling, sag into narrowing threads, break, recoil and settle. The far side of the bowl should barely move. Repeat without resetting, from a second camera angle and with a different path.

## What we're optimizing for

Assume native desktop, the local RX 9070 as the first performance target, a fixed bowl, one mouse-controlled spoon, freely orbiting camera, and already melted cheese. Prioritize responsive, repeatable interaction and plausible material behavior. Keep SI units and diagnostic experiments. Predicting a particular recipe's forces, full cooking, a second utensil, and browser support are separate projects. All proposed sizes, thresholds and budgets below are starting points to test.

Before tuning, record or obtain a reference of the intended dish from the side and above with a known spoon width. Measure kernel coverage, scoop size, lift speed, string lengths at break, time to drain and how long a scrape stays open. Save a different scoop for evaluation. Until then use explicit engineering fixtures and label the preset provisional. A deep bowl of mixed corn and a baked cheese lid over corn need different initial conditions.

## Why replace the physics

I ran both release benchmarks on the current checkout with RADV, Mesa 26.2.5, RX 9070, 960 × 960. Commands below refer to the executable built by `nix develop --command cargo build --locked --release -p sim_bench`. On this host I launched it with the installed glibc 2.44 loader and matching library directory ahead of the shell libraries because the pinned shell's glibc 2.42 failed to load the host Vulkan driver.

| Arguments to sim_bench | Observed result |
| --- | --- |
| `--continuum --scene scoop --spacing 0.024 --steps 600` | Failed at 5.06569 s of 10 s, 143 retries recorded, 37.31 ms median and 159.45 ms p95 through failure. A second run with diagnostics and captures stopped at the same simulated time. |
| `--scene pan --steps 180` | Completed with 7,407 cheese particles plus 1,440 proxies for 360 kernels, 9.94 ms median and 16.62 ms p95. |

Both timings include synchronized rendering. The scenes differ. The second run shows the cost of the old workload, not that a full 3D scoop will fit. Earlier results are in [continuum](continuum.md) and [legacy validation](validation.md).

* **Scene.** [Mesh::slab](../sim_core/src/continuum/mesh.rs) makes an 8 mm layer with two elements through its depth. [Simulation::new](../sim_core/src/continuum/solver.rs) places 40 kernels at 12 mm height on top. At default detail the 24 mm horizontal spacing exceeds two kernel lengths and gives only 1.5 intervals across the 36 mm spoon. In captures at 0, 2.5 and 5 seconds the kernels scatter toward the wall and a large section of the slab tents up. This setup cannot resolve flow between kernels.
* **Failure.** At the last accepted state, stored material volume drift was about 1.3e-15 while the worst local volume error was 42.6%. Debug output shows rejected conformation updates and the finite-state/speed/height guard in [try_step](../sim_core/src/continuum/solver.rs). This identifies rejection sites, not a unique root cause. A faster version of this same algorithm would still have to solve contact and remeshing under severe distortion.
* **Legacy.** The [GPU shader](../sim_core/src/shaders/sim.wgsl) has a useful neighbor search, but a horizontal capsule cannot cradle corn. Its persistent bonds and rendered bridges do not provide independent strand mass, sag or midspan collision. Keep the grid and gather patterns, tests and profiling techniques. Replace the scale, boundary model, material rules and surface reconstruction.

Keep the continuum material lab, thermal checks, [research harness](../research/mozzarella/README.md), camera picking, controls, shadow pass, capture and benchmark infrastructure. Freeze both old physics paths. Avoid a shared mutable solver abstraction or maintaining three production apps.

## Design and alternatives

Use [position-based fluids](https://mmacklin.com/pbf_sig_preprint.pdf) for bulk compression and [XPBD](https://mmacklin.com/xpbd.pdf) for compliant contact and tension. These fit a GPU gather solver and allow gravity, collisions and material response to be iterated together. Borrow the distinction between volume and threads from [Codimensional Non-Newtonian Fluids](https://people.csail.mit.edu/boolzhu/papers/codimensional_non_newtonian.pdf). The simplified transition proposed here is experimental. None of these papers establishes performance for this scene.

A volumetric particle/grid method such as MPM is a credible alternative for severe bulk deformation. It would add grid transfers and still need a treatment for gaps and threads thinner than a cell. A connected tetrahedral mesh gives explicit surfaces but makes every stir a mesh repair problem. A particle-only solution is worth measuring as the baseline. Require visible evidence of its limitations before paying for richer sheet dynamics. Don't start with general mesh surgery, a molecular model or a graphics-only string generator.

### 1. Geometry, packing and input

* Define one `BowlProfile` as a revolved rounded cross-section, including a curved base, side, finite rim and exterior. Generate collision queries and the visible mesh from it. Allow lifting over the rim. Put a table underneath and keep spilled material in the mass ledger. Start around 140 mm inside diameter and 35 mm deep.
* Start with 300–400 kernels near the current 10 × 7.6 × 7 mm envelope. Use one pose, mass, inertia and angular velocity per kernel. Fit a small union of spheres to a rounded, slightly asymmetric kernel mesh. Test rolling and stable piles. Avoid counting overlapping proxies twice in displaced cheese volume. Vary shape, color and orientation by seed.
* Seed kernels in multiple layers, settle under gravity, then fill unoccupied space with a measured cheese volume, including a patchy cap. Settle together with the spoon outside. Save a reproducible warm start. Hold ingredient volumes fixed when changing spacing. For 150 mL of cheese, nominal cubic spacing of 3 mm gives about 5,560 parcels, 2.5 mm about 9,600 and 2 mm about 18,750. Test how much cheese can actually enter gaps at each setting.
* Start from the [parabolic spoon](../sim_core/src/continuum/contact.rs). Give it a rounded lip, two-sided shell, neck and handle, with matching visible and collision surfaces. Drive translation, pitch and yaw through a force/torque-limited motor. Include tool angular velocity in surface speed. Sweep the previous to proposed pose, including rim rotation, and resolve the earliest crossing. A trapped kernel must deflect the tool or roll out. Never teleport it through the floor.
* Keep left drag on the current height plane, wheel height, Shift-wheel pitch, right drag orbit and reset/pause. Add yaw, extend pitch past 90° for pouring, and add a side-view preset. Show target versus actual pose when blocked. Record timestamped target poses and replay at physics time. Release holds the target. Camera motion must leave physical state unchanged.

### 2. One coupled GPU step

Store hot state in separate GPU buffers for parcels, bodies, contacts, material links and threads, with stable IDs independent of sorting. Keep inputs small and render directly from GPU state. Use a tiny scalar Rust implementation for isolated tests of each rule.

1. Start with three fixed substeps per 60 Hz tick. Interpolate the tool target, predict motion, and build a count/scan/scatter grid of active parcels, rigid proxies and strand segments. Size cells from support distance and cover the full lift. Check overflow and out-of-domain counts. Rebuild when corrections invalidate the neighbor margin.
2. Generate contact pairs once per valid neighborhood. Solve signed gap, friction and rigid rotation with effective inverse mass. Emit equal and opposite contributions at the contact point, then reduce per body including torque. Use indexed gathers or segmented reductions to avoid racing float writes. Include spoon and bowl reactions in diagnostics.
3. Interleave contact with one-sided density constraints and tensile constraints. Use boundary-volume samples for displaced fluid, normalized on flat-wall and single-kernel tests. Recheck contact after density corrections. Compare two to five iterations at equal frame cost. Measure density separately in the interior, at walls and at free surfaces.
4. Reconstruct velocities, solve dissipative viscosity using relative velocities, and apply bounded tangential drag at wet surfaces. Update material history once per physical substep, never per iteration. Keep static friction, viscosity, cohesion and adhesion independently switchable.
5. Commit topology changes in a separate pass. Validate counts, local residuals, momentum and invalid values. Publish previous/current render state. A failed step should retain the last valid state and report the offending pass, ID, seed and input trace. No silent clipping, dropped contacts or discarded mass.

### 3. What makes it cheese

**Bulk.** First tune nonelastic cheese against slump, squeeze, scrape and channel closure. Add short-range cohesion for free surfaces. Establish that there is no permanent tensile stiffness in a rested pool. Avoid using very high viscosity to simulate elasticity.

**Memory.** Start with a sparse, approximately direction-balanced graph of temporary tensile links between parcels already in sustained material contact. Give each link a reference length, represented area, relaxation history and damage. Share each parcel's area budget across links so denser sampling does not automatically stiffen it. Solve extension only. For a single Maxwell-like mode, decay excess length by `exp(-dt/tau)` at fixed separation by moving its relaxed length toward current length. Scale axial stiffness by `E A / L0` and XPBD compliance by inverse stiffness, with the timestep factor applied once in the solver. Verify macroscopic response in extension, shear, hold and reversal. Avoid resting pre-tension, repeated link creation across a crack and persistent shear locking after stirring.

This is a coarse approximation. Check the resulting relaxation curve against [the material lab](../sim_core/src/continuum/material.rs), including its four-mode preset. Do not copy tensor moduli directly into link constants. If a single mode cannot match short recoil and slow creep, compare positive parallel modes. If directional bias or link churn dominates, test [particle conformation constraints](https://robotica.uv.es/~ignacio/papers/SA17/SA2017_BGAO.pdf) in the same fixtures before extending the graph. The [research follow-up](mozzarella-research-followup.md) leaves nonlinear calibration open.

**Wetting.** Use short-range attraction and contact-age-dependent shear resistance at a real contact patch. Track an anchor in body-local coordinates, allow slip, and release on excessive gap or separation work. Tune spoon, kernel and ceramic separately. A dry spoon must still carry loose kernels. A wet inverted spoon should drain, leaving a little coating. No selection by mouse radius.

**Threads are the main research risk.** Prove them first with two prescribed separating grips, then a spoonful. Use the following minimal state machine.

1. Detect a narrow chain of previously connected, stretching parcels with falling transverse support and two supported ends. Require persistence and hysteresis. Reject broad sheets, ambiguous branches and unrelated surfaces passing close together. Never connect spoon to bowl just because the spoon is rising.
2. Convert the interior chain to axial segments with movable nodes. Assign its existing volume exactly once, removing those parcels from bulk density and drawing. Leave end patches in the bulk and distribute endpoint forces by normalized local weights. Transfer mass, momentum, heat and tensile memory. Disable replaced bulk links. Reject a conversion that injects unexplained energy or exceeds the pool.
3. For each segment use `A = V / length` and `radius = sqrt(A / pi)` above a minimum length. Gravity, damping, axial tension and segment contacts produce sag and wrapping. Split overstretched segments by dividing their volume and history consistently. Merge short ones before the radius becomes singular. Explicitly test sliding over a spoon lip and landing on corn.
4. Accumulate damage in a thinning neck under tensile load. Break at a local failure criterion, preserve both free ends and let stored tension recoil. Test multiple pull rates and holds. Return slack or deposited material to parcels after sustained contact, with a droplet fallback for isolated ends. Account for every transfer and block immediate re-welding.
5. Start with a preallocated pool and deterministic conflict resolution by ID. If full, keep the original material active, record the missed transition and fail the capacity test. If automatic extraction fails, isolate detection from mechanics using manually seeded strands in fixtures only. Do not ship scripted pulls.

Leave broad ribbons as bulk while resolved. Add a separate sheet representation only if repeated lifted sheets vanish or turn into ropes in reference comparisons. That decision should follow a working mixed bowl.

### 4. Rendering, cooling and runtime

* Begin with diagnostic spheres, contact normals, strand tubes and colored material IDs. Then reconstruct bulk in world space from a compact anisotropic density field in active tiles. Generate a surface on the GPU with counted triangles and indirect drawing. Exclude solids, keep disconnected surfaces separate across thin gaps, and render thread tubes with overlapping root collars restricted to their attached patch. Check the silhouette against raw particles from overhead, side and under the spoon. No smoothing across a rupture.
* Use the existing shadow pass, warm translucent edges, glossy highlights, contact occlusion and irregular kernel meshes. Add a thin visual wet layer only where contact history supports it. Show breakage and spills from any angle. Interpolate surviving IDs only, invalidating history at reset, conversion and rupture.
* Hold the first preset at 70 °C. Then port heat capacities and exchanges from [thermal.rs](../sim_core/src/continuum/thermal.rs) to a slower conservative pass with positive conductances. Carry temperature through splits and return. Vary relaxation, viscosity and wetting independently with temperature. Keep hold and accelerated thermal time. Verify heat balance and temperature bounds before tuning cooling visuals.
* Start with 9 ms physics, 5 ms reconstruction and rendering, and 2.67 ms headroom per 60 Hz tick. Profile full-capacity contact and reconstruction early. Keep GPU readback asynchronous except explicit benchmark waits. Cap catch-up, expose discarded wall time and simulated seconds per wall second, and avoid increasing the timestep under load. Reduce visual resolution before changing physics. If physics exceeds budget, profile grid rebuilds, neighbor scans and reductions before lowering particle count. Revalidate every quality preset.

## Delivery order and stop conditions

Add an opt-in `--bowl` path to both binaries. Put scene definitions, replay and mechanics in `sim_core/src/bowl/`, compute passes under it in WGSL, the input adapter in `sim_app` and measurements in `sim_bench`. Use the same step and renderer in both. Each row should yield a runnable example.

| Milestone | What to build | Evidence required to proceed |
| --- | --- | --- |
| 0. Common fixtures | Seeded warm start format, pose trace, event log, per-pass timings and capture views. Preserve the old scoop as a regression trace in its original dimensions. | Repeatable metrics, a failing baseline and a 10 s lift/hold/pour trace scaled for the new bowl. Test empty spoon and no-motion controls. |
| 1. Dry corn | Bowl, spoon, rigid pile and motor. | Scoop several kernels, retain them when level, release on tilt. Scrape against the rim and reverse fast without tunnelling, jitter or launches. |
| 2. Hot mixture | Particle fill, density, viscosity, two-way coupling, wetting and simple surface. | Local furrow, partial closure, coating and a carried cluster. A push moves neighboring kernels more than distant ones. Profile 3 and 2.5 mm at full fill. |
| 3. Pull experiment | Extension/hold/release, one thread, then automatic conversion in mixed scoops. | A connected neck thins, sags, breaks and retracts. Broken ends remain separate across empty space. Run 100 conversion/return cycles with no mass leak or growing pool usage. |
| 4. Complete bowl | World-space surface, camera, thermal pass, controls, reset and replay. | Compare overhead and oblique captures, hot versus cooled repeats, spill, stir, reversal, repeated scoop and redeposit. Review real hands-on input. |
| 5. Promote | Allocation limits, performance presets, docs, smoke and regression suites. | Pass the gates below, then change app and bench defaults together. Retain reference fixtures. Remove old implementations only as a separate decision. |

### Proposed acceptance gates

* **Interaction.** In a standardized loaded path across ten seeds, at least eight carry three or more kernels plus cheese 80 mm above the initial surface for one second, then release at least half the carried kernels within two seconds of tipping past vertical. Measure in the moving spoon frame, checking actual support and material connectivity. Count failures including empty scoops. Compare against empty, dry and adhesion-disabled controls. Track displaced volume, remote motion, strand lifetime and release fraction. Tune ranges against the reference before freezing them.
* **Integrity.** No NaNs, resets, unreported overflows, solid crossings or lost ingredients during ten minutes of varied input. Include spilled material. Start with relative mass drift below 0.01%, p99 solid penetration below 10% of parcel spacing and p95 interior compression below 5%. Record worst values over time and independently voxelize selected frames for excluded volume and voids. Test isolated contact momentum and energy decay in unforced relaxation.
* **Sensitivity.** Run matched volumes and trajectories at two spacings and two substep counts. Compare distributions of payload, neck area, break extension, recoil and furrow closure. Investigate shifts above 20% in median outcomes or changes of behavior class. Include a held-out path, fast reversals and slow holds. Visual inspection and numerical checks both matter.
* **Real time.** After warm-up, measure 960 × 960 synchronized p50/p95/p99 for stir, dense scrape and repeated scoop separately. Target p95 ≤ 16.67 ms on the reference desktop and at least 0.99 simulated seconds per wall second in the live app. Record input-to-visible-motion latency, queue depth, memory high water and rendering cost separately. Report other devices and resolutions independently.

**First implementation decision.** Build milestones 0–1 and a small two-grip strand experiment before investing in final shading or temperature dependence. If the spoon cannot physically carry dry corn, adhesion will conceal that defect. If a thread cannot survive a hold and release cleanly, changing the bulk material preset will not settle the representation question.
