# Corn cheese

[Play in a WebGPU browser](https://corncheese.org/)

## Interactive 3D skillet

The [GPU simulation](docs/bowl.md) serves corn cheese in a small cast-iron skillet. Orbit the camera and scoop up kernels and cheese strands with the steel spoon. Cheese gathers on individual kernel surfaces and drains as they turn. [Compare the coating](docs/bowl.md#inspecting-the-cheese) on a paused scoop. The existing continuum and legacy modes remain available. The [implementation plan](docs/interactive-bowl-plan.md) describes the targets and alternatives.

### Run with Nix

From this checkout, `nix run` launches the desktop skillet. `nix run .#web` serves the browser version at [localhost](http://127.0.0.1:8000/). Both use the locked dependencies and build without a development shell.

```sh
nix run . -- --spacing 0.002 --screen-fluid
nix run .#bench -- --bowl --scene scoop --steps 600 --accept --check-contacts
```

`nix build` produces `result/bin/sim_app` and `result/bin/sim_bench`, plus a Linux desktop entry. Use `nix develop` for the Cargo commands in this repository and `nix develop .#research` for the material experiments.

The skillet opens in white wireframe on black. Over five seconds the cork, cast iron, corn, cheese, spoon and tabletop fade into full color. You can interact throughout the fade.

[Aim with the pointer](docs/bowl.md#assisted-controls), hold and drag to stir, then release to scoop. Release early to cancel. Hold the right button to pour. Shift-drag or middle-drag to orbit. **H** toggles the menu, **Space** pauses and **R** resets.

Physics advances once per unpaused frame using elapsed time. The solver divides long intervals into smaller steps. On desktop, `--hz 400` and `--hz 1000` select rendering and presentation presets. The [benchmark](docs/bowl.md#400-hz-on-native-wgpu) still supports fixed clocks. Add `--intro` to a bowl benchmark to capture the reveal in simulation time. For [finer cheese](docs/bowl.md#fine-spacing), choose **Ingredients → Spacing → 2.0 mm** or add `--spacing 0.002` to either command.

### Browser build

Build the static site for deployment or start the packaged preview server on a custom port.

```sh
nix build .#web -o result-web
nix run .#web -- 8080
```

Open [the preview](http://127.0.0.1:8080/) in a WebGPU browser. On a touch screen, hold and drag with one finger and release to lift. Serve the contents of `result-web/` over HTTPS on other devices. The [browser and desktop apps](docs/bowl.md#frame-scheduling) share the wgpu solver and assisted controls.

If WebGPU is missing or cannot provide a device, WebGL2 shows the wireframe rotating without controls. If both APIs are unavailable, the browser still displays the compatibility message.

The wireframe follows the edges of the rendered triangles. During the fade it tracks the live simulation. While WebAssembly loads, a separate WebGPU pipeline draws a baked snapshot of the mobile preset. The WebGL2 fallback rotates that same snapshot. It includes the reconstructed cheese and kernel skins, so the food can shift slightly when the live simulation takes over. The build bundles the mesh and shared wire shader into `sim_app.js` so the public site needs only the HTML, JavaScript and WASM paths. After changing the opening camera, models or reconstruction, regenerate the snapshot on a machine with a working GPU using `nix run .#bench -- --bowl --opening-mesh sim_app/web/opening.mesh`.

`nix flake check` runs the workspace tests and validates the generated JavaScript and WASM. For a live GPU test on Linux, run `nix run .#check-web -- http://127.0.0.1:8080/` while the preview is running.

### Diagnostics

Press **H** to access **Replay scoop**, **Replay cheese pull** and the diagnostic tools.

To isolate flicker during a lift, open [Diagnostics → Scene layers](docs/bowl.md#isolating-flicker) and click **Solo** beside Strands, Webbing or Spoon. You can change lighting, surface reconstruction, coating and sampling while paused. **Restore visuals** keeps the current scoop.

**Diagnostics → Sampling & motion → [Kernel occlusion culling](docs/bowl.md#kernel-occlusion-culling)** skips hidden kernels in the camera color pass. Single-sample launches enable it by default. Diagnostics shows the number skipped as you orbit.

## Material-model research

The [mozzarella model-selection report](docs/mozzarella-model-selection.md) compares published experimental controls and explains why the evidence does not yet select a validated material law. The isolated [research harness](research/mozzarella/README.md) includes digitized data, provenance, held-out comparisons and a dedicated `nix develop .#research` shell. The [expanded investigation](docs/mozzarella-research-followup.md) corrects the literature account and tests broader relaxation spectra, with 17 additional fits.

## Cooling mozzarella continuum implementation

The new implementation is in `sim_core/src/continuum`. It simulates material deformation and stress memory with a bounded, positive four-mode relaxation spectrum. The preset spans 0.02–5.18 seconds at 70°C and remains uncalibrated. Start it with:

```bash
nix develop
cargo run -p sim_app --release -- --continuum
```

Left-drag moves the spoon, the wheel changes its height, Shift-wheel tilts it for pouring, and right-drag tilts/rotates the camera. Releasing the mouse leaves the spoon in place. Space pauses, R resets. The panel provides real-time/accelerated cooling, temperature hold, an overhead-view reset, a tensile specimen, and material controls.

The CPU reference solver runs on a worker thread, independently of the GPU renderer and input handling. The desktop pan starts at 24 mm mesh spacing; the Detail selector offers 18 mm and 12 mm settings, and headless experiments accept arbitrary spacing. This is a research prototype with uncalibrated material parameters, approximate contact, and incomplete demanding-interaction validation. See [the continuum implementation and validation boundary](docs/continuum.md) before interpreting its forces, timing, or appearance as predictions of real mozzarella.

```bash
cargo run -p sim_bench --release -- --continuum --scene scoop --spacing 0.018 --steps 360 --capture /tmp/cheese --sequence
cargo run -p sim_bench --release -- --continuum --scene tensile --spacing 0.008 --steps 600 --csv /tmp/tensile.csv
cargo run -p sim_bench --release -- --continuum --scene cooling --spacing 0.018 --steps 600
cargo run -p sim_app --release -- --continuum --smoke-frames 120
```

## Legacy GPU prototype

The following describes the older backend, retained as a comparison while the continuum implementation is validated. Pass `--legacy` to the app to select this backend. Legacy benchmark scenes remain selected by omitting `--continuum`.

A top-down, interactive **shallow 3D** pan of corn cheese in Rust and WebGPU (`wgpu`). Cheese particles, rigid corn, material bonds, neighbourhood construction, and surface reconstruction stay on the GPU. The desktop app uses `winit` and `egui`.

## Run

```bash
nix develop
cargo run -p sim_app --release -- --legacy
```

The existing Nix shell provides Rust, native window-system libraries, and the Vulkan loader. A compute-capable GPU is required. The legacy comparison is desktop-only.

- **Left-drag:** move the spoon through the food.
- **Scroll:** raise or lower the spoon while dragging; attached cheese lifts with it.
- **Space:** pause/resume.
- **R:** reset the selected scene.
- The panel selects pan, cheese-pull, kernel-pile, scrape-channel, and controlled tensile scenes and exposes material controls. The pull scene has a fixed clamp at its left edge. In the tensile scene, drag right to separate two grips; releasing holds their position.

A fixed 60 Hz simulation tick contains three substeps and five constraint iterations per substep, followed by two contact-polishing iterations in scenes with corn. `SolverConfig` exposes these counts. Rendering follows the display refresh rate. Catch-up is capped at two ticks per frame; under sustained overload simulation time slows instead of increasing the timestep or queuing unbounded work. The normal interactive path does not read particles back to the CPU.

## Implementation

- `sim_core/src/lib.rs`: deterministic scene generation, material parameters, GPU buffers, and dispatch scheduling.
- `sim_core/src/shaders/sim.wgsl`: count/scan/scatter spatial grid, unilateral PBF density constraints, implicit viscosity iterations, XPBD tensile bonds with rest-length relaxation/yielding/damage, swept spoon contacts and persistent breakable adhesion, rigid shape matching, and surface covariance.
- `sim_core/src/render.rs` and `sim_core/src/shaders/`: instanced corn meshes, cast-iron pan, particle/bridge depth and thickness splats, bilateral surface smoothing, and depth-aware composition with warm diffuse/specular shading and approximate contact shadows.
- `sim_app`: native window, fixed-step accumulator, controls, and surface recovery/resize handling.
- `sim_bench`: headless scripted scenarios using the **same solver and renderer** as the app, with explicit diagnostic readback and optional PPM captures.

Positions are in metres; z points upward. The pan's internal radius is 0.82 m (a deliberately enlarged simulation scale). Four sphere proxies per kernel share one fitted rigid transform; their individual contact corrections produce translation and rotation. Corn contributes approximate boundary volume to the density solve and receives reaction corrections and viscous drag.

Particles have stable IDs. Each cheese particle owns at most six outgoing material bonds selected by hashed pair ownership and proximity; incoming connections use an uncapped linked adjacency structure within the fixed edge allocation. Bonds persist independently of the fluid-neighbour radius, relax under sustained deformation, fail under extension/damage, and require consecutive contact before maturing. XPBD multipliers and position corrections use the same degree-based relaxation; rupture also tracks stretch relative to birth length. No float atomics or fixed-capacity per-cell neighbour arrays are used. The spatial grid is rebuilt after each position iteration.

Surface splats use bounded covariance-derived anisotropy. Stretched bonds render narrowing bridges, but these are **surface reconstruction elements, not additional physical strands or new simulated mass**. Adaptive strand-chain creation remains deferred as in the design. Screen-space smoothing preserves empty pixels, and reconstruction runs at half the output resolution with mask-aware upsampling.

See [the mozzarella physics mapping](docs/mozzarella-physics.md) for the relationship between numerical bonds and real cheese. This is an interactive material approximation, not calibrated food rheology. Finite-iteration density constraints do not guarantee exact volume conservation. Boundary-volume estimates, rigid collision proxies, adhesion, and scattering/shadows are approximate. Rendered corn geometry is slightly more detailed than its collision envelope. The camera is orthographic/top-down; the renderer reconstructs only visible surfaces.

## Validation and profiling

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
# GPU regression is opt-in so CPU-only environments can run the ordinary tests.
cargo test -p sim_core --release -- --ignored

# All five scenarios, with finite-state, speed/height, and pan-containment checks.
cargo run -p sim_bench --release
cargo run -p sim_bench --release -- --quick
cargo run -p sim_bench --release -- --scene pan --steps 600 --capture /tmp/corn
# Writes /tmp/corn-pan.ppm. Other scene names: pull, pile, channel, tensile.
# Add --sequence to capture every 30 ticks as well as the final frame.

# Open the real app, render frames, exercise window resizing, then exit.
cargo run -p sim_app --release -- --legacy --smoke-frames 12
```

Six GPU regressions check analytic XPBD corrections, contact and compression residuals, rigid geometry, bond persistence and consecutive-contact maturation, directional bias, spoon lift/release, and tensile necking/rupture at two substep counts. Diagnostic readbacks occur outside benchmark timing. Neck area and bond reaction are numerical proxies, not calibrated rheology. Benchmark timing includes submission, simulation, a 960×960 render, and a GPU completion wait. It is synchronized frame latency, not just CPU dispatch time or an isolated shader timer. GPU initialization and scene construction are outside the measured loop.

Measured results and the validation boundary are recorded in [docs/validation.md](docs/validation.md).

The 60 fps target must be checked on each intended device. Results from a discrete desktop GPU do not establish performance on integrated GPUs or mobile hardware. Resolution, particle spacing, kernel count, and dense contact behaviour all affect cost.

## Algorithm references

- [XPBD: compliant constrained dynamics](https://mmacklin.com/xpbd.pdf)
- [Unified Particle Physics for Real-Time Applications](https://mmacklin.com/uppfrta_preprint.pdf)
- [Particle-based Viscoelastic Fluid Simulation](https://diglib.eg.org/items/7cad7994-b781-40ce-ad04-0bf61dc94279)
- [Screen-space fluid rendering](https://developer.download.nvidia.com/presentations/2010/gdc/Direct3D_Effects.pdf)
- [Anisotropic fluid surface reconstruction](https://faculty.cc.gatech.edu/~turk/my_papers/sph_surfaces.pdf)
