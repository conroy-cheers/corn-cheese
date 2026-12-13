# Mozzarella constitutive-model selection

**Follow-up:** [The expanded investigation](mozzarella-research-followup.md) corrects
the Song literature account and tests broader relaxation spectra. The original
benchmark below does not establish that these model families are inadequate.

**Decision, 2026-09-05: insufficient evidence to select a validated constitutive
law for the pan. Do not replace FENE-P with PTT on the strength of the current
literature or these fits.** Keep both, Giesekus and history-dependent network
models as hypotheses. The production material parameters remain uncalibrated.

The research step produced a source audit, 34 digitized experimental observations,
a standalone material-test harness, held-out predictions and numerical checks.
It did **not** change the pan solver, rendering or material parameters. The
[reproduction instructions](../research/mozzarella/README.md),
[source inventory](../research/mozzarella/sources.json) and
[search trail](../research/mozzarella/search-log.md) separate measured evidence,
author interpretations and our modeling inferences.

## What the evidence changes

Mozzarella should not be understood simply as molecular strings suspended in
liquid fat that progressively untangle during stirring. Processing changes the
protein matrix and the distribution of fat and serum; the direction and duration
of deformation matter. In particular, Sharma's model-cheese experiments show
substantial **work thickening**, with markedly different responses after larger
work inputs. This is evidence against assuming that accumulated stirring can only
soften cheese. It does not establish the same transition threshold in commercial
whole-milk mozzarella. [Sharma, 2016, chapters 4–6](https://mro.massey.ac.nz/server/api/core/bitstreams/466b21ea-904c-435e-a33e-eb7cccd894a7/content).

Microstructural alignment also does not automatically establish macroscopic
anisotropy: block formation, subsequent elongation, sampling direction and
storage affect what a test measures. Preparation temperature must not be
confused with test temperature. The sheared model-cheese tensile experiments in
Sharma chapter 7 were tested at **21°C**, despite being prepared from melted
cheese. They cannot directly calibrate hot strand fracture.
[Bast et al., 2015](https://digitalcommons.usu.edu/nfs_facpub/937/),
[Dahl et al., 2024](https://cs.au.dk/~hjschulz/pdfs/dahl2024b.pdf).

There are more relevant models than the initial shortlist. Wang et al. directly
tested a **Lodge rubberlike liquid**, finding that an amplitude-dependent change
in the relaxation-modulus scale was needed to describe their large-strain regime.
That rescaling is a limitation of cross-regime prediction, not a free calibration
step to apply separately to every test. Generalized Maxwell spectra, Burgers
creep models, Zapas damping and HB flow models have also been applied to cheese,
with different intended observables.
[Wang et al., 2001](https://doi.org/10.1515/arh-2001-0017),
[Sharma et al., 2017](https://digitalcommons.usu.edu/nfs_facpub/931/),
[Muliawan and Hatzikiriakos, author-uploaded 2008 primary article](https://www.researchgate.net/publication/262103205_The_Effect_of_Refrigerated_Storage_on_the_Rheological_Properties_of_Three_Commercial_Mozzarella_Cheeses).

A recent direct test in **Cheddar** is especially instructive: fractional
relaxation plus K-BKZ damping misses late thermal stiffening, but adding a
time-dependent mutation term improves agreement using independently estimated
parameters at low rate. The wider rate comparison refits four parameters at each
rate, so it is not a single-parameter-set predictive validation. This is positive
evidence for evolving structure, rather than a general failure of BKZ; it does
not calibrate a mozzarella structural law.
[Song, 2025, Fig. 4](https://jake-song.com/files/publications/cheese.pdf).

## Quantitative controls and results

The selected experimental cohort is **full-fat model mozzarella**, manufactured
at 150 rpm with 8.8 kJ/kg work input. Its reported composition is 52.8% moisture,
23.2% fat and 20.7% protein. It is a separate proxy cohort, not the requested
low-moisture whole-milk target. The source is Sharma's thesis, Table 4.1 run 15.

| Control | Data accepted | Use and limitation |
|---|---|---|
| Fig. 5.2a, 70°C | 11 G′ and 11 G″ measured markers; approximately 0.1–10 Hz; 0.2% strain | Fit the complete G″ curve; predict the complete G′ curve. Shared one/two-mode linear spectrum. No nonlinear-family discrimination. |
| Fig. 8.4, 45°C | 12 measured iso-strain values at three prescribed biaxial rates, 0.001/0.01/0.1 s⁻¹ | Fit two entire rates; predict the third. Four values per rate, at strains 0.01/0.1/0.5/0.9, remain grouped as one transient response. |

The extension control assumes lubricated slip and homogeneous biaxial
kinematics, as in the source analysis. It is therefore a **conditional** material
control. It does not reproduce an evolving hook specimen. The source explicitly
lacks a matched relaxation spectrum for this 45°C experiment. We do not infer
one from the 70°C data using an unmeasured temperature law.

The [data manifest](../research/mozzarella/data/manifest.json) records the
instrument, preparation, temperature, conditioning, unresolved storage details,
units, extraction coordinates, assumptions and checksums. Only the measured
colored markers were digitized; the authors' black regression lines and fitted
parameter tables were not used as experimental controls. Both final extraction
overlays were visually checked. Experimental standard deviations are unavailable
for the selected plots; pixel uncertainty is kept separate from measurement
uncertainty.

The numerical results are in
[results/summary.md](../research/mozzarella/results/summary.md), with full
[fit diagnostics](../research/mozzarella/results/run.json) and
[point residuals](../research/mozzarella/results/predictions.csv).

| Model | Held-out 0.001 s⁻¹ | Held-out 0.01 s⁻¹ | Held-out 0.1 s⁻¹ |
|---|---:|---:|---:|
| One-mode FENE-P | 42.7% | 33.1% | 104.1% |
| One-mode affine linear PTT | 42.7% | 36.9% | 100.2% |
| One-mode Giesekus | 42.7% | 36.9% | 100.2% |
| One-mode Lodge / UCM baseline | 42.7% | 36.9% | 100.2% |

Values are mean absolute relative prediction errors, **not confidence intervals**.
Fits minimize an equal-curve-weighted log residual; that objective and relative
errors are reported separately. Comparing only training fits would overstate
success. These large held-out discrepancies do not justify naming a winner.

PTT and Giesekus shape parameters reach the near-zero lower bound in these fits,
while one FENE-P fold reaches the high-extensibility bound. Several Jacobians
become poorly conditioned. Thus the nonlinear mechanisms are often scarcely
identified. FENE-P's modest advantage at the middle held-out rate does not survive
as a consistent advantage at the other rates. The data cannot support reporting
these fitted parameters as mozzarella material constants.

For the 70°C small-strain control, one and two modes give **49.3% and 33.9%**
mean relative errors on the held-out G′ curve. Two modes improve this specific
prediction but do not make it accurate. All shortlisted families share the same
linear response for a given spectrum, so this cannot select FENE-P versus PTT
versus Giesekus. Two nonlinear modes at 45°C are gated out: only eight training
values per fold and no independently matched linear spectrum justify neither
the extra parameters nor a physical interpretation of them.

![Conditional comparison of measured model-mozzarella controls](../research/mozzarella/results/comparison.png)

Eight deterministic starts were used per base fit. The harness also refits after
perturbing each whole training curve separately within a ±3 pixel reading range;
SAOS frequency calibration is perturbed too. These are sensitivity cases, not
extra replicates. Numerical refinement halves the maximum strain step and
reduces integration tolerance tenfold, requiring changes below 1% on **training
and held-out predictions**. All recorded fits passed. Tests independently check
equilibrium, superposed rotation, the small-strain spectrum and relaxation,
steady-shear analytic identities, full-tensor versus reduced biaxial integration,
and the biaxial low-rate Trouton ratio of six. None of these numerical tests is
physical cheese validation.

## Why other measurements were not pooled

- Zhu's low-rate rotational protocol is a descending four-minute ramp. Fitting
  it as independent steady states would discard the applied history. Its
  power-law/temperature model is not a high-rate stirring or pulling law.
  [Zhu, 2013, methods and appendix](https://mro.massey.ac.nz/items/73489484-5c4f-4ca1-a77c-46a50c89d197).
- Hot-oil constant-force extension changes both temperature and strain rate.
  Hook load and strand length additionally depend on adhesion and specimen
  geometry. These require different forward models; the present harness does
  not convert them into homogeneous constant-rate stress data.
  [Ak and Gunasekaran, 1995](https://doi.org/10.1111/j.1745-4603.1995.tb00790.x),
  [Ma et al., 2012](https://doi.org/10.3168/jds.2012-5486).
- A 2025 industrial study has composition closer to our target: 45.8% moisture,
  23.0% fat, 26.2% protein. It supplies useful storage/history evidence, but its
  temperature-sweep and single-rate viscosity characterization does not provide
  a matched shear-memory-extension selection dataset. Target-relevant literature
  exists; the gap is the combination of controls, not the existence of any
  measurement of low-moisture full-fat cheese.
  [Golzarijalal et al., 2025](https://minerva-access.unimelb.edu.au/server/api/core/bitstreams/0b805e63-52d5-40d2-a179-e8834072b5e5/content).
- Accessible Burgers, Maxwell, Zapas and HB fits are evidence for those models'
  limited observables. They are not raw controls for fitting another model.
  We did not reconstruct measurements from published fitted coefficients.
  HB remains a future steady-flow baseline; Burgers remains a creep baseline.
  Neither supplies a general finite-deformation strand law by itself.

The public-source search stopped after two successive follow-up passes added no
new qualifying comparison dataset or directly tested cheese-model family to the
inventory. The audit records inaccessible files and duplicate study lineages.
This is a bounded search, not proof that no further useful data exist. The
quantitative benchmark is deliberately representative; not every available
figure or cohort has been digitized.

## Recommendation for the simulation design

**Inference from the evidence:** separate three problems that a constitutive
model name alone cannot solve.

1. **Transient viscoelastic stress:** a calibrated relaxation spectrum and
   nonlinear response under matching thermal/material histories. FENE-P, affine
   PTT and Giesekus remain candidates; the present evidence does not favor a
   replacement. An integral network model is also worth testing if matched data
   allow its damping and memory to be identified.
2. **Evolving structure:** retain the possibility of changes in stress-bearing
   connectivity, directional structure and phase distribution. Do not hard-code
   “more work means fewer bonds” or assume an always-reversible single relaxation
   process. A structural state coupled to stress is a design hypothesis, not a
   fitted result of this study.
3. **Geometry and interfaces:** free surfaces, thinning, breakup, adhesion and
   coalescence require their own treatment and validation. A visible sheet or
   strand is a shape of the material, not proof that the bulk should be modeled
   as permanently bonded sheets or individually tracked molecular strings.

A conformation tensor can encode deformation-induced orientation and stress
memory; it is not a complete description of a heterogeneous casein/fat/serum
microstructure. Adding explicit geometric strands later may preserve thin
features, but must not invent unsupported persistent material bonds.

The current pan's visual or numerical deficiencies cannot identify the correct
constitutive law: contact, geometry, discretization and stress coupling are
confounding factors. This research intentionally leaves those implementation
questions for a separately validated change.

## Smallest useful missing experimental campaign

These are proposed controls, **not experiments performed in this step**. Use one
specified brand/batch of low-moisture whole-milk mozzarella; record composition,
pH/calcium if available, manufacture/storage age, freeze history, thermal history
and water/oil loss. Use fresh matched specimens for destructive protocols and
at least three independent specimens per condition. Keep added corn, cream,
butter and mayonnaise out of the baseline campaign.

| Question | Proposed controlled measurement | Distinguishing evidence |
|---|---|---|
| How much stress memory? | SAOS over approximately 0.01–100 rad/s, within an independently measured linear strain range; step relaxation/creep at matching temperatures | Relaxation spectrum constrained independently of extension. |
| Does stirring change the material? | Shear startup, cessation and reversal at several rates; repeat after prescribed work and rest intervals; check wall slip and thermal drift | Separates instantaneous shear thinning, memory, structural change and recovery. |
| Which nonlinear model predicts pulling? | Isothermal uniaxial extension at several controlled rates, recording force and local radius/strain; reserve complete rates as holdouts | Extensional growth, rate dependence and necking prior to failure. Biaxial controls help but cannot replace this. |
| What changes on cooling? | Repeat the matched protocols at, for example, 45/55/70°C, with a specified melting-and-cooling schedule | Distinguishes temperature effects from aging, moisture loss and irreversible heating history. |
| When do threads break or rejoin? | Filament thinning, recoil, breakup, and controlled recontact tests with temperature and interface conditions recorded | Data for surface tension, damage/rupture, adhesion and coalescence, beyond the homogeneous stress law. |

Fit compatible protocols with shared parameters, then assess whole held-out rates
and histories. Add modes, temperature laws or a structural state only when those
controls constrain them. Only after the pure-cheese baseline is defensible should
we measure mixture effects and revisit the real-time pan implementation.
