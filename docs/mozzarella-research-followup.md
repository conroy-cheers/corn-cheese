# Follow-up: were the models bad, or was the comparison inadequate?

**The earlier comparison was too narrow to judge the model families.** Further
work finds evidence for both a broad relaxation spectrum and evolving material
structure. Neither observation selects a validated mozzarella law on its own.
The most useful next direction is to represent a broader spectrum first, then
identify nonlinear damping and structural evolution from compatible tests.

This follow-up adds **17 fits/ablations**, using the same 34 qualified plot
observations, plus a closer examination of the primary literature. No additional
experimental observations, author contact or physical experiments are claimed.
The original results are preserved, and the pan implementation is unchanged.

## 1. A substantive correction to the literature account

The initial report emphasized the failure of the time–strain separable BKZ
model in Song's Cheddar study. It omitted the subsequent successful extension of
that model. The complete result is:

- A fractional relaxation kernel describes the material's broad memory.
- A damping function describes strain softening.
- A separate time-dependent “mutation” term accounts for thermal structural
  changes. With parameters obtained from other measurements, the combined model
  agrees much better with the low-rate startup experiment in Fig. 4A.
- The broader rate comparison in Fig. 4B **refits four parameters** at different
  rates. It is not a demonstration that one fixed parameter set predicts all
  rates. The fastest-rate experiment also has equilibration problems.

That is positive evidence for the architecture, with a narrower predictive
validation boundary than “complete description” might suggest. It is still
**Cheddar**, at 55°C, rather than whole-milk mozzarella under a spoon.
[Song, 2025, sections 3.4–3.5 and Figs. 4–5](https://jake-song.com/files/publications/cheese.pdf).

The specific published mutation expression should not simply be pasted into our
solver. In the printed equations, Eq. (2) describes an **additive modulus change**
whereas Eq. (9) inserts a **multiplicative factor**; the normalization must be
made explicit. The expanded integrals also need an unambiguous distinction
between elapsed age and memory lag. These are reproduction questions, not a
refutation of the experimental result. No independently reproduced Song fit is
claimed here.

Other research also demonstrates successful use of richer memory models. Faber,
Jaishankar and McKinley report fractional models connecting creep-related
firmness, springiness and rubberiness across full-fat, low-fat and zero-fat
semi-hard cheeses. This is support for testing broad memory, not evidence that
their parameters describe molten mozzarella.
[Faber et al., 2017, primary author record](https://nnf.mit.edu/biblio/article-248/).

The broader fractional BKZ literature combines a measured linear memory kernel
with an independently measured nonlinear damping function. Its illustrative
nonlinear validation is on xanthan gum, so it supplies a modeling method rather
than cheese calibration.
[Jaishankar and McKinley, 2014](https://nnf.mit.edu/biblio/article-221/).

## 2. Directly testing whether one relaxation time was the problem

I added an independent analytic solution for one- and two-mode Lodge/UCM
responses. It matches the original numerical material solver and reproduces the
original one-mode errors. This supports the implementation of that response;
it does not establish the correctness of the material model.

I also tested a continuous power-law relaxation kernel:

`G(t) = V t^(-alpha) / Gamma(1-alpha)`, with `0 < alpha < 1`.

Its Lodge extension is a superposition of affine Maxwell responses with broad
memory. It is **our diagnostic extension of that kernel**, not a claimed
reproduction of Song's damping/mutation model or a published mozzarella fit.
It has three fitted parameters including a solvent viscosity, the same count as
the original one-mode UCM baseline. Thus its improvement does not come simply
from adding more fitted coefficients.

The same whole-rate holdouts and equal-curve-weighted log objective were retained.
Each fit used 24 deterministic starts. Percentages below are mean absolute
relative prediction errors on measured held-out values.

| Memory model | 0.001 s⁻¹ holdout | 0.01 s⁻¹ holdout | 0.1 s⁻¹ holdout |
|---|---:|---:|---:|
| One-mode UCM, 3 parameters | 42.7% | 36.9% | 100.2% |
| Two-mode UCM, 5 parameters | 54.1% | 25.5% | 70.5% |
| Power-law Lodge memory, 3 parameters | 23.4% | 14.1% | 75.9% |

For context, the previous one-mode FENE-P middle-rate error was 33.1%.
Broad memory improves the middle-rate prediction substantially. Adding a second
discrete mode is less consistent: it makes the slowest-rate prediction worse.
Neither result establishes a generally accurate replacement.

The power-law exponent fitted to each pair of rates changes from approximately
0.62 to 0.54 to 0.34. That variation warns against treating any one fit as a stable
material constant. The two-mode fits also have less favorable conditioning than
the one-mode baseline. More parameters alone are not a solution.

A deliberately infinitesimal-strain power-law response was included as an
ablation, giving 23.7%, 17.7% and 79.3%. Its errors are close to those of the
finite-deformation Lodge version, suggesting that the memory description is
responsible for much of this particular improvement. The infinitesimal model is
not a valid general finite-strain solver.

![Whole-rate predictions with different memory models](../research/mozzarella/results/followup/extension-ablations.png)

### Rate holdout also changes the observed time range

These are iso-strain samples, so `elapsed time = strain / rate`:

| Held-out rate | Held-out times | Training time range |
|---|---|---|
| 0.001 s⁻¹ | 10–900 s | 0.1–90 s |
| 0.01 s⁻¹ | 1–90 s | 0.1–900 s |
| 0.1 s⁻¹ | 0.1–9 s | 1–900 s |

The extreme-rate holdouts test **time extrapolation as well as rate prediction**.
The middle-rate test is the cleaner comparison within the observed time range,
although different strain histories still matter. Without independently measured
short- and long-time relaxation, extreme-rate failures cannot cleanly distinguish
an incorrect nonlinear law from an incorrect memory spectrum.

This also limits relevance to an interactive pan: many of these observations
occur tens or hundreds of seconds into a 45°C test. They do not directly
characterize a fast spoon motion through hotter cheese.

## 3. The original small-strain test was easy to overinterpret

The original fits used only G″ and predicted the entire G′ curve. That is a
useful cross-observable challenge, but it is not how we should establish the best
linear spectrum when **both measurements are available**. A finite measured
frequency range leaves uncertainty in modes outside that range.

Fitting both measured curves jointly gives:

| Discrete relaxation modes | Mean absolute relative residual |
|---|---:|
| 1 | 33.3% |
| 2 | 10.7% |
| 3 | 7.8% |

These are **in-sample descriptive residuals**, not held-out prediction scores.
They demonstrate that a richer common spectrum can represent these measurements
much better than our initial summary implied. They do not establish that three
modes will predict extension or another thermal history.

Conversely, a springpot-plus-solvent and a fractional Maxwell model did not
improve the original G″-to-G′ holdout: their errors were approximately 54% and
52%. A power-law kernel is not automatically better at every observable.

The conclusion is about the **spectrum**, not a specific family: FENE-P, affine
PTT, Giesekus and UCM have the same infinitesimal-strain response when supplied
with the same spectrum. The nonlinear family should be compared after a matched
linear spectrum has been constrained.

## 4. What remains unresolved

The new fits cannot distinguish all of these possibilities:

- A stationary material with more complex nonlinear relaxation or damping.
- Structural change during heating, resting or deformation.
- Residual orientation or stress after specimen conditioning.
- Departures from homogeneous slip in lubricated squeezing flow.
- Measurement noise and instrument transients, which cannot be reconstructed
  from the sparse plotted summaries.

The Sharma measurements remain a useful **conditional proxy control**, not a
matched suite for our target material. No matched 45°C spectrum was supplied for
the selected extension experiment; the 70°C spectrum cannot be transferred by
assuming a temperature shift law. Iso-strain points are not additional independent
replicates. These constraints remain in the original manifest.

I also followed the previously missing Muliawan thesis to its UBC identifier
[10.14288/1.0058597](https://doi.org/10.14288/1.0058597). The direct PDF endpoint
returned HTML rather than a thesis, so no new quantitative data from it are
claimed. MIT author records supplied additional primary-study context; attempts
to retrieve their linked PDFs did not succeed. These access limits are recorded,
not replaced by synthetic experimental curves.

## 5. Revised direction for the simulation

The evidence supports a **hierarchy of models**, rather than choosing a brand-name
constitutive equation immediately:

1. Fit a passive, positive relaxation spectrum to joint G′/G″ and compatible
   creep/relaxation data for the same material state. A small Prony series is a
   practical candidate; a fractional kernel is a useful compact diagnostic.
2. With that memory constrained, compare finite-deformation damping/stretch
   mechanisms using complete held-out rates and reversals. Revisit multimode
   FENE-P, PTT and Giesekus on that basis.
3. If response changes with elapsed heating time, accumulated work or rest in a
   way stationary models cannot predict, add an evolving structural state and
   measure its kinetics independently. Song offers evidence for this strategy,
   not universal mozzarella coefficients.
4. Validate free-surface thinning, rupture, adhesion and rejoining separately.
   None follows automatically from a successful homogeneous stress fit.

An unbounded power-law kernel has no finite terminal relaxation time and an
unbounded short-time modulus. It is therefore not ready to drop into the pan.
A finite positive-mode approximation would need physically justified short/long
time cutoffs, followed by validation outside the fitting window.

**Updated answer to the original question:** the research models were not all
terrible. The first comparison restricted memory too severely, tested an
incomplete calibration, and summarized one important paper incompletely. The
follow-up shows a useful improvement from broader memory and stronger published
support for evolving-structure models, while leaving nonlinear model selection
open.

## Reproduction and validation

```sh
nix develop .#research --command python research/mozzarella/followup.py
nix develop .#research --command python -m unittest discover -s research/mozzarella/tests -v
```

[Machine-readable results](../research/mozzarella/results/followup/ablations.json)
record parameters, bounds, multistart objectives, conditioning and input hashes.
[Predictions](../research/mozzarella/results/followup/predictions.csv) retain the
individual measured values and residuals. The three new numerical checks verify
analytic UCM against the independent ODE, the fractional kernel against singular
quadrature, and the small-strain/spectrum limits. All ten tests passed. These
checks verify the equations, not the physical adequacy of cheese models.
