# Interactive cast-iron skillet

The skillet is the default [interactive simulation](interactive-bowl-plan.md) in `sim_app`. Hold and drag to dip and stir, then release to lift. Press **H** to show or hide the menu. The goal is plausible, repeatable interaction. The numerics are approximate and the preset has no experimental calibration.

## Running the desktop app

Run `nix run` for the packaged app. For example, `nix run . -- --screen-fluid` enables screen-space reconstruction. The native package locates the graphics libraries at runtime without a shell. To work on the sources, use Cargo in the development shell.

```sh
nix develop
cargo run --locked --release -p sim_app -- --bowl
```

On x86-64 NixOS, [Cargo](../.cargo/config.toml) automatically uses the [host loader](../scripts/host-glibc) when the system glibc is newer than the executable's. This lets the host Vulkan driver load alongside the shell's Vulkan and window libraries. Run Cargo from the repository or one of its subdirectories. Launching a binary directly bypasses the Cargo runner. For example, use `./scripts/host-glibc target/release/sim_app --bowl` for a direct launch on NixOS. If adapter discovery fails, prefix the Cargo command with `VK_LOADER_DEBUG=error` to see driver loading errors.

### Browser (WebAssembly and WebGPU)

Run `nix run .#web` to serve [the local page](http://127.0.0.1:8000/) or `nix build .#web` to produce the document root in `result/`. The Nix package uses [the same build script](../scripts/build-web) as the development shell.

```sh
scripts/build-web
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/web
```

Deploy the contents of `target/web` together over HTTPS with `.wasm` served as `application/wasm`. The browser needs WebGPU and a compatible adapter. The canvas fills the page and uses the screen-space fluid and single-sample rendering at 3 mm spacing by default. The build script removes a retired limit requested by wgpu 0.19 from the generated device request.

On Linux, run `nix run .#check-web` from another terminal. This supplies Node.js, Playwright Core and Chromium. The default target is `http://127.0.0.1:8000/`. Pass a different URL after `--` to check a deployed site. The test reads the spoon height from GPU telemetry, exercises mouse and touch scoops, and compares physics updates with rendered frames before checking pause and the overlay.

On iPhone and iPad, use [Safari 26 or later](https://webkit.org/blog/17333/webkit-features-in-safari-26-0/). Browsers reporting touch points use a lighter preset. It limits the backing canvas to about 390,000 pixels, keeps input in full viewport coordinates and uses single-sample fast rendering. It simulates 240 kernels and 3,499 cheese parcels at 3.5 mm spacing. The dense reconstruction grid covers 80³ samples at the same 2 mm pitch, with sparse storage beyond it.

On touch displays each frame advances at most 16.67 ms (four substeps at the default mobile spacing). Elapsed time beyond that is discarded, so slow devices run in slow motion. Every two active frames the app waits asynchronously for GPU telemetry before submitting another frame. The native benchmark accepts `--bowl --mobile --size 424x920` to exercise the preset. Use a timed replay to exercise the variable frame cap. The benchmark omits browser presentation and readback pacing.

 The Chromium test exercises the fallback resize path and checks for the compare-exchange operation that failed in Safari's Metal compiler. Testing Metal compilation itself requires an Apple device.

#### Publishing a release

The [public site](https://corncheese.org/) serves the `web` package from a dedicated Nix profile on `sleet`. For a release that keeps the same filenames, switch the profile and run the live check.

```sh
set -e
nix flake check
site=$(nix build .#web --no-link --print-out-paths)
nix copy --to ssh://sleet "$site"
ssh sleet "sudo -n nix-env --profile /nix/var/nix/profiles/corncheese-web --set $site"
nix run .#check-web -- https://corncheese.org/
```

The profile retains earlier releases for rollback with `nix-env --profile /nix/var/nix/profiles/corncheese-web --rollback` as root on the server. The document links and public route are defined in `hosts/nixos/corncheese-public-services.nix` in the system configuration. If asset names change, update both the links on `sleet` and the route on `snow`.

## Fine spacing

Select **Ingredients → Spacing → 2.0 mm** or start either executable with `--spacing 0.002` (metres). The change resets the bowl. Both 2 and 3 mm use about 150 mL of cheese and 330 kernels. Decreasing the spacing from 3 to 2 mm raises the parcel count from 5,556 to 18,750. The surface grid and output resolution are independent of parcel spacing.

```sh
cargo run --release -p sim_app -- --bowl --spacing 0.002 --size 1600x900
cargo run --release -p sim_bench -- --bowl --spacing 0.002 --size 1600x900 --throughput
cargo run --release -p sim_bench -- --bowl --spacing 0.002 --physics-only --accept --check-contacts
```

The radius of each corn collision proxy stays at 3.55 mm as the particles get smaller. At tick 45 of the original fine scoop, 52 of the 660 proxies exceeded the shared 192-entry limit. The longest list contained 254 entries. Every query for an overflowing list scanned all 19,410 particles. Corn now has 384 entries per proxy, adding about 495 KiB at 330 kernels. Cheese retains 192 entries per parcel and both paths still support exhaustive fallback. The solver also skips out-of-range fluid bins and combines spoon forces, heat and blocked motion in groups of 256 particles.

At 60 Hz, spacings below 2.5 mm use seven substeps with three coupled iterations each. Switching back restores the original four substeps and four iterations. The benchmark accepts explicit `--substeps` and `--iterations` overrides, including `--substeps 6 --iterations 3` for older fine-bowl snapshots. At 400 Hz, spacings below 3 mm use the same surface refitting technique as the 1,000 Hz preset for three ticks (7.5 ms), with full kernel tessellation and the usual shading settings. At 1,000 Hz, pressure gain increases gradually for finer spacings. Both fast clocks still advance once per tick.

### Neighbor and strand performance at 2 mm

These measurements predate the [switch to meshed drips](#lifted-cheese-and-drips). On the RX 9070 (RADV GFX1201), the same ten-second scoop ran twice per build in original, updated, updated, original order at each clock. These are ranges across the two runs. Each used seed 1, 330 kernels, both screen-space fluid projections and one offscreen frame per physics tick. Timing excludes 30 warmup ticks. The wall rate includes CPU submission and waiting for the GPU. The reconstruction column includes strand geometry. The screen-space projections are timed under shadows and drawing.

| Clock | Build | Physics mean (ms) | Reconstruction mean (ms) | Total GPU p95 (ms) | Wall frames/s |
| --- | --- | ---: | ---: | ---: | ---: |
| 400 Hz | Original | 1.078–1.097 | 0.210–0.230 | 2.433–2.436 | 516–521 |
| 400 Hz | Updated | 0.712–0.742 | 0.165–0.177 | 1.914–1.971 | 661–688 |
| 1,000 Hz | Original | 0.526–0.529 | 0.101–0.105 | 1.425–1.552 | 931–940 |
| 1,000 Hz | Updated | 0.380–0.386 | 0.084 | 1.181–1.195 | 1,116–1,122 |

The 1,000 Hz preset averaged more than 1,000 frames/s, although its slowest 5% of GPU frames still exceeded 1 ms. These timings use the fixed benchmark clock. For a matching offscreen run, use either clock in this command.

```sh
cargo run --release -p sim_bench -- --bowl --scene scoop --hz 1000 --spacing 0.002 --screen-fluid --single-sample --size 1600x900 --throughput
```

With the same size, spacing and renderer, the windowed app measured 399.9 physics ticks/s and 399.9 redraws/s with new physics at 400 Hz over 9.01 s. At 1,000 Hz it measured 999.9 ticks/s and 964.2 redraws/s with new physics over 9.34 s. Both smoke tests reported zero discarded simulation time. The redraw counts measure the app, independent of monitor refresh rate.

Separate ten-second scoop checks held at least nine kernels and released them all at both rates. Independent contact audits sampled every 0.1 s and on the final tick. The worst sampled p95 compression was 4.37% at 400 Hz and 4.16% at 1,000 Hz. Pooled p99 overlap reached 0.075 mm and 0.064 mm respectively. Sampling can miss brief peaks.

### Earlier 2 mm measurements

On the RX 9070 at 1600 × 900, the first simulated second of the 60 Hz scoop improved from 5.65 to 89.19 frames/s. Mean GPU physics time fell from 174.70 to 8.37 ms. Both runs excluded the first 30 ticks. The table uses the entire ten-second scoop with one new physics tick per offscreen render, excluding those same warmups. Each run used seed 1, Hybrid coating, the preset's default shading and the release build. These measurements predate the change from six to seven substeps at 60 Hz.

| Physics clock | Frames/s | Physics mean (ms) | Total GPU p95 (ms) |
| --- | ---: | ---: | ---: |
| 60 Hz | 87.73 | 8.488 | 11.063 |
| 400 Hz | 350.95 | 1.110 | 2.818 |
| 1,000 Hz | 660.92 | 0.556 | 1.739 |

These historical windowed measurements used the earlier fixed clock with the controls visible. These windowed smoke runs all reported zero discarded simulation time. Actual display refresh is limited by the monitor.

| Clock and main pass | Physics ticks/s | Redraws/s with new physics | Wall seconds after reset |
| --- | ---: | ---: | ---: |
| 60 Hz, 4× MSAA | 59.8 | 59.6 | 8.20 |
| 400 Hz, 4× MSAA | 399.7 | 290.3 | 12.00 |
| 400 Hz, `--single-sample` | 399.7 | 344.1 | 11.62 |
| 1,000 Hz, fast preset | 998.8 | 323.2 | 9.90 |

The 60 Hz check audited all 600 ticks. Worst per-tick p95 compression was 3.43% and worst pooled p99 overlap was 0.043 mm. The scoop held at least 10 kernels and 338 parcels through the hold, with zero kernels left at release. The 400 Hz and 1,000 Hz runs used sampled audits at 0.1 s intervals plus the last tick. Sampled p95 compression reached 2.60% and 3.76% respectively. These samples can miss brief peaks.

## 1000 Hz on native wgpu

Use `--hz 1000` for 1 ms steps in `sim_bench`. In `sim_app` this selects the fast rendering preset with uncapped presentation and [frame-based physics](#frame-scheduling). Start at 1600 × 900 on the RX 9070. Both scenes exceeded 1,000 frames/s on average at that size. The two throughput commands measure the complete scoop and the slower reference pull with a fresh step for each render. The last two commands run independent per-tick contact checks.

```sh
cargo run --release -p sim_app -- --bowl --hz 1000 --size 1600x900
cargo run --release -p sim_bench -- --bowl --hz 1000 --size 1600x900 --throughput
cargo run --release -p sim_bench -- --bowl --hz 1000 --size 1600x900 --throughput --scene pull
cargo run --release -p sim_bench -- --bowl --hz 1000 --physics-only --accept --check-contacts
cargo run --release -p sim_bench -- --bowl --hz 1000 --physics-only --scene pull --check-contacts
```

### Where the time goes

A 400 Hz comparison on the RX 9070 used the first 1,600 ticks of the 1080p scoop, including 30 warmup ticks. Switching from 4× MSAA to one sample increased throughput from 436 to 505 frames/s. The mean GPU time for shadows and drawing fell from 0.741 to 0.522 ms. Disabling temporal filtering as well gave 545 frames/s. The larger costs were pressure and contact work plus building a new surface from the volume on every frame.

* The 1,000 Hz preset keeps all 330 kernels and 5,556 cheese parcels. It runs one coupled pressure and tension iteration and two additional contact iterations per millisecond. Less pressure carries forward between steps to suppress oscillation. Neighbor searches run in packed cell order. Workgroup lanes share the six directional wetting sums for each kernel.
* [Surface refitting](../sim_core/src/bowl/refit.wgsl) reuses triangle connectivity, normals and material attributes for up to eight ticks. Each render moves vertices from reference positions using current parcel displacements, strand knots and web attachments. Motion uses the previous distinct tick. New connections, cuts, shading and surface details can lag by up to seven ticks at one draw per tick. When a frame spans several ticks, the renderer rebuilds early if another frame of the same length would exceed the interval. For example, at six ticks per draw it refreshes the normals every draw to avoid a twelve-tick lighting jump. Returning strands collapse immediately. The spoon and kernels regenerate each draw. The additional voxel and vertex buffers cost about 39 MiB at default spacing.
* The main pass uses one color, depth and motion sample per pixel. The reduced-resolution coating mask keeps its own multisampling. Motion reprojection for fluid and threads, depth rejection and temporal filtering stay enabled. The filter has no camera jitter. A minimum visible thread diameter of about 1.28 pixels reduces gaps at the cost of thicker fine strands. Other silhouettes can still alias. Kernel geometry uses 12 sectors and 7 bands. Screen coating uses 16 taps, with 6 blocker and 12 comparison samples for shadows.

### Measured on the RX 9070

These are individual release runs with native wgpu, RADV GFX1201, seed 1 and Hybrid coating. Each submission includes physics, reconstruction and offscreen drawing. The benchmark excludes 30 warmups, allows four submissions in flight and waits for completion. It verified 10,000 accepted ticks for the scoop and 12,000 for the pull. Frames/s includes CPU work. The three component columns give GPU means.

| Size | Scene | Frames/s | Physics (ms) | Mesh (ms) | Shadows and draw (ms) | Total GPU p95 (ms) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1280 × 720 | Scoop | 1263.95 | 0.388 | 0.142 | 0.231 | 1.303 |
| 1280 × 720 | Pull | 1218.34 | 0.344 | 0.154 | 0.292 | 1.465 |
| 1600 × 900 | Scoop | 1157.43 | 0.379 | 0.153 | 0.300 | 1.346 |
| 1600 × 900 | Pull | 1064.31 | 0.355 | 0.163 | 0.389 | 1.566 |
| 1920 × 1080 | Scoop | 1035.49 | 0.401 | 0.157 | 0.374 | 1.479 |
| 1920 × 1080 | Pull | 943.37 | 0.359 | 0.169 | 0.497 | 1.674 |

Physics alone reached 2762.69 ticks/s on the scoop. Full mesh rebuilds are slower than refits, so the average throughput can exceed 1,000 frames/s while some frames take longer than 1 ms.

The previous fixed-clock app with controls visible (`--smoke-frames 10100`) submitted 991.0 redraws/s with new physics and 999.9 ticks/s at 1280 × 720 over 10.09 s. It submitted 999.9 redraws/s with new physics and 999.9 ticks/s at 1600 × 900 over 10.00 s and 998.8 redraws/s with new physics and 999.9 ticks/s at 1920 × 1080 over 10.02 s. None of these runs discarded simulation time. Counts describe work submitted after reset. The monitor refreshed at 160 Hz.

The separate CPU contact audits checked all 22,000 ticks. Worst per-frame p95 compression was 4.21% for scoop and 4.17% for pull, with worst pooled p99 overlap of 0.106 mm and 0.115 mm respectively. The scoop held at least 12 kernels and 186 cheese parcels and had no kernels left at the 7.8 s release check. Three consecutive scoops and resting vibration also passed the native GPU tests.

## 400 Hz on native wgpu

Use the release build. The 400 Hz benchmark uses a fixed 2.5 ms step. The benchmark measures how many complete steps and renders the GPU can finish per wall second. Try the scoop and the closer reference pull separately.

```sh
cargo run --release -p sim_app -- --bowl --hz 400 --size 1920x1080
cargo run --release -p sim_bench -- --bowl --hz 400 --throughput
cargo run --release -p sim_bench -- --bowl --hz 400 --throughput --scene pull
cargo run --release -p sim_bench -- --bowl --hz 400 --throughput --physics-only
cargo run --release -p sim_bench -- --bowl --hz 400 --accept --check-contacts
```

* `--size WIDTHxHEIGHT` sets the physical render size. The benchmark defaults to 960 × 960. An explicit desktop size requests a fixed window. Compositor policies can override the request. Omit the flag to keep resizing enabled.
* In the desktop app `--hz 400` requests `AutoNoVsync`. Add `--smoke-frames 4295` for a timed windowed run. A compositor can present fewer frames than the app renders.
* `--throughput` requires GPU timestamp queries. It runs one tick, one reconstruction and one draw per submission, except with `--physics-only`. It drains 30 warmup submissions, allows up to four in flight, waits for completion at the end and verifies the accepted substep count. The wall rate includes CPU work and queue overhead. GPU percentiles measure the interval between timestamps. Neither measures input latency or display refresh.
* Run validation, captures and CSV logging separately. The synchronized path can inspect every tick and recompute contact errors on the CPU. `--profile` on that path also reports GPU times. Use `--hz 60` to measure the original clock with the updated renderer.

### What changed

| Work per simulated second | 60 Hz preset | 400 Hz preset |
| --- | ---: | ---: |
| Integration steps | 240 | 400 |
| Coupled pressure, contact and tension iterations | 960 | 1,200 |
| Additional solid contact iterations | 1,440 | 1,600 |

The faster clock uses one integration step, three coupled iterations and four contact iterations per tick. Two coupled iterations failed the scoop compression check at 6.28%. The 5% limit is unchanged. The solver still processes 330 kernels and 5,556 cheese parcels at 3 mm spacing. Film pickup, drainage and spreading account for elapsed time. The changed integration and constraint schedule can change individual trajectories and the timing of strand breaks.

The original strand pass shaded all ten sectors of an end cap on one GPU lane. Distributing the sectors across the existing workgroup preserves the geometry and the sampling at each join. The density filter also publishes eight corner signs in the spare high byte of each filtered grid value. Surface extraction and strand joins can skip empty or interior cells without clearing every old vertex. All three clocks use these rendering changes.

### Radeon RX 9070 measurements

These release measurements used native wgpu on Linux with RADV GFX1201, seed 1, default ingredients, Hybrid coating, shadows, temporal filtering and both motion channels. Each offscreen frame includes a new physics tick. The scoop and orbit each ran for 4,000 ticks, the pull for 4,800. Orbit adds `--orbit --zoom 3.35`. The first 30 ticks are excluded from the rates. The table gives individual runs, with timings rounded to two decimals.

| Size | Scene | Main samples | Frames/s | Physics mean (ms) | Total GPU p95 (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| 960 × 960 | Scoop | 4 | 472.6 | 0.81 | 2.38 |
| 960 × 960 | Orbit | 4 | 447.4 | 0.78 | 2.38 |
| 960 × 960 | Pull | 4 | 398.2 | 0.91 | 2.69 |
| 1920 × 1080 | Scoop | 4 | 451.6 | 0.78 | 2.59 |
| 1920 × 1080 | Orbit | 4 | 403.3 | 0.77 | 2.74 |
| 1920 × 1080 | Pull | 4 | 377.9 | 0.75 | 2.81 |
| 1920 × 1080 | Scoop | 1 | 496.9 | 0.78 | 2.22 |
| 1920 × 1080 | Orbit | 1 | 469.0 | 0.79 | 2.34 |
| 1920 × 1080 | Pull | 1 | 441.6 | 0.76 | 2.44 |

For more headroom on the close-up, add `--single-sample` to either executable. This disables 4× MSAA for color, depth and motion. It keeps multisampling on the lower-resolution cheese contact mask. Thin strand silhouettes can look rougher. The 1080p pull still took 2.95 ms at GPU p99 with this option. A high average leaves occasional frames over the 2.5 ms budget.

```sh
cargo run --release -p sim_bench -- --bowl --hz 400 --size 1920x1080 --scene pull --single-sample --throughput
```

With the original 60 Hz configuration at checkpoint `2a0533f`, a 960 × 960 scoop ran at 165.4 complete ticks/s using the same four-submission timing method in a profiling build. Physics took 4.16 ms on average and reconstruction took 1.24 ms. With the updated renderer at 60 Hz the scoop reached 191.6 ticks/s and reconstruction took 0.67 ms. At 400 Hz the physics-only scoop reached 1,279 ticks/s. A 400 Hz tick advances 2.5 ms of simulated time, while the 60 Hz tick advances 16.67 ms.

The 1920 × 1080 windowed smoke run with controls visible and 4× MSAA averaged 399.9 physics ticks/s and 399.3 redraws/s with new physics over 10.51 seconds after reset. With `--single-sample` it averaged 399.9 ticks/s and 399.9 redraws/s with new physics over 10.50 seconds. At 1883 × 2051 the app averaged 399.7 physics ticks/s and 360.0 redraws/s with new physics. The active display refreshed at 160 Hz. Workload and GPU timing vary between runs, particularly as threads form and break.

Separate per-tick checks measured worst post-projection p95 compression of 4.07% in the scoop and 4.30% in the pull. Worst pooled p99 overlap was 0.122 mm and 0.125 mm respectively. The scoop held at least 12 kernels and 175 cheese parcels, with zero kernels left at the 7.8 s check. The native GPU suite checks resting vibration, retention, release and three consecutive scoops at all three rates.

## Try a scoop

### Assisted controls

The spoon always manages its own depth and tilt. On a touch screen, one finger works like the left mouse button. For a finer desktop simulation, try this command.

```sh
cargo run --release -p sim_app -- --bowl --hz 400 --spacing 0.002 --single-sample --screen-fluid
```

**Move the cursor to aim.** The spoon returns to **Hovering** after a scoop, a pour, or a canceled dip. The same controls work whether the spoon is empty or full. The cursor grips the handle one third of the way from the dish to the far end. Aim a little above and to the right of the spot you want to stir in the default view. The handle points toward the upper right when viewed from above, even when you hover or dip at the rim.

1. Hold the left button. The spoon quickly tips from its 23° resting angle to about 44° before descending. Pressing the button keeps the same heading. Release while the panel says **Dipping** to cancel and return to hover.
2. When the panel says **Stirring**, move in circles or push through the cheese. To scrape the wall, drag along the outermost 2 mm of the spoon’s reach. After about 4 mm of travel along the edge, the spoon starts turning parallel to the wall. It keeps its grip through pauses and reversals. Move inward to return the handle to the upper right.
3. Release to level and lift. The spoon turns around the grip to scoop unless you were scraping the wall, in which case it lifts with the same heading. Once raised, it eases back to its resting angle so cheese can slide off slowly. Move the cursor up the screen for a higher lift. Hold right for a full pour and release to return to the resting angle. Press left again to start another dip.

| Other actions | Gesture |
| --- | --- |
| Return to hover | Scroll down or press **D** |
| Perform a full scoop | Scroll up or press **L** |
| Toggle pouring | Press **P** while raised |
| Orbit | Middle-drag or Shift-left-drag |

Horizontal movement follows the cursor on the next frame, without smoothing. The pivot can reach 42 mm from the center in the food. As it clears the rim, the reach expands to 160 mm so the handle can follow the pointer even in the foreground. The motor aims for 4 mm above the floor when stirring. Hover height varies from 62 to 110 mm to keep the dish over the skillet when the pointer allows. Near the edges or in a steep side view, the spoon can still sit away from the pointer. Orbiting or moving over the controls suspends tracking unless a stir is already in progress. Drag through the food before releasing for a fuller scoop. Physical contacts determine the actual depth and what stays on the spoon.

**Replay scoop** resets and plays the ten-second loop. Drag, scroll, use a spoon control or select **Take control** to steer from the current pose. Space pauses and R resets. Changing spacing or switching to dry corn rebuilds the scene. Start at 3 mm.

**Replay cheese pull** resets and plays a slower twelve-second loop with a closer camera. Watch the cheese peel over the rim, then pause around 5.5 s and orbit under the spoon. Only the motor target follows the replay. The solver decides which kernels come up, which threads form and when each one breaks.

**Ingredients** controls viscosity, wetting, cohesion, elasticity and cooling. A cooling setting of zero holds temperature and 20 advances thermal time twenty times faster than the mechanical clock. **Diagnostics** contains the particle and temperature views, timing, strand counters and, on desktop, **Save input trace**. The longest strand readout measures the distance between intact endpoints. It excludes broken ends.

Desktop traces record up to ten simulated minutes of motor targets and frame durations (`dt_ns`) since reset. Handle steering also records the cursor ray so the replay can account for actual height and tilt. Traces without that ray still target the pivot. Use the same starting configuration for replay. The benchmark reads each frame duration from the file. Older traces with `tick60`, `tick400` or `tick1000` require the matching `--hz`. Both `direct_xy` and the older `direct_hover` column are supported. Traces omit camera and material changes. GPU summation order can change individual trajectories.

## Isolating flicker

Start **Replay cheese pull** and open **Diagnostics**. Pause with Space near 5.5 s to inspect a single frame. Resume to check changes in motion. Hover over a switch for its effect.

| Group | What to try |
| --- | --- |
| **Scene layers** | Click **Solo** beside Strands, Webbing, Spoon or Skillet. Switch between solos, then click **Exit solo** to return to the previous mix. Editing a layer checkbox leaves solo and keeps the visible layers as your new mix. **Loose drops** controls the cheese surface outside the main grid, including spills on the counter. |
| **Lighting & materials** | For flashes on the spoon, try **Shadow map**, **Reflections** and **Specular highlights** individually. Disable **Surface lighting** to see base colors. Switch off **Cast-iron texture** to remove the skillet’s grain and seasoning. |
| **Cheese surfaces** | Check density smoothing, fluid normals, mesh relaxation and buildup at the spoon lip. Isolate flares, surface rise, blended joins, split fibers and end caps on stretched strands. |
| **Coating** | Toggle the spoon film, corn meniscus, retained glaze and fresh contact film independently. Hybrid also exposes its contact normals. |
| **Sampling & motion** | Compare temporal filtering, strand and fluid motion vectors, scene MSAA and contact-mask MSAA. When available, turn off **Reuse cheese mesh** to rebuild on every moving frame. At 1,000 Hz, test strand widening, coarser kernels and reduced shadow and contact sampling separately. |

Hiding a layer removes its triangles from the image, shadows and screen-space contacts. The simulation keeps running and the underlying fields still shape nearby liquid, joins and wet surfaces. For example, turning off the spoon leaves its load visible. Shading changes reuse the current mesh while paused. Geometry switches can rebuild it at the current tick. The temporal filter rejects history with different visual settings. Changing MSAA recreates the render targets and can briefly interrupt drawing.

**Restore visuals** restores the launch preset, including the sampling defaults for the selected clock and `--single-sample`. It preserves the camera, spoon, ingredients, time and pause state.

## Kernel occlusion culling

**Diagnostics → Sampling & motion → Kernel occlusion culling** starts on with single-sample rendering, including the 1,000 Hz preset, and off with 4× scene MSAA. Changing MSAA after launch leaves the switch alone so you can compare the two settings independently. The count above the controls includes offscreen kernels. It updates while orbiting a paused bowl.

The renderer builds an indexed skin for every kernel. Adjacent triangles share 74 vertices per coarse kernel or 314 at full detail. Physics, wetness, shadow casting and the Hybrid contact mask still use the entire bowl. Camera culling only skips work in the final shaded draw.

With culling enabled, the renderer first draws depth from the current camera. The GPU reduces every 8 × 8 tile to its farthest sample, including all MSAA samples. It projects the actual vertices of each kernel, including displaced coating, and pads the screen rectangle by one pixel. A kernel stays in the shaded draw if any overlapping tile could expose it. The GPU compacts the surviving indices in kernel order and reuses the depth buffer during shading. Small gaps can keep a hidden kernel in the draw. The test uses fresh depth on each redraw, so a turn or lift can reveal a kernel immediately.

### Cost on the RX 9070

These are mean GPU milliseconds for the benchmark's shadow and draw interval, including the depth prepass and visibility work when enabled. Each column used a separate release run at 1600 × 900 with 330 kernels and seed 1. The 1,000 Hz rows cover the first 960 ticks and the 400 Hz row the first 720 ticks, excluding 30 warmups. The last column is the number skipped on the final frame.

| View | Original triangles | Indexed | Indexed + culling | Skipped |
| --- | ---: | ---: | ---: | ---: |
| 1,000 Hz scoop, 3 mm | 0.278 | 0.267 | 0.268 | 230 |
| 1,000 Hz side, 2 mm | 0.262 | 0.250 | 0.257 | 274 |
| 1,000 Hz pull, 3 mm, 3.8× zoom | 0.400 | 0.392 | 0.313 | 242 |
| 400 Hz scoop, 3 mm, 4× MSAA | 0.539 | 0.493 | 0.520 | 217 |

The extra depth pass helped most at high zoom. A high skipped count alone is a poor predictor of speed because small kernels can be cheap to shade. These short runs measure a rendering stage. A separate 1,000 Hz bowl instance was running on the same GPU throughout these tests. Wall throughput under that shared load was 135–211 frames/s.

To time the indexed paths independently and capture matched images of a moving lift, run the following. The paired capture shares one simulation and uses separate temporal histories. Files with `-unculled-` in the name are the reference images.

```sh
cargo run --release -p sim_bench -- --bowl --hz 1000 --size 1600x900 --scene pull --zoom 3.8 --steps 960 --throughput --kernel-culling
cargo run --release -p sim_bench -- --bowl --hz 1000 --size 1600x900 --scene pull --zoom 3.8 --steps 960 --throughput --no-kernel-culling
cargo run --release -p sim_bench -- --bowl --scene pull --orbit --size 1024x576 --capture /tmp/corn --sequence --capture-every 15 --compare-culling
```

## Inspecting the cheese

Select **Replay scoop**, set **Zoom** near 4 and pause with Space as the spoon clears the surface. Shift-drag to inspect the sides. **Diagnostics → Coating** defaults to **Hybrid**. The shader rounds the edges of visible cheese contacts and adds a glossy film to the corn. A small wetness record on each kernel keeps the glaze on the same side as the kernel rolls out of the pool.

Select **Mesh** for the original displaced coating. When switching from Hybrid, the mesh starts from the kernel's current directional wetness. For an independent comparison from the beginning of the replay, use the benchmark below. Turn off **Show cheese coating** to hide the film on the corn, the meniscus where corn meets the pool and the wet patches on both sides of the spoon together. Switching views while paused leaves the recorded wetness and pose intact. Particle and temperature views hide the effects.

Direct cursor motion is divided across the physics substeps of the current frame. Cheese near the steel resists sliding relative to the moving contact point. A short-range attraction also pulls separating cheese back towards the spoon, losing strength as the gap opens and releasing by 0.95 mm. This allows a load to creep towards the lip during a tilt while some cheese clings underneath. No kernel or parcel is locked to the spoon.

A thin smear on both faces of the spoon fades over several seconds of simulation time after contact. This visual history is stored on the spoon vertices, leaves particle mass unchanged and starts clean on reset or checkpoint load. Hiding the spoon film only changes its visibility.

**Ingredients → Wetting** changes the actual contact forces, pickup rate and meniscus. Setting it to zero clears the film on the next accepted tick. Use the diagnostic switch for a reversible comparison. A fresh bowl starts with clean kernels. The first few ticks deposit cheese wherever the skin is immersed.

**Diagnostics → Sampling & motion → Temporal filtering** is on by default. Toggle it during a replay to compare shimmer along kernel edges and highlights on the cheese. It works with either coating mode. **Strand motion vectors** and **Fluid motion vectors** are both on by default. During **Replay cheese pull**, watch the cheese slide off the spoon around 9 s. Toggle **Fluid motion vectors** to compare the pour while keeping strand tracking on. Disable both motion switches to keep camera tracking alone. Particle and temperature views bypass the filter.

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

### Experimental screen-space bulk fluid

Use **Diagnostics → Cheese surfaces → Screen-space fluid (experimental)** to switch while paused, or launch with `--screen-fluid`. Restore visuals returns to the launch choice. The surface mesh remains the default. Particle and temperature views keep their original rendering.

```sh
cargo run --release -p sim_app -- --bowl --hz 1000 --spacing 0.002 --single-sample --screen-fluid
cargo run --release -p sim_bench -- --bowl --hz 1000 --spacing 0.002 --single-sample --size 1600x900 --scene scoop --steps 8001 --zoom 1.7 --compare-screen-fluid --sequence --capture-every 20 --capture /tmp/bulk
```

Compare `/tmp/bulk-mesh-scoop-4000.ppm` (mesh) with `/tmp/bulk-scoop-4000.ppm` (projected). Each tick, the benchmark copies the same accepted particles, links, strands, spoon and coating to a second bowl on the GPU. Both renderers maintain separate mesh caches and temporal histories even between captures. Add `--capture-from 3900` to start writing later in the sequence. The final frame is always captured.

The [projection pass](../sim_core/src/bowl/screen.wgsl) keeps a 192 × 192 top-down grid fixed to the bowl at 1 mm spacing. This keeps the pool continuous at shallow viewing angles. It clips each elongated particle footprint against the spoon and filters depth, thickness and motion in two directions. If only the top of a column crosses the underside of the steel, the column ends at the contact plane. A column entirely on the wrong side is discarded. At a depth break the renderer chooses the triangle diagonal that avoids bridging empty space. The pool participates in the same lighting, kernel occlusion, contact film and temporal filtering as the rest of the bowl. Its particles cast shadows from the light's point of view.

Before lighting, the renderer uses backward parcel motion to sample normals, occlusion and browning from the last distinct rendered tick. It rejects history across mismatched tick intervals, large depth changes and opposing normals. Turning off temporal filtering or fluid motion disables this extra filtering as well. Orbiting while paused never accumulates extra samples.

#### Lifted cheese and drips

A single depth layer tended to fill the gaps between falling drops and inflate the edge of the spoonful. The projected mode now uses the same [3D surface net](../sim_core/src/bowl/surface.wgsl) as the mesh renderer for lifted cheese and spills. This includes the underside of folds, attachment geometry, thickness, motion vectors, refitting and shadows. The pool remains visible under a lifted spoon. Removing the camera-facing grid reduces the extra GPU buffers at 2 mm from 26.3 MiB to 5.5 MiB.

The mesh takes over at solid grid samples 4.5 mm above the estimated fill level or outside the skillet wall, following the curve below the 72 mm rim radius. The projected footprint and its shadow fade over the next 1.1 parcel spacings. The density filter marks the cells that need mesh vertices, including a band for smoothing. Within 34 mm of the spoon center, the renderer also keeps the 3D contour alongside the projected pool. This covers the sides of steep wakes and folds that expose submerged corn during a fast stir. The local mesh shares the same motion and refit data as the lifted cheese. The projection remains intact across the patch boundary. The overlap is approximate, so a fold very close to the pool can still flatten into the projected layer. Strands and webs keep their own geometry. The choice of renderer has no effect on the solver.

To check the airborne silhouette against a full mesh on the same ticks, run

```sh
cargo run --release -p sim_bench -- --bowl --scene scoop --side --zoom 1.85 --hz 400 --spacing 0.002 --single-sample --size 1600x900 --steps 2881 --compare-screen-fluid --sequence --capture-from 2640 --capture-every 8 --capture /tmp/drips
```

On the RX 9070, the 348 × 316 crop starting at pixel (700, 90) around the lip and falling cheese matched the full mesh in all 31 frames. The previous two-grid renderer averaged 5.88 levels of absolute difference per 8-bit RGB channel in the same crop. Each version ran its own scoop with a matched mesh reference. This comparison excludes the pool, whose appearance intentionally differs from the mesh.

Two eight-second offscreen scoops per version ran in opposite orders at 1600 × 900, 2 mm spacing, single-sample with `--screen-fluid --throughput` and the default camera. Mean wall throughput stayed close to the previous renderer. Reconstructing the lifted mesh costs more on rebuild frames. The smaller projection saves GPU drawing time on every frame.

| Clock | Surface | Mean wall frames/s | GPU p95 range (ms) |
| --- | --- | ---: | ---: |
| 400 Hz | Two projections | 674 | 1.926–1.970 |
| 400 Hz | Projected pool and meshed drips | 677 | 2.043–2.052 |
| 1,000 Hz | Two projections | 1,104 | 1.294–1.298 |
| 1,000 Hz | Projected pool and meshed drips | 1,104 | 1.398–1.444 |

#### Earlier two-grid grazing angles and temporal stability

A paired test rendered the previous single camera-facing projection and the two-grid revision from identical accepted states with independent histories. It used 400 Hz, 2 mm spacing, 1600 × 900 and single-sample rendering. The [flicker check](#checking-flicker) measures mean deviation from the two neighboring frames in 8-bit RGB levels across the full frame. The numbers include real motion.

| Scene | Frame range | Zoom | Previous | Revised | Reduction |
| --- | --- | ---: | ---: | ---: | ---: |
| `stir --side` | 540–619 | 2.25 | 0.19590 | 0.15857 | 19% |
| `stir` | 540–619 | 2.25 | 0.25125 | 0.23314 | 7% |
| `pull` | 1700–1779 | 2.00 | 0.07075 | 0.06443 | 9% |

Use the following command to inspect the low-angle stir against the default mesh. The benchmark's `--compare-screen-fluid` reference is always the mesh. The single-projection comparison above used a temporary build with the earlier shader.

```sh
cargo run --release -p sim_bench -- --bowl --scene stir --side --zoom 2.25 --hz 400 --spacing 0.002 --single-sample --size 1600x900 --steps 620 --compare-screen-fluid --sequence --capture-from 540 --capture-every 1 --capture /tmp/side
```

#### Cost of the two-grid revision on the RX 9070

These are ranges from two runs of the eight-second scoop per version and rate. Both versions used `--screen-fluid --throughput --spacing 0.002 --single-sample --size 1600x900`. The second pair ran in reverse order. The shadow and draw interval includes the projections and their filtering. The wall rate includes physics, command submission and one offscreen frame per tick.

| Clock | Projection | Mean shadow + draw (ms) | Mean total GPU (ms) | Wall ticks/s |
| --- | --- | ---: | ---: | ---: |
| 400 Hz | Previous | 0.422–0.438 | 1.718–1.799 | 416–509 |
| 400 Hz | Revised | 0.454–0.466 | 1.762–1.800 | 395–423 |
| 1,000 Hz | Previous | 0.317–0.318 | 0.967–0.969 | 760–817 |
| 1,000 Hz | Revised | 0.348–0.352 | 1.000–1.018 | 709–746 |

The revision added about 0.03 ms to the mean GPU draw interval at both rates. Wall throughput varied considerably. One revised run fell just below 400 ticks/s.

#### Earlier RX 9070 comparison with the single camera-facing projection

The following ranges cover two eight-second offscreen scoops per mode on RADV, in mesh, projected, projected, mesh order at each rate. The benchmark verified every tick and excluded 30 warmup ticks. Each tick rendered one frame. Use `--throughput` separately from captures. Camera projection runs in the **shadow + draw** interval, so the reconstruction timer alone overstates the saving.

```sh
cargo run --release -p sim_bench -- --bowl --scene scoop --hz 1000 --spacing 0.002 --single-sample --size 1600x900 --steps 8000 --throughput
cargo run --release -p sim_bench -- --bowl --scene scoop --hz 1000 --spacing 0.002 --single-sample --size 1600x900 --steps 8000 --throughput --screen-fluid
```

For the 400 Hz comparison use `--hz 400 --steps 3200`.

| Clock | Surface | GPU mean (ms) | GPU p95 (ms) | Wall ticks/s |
| --- | --- | ---: | ---: | ---: |
| 1,000 Hz | Mesh | 0.990–1.003 | 1.700–1.706 | 814–833 |
| 1,000 Hz | Projected | 0.965–0.971 | 1.558–1.560 | 850–852 |
| 400 Hz | Mesh | 1.769–1.770 | 2.565–2.578 | 473–475 |
| 400 Hz | Projected | 1.728–1.738 | 2.408–2.413 | 464–473 |

The mean GPU saving was about 3% at 1,000 Hz and 2% at 400 Hz. Wall throughput barely changed at 400 Hz. Neither view sustained 1,000 ticks/s in these runs.

For the [flicker check](#checking-flicker), use the same 1,000 Hz comparison settings with `--capture-every 1` and the indicated frame ranges. Each pair measures 64 consecutive full frames, including actual motion, in 8-bit RGB levels. Lower values mean less variation.

| Scene | Frame range | Zoom | Mesh | Projected |
| --- | --- | ---: | ---: | ---: |
| `rest --settle 2300` | 36–99 | 2.25 | 0.00453 | 0.00447 |
| `stir` | 1436–1499 | 2.25 | 0.12129 | 0.13000 |
| `pull` | 4336–4399 | 2.00 | 0.02264 | 0.02811 |

At rest the two were close. During the stir and lift, variation increased by 7% and 24% respectively. Those measurements predate the two-grid revision.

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

Within the same shell, use the following commands. `--steps` counts ticks at the selected rate. It defaults to the file length for a recorded replay, twelve seconds for `pull` and ten seconds for other scenes. The default rate is 60 Hz. Set the desired output prefix under an existing directory.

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
* Use `--seed`, `--spacing` (metres), `--kernels`, `--substeps` and `--iterations` to vary resolution and cost. `--no-wetting`, `--no-links` and `--dry` isolate interactions. Use `--overhead`, `--side` or `--orbit` to change the view. Set `--camera-yaw` in radians for a fixed view, and `--zoom` between 0.8 and 5. With `--orbit` the camera starts at the chosen zoom and pulls back during the lift. Add `--points` or `--temperature` for diagnostics. Sequences write PPM frames every half second and at completion. At 60 Hz, use `--sequence --capture-every 2` for 30 samples per simulated second.
* At 60 Hz with no `--iterations` override, the benchmark schedules at least 16 coupled passes per tick and at least three per substep. Two, three and four substeps use eight, six and four iterations each. An explicit override still sets the exact count per substep. Too few iterations at a long timestep can leave the bed compressed and oscillating. To load a checkpoint written with the previous default, pass `--iterations 3` with the original substep count.
* `--settle` runs untimed ticks before the trace. `--save-start` creates a versioned binary checkpoint after settling and before the first timed tick. `--load-start` restores particles, motor, links, knots, history, counters and temperatures. Use locally generated checkpoints with matching configuration. Version 5 stores directional wetness and the mesh history when valid. The loader preserves version 4 mesh coverage and samples its poles and equator to initialize Hybrid. Regenerate snapshots older than version 4.
* `--accept` checks the standardized scoop. The center must stay at least 100 mm above the floor throughout the one-second hold. The same three or more kernel IDs must remain inside and connected to the spoon on every tick of the hold. The [CPU check](../sim_bench/src/bowl/audit.rs) starts at proxies touching the spoon and follows contacts inside its moving volume, with 0.1 spacing tolerance. It checks proximity and identity. It cannot establish load-bearing force. Wet runs also require cheese inside the spoon. By 7.8 s the kernel count must have fallen by at least half from the minimum hold count. The seed script runs this gate with physics only.
* `--audit` rebuilds spatial bins on the CPU from final positions. It reports p99 over overlapping kernel–kernel and kernel–cheese proxy pairs, both separately and pooled. It excludes the two proxies on the same kernel. It separately estimates distances to the finite spoon, grip and revolved skillet wall using the final poses. The spoon check solves for the nearest surface point and minimizes along the elliptical rim when necessary. It also recomputes p95 positive density excess over the reference sum 5.1 for parcels with support of at least 4, weighting parcels by their remaining bulk fraction. This estimates interior compression. CSV columns and the first summary line still show shader estimates from before the final density and contact corrections. Both reports use the worst sampled frame for each statistic.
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

The renderer uploads the skillet and cork trivet once and reuses their indexed mesh for lighting, shadows, depth and coating contacts. The cooking surface follows the same circular floor and wall used by the spoon and food solver. The rounded contact surface extends over the two pour lips. The inside stays circular for smooth scraping. The handle is visual only. Food that clears the rim can land on the trivet or the lower counter. The trivet has a vertical side and a 1 mm rounded shoulder. Parcels and kernel lobes slide around the shoulder and press sideways against the edge, so crossing the cork footprint from the counter no longer lifts them by 8 mm. A large correction that would cross the wall below the rim is shortened on the side where the particle started.

The [cast-iron shader](../sim_core/src/bowl/cast_iron.wgsl) uses three masks in the mesh to distinguish exposed edges, the cooking surface and the grip. A three-dimensional height field gives the casting its grain. Its gradients tilt the shading normals across the lip and around the hanging hole. As the grains become smaller than a pixel, the shader fades the relief into a broader reflection. The oiled cooking surface catches a tighter highlight than the seasoned exterior. Compare them under **Diagnostics → Lighting & materials → Cast-iron texture**. The **Table** layer includes the cork trivet and marble counter.

[Scene generation](../sim_core/src/bowl/scene.rs) places 330 kernels in layers with seeded rotation and fills the remaining space from the bottom with about 150 mL of cheese. At 3 mm spacing this gives 5,556 cheese parcels and 660 corn proxies. The [cast-iron skillet](../sim_core/src/bowl/skillet.rs) has a 70 mm inner radius, a 17 mm curved transition and a 23 mm high rim. A 36 × 52 mm parabolic spoon has two sides, a lip and a handle. Position is in metres, time in seconds, temperature in degrees Celsius. The default is already molten.

By default, [mechanics](../sim_core/src/bowl/physics.wgsl) runs four substeps per 60 Hz tick. Each substep starts with four coupled iterations for density, elasticity and contact. A bounded pressure multiplier carries part of the density error into the next substep. Six additional iterations resolve solid contacts with no extra tensile or wetting forces. Each kernel consists of two constrained sphere centers. The contact correction accounts for how much motion along the kernel axis transfers to the other center. Off-center pushes turn the kernel. The spoon motor estimates the closest point on its finite parabolic surface or elliptical rim. It uses the previous pose to resist crossings. If the bowl blocks food motion, a parallel reduction finds the largest blocked displacement and backs off the tool before the next solve. During insertion a second correction uses opposing particle and spoon penetration. Force and pitch torque feed the next motor update. Short-range wet shear tracks the relative motion of the contact patch.

A fresh bowl containing cheese ramps the gravitational load up over 0.2 s so the initial layers settle without hitting the floor together. Each coupled pass applies 58% of the summed pair correction. The pressure estimate retains part of the previous substep’s support and its upper limit scales with the predicted gravitational displacement in parcel spacings. Viscous drag acts on relative motion during projection, so two parcels moving together are free to travel at the same speed. The link solver relaxes its tensile multiplier separately.

Each kernel has an effective mass of 0.36 g, split equally between its two proxies. The wet film resists sliding and separation within 0.64 parcel spacings of the kernel skin. Both materials share the correction according to their masses. The attraction falls to zero at hard contact so it does not press a parcel through the skin. During each coupled iteration the spoon also backs off if its push would trap food against the skillet.

During a pour, mature links resist increases in length over the current substep. The added drag vanishes for closing links and rigid motion, and weakens as the cheese thins into a long neck. A bounded force pulls cheese along with the steel near the contact patch. It fades out over the first millimetre of separation, allowing the load to peel off the lip.

The GPU packs particles into 6 mm cells. Each cell starts with its corn proxies so thread collision can skip the cheese. Each candidate list starts with potential solid contacts. Cheese parcels group the remaining corn proxies directly after those contacts, so the solver can process the cheese-only tail without testing material type. Each parcel uses one GPU lane. Each corn proxy splits its longer list across 16 lanes, which combine the forces, maximum overlap, velocity, heat and rolling terms. This changes floating-point summation order and can change individual trajectories. The material laws and iteration counts stay the same.

Candidate lists retain their original padding. At 60 Hz they use 1.65 mm of padding and rebuild at the start of every tick. At 400 Hz they use 0.95 mm of padding and at 1,000 Hz they use 0.75 mm. Both faster presets can reuse a list across ticks. In every preset, movement beyond half the padding triggers a rebuild before the next query. A full scan handles lists longer than 192 for cheese or 384 for corn. The dense-cluster regression checks that 200 coincident samples each see all 200 density contributions.

Each parcel owns up to three tensile links. Incoming adjacency is uncapped. Link tension uses compliant constraints and exponential relaxation. Separation of an existing, mature link with weak transverse support can initiate a thread. Atomic claims allow at most one thread per endpoint. Each endpoint contributes 30% of its volume. Five moving knots share the resulting 60% parcel volume. They respond to gravity, axial projections and collision. Extension beyond six times the original length accumulates damage. As the rest length catches up, damage can slow to 35% of the original rate. Extreme stretches retain the full rate. A rupture opens the center region and the two ends retract. Reclustering or completed recoil returns mass, momentum and heat to the endpoints. These links are a coarse material approximation. The [continuum material lab](continuum.md) and [research comparison](mozzarella-research-followup.md) remain independent.

Stirring can stretch a link between two parcels in the pool. It stays an ordinary elastic link until at least one end clears the fill by two parcel spacings or leaves the bowl. A free strand can merge back into the liquid after 80 ms when both ends and all five knots drop below the lower threshold, half a spacing below the extraction threshold. This lets a long strand settle back into the pool even when its endpoints are far apart. A raised middle knot keeps a strand draped over the spoon intact.

The solver estimates the fill from the original cheese volume and the displaced volume of the kernels over a disk of radius 67 mm. For the standard bowl this gives about 19 mm. The estimate works without rendering and stays independent of the camera and diagnostic switches. It can suppress short low pulls over a local hollow, or allow a strand on a tall mound of cheese.

### Coating and rendering

The [stainless spoon](../sim_core/src/bowl/spoon.rs) is a single closed mesh with 1,802 vertices and 3,600 indexed triangles. The mesh concentrates detail around the rolled lip, narrow neck and grooves in the flared grip. The bowl uploads it once. On each reconstruction the GPU moves the vertices with the spoon and samples the cheese film on the underside. Color, shadows, coating and kernel occlusion use the same posed mesh.

The center of the spoon follows the contact solver’s 10 mm deep paraboloid. The tapered lip and shoulders differ slightly from its elliptical boundary. The grip curves away from the straight collision capsule above the bowl, so contact at the far end of the handle is approximate. The steel reflects an analytic approximation of the room, tabletop and food.

Once per accepted tick, [the wetness update](../sim_core/src/bowl/physics.wgsl) measures nearby cheese in six directions fixed to each kernel. It counts each parcel once per direction using the nearer of the two corn proxies. Exposure and dwell time control pickup. The upper side drains faster, and cooling slows drainage. [The kernel shader](../sim_core/src/bowl/common.wgsl) blends the six values using squared normal components. The resulting glaze follows the material frame even when the kernel is hidden. Camera movement, paused draws, skipped draws and rejected ticks leave the wetness history unchanged.

For fresh contacts, [the screen-space pass](../sim_core/src/bowl/coating.wgsl) records visible cheese coverage, camera depth and normal at one third of the output width and height. Corn, cast iron and steel occlude the cheese. Each visible corn fragment samples a 3 mm disk projected through the current camera. Samples fade to zero at 3.5 mm of three-dimensional separation so distant cheese behind the spoon has little influence. [Lighting](../sim_core/src/bowl/lighting.wgsl) blends the contact normal, opacity and gloss with the retained glaze. Hybrid leaves the kernel silhouette unchanged. Fine contacts can vary with viewing angle or disappear at the edge of the screen.

The **Mesh** reference keeps 314 coverage samples on 13 rings and two poles. It models spreading and downhill flow and displaces the skin by up to about 1 mm. The renderer reserves space for these samples so it can switch modes live. Hybrid skips their update. The six directional values continue to update in either mode.

Both modes use [surface extraction](../sim_core/src/bowl/surface.wgsl) to filter parcel density at 2 mm spacing. Kernel occupancy biases the isosurface near existing cheese, lifting a meniscus around the corn. Short tapers help pulled thread ends meet the pool. Surface nets relax like-facing neighbors and estimate optical depth inward until they reach air or corn. The lighting pass models light passing through thin strands and absorption over opaque corn separately.

To reduce shimmer during stirring, each parcel deposits density over a slightly wider area with a lower peak to approximate the average over a voxel. The renderer interpolates the eight corner gradients at the surface vertex so its lighting follows the crossing as it moves through a cell. In Diagnostics, **Density smoothing** applies a separate filter to the combined field. **Smooth fluid normals** blends the interpolated gradient with the mean corner gradient. Both switches can be off while the surface still follows the moving liquid.

Beyond the dense 112³ grid, a GPU hash table extends the same 2 mm lattice across the countertop. The renderer allocates entries for occupied samples and adjacent surface cells. A spill can straddle the grid boundary with shared density, normals, motion and wetting. Only particle diagnostics draw the individual parcel markers. The sparse extension reserves 65,536 slots and adds about 4.8 MiB with refitting enabled. The bench reports surface overflow if allocation fails.

The bed stays on a fixed grid up to 30 mm above the floor. Across the next four layers, the grid shifts to follow the actual translation of the spoon. Above the transition, a whole cell of travel only changes sample indices. This keeps a carried clump from repeatedly changing shape as it crosses cell boundaries. Density, occupancy, surface vertices, wet contact and strand joins share the same mapping. The shift applies to everything above the transition. Food rotating, slipping, falling or passing through the transition can still shimmer.

Coverage and the meniscus are visual approximations. They neither debit parcels nor add collision volume or payload. The contacts and thread ledger still operate on the underlying proxies and bulk masses.

### Pulled cheese

Each segment between a pair of neighboring knots or an endpoint and its closest knot must clear the skillet. The test clips each segment to the height of the rim and compares its ends against the curved wall. It skips the gap in a broken thread. A strand can hang over the rim with both ends below it. If a segment cuts through the iron, the renderer suppresses that pull immediately and the next physics step credits its mass, heat and momentum back to the endpoints.

On a full rebuild, a GPU pass collects the indices of active strands. Up to 512 workgroups walk this list in strides until all the strands have been built. Once their roots are available, the same storage holds potential web links between intact roots. This avoids launching a full workgroup for every unused link slot and preserves the tessellation and motion history of each live strand. The list uses three spare words per parcel, one per possible outgoing link.

[The strand mesh](../sim_core/src/bowl/filaments.wgsl) follows the five simulated knots between two parcels. If an intact pull straddles the steel, [the surface pass](../sim_core/src/bowl/surface.wgsl) guides two control points over the elliptical lip and blends back toward the simulated tail. It uses this path for shading too. The particle view exposes the original knots. Each pull uses up to 60 Hermite intervals. Each span gets two, each end gets two more and a guided bend gets six more. The remaining intervals are distributed by length. Ten vertices around each section form a gently twisting ellipse, aligned across the lip at contact.

The initial bed is seeded from the bottom up. A fraction of the upper parcels carry a toasted color that travels with them. The renderer averages this pigment using the same weights as surface density, then shades only exposed upward faces. The temperature diagnostic uses the same storage for the simulated temperature. Browning is an appearance choice and has no effect on heat transfer.

The renderer estimates the volume of the tapered core and scales it to the material assigned to the thread. Stretch flattens the cross section. Some broad ribbons open along the grain, dividing their area between a wide strand and a finer fiber that rejoins it. Both follow the same simulated knots. The orientation and position of the opening stay fixed in material coordinates. As damage accumulates the neck narrows and its shoulders swell, especially on the downhill side. At rupture the renderer sweeps and caps the pieces separately. Two knots retract toward one end and three toward the other. Each piece gets its corresponding share of the thread volume.

[A second mesh pass](../sim_core/src/bowl/webs.wgsl) draws curved films at shared roots. Each intact pull records nine samples along the main branch at each end. A short bulk link between two endpoint parcels can support a film if the pulls align and stay in order across those samples. The film recedes as the link stretches or either strand approaches rupture. A redraw clears all root markers before sampling, so a broken thread cannot leave a stale film. The particle view omits the films.

The pool rises around each pull where the strand overlaps liquid density. This forms a meniscus while leaving fine threads in air below the grid resolution. The same strand occupancy field softens shadows within a bundle, shapes a wet patch on the underside of the spoon and thickens the film where strands touch corn. Only the corn retains a coating history.

The strands widen where they meet liquid and taper away from it along their length. At each join the renderer estimates a tangent plane from nearby surface samples, ignoring empty cells and opposing faces. The strand, its cap and any connecting sheet gradually inherit the pool's normal, occlusion, optical thickness and browning. All use the same ivory material and light transmission. The thinnest exposed regions also catch a narrow highlight along the pull. Fine grooves fade near the pool and as their spacing approaches a pixel.

The extra fibers, webs, flared roots and wet spoon patches are visual approximations. They add no mass or collisions and leave rupture timing unchanged. Narrow gaps and folded ribbons can still overlap, particularly where a pull emerges past the spoon lip.

For a close view during the lift, use `--bowl --settle 60 --steps 231 --side --zoom 4 --capture /tmp/pull` with `sim_bench`. The GPU mesh tests check unit normals, the opening in a ribbon, thinning, end caps and a gap after rupture. A two-strand fixture also checks that the arch disappears for unrelated, crossing, widely spaced or broken pulls and respects diagnostic views.

### Frame scheduling

The desktop and browser apps sample the assisted spoon and advance physics once per acquired, unpaused frame. The elapsed interval is clamped to 0.25–33.33 ms to bound solver work after a stall and keep very small steps numerically stable. The solver splits this interval evenly into steps of at most 4.3 ms at 3 mm spacing or 2.5 ms at 2 mm spacing. The apps discard excess time after stalls. Pausing freezes the simulation with no backlog. A rejected update restores a GPU snapshot and retains the failure ID until reset.

The renderer reuses the world mesh across camera-only redraws and reads a small asynchronous status buffer. Motion history follows distinct rendered frames independently of the number of solver substeps. The desktop `--hz` option selects presentation and rendering defaults. The fixed rates reported in the performance tables refer to `sim_bench` or historical desktop measurements.

[Strand motion](../sim_core/src/bowl/motion.wgsl) follows a point along and around each ribbon. The previous sections store centers, ellipse axes and the split between fibers. The renderer interpolates them at the new material coordinates even when the tessellation changes. Vertices carry a backward displacement in two-micron units, a one-to-eight-tick interval and a branch ID. Newly formed, rerouted and broken pulls reject earlier history. Webs between strands, kernels, steel and cast iron use camera reprojection alone.

[Fluid motion](../sim_core/src/bowl/flow.wgsl) follows parcels between the last two distinct mesh builds. It tracks the centers of the extra density patches at each strand foot and over the spoon lip separately. Each source contributes its density weight, backward displacement and squared displacement to the same grid samples as its density, with the same clipping at the steel. The surface samples this field alongside the toasted color. A multi-tick draw stores the mean displacement per tick. The resolve multiplies by the recorded interval to recover the full motion.

Reconstruction reserves five 32-bit channels per grid point and three pairs of positions per cheese parcel, about 27 MiB extra at the default spacing. The motion switches control history reuse at draw time. They leave the fields available so comparisons can share a single mesh and a paused view can change immediately.

When nearby parcels move in different directions or much of the surface has no prior match, confidence falls. A steady patch retains a little more history. Subpixel movement fades in between 0.04 and 0.35 pixels so slight movement in the settled bed does not keep resampling its highlights. Fluid has its own surface ID. Freshly exposed spoon pixels reject fluid history even at nearly identical depth and color. The vectors approximate the motion of a remeshed surface. Fast-moving thin sheets, impacts and a change from fluid to strands can still lose history.

After shading and before the UI, [the temporal filter](../sim_core/src/bowl/temporal.wgsl) selects motion and depth from the same nearest covered sample. It projects the earlier position into the previous camera and checks each of four taps for matching surface ID and depth. Partial coverage reduces reuse at thin edges. Large changes in color, depth or camera position reduce reuse further. The current pixel and its four neighbors bound the old color to limit trails.

[History management](../sim_core/src/bowl/temporal.rs) alternates two sets of color, depth, ID and coverage images. Repeated draws of a paused tick read the same prior image. Reset, checkpoint load, resize, changes to coating appearance or either motion switch and gaps longer than two ticks at 60 Hz or eight ticks at higher rates start fresh. History stays out of the solver and checkpoints.

## Limits and open work

* This remains an opt-in prototype. Keep the old modes for comparison. The ten-seed payload check, a benchmark that completes, a passing material ledger and a fast display each test a different property.
* Two constrained proxies approximate a rotating kernel. Axial spin affects appearance only. The collision solver still uses paired spheres. The tool uses prior-side tests and bounded motion, not complete continuous collision detection. The shaft is a capsule. Corn and cheese can still overlap under load. Finite iterations allow local compression. The independent audit excludes thread contact, tool–skillet contact and continuous paths between samples.
* The bulk approximation uses a sparse link network with one relaxation time, not the continuum laboratory's four-mode tensor law. Short-range wetting permits slip. There is no fitted dwell-time or separation-work law. The mixed bowl has no matched physical reference measurements. Quantitative cooking predictions, held-out comparison and a full resolution study remain open.
* A thread is a reduced model with five knots, a lumped axial constraint at its endpoints, knot contact and a central break. It cannot adaptively split, handle general sheets, resolve all midspan collisions or deposit independent droplets. Knot dynamics do not transmit full bending and contact reactions back to the bulk. The count check does not prove exact energy, angular momentum, heat or occupied-volume conservation.
* Bulk parcels use isotropic splats with directional tapers at strand attachments. Thin gaps near the resolution limit can merge. Surface extraction has finite vertex and sparse sample budgets. The bench checks for overflow. Visual inspection at more angles, extended manual use, end-to-end input latency and performance on additional devices remain to be checked.

## Hybrid coating validation

The [GPU tests](../sim_core/src/bowl/tests.rs) wet one side of a kernel, turn it over, remove the cheese and check drainage in both modes. A render test compares nearby cheese, distant cheese and steel at two zoom levels. The checkpoint test covers reset, reload and invalid coverage data.

In one 960 × 960 release run on a Radeon RX 9070, the 600-tick scoop with `--settle 60 --orbit --zoom 3.35 --accept --check-contacts --profile` held at least seven kernels and 109 cheese parcels, then released all kernels. The 720-tick pull also passed contact checks.

| Scene | GPU shadows and drawing, median | GPU shadows and drawing, p95 | Whole frame, p95 |
| --- | ---: | ---: | ---: |
| Scoop | 0.56 ms | 1.98 ms | 47.67 ms |
| Pull | 0.79 ms | 1.09 ms | 34.05 ms |

Drawing includes the screen-space contact pass. Whole-frame times include the solver. These measurements do not isolate the cost of the coating.

## Vibration checks

### Standing wave after a deep stir and lift at 400 Hz

The three pressure projections in a 400 Hz tick all read the previous tick’s pressure multiplier. After repeated deep stirs this delayed correction could sustain a vertical wave in the pool even with the spoon held clear. The solver now retains 70% of the previous multiplier and scales the current density error by 0.80 at 3 mm and 0.92 at 2 mm, interpolating between those spacings. Increasing the fine-spacing response further caused a few parcels beside corn to reverse direction every tick. The 60 Hz and 1,000 Hz presets retain their previous settings.

On the RX 9070, a recorded input with two bouts of stirring and lifting produced a roughly 30 Hz oscillation at 2 mm. Over the last 272 ticks of the 47.68 s replay, RMS vertical displacement per tick dropped from 31.35 µm to 0.68 µm. This measurement follows cheese parcels initially within 72 mm of the bowl axis and below 40 mm, excluding the raised spoonful. Reruns can differ as contacts and drips rearrange.

A separate rendering check started both builds from the same vibrating checkpoint at 47 s, then held the target still for another second. Across the following 80 frames, the [frame variation measure](#checking-flicker) fell from 0.0889 to 0.0161 levels per RGB channel at 1600 × 900, 2.75× zoom, single-sample and projected pool enabled. An independent ten-second 2 mm scoop audit sampled every 0.1 s and on the last tick. Worst sampled p95 compression was 4.61% and pooled p99 overlap reached 0.063 mm.

The [GPU regression](../sim_core/src/bowl/tests.rs) uses a synthetic circular sweep and lift at both spacings. It checks the signed average vertical step of the bed over 80 ticks to catch synchronized motion that a per-particle reversal check can miss.

```sh
cargo test --release -p sim_core standing_wave_at_400_hz -- --ignored
```

### After a clockwise stir

The [stir regression](../sim_core/src/bowl/tests.rs) drops the spoon into a 2 mm bowl, makes one clockwise turn over three seconds and holds the target in place for two seconds. It checks the active strand count, the two parcel debits per strand and vertical motion over the following 48 ticks at 1,000 Hz. A separate fixture checks a raised span, then lowers its middle knot and verifies the return of material, heat and momentum.

```sh
cargo test --release -p sim_core clockwise_stir -- --ignored
cargo test --release -p sim_core only_free_spans -- --ignored
cargo test --release -p sim_core crossing_the_fillet -- --ignored
```

In a seed 1 replay at 2 mm and 1,000 Hz on the RX 9070, 492 strands were still active two seconds after the turn in the earlier solver. Two runs with the updated 1,000 Hz solver had none. Over the next 96 ticks, the RMS change in a cheese parcel's displacement between successive ticks fell from 1.54 µm to 0.15 µm and 0.05 µm in those runs. This measures rapid changes in motion along all three axes and includes real settling. Results vary with particle ordering.

Suppressing extraction alone could still leave a pressure wave. The short steps now release stored pressure more quickly, and the spoon responds more gently to food jammed between moving neighbors. Food trapped against the pan wall still blocks the spoon.

The 3 mm replay also exposed a spurious collision as a kernel crossed a radius of 53 mm, the center of curvature of the bowl's rounded base. Clamping the length used to normalize the wall direction could move the apparent wall into the food. The flat base now includes the center itself, so the curved branch always has a nonzero direction. The boundary test checks that parcels just above the curve can cross this radius without moving sideways.

### Local motion in the particle view

When several neighbors push on the same particle, their combined corrections can reverse its vertical motion every tick. The solver softens the first 3% of a spacing in cheese pair repulsion and the final solid contact passes. It also excludes the first 1.5% from the extra push based on the previous overlap. Deeper impacts retain the original incremental response. The fine 60 Hz preset carries less pressure between substeps and uses a shorter prediction step to limit compression.

At 400 Hz, two kernels can pin cheese against the flat base. Both lobes of each kernel can then push the same parcel sideways in a single contact pass. The solver scales these paired corrections to 55% at the floor and smoothly restores full strength over the first 0.2 mm of clearance.

The [resting bowl test](../sim_core/src/bowl/tests.rs) checks each particle over 30 ticks after three seconds of settling. A reversal counts when successive vertical displacements have opposite signs and differ by more than 8 µm. The test also counts changes of direction over 90° when the displacement vectors differ by more than 8% of a parcel spacing, catching sideways motion along the floor. No particle may do this on 24 or more ticks. To catch slower oscillations, the test also limits how many cheese parcels repeatedly change their vertical displacement by over 16 µm.

In a separate seed 1 run at 1,000 Hz and 2 mm spacing, the most affected particle went from 142 qualifying reversals in 142 comparisons to one. At 60 Hz and 2 mm, the RMS change in vertical displacement across cheese parcels fell from 15.6 to 4.4 µm. Gradual settling and occasional rearrangements still occur. The extra substep raised mean GPU physics time from 7.72 to 8.91 ms in the 60 Hz resting bowl (median of three 200-tick runs with 30 warmup ticks, RX 9070, 1600 × 900). Independent checks at that spacing and rate measured worst per-tick p95 compression of 4.88% during a six-second stir and 3.93% during an eight-second scoop and pour.

### Earlier whole-bowl measurements

Repeated corrections could move food back and forth inside a single frame. With four substeps, the two directions partly cancelled by the time the renderer sampled the bowl. With three substeps the alternating displacement was visible between frames. The [resting bowl regression](../sim_core/src/bowl/tests.rs) measures both the final substep displacement and the change in displacement between successive ticks. It checks cheese and corn separately after three seconds at rest at all three rates, including the 2 mm presets and the two- and three-substep variants at 60 Hz.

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

A historical 265-tick stress run before the [fine-spacing fix](#fine-spacing) used 400 kernels at 2 mm spacing. It reached 41 simultaneous strands at least 30 mm long without draw overflow. Reconstruction took 0.63 ms p95. Physics reached 165.51 ms p95, well outside the real-time budget. The default uses 330 kernels and 3 mm spacing.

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
