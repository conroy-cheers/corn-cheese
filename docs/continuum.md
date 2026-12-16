# Cooling mozzarella continuum prototype

This is the new implementation of the cooling, three-dimensional mozzarella design. It is **not yet a validated replacement for the legacy interactive backend**. In particular, large scoop/stretch motions remain a more demanding test than resting cheese or a controlled tensile specimen. Pass `--continuum` to select this backend in `sim_app`; `--legacy` retains access to the old comparison backend. `sim_bench` requires `--continuum` for the new scenarios.

## Run and controls

```sh
cargo run -p sim_app --release -- --continuum
```

The pan has a 12 cm internal radius, 8 mm initial cheese depth, and 40 rigid corn kernels. All mechanics use SI units and double precision. Cheese and corn start at 70°C, the finite-capacity pan at 90°C, and the spoon/room at 22°C. This models food cooling after melting; it does not model melting solid shreds, evaporation, browning, or phase separation.

- Left drag: move the target of the physical spoon controller.
- Wheel: raise/lower the spoon. Shift-wheel: pour tilt.
- Release: retain the target; no cheese attachment is deleted.
- Right drag: camera yaw/tilt. The panel restores overhead view.
- Space: pause. R: reset.
- Panel: temperature hold, cooling time multiplier (1–20), tensile specimen and grip extension, material parameters, temperature overlay, and solver diagnostics.

The native scene uses 24 mm initial horizontal spacing; the Detail selector also offers 18 mm and 12 mm settings. The tensile specimen uses 8 mm. Thickness has three initial vertex layers. Mesh spacing is a numerical resolution, not a molecular length or strand diameter. Use `sim_bench --spacing` for resolution experiments.

## Material state and mechanics

`sim_core/src/continuum/material.rs` stores four world-space logarithmic conformation tensors per material element. The stress is

```
A_k = exp(log_A_k)
f_k = (b_k - 3) / (b_k - trace(A_k))
sigma = -p I + 2 eta_s D + sum_k G_k (f_k A_k - I)
```

This is a phenomenological four-mode FENE-P material. It represents reversible stress storage, relaxation, directional alignment, and finite extensibility. It does not explicitly simulate casein molecules or create molecular bonds between nearby vertices. Values at 70°C are solvent viscosity 20 Pa·s, modal moduli 400/300/200/100 Pa, relaxation times 0.02/0.1/0.5/5.18 s, and extensibility parameter 100 for each mode. These are **unfitted starting parameters**, not measured constants for a particular mozzarella.

The bounded positive Prony spectrum follows the [research recommendation](mozzarella-research-followup.md). It preserves the earlier instantaneous modulus (1000 Pa) and zero-shear viscosity including solvent (676 Pa·s), while broadening the distribution of memory. This isolates spectrum shape from aggregate stiffness/viscosity changes. Every mode has its own transported state, contributes to stress, energy and the implicit tangent, and survives topology changes. `Properties` exposes the linear relaxation and storage/loss responses for calibration and independent numerical checks. The 45°C extension proxy and 70°C spectrum have not been combined into a purportedly calibrated pan preset. FENE-P remains a provisional nonlinear closure; no unmeasured structural-evolution kinetics have been added.

Temperature smoothly changes viscosity, relaxation times, and moduli through a log-interpolated table. Cooling preserves the existing conformation; it does not rebuild an unstressed network. Rigid rotation is objective. Bulk material transports conformation with its actual affine mesh deformation, normalized to remove numerical volume drift. Thin elements use a velocity-gradient closure for unresolved transverse contraction and rotation. Implicit relaxation solves a scalar trace equation while retaining positive definiteness and the finite-extension domain. A relaxed stress predictor enters the momentum solve to avoid applying the old near-singular FENE stress explicitly.

`solver.rs` combines matrix-free implicit symmetric-gradient viscosity, a semi-implicit isotropic elastic tangent estimate, a shared nodal pressure projection, local bulk stabilization, and a global volume correction. Free-surface pressure is zero; grounded vertices retain tangential freedom. Contact and volume corrections alternate. An inactive local volume band engages outside approximately ±20% distortion. The band uses signed-volume gradients so trial slivers can recover.

This pressure discretization and the volume band are **numerical approximations**. They are not the published codimensional paper's full mixed pressure/velocity operators, nor a converged incompressible nonlinear solve. Small global volume error can coexist with substantial local distortion; both RMS and maximum local volume errors are recorded. The implicit tangent is an estimate, not a full Newton Jacobian. Thin-element forces use the adjoint of the transverse kinematic closure so virtual work and the symmetric implicit operator agree. Successful PCG solves are not proof of physical accuracy.

Substeps are at most 1/120 s and are reduced by a velocity CFL bound and rejection/retry. Failed steps restore the entire previous state. Cheese velocity is not clipped to conceal instability. The app surfaces a failure and retains the last accepted state for inspection/reset.

## Physical geometry and topology

`mesh.rs` and `topology.rs` carry fixed physical material volume on tetrahedra, triangles, segments, and point droplets. Sheet thickness is volume/area; filament radius is `sqrt(volume/(pi*length))`. Thus thinning changes the actual mass-bearing geometry rather than adding decorative bridges.

Local operations include:

- Edge refinement, with inherited conformation and material volume.
- Flattened volume → sheet and narrow sheet → filament transitions.
- Compressed isolated thin regions → higher-dimensional elements, with hysteresis. Existing vertices remain connected. Inflation adjacent to bulk or across a pan boundary is deferred.
- Collapse of short edges belonging only to thin material.
- Unresolved filament pinch-off into endpoint droplets, retaining volume and stress history.
- Contact-driven joining of a separate thin component to a bulk face by subdividing the contacted tetrahedron.

Remapping rebuilds nodal mass and restores total linear momentum, angular momentum within tolerance, and sensible heat. It rejects new bulk strain energy or kinetic energy that cannot be eliminated without violating momentum. It can dissipate kinetic energy. It does **not** enforce a complete combined capillary/elastic/gravitational energy inequality across all topology changes. Joining is limited local reconnection, not general volumetric mesh union. Inflation has no full overlap-aware remeshing of neighboring elements. Thin-feature collapse and unresolved pinch-off remain resolution dependent.

## Contact and heat

`contact.rs` represents corn as rotating rigid ellipsoids, with analytic inertia and impulse torque. Contact uses an approximate ellipsoid distance and support envelope. The spoon is a finite paraboloid bowl with a bounded, damped hand controller and two-way reaction. Normal contact has finite compliance; tangential slip and a short-range surface-energy attraction model wetting. Adhesion comes from local surface contact and can release naturally; there is no persistent mouse-selection bond.

`self_contact.rs` adds spatially hashed vertex–surface contact and segment-interior contact against corn. Broad-phase candidates have no fixed per-cell cap. This is not complete continuous collision detection: triangle interiors against the spoon, edge–edge crossing, filament–filament contact, and difficult folded configurations remain limitations. Kernel–kernel contact uses approximate directional support, not an exact convex hull solve. Contact corrections are reported, not asserted to be zero residual penetration.

`thermal.rs` uses backward-Euler heat exchange with positive edge conductances and finite heat capacities for cheese, pan, corn, and spoon. Exposed surfaces exchange convection and radiation with the room. Contact areas exchange heat with bodies. The cooling multiplier scales thermal elapsed time only; hold freezes thermal evolution. Heat transfer is a coarse network approximation, not a resolved temperature field through individual corn kernels. Dissipated mechanical energy is not fed back into temperature.

## Rendering and responsiveness

`render.rs` and `surface.wgsl` draw the physical volume boundary, sheet faces and edges, filament tubes, droplets, ellipsoidal corn, spoon, and pan. Actual geometry casts shadow-map shadows. Wet highlights and restrained thickness-dependent backlighting approximate the appearance of cheese; this is not calibrated subsurface scattering. Bulk optical thickness is estimated from nodal material volume and boundary area. Sheet/filament thickness comes directly from their physical volume.

Geometry is independent of the camera and supports overhead and tilted orthographic views. Thin geometry is deliberately visible in diagnostic captures; the coarse mesh can look faceted. There is no screen-space proximity bridge that can visually reconnect a broken strand.

`worker.rs` owns CPU mechanics on a background thread. Controls coalesce to their newest value and snapshots are immutable. Reset generations prevent an old simulation snapshot from restoring a reset scene. Rendering interpolates snapshots and remains responsive while mechanics slows down. The displayed frame rate and simulated-time/wall-time ratio measure different things. A fast UI does not establish real-time physics.

The numerical kernels are CPU reference code, not yet wgpu compute kernels. GPU work currently covers rendering. Scaling, GPU porting, general mesh repair, and broad device performance remain future work.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
cargo test -p sim_core --release -- --ignored  # legacy GPU regression checks
cargo run -p sim_app --release -- --continuum --smoke-frames 120

# Each benchmark frame requests exactly 1/60 simulated seconds.
cargo run -p sim_bench --release -- --continuum --scene pan --spacing 0.018 --steps 3600
cargo run -p sim_bench --release -- --continuum --scene scoop --spacing 0.018 --steps 600 --capture /tmp/cheese --sequence
cargo run -p sim_bench --release -- --continuum --scene tensile --spacing 0.008 --steps 600 --csv /tmp/tensile.csv
cargo run -p sim_bench --release -- --continuum --scene cooling --spacing 0.018 --steps 600 --csv /tmp/cooling.csv
```

The CPU tests cover spectral tensor round trips, rotational objectivity, relaxation energy decay, cooling-dependent memory, finite extension, affine gradients, free translation momentum, thermal conservation/max principle, conservative remapping, dimensional collapse/inflation, actual-contact-only joining, segment–kernel momentum exchange, invalid input rollback, virtual-work consistency, unforced stretched-sheet energy decay, and worker reset/pause behavior. They do not validate a food material against laboratory measurements.

Benchmark timing includes CPU mechanics, geometry generation, a 960×960 render, and GPU completion. Initialization, CSV diagnostics, and image readback are excluded. `--sequence` writes PPM frames every half simulated second. CSV reports a binned neck-area proxy and estimated grip reaction; the reaction excludes some final positional constraint reactions, so it is not a complete load-cell prediction. Neither quantity should be presented as calibrated mozzarella rheology.

Acceptance still requires reproducible scoop/pour durability, tensile necking/rupture curves across resolutions and timesteps, complete energy accounting, and longer interactive trials. A ten-minute demanding-interaction soak and commodity-device 60 fps have not been established.

## Research basis

- [Yang et al., 2016](https://doi.org/10.1016/j.idairyj.2016.06.013): mozzarella microstructure during melting and stretching.
- [Ma et al., 2012](https://doi.org/10.3168/jds.2012-5486): mozzarella extension and necking; apparent strain hardening is not evidence that stirred cheese creates arbitrary new elastic springs.
- [Codimensional Surface Tension](https://people.csail.mit.edu/boolzhu/projects/codimension.htm): material volume carried across dimensions.
- [Codimensional Non-Newtonian Fluids](https://people.csail.mit.edu/boolzhu/papers/codimensional_non_newtonian.pdf): a research reference for mixed-dimensional viscoelastic simulation; this prototype uses a simpler discretization.
- [Basilisk log-conformation implementation](https://basilisk.fr/src/log-conform.h): log-conformation and FENE-P numerical reference.

## Implementation validation record — 2026-09-05

Release build on AMD Radeon RX 9070, Vulkan/RADV GFX1201, Mesa 26.2.1. These are single-desktop observations, not commodity-device certification.

| Check | Result |
| --- | --- |
| Workspace formatting and strict Clippy | Pass |
| Ordinary workspace tests | 17 passed; 6 GPU tests intentionally ignored |
| Explicit legacy GPU tests | 6 passed |
| Coarse resting pan, 24 mm, 10 simulated seconds | Pass; 21.61 ms median / 24.74 ms p95 synchronized frame latency |
| Coarse resting pan, 24 mm, 60 simulated seconds | Pass, no rejected steps; 28.16 / 31.86 ms; final local volume RMS 2.34%, maximum 14.15%; total material volume drift below 1e-14 |
| Coarse cooling, 24 mm, 10 seconds at 20× thermal time | Pass; 25.08 / 27.35 ms; final local volume RMS 0.14%, maximum 1.52% |
| Tensile, 8 mm, 10 simulated seconds | Completes; 8.87 / 22.02 ms; final local volume RMS 0.87%, maximum 5.17% |
| Coarse scoop/pour, 24 mm, requested 10 seconds | **Fails at 5.653 simulated seconds**, after 28 retries; last accepted height 9.60 cm. Sustained thin-feature stretching is not robust yet. |
| Medium scoop/pour, 18 mm, requested 10 seconds | **Fails at 4.672 simulated seconds**. Finer resolution is not a fix for this failure. |
| Native 120-frame smoke | Completes with no reported solver error; exercises resize, view change, pause/resume, tool targets, tensile/reset transitions. This short test does not establish scoop durability. |

The tensile run establishes a working fixture, not validated fracture or force curves. The final estimated grip reaction can even have a small negative residual; positional-constraint reaction accounting and a calibrated load measurement remain unfinished. The scoop failures are coupled mechanics/contact/remeshing failures. The retained state and nonzero benchmark exit code are deliberate failure reporting, not successful completion of the requested scenario.

Offscreen images were inspected for the physical spoon, lifted material, corn, pan, and tilted view. The coarse mesh remains visibly faceted in stretched regions. Native smoke testing establishes that the window, render path, and scripted controls run; it is not a substitute for extended hands-on interaction testing.

Cold cheese may need an additional elastoviscoplastic branch: experimental rheology describes a transition from viscoelastoplastic behavior at room temperature to viscoelastic behavior near 60°C ([Rheology of mozzarella cheese](https://www.sciencedirect.com/science/article/pii/S0958694607000143)). The current temperature-dependent FENE-P material does not claim to reproduce that entire transition. Adding an arbitrary stress cap to conceal the scoop instability would not establish such a material model.

## Relaxation-spectrum validation

Export the actual pan preset's linear relaxation and oscillatory response in SI
units (frequency is angular frequency, not Hz):

```sh
nix develop --command cargo run --release -p sim_core --example material_spectrum -- 70 > /tmp/pan-spectrum.csv
nix develop --command cargo test -p sim_core continuum --lib
```

The material tests compare tensor step relaxation and startup oscillatory shear
against independent analytical Maxwell responses, check positive decay and
terminal limits, and retain the objectivity, dissipation and extension checks.
The remeshing test transfers distinct nonzero histories for every mode.
These checks establish numerical consistency, not experimental calibration.

Validation on 2026-09-05: all 19 continuum tests passed, and the strengthened
nonzero-history remeshing test passed after its update. `cargo check --workspace
--all-targets` passed. Release runs completed without retries: pan at 24 mm for
120 substeps (13.58 ms/substep), tensile at 8 mm for 120 substeps (5.21 ms/substep),
and scoop at 24 mm for 120 rendered frames (median 33.94 ms, p95 38.26 ms).
These short runs are not long-duration or human interaction validation. Scoop
ended with about 1.78 mm maximum contact correction and 20.5% maximum local volume
error, despite negligible global material-volume drift. The broader spectrum
does not resolve these existing discretization/contact limitations.
