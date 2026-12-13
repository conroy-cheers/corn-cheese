# Interactive GPU bowl

This is the opt-in implementation of the [interactive bowl plan](interactive-bowl-plan.md). Try the scripted scoop first, then take control and try to change the amount carried by varying entry depth and pitch. The goal is plausible, repeatable interaction. The numerics are approximate and the preset has no experimental calibration.

## Running the desktop app

```sh
nix develop
cargo run --locked --release -p sim_app -- --bowl
```

On NixOS a newer host graphics driver can fail to load in the pinned shell. If `VK_LOADER_DEBUG=error` reports a missing glibc symbol version, set the following variable inside the development shell and repeat the Cargo command. This selects the host loader for the executable, keeps the shell's Vulkan and window libraries, and does not change the system.

```sh
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=./scripts/host-glibc
```

### Try a scoop

1. Press **D** to dip at the current position. As the spoon settles, left-drag from the near edge toward the center.
2. Press **L** to level and lift, then **P** to pour. The presets change height and pitch at 60 Hz. Steering stays live. How much food comes up depends on the approach, packing and resistance.
3. For manual control, **Shift-drag** up or down to lift or lower and left or right to change pitch. The wheel adjusts height and Shift-wheel adjusts pitch. The **Spoon** sliders also let you change yaw. The display shows actual and requested height. A trapped kernel can keep the spoon above the requested height.
4. **Right-drag** orbits. Choose Top, Side or Oblique to reset the angle. H hides or restores the controls. The default framing adjusts to narrow windows.

**Replay scoop** resets and plays the ten-second loop. Drag, scroll, use a spoon control or select **Take control** to steer from the current pose. Space pauses and R resets. Changing spacing or switching to dry corn rebuilds the scene. Start at 3 mm.

**Replay cheese pull** resets and plays a slower twelve-second loop with a closer camera. Watch the cheese peel over the rim, then pause around 5.5 s and orbit under the spoon. Only the motor target follows the replay. The solver decides which kernels come up, which threads form and when each one breaks.

**Ingredients** controls viscosity, wetting, cohesion, elasticity and cooling. A cooling setting of zero holds temperature and 20 advances thermal time twenty times faster than the mechanical clock. **Diagnostics** contains the particle and temperature views, timing, strand counters and **Save input trace**. The longest strand readout measures the distance between intact endpoints. It excludes broken ends.

Traces contain the first 36,000 target poses since reset, excluding camera movement, material sliders and machine timing. Use the same starting configuration for replay. GPU summation order can change individual trajectories.

## Inspecting the cheese

Select **Replay scoop**, set **Zoom** near 4 and pause with Space as the spoon clears the surface. Right-drag to inspect the sides. **Diagnostics → Coating** defaults to **Hybrid**. The shader rounds the edges of visible cheese contacts and adds a glossy film to the corn. A small wetness record on each kernel keeps the glaze on the same side as the kernel rolls out of the pool.

Select **Mesh** for the original displaced coating. When switching from Hybrid, the mesh starts from the kernel's current directional wetness. For an independent comparison from the beginning of the replay, use the benchmark below. Turn off **Show cheese coating** to hide the film on the corn, the meniscus where corn meets the pool and the wet patches under the spoon together. Switching views while paused leaves the recorded wetness and pose intact. Particle and temperature views hide the effects.

**Ingredients → Wetting** changes the actual contact forces, pickup rate and meniscus. Setting it to zero clears the film on the next accepted tick. Use the diagnostic switch for a reversible comparison. A fresh bowl starts with clean kernels. The first few ticks deposit cheese wherever the skin is immersed.

**Diagnostics → Temporal filtering** is on by default. Toggle it during a replay to compare shimmer along kernel edges and highlights on the cheese. It works with either coating mode. **Strand motion vectors** and **Fluid motion vectors** are both on by default. During **Replay cheese pull**, watch the cheese slide off the spoon around 9 s. Toggle **Fluid motion vectors** to compare the pour while keeping strand tracking on. Disable both motion switches to keep camera tracking alone. Particle and temperature views bypass the filter.

Watch the first second of the pour at 6 s in **Replay scoop**. **Viscosity** controls how strongly the cheese resists stretching, sliding over wet corn and slipping off the spoon. **Cohesion** controls how strongly nearby parcels pull together. **Elasticity** changes the restoring force in stretched links.

### Reference footage

I used [Seonkyoung Longest’s Korean Corn Cheese](https://seonkyounglongest.com/korean-corn-cheese/) as the primary reference. In the [first spoon lift at 2:01–2:06.5](https://cdn.jwplayer.com/videos/qIxVjmYd-720.mp4#t=121,126.5), a lightly browned layer peels up over the lip. The openings widen into irregular gaps between ribbons and fine threads. Several remain attached as the spoon lowers slightly and pauses. The [second scoop at 2:19–2:24.5](https://cdn.jwplayer.com/videos/qIxVjmYd-720.mp4#t=139,144.5) exposes more corn and pulls a smaller patch. [The final lift in Have a Nice Meal’s short](https://www.youtube.com/watch?v=WwQbyaXkPTo&t=57s) shows a kernel caught in a stretch of cheese. The simulation can wet a kernel at a strand contact, but the filament mesh cannot suspend a kernel on its own.

The [pull trace](../sim_core/src/bowl/scene.rs) uses twelve manual observations of the junction between handle and spoon, sampled every half second in a 320 × 180 view. The observed interval maps to 3.05–8.55 s in the replay. Its 74-pixel rise becomes a 59.2 mm lift with a small horizontal drift, followed by a 14.4 mm dip and partial recovery. Cubic interpolation fills in motor targets at 60 Hz. Scale, depth and pitch are estimates from one camera. The approach and final pour are synthetic. No video files are needed at runtime.

To capture the same view, run the following in the development shell. The low pull uses its own framing and duration. Use the original scoop for the 100 mm payload test.

```sh
cargo run --release -p sim_bench -- --bowl --scene pull --profile --check-contacts --csv /tmp/hold.csv --sequence --capture-every 2 --capture /tmp/hold
```

### Coating comparison

For a comparison at tick 210 of the scoop, run the following from the development shell.

```sh
cargo run --release -p sim_bench -- --bowl --settle 60 --steps 211 --zoom 4 --compare-coating --capture /tmp/corn
```

The benchmark tracks both coating histories from the first settling tick. It saves three views of the same accepted tick.

| File | Coating |
| --- | --- |
| `/tmp/corn-scoop-0210.ppm` | Hybrid |
| `/tmp/corn-mesh-scoop-0210.ppm` | Original mesh |
| `/tmp/corn-bare-scoop-0210.ppm` | Coating hidden |

The extra draws run outside the measured frame. Updating both histories adds work during simulation. This comparison disables temporal filtering for all three views so each shows only its own coating. Omit `--compare-coating` to time the default path alone, or use `--mesh-coating` to run the original mesh renderer. Add `--sequence` for captures throughout the motion. The separate `--no-wetting` option changes the simulated trajectory, including during settling.

### Checking flicker

Use `--compare-temporal` for matched filtered and unfiltered frames. Each pair shares the same tick, camera and reconstructed mesh. For example, compare `/tmp/steady-rest-0050.ppm` and `/tmp/steady-raw-rest-0050.ppm`. The second draw runs outside the timed frame. Use `--no-temporal` for a standalone unfiltered run.

```sh
cargo run --release -p sim_bench -- --bowl --scene rest --settle 240 --steps 180 --zoom 3.75 --compare-temporal --sequence --capture-every 1 --capture /tmp/steady
```

For each RGB channel, take the absolute difference between the middle frame and the average of its two neighbors. Average that over pixels, channels and consecutive triples of uncompressed 8-bit frames. In one 960 × 960 run, frames 12 through 179 of the settled bowl measured 0.178 unfiltered and 0.118 filtered, a 34% reduction. In a `pull` run at the same zoom without settling, frames 311 through 365 measured 0.419 and 0.288 in the area beside the spoon (columns 10–299, rows 490–789), a 31% reduction. This measure also responds to real motion. Inspect the spoon lip and strand breaks in motion for trails.

### Comparing motion vectors

`--compare-fluid-motion` renders the pour twice per tick. The reference keeps strand tracking enabled. Both views use the same camera, lighting, food and mesh, with independent temporal histories. Only the first draw is timed. This angle in radians looks into the spoon as it tips.

```sh
cargo run --release -p sim_bench -- --bowl --scene pull --steps 610 --camera-yaw 2.35 --zoom 4.25 --compare-fluid-motion --sequence --capture-every 1 --capture /tmp/pour
```

Compare `/tmp/pour-pull-0540.ppm` with `/tmp/pour-no-fluid-pull-0540.ppm`. Only the reference disables fluid tracking. For a lighter capture, increase `--capture-every`. Both histories still advance on every rendered tick.

In a 960 × 960 diagnostic capture, the mean absolute RGB change along moving fluid fell from 5.39 to 3.69 levels out of 255. That is a 31.5% reduction for this pour. The check used temporary motion and coverage outputs from frames 520–565, columns 360–899 and rows 45–759. It compared each pixel with its bilinearly sampled previous position in both sequences. It required fully covered liquid moving more than one pixel, representable motion and over 98% fluid coverage at the previous position. This measures temporal consistency along the estimated flow. It also responds to true lighting and shape changes.

The settled bowl check above measured 0.126 levels with strand tracking alone and 0.121 with both motion switches on, using frames 10–99 of a separate 100-frame run after 240 settling ticks. Neither comparison changes the simulation.

Use `--compare-motion` to compare all enabled motion against camera tracking alone. Add `--no-fluid-motion` to isolate strand tracking during a lift.

```sh
cargo run --release -p sim_bench -- --bowl --scene pull --steps 360 --zoom 3.75 --no-fluid-motion --compare-motion --sequence --capture-every 1 --capture /tmp/lift
```

Compare `/tmp/lift-pull-0300.ppm` with `/tmp/lift-camera-pull-0300.ppm`. For a separate camera-only run use `--no-strand-motion --no-fluid-motion`.

In a diagnostic capture at 960 × 960, frames 240–329 gave the following results. The two measurements use different regions and methods. Both include real changes in lighting and shape.

| Region | Measurement in 8-bit RGB levels | Before | After |
| --- | --- | ---: | ---: |
| Moving strand interiors | Mean absolute change from the same surface point one frame earlier | 1.65 with camera tracking | 0.91 with strand tracking |
| Top of the spoon | Mean absolute difference from the average of the adjacent frames, following the spoon | 3.94 with a fixed grid | 0.79 with a moving upper grid |

The strand check used a temporary motion and ID capture. It sampled columns 250–849 and rows 300–669, followed points moving at least one pixel, and required full strand coverage and at least 98% matching bilinear weight at the previous location. The spoon check used a separate redraw of the same ticks with the old grid. It kept camera tracking in both views and sampled a 253 × 84 patch starting 134 pixels left and 194 pixels above the projected spoon center. Turning off shadow sampling in an earlier diagnostic left the fluctuation on the spoon essentially unchanged.

## Experiments

Within the same shell, use the following commands. `--steps` counts 60 Hz ticks. It defaults to the file length for a recorded replay, 720 for `pull` and 600 for other scenes. Set the desired output prefix under an existing directory.

```sh
cargo run --release -p sim_bench -- --bowl --scene scoop --steps 600 --accept --check-contacts --profile --csv /tmp/scoop.csv --sequence --capture /tmp/lift
cargo run --release -p sim_bench -- --bowl --scene dry --accept --side
cargo run --release -p sim_bench -- --bowl --scene tensile --steps 390 --csv /tmp/thread.csv
cargo run --release -p sim_bench -- --bowl --scene cooling --temperature
cargo run --release -p sim_bench -- --bowl --scene soak --steps 2400 --physics-only --check-residuals
cargo run --release -p sim_bench -- --bowl --scene soak --steps 36000 --physics-only --audit
cargo run --release -p sim_bench -- --bowl --scene rest --settle 90 --save-start /tmp/bed.bowl --steps 1
cargo run --release -p sim_bench -- --bowl --load-start /tmp/bed.bowl --scene alternate
cargo run --release -p sim_bench -- --bowl --replay bowl-EXAMPLE.csv
cargo run --release -p sim_app -- --bowl --smoke-frames 120
cargo test --workspace --release
cargo test --release -p sim_core bowl -- --ignored --test-threads=1
scripts/check-bowl
```

* Scenarios also include `empty`, `stir` and `scrape`. Soak alternates scoop, stir, offset scoop and rapid scrape every ten seconds. Tensile imposes a displacement on two rows of parcels and observes the center link. Each 6.5 s cycle opens, holds and closes the grips. It is a numerical fixture.
* Use `--seed`, `--spacing` (metres), `--kernels`, `--substeps` and `--iterations` to vary resolution and cost. `--no-wetting`, `--no-links` and `--dry` isolate interactions. Use `--overhead`, `--side` or `--orbit` to change the view. Set `--camera-yaw` in radians for a fixed view, and `--zoom` between 0.8 and 5. With `--orbit` the camera starts at the chosen zoom and pulls back during the lift. Add `--points` or `--temperature` for diagnostics. Sequences write PPM frames every 30 ticks and at completion. Use `--sequence --capture-every 2` for 30 samples per simulated second.
* With no `--iterations` override, the benchmark schedules at least 16 coupled passes per tick and at least three per substep. Two, three and four substeps use eight, six and four iterations each. An explicit override still sets the exact count per substep. Too few iterations at a long timestep can leave the bed compressed and oscillating. To load a checkpoint written with the previous default, pass `--iterations 3` with the original substep count.
* `--settle` runs untimed ticks before the trace. `--save-start` creates a versioned binary checkpoint after settling and before the first timed tick. `--load-start` restores particles, motor, links, knots, history, counters and temperatures. Use locally generated checkpoints with matching configuration. Version 5 stores directional wetness and the mesh history when valid. The loader preserves version 4 mesh coverage and samples its poles and equator to initialize Hybrid. Regenerate snapshots older than version 4.
* `--accept` checks the standardized scoop. The center must stay at least 100 mm above the floor throughout the one-second hold. The same three or more kernel IDs must remain inside and connected to the spoon across all 60 ticks. The [CPU check](../sim_bench/src/bowl/audit.rs) starts at proxies touching the spoon and follows contacts inside its moving volume, with 0.1 spacing tolerance. It checks proximity and identity. It cannot establish load-bearing force. Wet runs also require cheese inside the spoon. By 7.8 s the kernel count must have fallen by at least half from the minimum hold count. The seed script runs this gate with physics only.
* `--audit` rebuilds spatial bins on the CPU from final positions. It reports p99 over overlapping kernel–kernel and kernel–cheese proxy pairs, both separately and pooled. It excludes the two proxies on the same kernel. It separately estimates distances to the finite spoon, grip and revolved ceramic using the final poses. The spoon check solves for the nearest surface point and minimizes along the elliptical rim when necessary. It also recomputes p95 positive density excess over the reference sum 5.1 for parcels with support of at least 4, weighting parcels by their remaining bulk fraction. This estimates interior compression. CSV columns and the first summary line still show shader estimates from before the final density and contact corrections. Both reports use the worst sampled frame for each statistic.
* `--check-residuals` runs the independent audit every tick and fails if pooled p99 overlap reaches 10% of parcel spacing or interior p95 compression reaches 5%. Add `--check-contacts` to apply the same p99 limit to each of the four categories separately. This implies `--check-residuals`. The maxima are diagnostic. By itself `--audit` samples every six ticks and at completion. CSV and acceptance modes also request every tick. To reproduce the three scenarios in the comparison below, run the following loop inside the development shell.

  ```sh
  for scene in scoop stir scrape; do
    cargo run --locked --release -p sim_bench -- --bowl --scene "$scene" --steps 600 --profile --check-contacts --csv "/tmp/$scene.csv" || break
  done
  ```

* Default timing synchronizes GPU completion after physics, world-space reconstruction and 960 × 960 rendering. Readbacks and PPM writes are outside the timer. Up to 15 warm-up frames are excluded. `--physics-only` skips graphics. `--profile` requires GPU timestamp queries and separates physics, reconstruction, and shadow plus color rendering. Independently summarized percentiles do not add up to a frame percentile.

## Rendering a preview

With FFmpeg on your path, the following commands render ten seconds at 30 frames per simulated second. Tick 598 is the last even sample in that interval. The video plays at simulation speed regardless of GPU load.

```sh
frames=$(mktemp -d)
cargo run --release -p sim_bench -- --bowl --settle 60 --steps 599 --orbit --zoom 3.6 --sequence --capture-every 2 --capture "$frames/bowl"
ffmpeg -framerate 30 -pattern_type glob -i "$frames/bowl-scoop-*.ppm" -c:v libx264 -crf 16 -pix_fmt yuv420p -movflags faststart target/bowl-preview.mp4
```

## How it works

[Scene generation](../sim_core/src/bowl/scene.rs) places 330 kernels in layers with seeded rotation and fills the remaining space from the bottom with about 150 mL of cheese. At 3 mm spacing this gives 5,556 cheese parcels and 660 corn proxies. The circular ceramic bowl has a 70 mm inner radius, a 17 mm curved transition and a finite rolled rim. A 36 × 52 mm parabolic spoon has two sides, a lip and a handle. Position is in metres, time in seconds, temperature in degrees Celsius. The default is already molten.

[Mechanics](../sim_core/src/bowl/physics.wgsl) runs four substeps per 60 Hz tick. Each substep starts with four coupled iterations for density, elasticity and contact. A bounded pressure multiplier carries part of the density error into the next substep. Six additional iterations resolve solid contacts with no extra tensile or wetting forces. Each kernel consists of two constrained sphere centers. The contact correction accounts for how much motion along the kernel axis transfers to the other center. Off-center pushes turn the kernel. The spoon motor estimates the closest point on its finite parabolic surface or elliptical rim. It uses the previous pose to resist crossings. If the bowl blocks food motion, a parallel reduction finds the largest blocked displacement and backs off the tool before the next solve. During insertion a second correction uses opposing particle and spoon penetration. Force and pitch torque feed the next motor update. Short-range wet shear tracks the relative motion of the contact patch.

A fresh bowl containing cheese ramps the gravitational load up over 0.2 s so the initial layers settle without hitting the floor together. Each coupled pass applies 58% of the summed pair correction. The pressure estimate retains part of the previous substep’s support and its upper limit scales with the predicted gravitational displacement in parcel spacings. Viscous drag acts on relative motion during projection, so two parcels moving together are free to travel at the same speed. The link solver relaxes its tensile multiplier separately.

Each kernel has an effective mass of 0.36 g, split equally between its two proxies. The wet film resists sliding and separation within 0.64 parcel spacings of the kernel skin. Both materials share the correction according to their masses. The attraction falls to zero at hard contact so it does not press a parcel through the skin. During each coupled iteration the spoon also backs off if its push would trap food against the ceramic.

During a pour, mature links resist increases in length over the current substep. The added drag vanishes for closing links and rigid motion, and weakens as the cheese thins into a long neck. A bounded force pulls cheese along with the steel near the contact patch. It fades out over the first millimetre of separation, allowing the load to peel off the lip.

The GPU packs particles into 6 mm cells. Each cell starts with its corn proxies so thread collision can skip the cheese. Candidate lists include 1.65 mm of padding and a separate range for potential solid contacts. Each tick forces a rebuild. Within the tick, movement beyond half the padding triggers a rebuild before the next query. A particle with more than 192 candidates falls back to a full scan. The dense-cluster regression checks that 200 coincident samples each see all 200 density contributions.

Each parcel owns up to three tensile links. Incoming adjacency is uncapped. Link tension uses compliant constraints and exponential relaxation. Separation of an existing, mature link with weak transverse support can initiate a thread. Atomic claims allow at most one thread per endpoint. Each endpoint contributes 30% of its volume. Five moving knots share the resulting 60% parcel volume. They respond to gravity, axial projections and collision. Extension beyond six times the original length accumulates damage. As the rest length catches up, damage can slow to 35% of the original rate. Extreme stretches retain the full rate. A rupture opens the center region and the two ends retract. Reclustering or completed recoil returns mass, momentum and heat to the endpoints. These links are a coarse material approximation. The [continuum material lab](continuum.md) and [research comparison](mozzarella-research-followup.md) remain independent.

### Coating and rendering

Once per accepted 60 Hz tick, [the wetness update](../sim_core/src/bowl/physics.wgsl) measures nearby cheese in six directions fixed to each kernel. It counts each parcel once per direction using the nearer of the two corn proxies. Exposure and dwell time control pickup. The upper side drains faster, and cooling slows drainage. [The kernel shader](../sim_core/src/bowl/common.wgsl) blends the six values using squared normal components. The resulting glaze follows the material frame even when the kernel is hidden. Camera movement, paused draws, skipped draws and rejected ticks leave the wetness history unchanged.

For fresh contacts, [the screen-space pass](../sim_core/src/bowl/coating.wgsl) records visible cheese coverage, camera depth and normal at one third of the output width and height. Corn, ceramic and steel occlude the cheese. Each visible corn fragment samples a 3 mm disk projected through the current camera. Samples fade to zero at 3.5 mm of three-dimensional separation so distant cheese behind the spoon has little influence. [Lighting](../sim_core/src/bowl/lighting.wgsl) blends the contact normal, opacity and gloss with the retained glaze. Hybrid leaves the kernel silhouette unchanged. Fine contacts can vary with viewing angle or disappear at the edge of the screen.

The **Mesh** reference keeps 314 coverage samples on 13 rings and two poles. It models spreading and downhill flow and displaces the skin by up to about 1 mm. The renderer reserves space for these samples so it can switch modes live. Hybrid skips their update. The six directional values continue to update in either mode.

Both modes use [surface extraction](../sim_core/src/bowl/surface.wgsl) to filter parcel density at 2 mm spacing. Kernel occupancy biases the isosurface near existing cheese, lifting a meniscus around the corn. Short tapers help pulled thread ends meet the pool. Surface nets relax like-facing neighbors and estimate optical depth inward until they reach air or corn. The lighting pass models light passing through thin strands and absorption over opaque corn separately.

The bed stays on a fixed grid up to 30 mm above the floor. Across the next four layers, the grid shifts to follow the actual translation of the spoon. Above the transition, a whole cell of travel only changes sample indices. This keeps a carried clump from repeatedly changing shape as it crosses cell boundaries. Density, occupancy, surface vertices, wet contact and strand joins share the same mapping. The shift applies to everything above the transition. Food rotating, slipping, falling or passing through the transition can still shimmer.

Coverage and the meniscus are visual approximations. They neither debit parcels nor add collision volume or payload. The contacts and thread ledger still operate on the underlying proxies and bulk masses.

### Pulled cheese

[The strand mesh](../sim_core/src/bowl/filaments.wgsl) follows the five simulated knots between two parcels. If an intact pull straddles the steel, [the surface pass](../sim_core/src/bowl/surface.wgsl) guides two control points over the elliptical lip and blends back toward the simulated tail. It uses this path for shading too. The particle view exposes the original knots. Each pull uses up to 60 Hermite intervals. Each span gets two, each end gets two more and a guided bend gets six more. The remaining intervals are distributed by length. Ten vertices around each section form a gently twisting ellipse, aligned across the lip at contact.

The initial bed is seeded from the bottom up. A fraction of the upper parcels carry a toasted color that travels with them. The renderer averages this pigment using the same weights as surface density, then shades only exposed upward faces. The temperature diagnostic uses the same storage for the simulated temperature. Browning is an appearance choice and has no effect on heat transfer.

The renderer estimates the volume of the tapered core and scales it to the material assigned to the thread. Stretch flattens the cross section. Some broad ribbons open along the grain, dividing their area between a wide strand and a finer fiber that rejoins it. Both follow the same simulated knots. The orientation and position of the opening stay fixed in material coordinates. As damage accumulates the neck narrows and its shoulders swell, especially on the downhill side. At rupture the renderer sweeps and caps the pieces separately. Two knots retract toward one end and three toward the other. Each piece gets its corresponding share of the thread volume.

[A second mesh pass](../sim_core/src/bowl/webs.wgsl) draws curved films at shared roots. Each intact pull records nine samples along the main branch at each end. A short bulk link between two endpoint parcels can support a film if the pulls align and stay in order across those samples. The film recedes as the link stretches or either strand approaches rupture. A redraw clears all root markers before sampling, so a broken thread cannot leave a stale film. The particle view omits the films.

The pool rises around each pull where the strand overlaps liquid density. This forms a meniscus while leaving fine threads in air below the grid resolution. The same strand occupancy field softens shadows within a bundle, shapes a wet patch on the underside of the spoon and thickens the film where strands touch corn. Only the corn retains a coating history.

The strands widen where they meet liquid and taper away from it along their length. At each join the renderer estimates a tangent plane from nearby surface samples, ignoring empty cells and opposing faces. The strand, its cap and any connecting sheet gradually inherit the pool's normal, occlusion, optical thickness and browning. All use the same ivory material and light transmission. The thinnest exposed regions also catch a narrow highlight along the pull. Fine grooves fade near the pool and as their spacing approaches a pixel.

The extra fibers, webs, flared roots and wet spoon patches are visual approximations. They add no mass or collisions and leave rupture timing unchanged. Narrow gaps and folded ribbons can still overlap, particularly where a pull emerges past the spoon lip.

For a close view during the lift, use `--bowl --settle 60 --steps 231 --side --zoom 4 --capture /tmp/pull` with `sim_bench`. The GPU mesh tests check unit normals, the opening in a ribbon, thinning, end caps and a gap after rupture. A two-strand fixture also checks that the arch disappears for unrelated, crossing, widely spaced or broken pulls and respects diagnostic views.

### Frame scheduling

Shadow softness increases with the separation between blocker and receiver. The color pass uses 4× multisampling on supported targets to smooth thin strands and the rim. The rendering grid never determines mechanical connectivity. The app reuses the world mesh across camera-only redraws. It reads a small asynchronous status buffer and advances at most two ticks per redraw. A 100 ms cap on pending simulation time lets the app recover from short frame stalls while reporting excess wall time as discarded. Pausing freezes both the simulation and its backlog. A rejected tick restores a GPU snapshot, retaining the failure ID until reset.

[Strand motion](../sim_core/src/bowl/motion.wgsl) follows a point along and around each ribbon. The previous sections store centers, ellipse axes and the split between fibers. The renderer interpolates them at the new material coordinates even when the tessellation changes. Vertices carry a backward displacement in two-micron units, a one- or two-tick interval and a branch ID. Newly formed, rerouted and broken pulls reject earlier history. Webs between strands, kernels, steel and ceramic use camera reprojection alone.

[Fluid motion](../sim_core/src/bowl/flow.wgsl) follows parcels between the last two distinct mesh builds. It tracks the centers of the extra density patches at each strand foot and over the spoon lip separately. Each source contributes its density weight, backward displacement and squared displacement to the same grid samples as its density, with the same clipping at the steel. The surface samples this field alongside the toasted color. A two-tick draw stores the mean displacement per tick, doubling the supported travel to just under 64 mm per draw.

Reconstruction reserves five 32-bit channels per grid point and three pairs of positions per cheese parcel, about 27 MiB extra at the default spacing. The motion switches control history reuse at draw time. They leave the fields available so comparisons can share a single mesh and a paused view can change immediately.

When nearby parcels move in different directions or much of the surface has no prior match, confidence falls. A steady patch retains a little more history. Subpixel movement fades in between 0.04 and 0.35 pixels so slight movement in the settled bed does not keep resampling its highlights. Fluid has its own surface ID. Freshly exposed spoon pixels reject fluid history even at nearly identical depth and color. The vectors approximate the motion of a remeshed surface. Fast-moving thin sheets, impacts and a change from fluid to strands can still lose history.

After shading and before the UI, [the temporal filter](../sim_core/src/bowl/temporal.wgsl) selects motion and depth from the same nearest covered sample. It projects the earlier position into the previous camera and checks each of four taps for matching surface ID and depth. Partial coverage reduces reuse at thin edges. Large changes in color, depth or camera position reduce reuse further. The current pixel and its four neighbors bound the old color to limit trails.

[History management](../sim_core/src/bowl/temporal.rs) alternates two sets of color, depth, ID and coverage images. Repeated draws of a paused tick read the same prior image. Reset, checkpoint load, resize, changes to coating appearance or either motion switch and gaps longer than two ticks start fresh. History stays out of the solver and checkpoints.

## Limits and open work

* This remains an opt-in prototype. Keep the old modes for comparison. The ten-seed payload check, a benchmark that completes, a passing material ledger and a fast display each test a different property.
* Two constrained proxies approximate a rotating kernel. Axial spin affects appearance only. The collision solver still uses paired spheres. The tool uses prior-side tests and bounded motion, not complete continuous collision detection. The shaft is a capsule. Corn and cheese can still overlap under load. Finite iterations allow local compression. The independent audit excludes thread contact, tool–ceramic contact and continuous paths between samples.
* The bulk approximation uses a sparse link network with one relaxation time, not the continuum laboratory's four-mode tensor law. Short-range wetting permits slip. There is no fitted dwell-time or separation-work law. The mixed bowl has no matched physical reference measurements. Quantitative cooking predictions, held-out comparison and a full resolution study remain open.
* A thread is a reduced model with five knots, a lumped axial constraint at its endpoints, knot contact and a central break. It cannot adaptively split, handle general sheets, resolve all midspan collisions or deposit independent droplets. Knot dynamics do not transmit full bending and contact reactions back to the bulk. The count check does not prove exact energy, angular momentum, heat or occupied-volume conservation.
* Bulk parcels use isotropic splats with directional tapers at strand attachments. Thin gaps near the resolution limit can merge. Surface extraction falls back to parcels outside the grid. The bench checks draw overflow. Visual inspection at more angles, extended manual use, end-to-end input latency and performance on additional devices remain to be checked.

## Hybrid coating validation

The [GPU tests](../sim_core/src/bowl/tests.rs) wet one side of a kernel, turn it over, remove the cheese and check drainage in both modes. A render test compares nearby cheese, distant cheese and steel at two zoom levels. The checkpoint test covers reset, reload and invalid coverage data.

In one 960 × 960 release run on a Radeon RX 9070, the 600-tick scoop with `--settle 60 --orbit --zoom 3.35 --accept --check-contacts --profile` held at least seven kernels and 109 cheese parcels, then released all kernels. The 720-tick pull also passed contact checks.

| Scene | GPU shadows and drawing, median | GPU shadows and drawing, p95 | Whole frame, p95 |
| --- | ---: | ---: | ---: |
| Scoop | 0.56 ms | 1.98 ms | 47.67 ms |
| Pull | 0.79 ms | 1.09 ms | 34.05 ms |

Drawing includes the screen-space contact pass. Whole-frame times include the solver. These measurements do not isolate the cost of the coating.

## Vibration checks

Repeated corrections could move food back and forth inside a single frame. With four substeps, the two directions partly cancelled by the time the renderer sampled the bowl. With three substeps the alternating displacement was visible between frames. The [resting bowl regression](../sim_core/src/bowl/tests.rs) measures both the final substep displacement and the change in displacement between successive ticks. It checks cheese and corn separately after three seconds at rest with two, three and four substeps.

```sh
cargo test --release -p sim_core resting_bowl_does_not_chatter -- --ignored
cargo run --release -p sim_bench -- --bowl --scene rest --settle 180 --steps 120 --sequence --capture-every 1 --zoom 4.5 --capture /tmp/rest
```

The resting comparison below used the default ingredients, seed 1 and four substeps. Each value is the mean of the per-tick RMS distances over the last 60 of 220 ticks. The change in frame displacement measures vibration while allowing steady motion.

| Measurement | Previous solver | Updated solver |
| --- | ---: | ---: |
| Last substep displacement, cheese | 0.0907 mm | 0.0046 mm |
| Last substep displacement, corn proxies | 0.0343 mm | 0.0029 mm |
| Change in frame displacement, cheese | 0.0263 mm | 0.0054 mm |
| Change in frame displacement, corn proxies | 0.0100 mm | 0.0025 mm |

All 31 CPU tests and 23 native GPU tests passed. Across ten seeds the standard scoop held 7–11 kernels continuously, down from 11–14 in the previous run. All ten spoonfuls released every kernel by the end of the pour.

The scoop, slow pull, stir and scrape passed the independent contact checks. Their worst per-tick p95 compression values were 3.18%, 3.06%, 3.84% and 3.36%. Separate 220-tick resting runs at two and three substeps measured 4.61% and 2.93%. On the Radeon RX 9070 the 960 × 960 scoop and pull took 12.36 and 10.71 ms at p95, excluding readback and capture. The desktop smoke run measured 0.997× real time. These tests allow slow settling and occasional local motion under load.

## Repeated scoops and pouring before stabilization

The comparison used the same starting seeds, default ingredients, 60 settling ticks and the same 60 Hz spoon targets in each solver. The renderer was unchanged. The following measurements come from particle positions in the simulated bowl.

| Measurement | Previous solver | Updated solver |
| --- | ---: | ---: |
| Kernels without nearby cheese at or above their center after five scoops, seeds 1–3 | 63, 55, 58 | 3, 4, 3 |
| Mean kernel height minus mean cheese height after five scoops | 2.73–3.13 mm | 0.92–1.13 mm |
| Median time for half the initial cheese parcels to leave the spoon, seeds 1–5 | 0.57 s | 0.73 s |
| Kernels inside the spoon as the first pour began, seeds 1–5 | 13–18 | 11–15 |

The mixing check runs five consecutive ten-second scoops without resetting. It counts a cheese parcel as nearby if it is within 6.6 mm of either kernel proxy. This measures local mixing even when a kernel retains a visible coating. For release, record the parcel IDs inside the moving spoon at tick 360, then count those still inside on each tick of the first pour. By tick 468 the updated solver had released all the initial kernels and more than 95% of those parcels in each run. The loading and release times depend on the bed and the tilt. The pour is scripted and the tuning is qualitative.

The [GPU tests](../sim_core/src/bowl/tests.rs) check retention and release on the first pour, mixing after three continuous scoops and the response of a single link to opening, translation and closing. To watch five cycles from the development shell, run

```sh
cargo run --release -p sim_bench -- --bowl --scene scoop --settle 60 --steps 3000 --sequence --capture-every 60 --capture /tmp/mixing
```

All 31 CPU tests, 22 native GPU tests and ten seeded payload checks passed. The 960 × 960 pull and scoop passed the independent contact audit with worst per-tick p99 spoon overlaps of 0.238 and 0.189 mm respectively. On a Radeon RX 9070, synchronized p95 frame times were 16.19 and 15.61 ms excluding capture and CPU audit. The 420-frame desktop smoke run kept pace with real time after reset.

## Surface blending validation

The [GPU contact test](../sim_core/src/bowl/tests.rs) draws a vertical pull out of a small patch of cheese. It checks for upward-facing normals, the pool's material and increased optical depth at the join, a thin free span, correct temperature colors and a clean redraw with the patch removed. The visual comparison uses the same 180 saved states and camera poses from the slow lift in both renderers.

All 31 CPU and 20 GPU release tests passed. The 720-tick pull at 960 × 960 on a Radeon RX 9070 passed the contact checks with 1.21 ms p95 GPU reconstruction and 12.43 ms p95 synchronized frame time, excluding capture and CPU audit. The standard scoop passed the contact and payload checks with 14 continuously connected kernels and zero remaining after the pour. The desktop smoke run measured 0.999× real time after reset.

## Reference pull validation before surface blending

In three 515-tick runs of `--scene pull --physics-only --seed N --csv /tmp/hold.csv`, the number of intact threads spanning at least 30 mm at tick 513 changed as follows. Each seed used the same input trace before and after adjusting the damage law.

| Seed | Previous damage rate | With relaxation |
|---|---:|---:|
| 1 | 0 | 14 |
| 2 | 1 | 13 |
| 3 | 0 | 12 |

This checks whether long connections persist through the observed hold. Several threads can overlap in projection. The counts are simulation diagnostics, and the footage gives no physical strand count. GPU summation order can change the results between runs.

The side-by-side render reuses 180 saved states from the original scoop with the same camera and knots in each frame. This isolates the changes to the surface, ribbons and lighting. The separate twelve-second replay includes both the new motion and the change to strand damage.

All 31 CPU and 19 GPU release tests passed. On a Radeon RX 9070 at 960 × 960, the 720-tick pull passed the contact checks. Synchronized frame time was 12.06 ms at p95, including simulation and rendering but excluding capture and CPU auditing. The standard scoop also passed the contact and payload checks, holding 14 continuously connected kernels and releasing all of them. The 420-frame desktop smoke test ran at 0.998× real time after reset.

## Earlier strand rendering validation

The release suite passed 30 CPU tests and 17 GPU tests, including both isolated mesh tests. The before and after comparison used 180 identical saved GPU states, one per tick from 195 to 374 inclusive. The same camera path and the same knots were rendered through both versions. Playing those frames at 30 fps shows the pull at half speed.

On the RX 9070 the updated 960 × 960 release capture used `--settle 60 --steps 599 --orbit --zoom 3.6 --accept --check-contacts --profile`. It passed both checks, held 14 continuously connected kernels and at least 159 cheese parcels, and released all kernels. GPU p95 was 9.36 ms for physics, 0.90 ms for all reconstruction and 0.64 ms for shadows and color. Synchronized frame p95 was 11.21 ms, excluding capture and CPU auditing. The 420-frame desktop smoke test measured 0.998× real time after reset.

A separate 265-tick stress run during tuning used 400 kernels at 2 mm spacing. It reached 41 simultaneous strands at least 30 mm long without draw overflow. Reconstruction took 0.63 ms p95. Physics reached 165.51 ms p95, well outside the real-time budget. The default uses 330 kernels and 3 mm spacing.

## Coating validation

The one-sided test touches one flank with a single parcel, checks pickup over two ticks, turns the kernel half a revolution, removes the parcel and verifies that the rendered film moved to the opposite world side. It checks that hidden and shown draws, rollback and zero wetting respect the stored coverage. Another test checks the stirred bowl, reset, checkpoint restoration and rejection of out-of-range coverage.

Before the strand changes, a 599-tick release capture on the Radeon RX 9070 at 960 × 960 with `--settle 60 --orbit --zoom 3.6 --accept --check-contacts --profile` passed the wet scoop and contact checks. It held 13 connected kernels and at least 158 cheese parcels, then released all kernels. GPU p95 was 0.64 ms for reconstruction and 0.59 ms for shadows and color. The coating update is included in physics, which measured 8.86 ms p95. Synchronized frame p95 was 10.43 ms. Capture and CPU auditing are outside the timed section.

The dry scoop can occasionally lift only two kernels and miss its three-kernel threshold. This occurred in both the earlier build and the coating work. The threshold and motion remain unchanged.

## Contact and motion validation before the coating update

All ten seeded physics-only scoops passed the identity and connectivity gate. Depending on seed, the minimum payload over the hold ranged from 14 to 18 connected kernels and from 106 to 154 cheese parcels. At 7.8 seconds every run had zero kernels in the spoon. The earlier tool penetrated deeper and lifted more food.

The reference desktop used Radeon RX 9070, RADV and a release build. These seed 1 runs used 3 mm spacing, four substeps, 960 × 960 rendering, timestamp queries and independent checks on all 600 ticks per script. Overlaps in the table are the highest per-frame p99 in mm.

| Path | Corn–corn | Corn–cheese | Spoon | Ceramic | Compression p95 | Synchronized p50 / p95 / p99, ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scoop | 0.087 | 0.144 | 0.239 | 0.001 | 4.27% | 9.14 / 12.64 / 17.43 |
| Stir | 0.199 | 0.163 | 0.069 | 0.009 | 4.27% | 10.25 / 13.14 / 19.49 |
| Scrape | 0.147 | 0.159 | 0.075 | 0.005 | 4.27% | 9.74 / 12.67 / 17.76 |

All three passed `--check-contacts`. The deepest single food overlap was 0.524 mm and the worst individual compression was 28.06%. For comparison, fresh 600-tick runs of the prior solver on this host had kernel–kernel p99 of 0.404, 0.411 and 0.279 mm respectively. Tool and ceramic measurements were added after that baseline. GPU timings vary with contention. In the revised 900-frame native smoke test, 819 ticks were submitted over 13.76 seconds after reset (0.992×) and 0.119 s was discarded. The test covered resize, preset commands, pause, reset and camera movement.

**The longer run still missed the spoon overlap target.** A 36,000-tick physics-only soak cycled four inputs for ten simulated minutes. It finished without a reported solver, shape or material-ledger failure. There were 27,624 activations, 2,582 breaks and 27,524 returns. The longest sampled intact span was 115.65 mm. This used the same mixed-bowl mechanics before a scratch-buffer cleanup for the isolated tensile fixture. Sampling every six ticks gave the following worst values.

| Post-projection statistic | Worst sample |
| --- | ---: |
| Corn–corn / corn–cheese p99 | 0.157 / 0.155 mm |
| Spoon / ceramic p99 | 0.557 / 0.007 mm |
| Deepest individual food overlap | 2.425 mm |
| Compression p95 / peak | 4.46% / 28.64% |

This is a sampled diagnostic run. The separate 600-tick checks have denser coverage but shorter histories. The shader's pre-correction compression p95 reached 6.23% during the soak. Keep the solver opt-in while working on transient pinches during repeated stirring and validating the material response.

<details>
<summary>Previous solver measurements</summary>

### Second solver version

The comparison used seed 1, 3 mm spacing, four substeps, 480 ticks per script and the same independent CPU audit on **every** tick. Both builds rendered 960 × 960 on a Radeon RX 9070 with GPU timestamps and CSV logging. The revised column includes the new surface and strand shading and predates the final handle mesh and multisampling change. Each arrow goes from the original solver to the revised solver.

| Script | Worst pooled overlap p99, mm | Worst compression p95 | Synchronized median, ms | Synchronized p95, ms |
| --- | ---: | ---: | ---: | ---: |
| Scoop | 0.877 → 0.163 | 5.25% → 4.38% | 14.27 → 9.25 | 57.17 → 37.43 |
| Stir | 0.877 → 0.229 | 5.92% → 4.38% | 15.48 → 12.34 | 58.68 → 45.98 |
| Scrape | 0.877 → 0.226 | 5.85% → 4.38% | 15.40 → 10.45 | 58.69 → 39.79 |

All three passed the pooled check. The scripts share the same initial bed. Some contacts remained much worse than the pooled figure. In the stir, kernel–kernel p99 reached 0.412 mm and an individual parcel reached 33.74% estimated compression. The deepest individual overlap across these runs was 1.520 mm in the scrape. These measurements cover food proxies only.

With the final handle and 4× multisampling, a 600-tick scoop held at least 29 kernels and 239 cheese parcels throughout the hold and released all kernels by the pour check. Worst pooled overlap p99 was 0.179 mm, kernel–kernel p99 was 0.376 mm and compression p95 was 4.38%. Synchronized median / p95 / p99 was 10.66 / 40.76 / 75.99 ms. GPU p95 was 36.878 ms for physics, 0.424 ms for surface reconstruction and 1.273 ms for shadows and color.

All ten 480-tick physics-only scoop seeds passed the payload check. The minimum counts during the holds ranged from 25 to 32 kernels and 191 to 263 cheese parcels. All ten had zero kernels inside the spoon at 7.8 s. The release tests passed on the CPU (27) and GPU (12), including 100 tensile cycles and the dense-neighbor fallback.

One continuous 2,400-tick physics-only run covered scoop, stir, offset scoop and scrape in the same bed. Every tick passed the pooled overlap and compression check, with little overlap margin. Worst p99 was 0.297 mm pooled, 0.391 mm between kernels and 0.255 mm between corn and cheese. The deepest single overlap was 2.032 mm. Compression p95 reached 4.38% and the peak parcel reached 24.33%. The run recorded 2,933 thread activations, 301 breaks and 2,838 returns, with no ledger failure. GPU ordering can vary between runs.

In a 900-frame native smoke run the app initially advanced at 0.903× and discarded 0.931 s. After retaining short backlogs and reusing unchanged meshes, the repeat submitted 461 ticks in 7.72 s after reset (0.996×) and reported zero discarded time. GPU contention and the elapsed interval differed between runs. Simulation rate measures submitted ticks per wall second, while the synchronized benchmark measures completion.

**The bowl remains opt-in.** Other GPU work was active during the comparison. Synchronized p95 exceeded the 16.67 ms budget, and these measurements cannot establish isolated performance. The previous ten-minute soak below does not validate the revised solver.

### First solver validation on 2026-12-12

The following results cover the initial solver with less frequent contact auditing and shader-side compression measurements. Use the comparison above for consistent measurement points.

Release build on Radeon RX 9070, Vulkan RADV, Mesa 26.2.5. The NixOS host loader workaround above was used. These results describe this device and these runs only. Different GPU summation orders can change the individual kernel paths.

| Script | Ticks | Median / p95 / p99 synchronized ms | Worst sampled compression p95 | Worst sampled post-projection overlap p99 |
| --- | ---: | ---: | ---: | ---: |
| Scoop with profiling and CSV | 600 | 8.88 / 14.05 / 14.48 | 6.57% | 0.586 mm |
| Stir | 360 | 10.13 / 11.28 / 11.99 | 6.17% | 0.678 mm |
| Scrape | 360 | 10.07 / 11.03 / 11.48 | 6.41% | 0.660 mm |

* All ten seeded physics-only scoops passed the geometric payload check. The minimum count during each hold ranged from 25 to 31 kernels and 214 to 260 cheese parcels. All ten had zero kernels in the spoon volume at 7.8 seconds. The separate profiled run held 31 kernels and at least 243 parcels. Its GPU p95 times were 12.804 ms for physics, 0.156 ms for reconstruction and 0.209 ms for shadow and color rendering.
* An eight-second offset scoop at 2.5 mm spacing (9,600 parcels) held 31 kernels, then released them, with 15.18 ms p95 and 9.13% worst sampled compression p95. A separate five-substep run at 20× cooling held 27 kernels, then released them, with 11.45 ms p95 and mean cheese temperature falling from 70 to 55.2 °C. These runs vary multiple inputs and do not establish convergence.
* A 900-frame native smoke run resized the window, paused, resumed, tilted the camera and reset. After reset, the app submitted 764 ticks in 12.72 wall seconds (1.001×) with zero reported discarded time. This checks sustained simulation progress for the interval, not that every displayed frame met its deadline.
* An earlier soak stopped without a completion report. The replacement 36,000-tick run completed 600 simulated seconds with no reported solver, ledger or kernel-shape failure. It recorded 37,631 activations, 3,537 breaks and 37,544 returns. Worst sampled compression p95 was 9.82%, pre-projection overlap p99 1.592 mm and speed 1.54 m/s. Other GPU work overlapped this run, so use the separate timings above. This run predates the final spill fallback and tube shading changes.
* The grip regression completed 100 open/close cycles at two substeps and two iterations, checking one conversion, break and return per cycle. Separate tests cover thinning, replay input validation, thermal and mechanical checkpoint state, invalid-tick rollback, dry scoop, pour and reset.
* **Promotion is deferred.** The three default timing samples passed the 16.67 ms synchronized p95 budget. The 5% compression and 0.30 mm overlap targets were missed. Resolving those tails, measuring material response against a real dish and testing more input paths take priority over changing the default.

</details>
