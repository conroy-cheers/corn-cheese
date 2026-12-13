# Mozzarella material-model research

This is an isolated, reproducible comparison of **experimental controls**, with a
literature audit. It does not change or validate the pan simulation. Read the
[decision report](../../docs/mozzarella-model-selection.md) first.

## Run

From the repository root:

```sh
nix develop .#research
python research/mozzarella/compare.py validate-data
python -m unittest discover -s research/mozzarella/tests -v
python research/mozzarella/compare.py compare
python research/mozzarella/compare.py report
```

The dedicated shell uses the existing flake lock and provides NumPy, SciPy,
Matplotlib, Pillow and Poppler. `--data`, `--config` and `--output` select other
locations. The supported protocols are SAOS and constant-rate biaxial startup;
this is not yet a general rheometer importer. A comparison currently takes a few
minutes on the development machine. It does not download sources at runtime.

- `data/manifest.json`: cohort, protocol, assumptions, qualification and checksums.
- `data/measurements.csv`: 34 measured markers with original coordinates and SI
  conversions. These are digitized plot values, not raw instrument exports.
- `data/calibration.json`, `digitize.py`: reproducible figure extraction.
- `config.json`: deterministic starts, bounds, objective, splits and tolerances.
- `models.py`: homogeneous constitutive responses, independent of Rust/WGPU.
- `results/run.json`: parameters, convergence/identifiability diagnostics,
  numerical refinement, digitization sensitivity, versions and input hashes.
- `results/predictions.csv`: measured values, predictions and residuals, with
  training/holdout membership. `summary.md` and `comparison.png` summarize them.
- `sources.json`, `search-log.md`: discovery and inclusion/exclusion audit.

Only the two **different-temperature model-cheese controls** in the manifest are
used for fitting. No temperature shift law links them. Extra nonlinear modes,
steady-shear fitting and target-cheese calibration remain evidence-gated.
Herschel–Bulkley is a steady-flow baseline and is not mislabeled as a transient
extensional or small-strain elastic model.

## Reproduce the digitization

Download the [Sharma thesis](https://mro.massey.ac.nz/server/api/core/bitstreams/466b21ea-904c-435e-a33e-eb7cccd894a7/content)
for private research to a location outside the repository. Its expected SHA-256
is in the manifest. Do not substitute the front-matter-only file or a revised PDF.

```sh
python research/mozzarella/digitize.py /path/to/sharma2016.pdf /tmp/mozzarella-digitization
```

Inspect both `*-overlay.png` images. The circles must surround the colored
experimental marker centers, not the black regression lines or legend symbols.
The extraction windows explicitly isolate symbols obscured by regression lines.
The final overlays were visually checked on 2026-09-05. Reproducing these with a
different Poppler version may change a center by a pixel; re-review before
updating the CSV/checksums. Original page PNGs, overlays and complete PDFs are
private scratch artifacts and are not redistributed here.

Calibration uses PDF pages **138 and 206**, numbered **99 and 167** in the thesis.
Figure 5.2a is rotated clockwise after rendering at maximum dimension 2200 pixels.
Frequency is labeled **Hz**, despite omega symbols in the fitted annotations:
`omega_SI = 2*pi*frequency_Hz`. For Fig. 8.4, the prescribed rates override tiny
pixel deviations; `t = biaxial_strain / prescribed_rate`.

## Model conventions and scope

`A_eq = I`, `L_ij = du_i/dx_j`, `dA/dt = L A + A L^T - R(A)/tau`.
Total deviatoric stress is solvent `2 eta_s D` plus the modal polymer stresses.

| Family | R(A) | Polymer stress / G |
|---|---|---|
| FENE-P | f A − I, f = (b−3)/(b−tr A) | f A − I |
| Affine linear PTT | [1 + epsilon tr(A−I)](A−I) | A−I |
| Giesekus | (A−I) + alpha (A−I)^2 | A−I |
| Lodge / upper-convected Maxwell | A−I | A−I |

The FENE-P convention is equilibrium-normalized; `b > 3`. It must not be mixed
with conventions where equilibrium conformation differs from I. PTT is **linear
in stress trace** and **affine**; exponential and non-affine PTT are different
models. Bounds restrict Giesekus to `0 < alpha <= 0.5`. Zero nonlinear strength is
represented explicitly by the UCM baseline; near-zero fitted shape parameters
are not discoveries of protein microstructure.

The conformation formulations follow the
[Bhat–Basaran–Pasquali primary manuscript, constitutive table](https://www.ruf.rice.edu/~mp/articles/Bhat-Basaran-Pasquali-JNNFM-VE-drop.pdf)
and the affine specialization of
[Shogin's full linear PTT analysis](https://arxiv.org/abs/2110.06359).
The FENE-P parameter normalization is stated above, rather than copying a symbol
from another convention. Analytic steady-shear identities are derived from these
equations and checked against independent full-tensor integration in the tests.

In the linear limit all families share
`G' = sum G (omega tau)^2 / [1 + (omega tau)^2]` and
`G'' = eta_s omega + sum G omega tau / [1 + (omega tau)^2]`.
Fitting the same linear spectrum repeatedly under different family labels would
create a meaningless ranking, so the common one/two-mode responses are fitted
once. All modes share parameters across the compatible observations in each fit.

The extension experiment uses `L = diag(rate,rate,-2 rate)` and
`eta_b = (sigma_rr-sigma_zz)/rate`. Its small-rate Trouton ratio is **6**, not 3.
Radau integrates the two independent conformation entries in Hencky strain;
tests compare it to independent full 3D tensor integration. The published
experiment assumes lubricated slip; we retain that assumption explicitly.

The optimizer minimizes equal-curve-weighted squared log10 residuals. Experimental
standard deviations were not published for these selected plots; no invented
error bars or statistical confidence intervals are used. Absolute relative
errors are separately reported. The ±3 pixel perturbations are a sensitivity
study, not a probability distribution. Each training curve is perturbed separately;
SAOS frequency calibration is also perturbed. Held-out data never enters the fit.

Bounds are broad numerical search domains, **not measured cheese ranges**:
G 0.1–10^7 Pa, tau 10^-3–10^5 s, effective solvent viscosity 10^-3–10^5 Pa s,
b−3 0.1–10^5, epsilon 10^-5–1, alpha 10^-5–0.5. Bound hits and ill-conditioned
Jacobians are reported, not interpreted as identified physical constants. Modal
label permutations are removed when reporting multistart parameter spans.

Numerical tests and step refinement establish equation implementation only.
They cannot validate the cheese physics, material failure, free surface, corn
coupling or spoon interaction.

Optimizer vectors are log10 values in the order `G[0:n], tau[0:n], eta_s, shape[0:n]`; the FENE-P shape coordinate is `b-3`. Bound indices in the result table refer to this vector. No shape coordinate is fitted for the linear spectrum or UCM.

## Expanded investigation

[Follow-up report](../../docs/mozzarella-research-followup.md): 17 exploratory fits
separate relaxation-spectrum limitations from nonlinear family selection. Run:

```sh
nix develop .#research --command python research/mozzarella/followup.py
```

Outputs in `results/followup/` preserve the original benchmark. Joint G′/G″ fits
are descriptive only; whole-rate predictions remain held out. The fractional
Lodge diagnostic is not a reproduction of Song's damping/mutation model.
