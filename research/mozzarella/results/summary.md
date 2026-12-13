# Conditional material-test results

conditional proxy-cohort comparison; not validation of whole-milk mozzarella or strands

No physical model winner is declared. Errors below are predictions of whole held-out curves.

| Fit | Train log RMSE | Holdout log RMSE | Holdout mean relative error | Active bounds | Jacobian condition |
|---|---:|---:|---:|---|---:|
| saos_1mode | 0.035 | 0.295 | 49.3% | [] | 5.9 |
| saos_2mode | 0.005 | 0.152 | 33.9% | [] | 21 |
| fene_p_holdout_0.001 | 0.111 | 0.310 | 42.7% | [3] | 6.6e+04 |
| fene_p_holdout_0.01 | 0.155 | 0.176 | 33.1% | [] | 4.8 |
| fene_p_holdout_0.1 | 0.052 | 0.338 | 104.1% | [] | 6.8 |
| linear_ptt_holdout_0.001 | 0.111 | 0.310 | 42.7% | [3] | 5.1e+05 |
| linear_ptt_holdout_0.01 | 0.167 | 0.183 | 36.9% | [3] | 1.7e+06 |
| linear_ptt_holdout_0.1 | 0.068 | 0.328 | 100.2% | [3] | 6.1e+05 |
| giesekus_holdout_0.001 | 0.111 | 0.310 | 42.7% | [3] | 8.7e+05 |
| giesekus_holdout_0.01 | 0.167 | 0.183 | 36.9% | [3] | 3.1e+06 |
| giesekus_holdout_0.1 | 0.068 | 0.328 | 100.2% | [3] | 1e+06 |
| lodge_ucm_holdout_0.001 | 0.111 | 0.310 | 42.7% | [] | 4.5 |
| lodge_ucm_holdout_0.01 | 0.167 | 0.183 | 36.9% | [] | 4.1 |
| lodge_ucm_holdout_0.1 | 0.068 | 0.328 | 100.2% | [] | 5.8 |

SAOS entries are the shared linear limit of FENE-P, affine linear PTT, Giesekus and Maxwell/Lodge. Shape parameters are unidentifiable from SAOS.

Extension fits use one mode. Two nonlinear modes are gated out: only eight training values per fold and no matched linear spectrum at 45 C.

Solvent viscosity is an effective continuum parameter, not a measurement of separated fat. Active bounds, singular Jacobians or large multistart spans prevent treating fit parameters as identified material constants.

Digitization sensitivity refits and individual residuals are in run.json and predictions.csv. Digitization bounds are not experimental confidence intervals.
