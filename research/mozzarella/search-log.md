# Search and qualification audit — 2026-09-05

Target: low-moisture whole-milk mozzarella under melting, cooling, stirring and
pulling. Search also includes separately labeled model mozzarella, part-skim,
fresh cheese and Cheddar as evidence about model families and measurement traps.
No author contact, purchase or new experiment was performed.

This is a bounded, public-source research audit, not a systematic-review claim.
Search-engine results and citation graphs are incomplete. “Not retrieved” means
not retrieved in this run, not that the paper or its data do not exist. Papers,
theses and later articles reporting the same experiment are one evidence lineage.

## Discovery trail

| Pass | Seeds / queries and citation route | Result |
|---|---|---|
| Initial | `Muliawan Hatzikiriakos 1063 mozzarella pdf`; `mozzarella constitutive Lodge rheology data`; `mozzarella rheology dataset zenodo`; `mozzarella Phan Tanner rheology` | Established high/low-rate viscosity, oscillation, extension and processing-history branches. Located Wang/Lodge; no downloadable raw-rheometer repository located by the dataset query. |
| Reference pass 1 | Sharma thesis references and publication list; USU faculty records 936, 934, 931, 937; `Zhu mozzarella viscosity thesis Massey`; `Olivares Mozzarella creep recovery 2009 pdf` | Full Sharma and Zhu theses located. Sharma chapters and 2015–2018 articles deduplicated. Burgers creep and empirical power-law models added to the inventory. |
| Reference pass 2 | Wang references → Tariq 1998; `mozzarella K-BKZ rheology`; `Measuring elongational properties of Mozzarella cheese pdf`; Muliawan 2007 → 2008 refrigerated storage and rolling | Lodge, generalized Maxwell/Zapas damping, HB and K-BKZ branches identified. Hook and hot-oil tests separated from homogeneous isothermal material functions. |
| Citation pass 3 | `Non-linear rheology of melted cheddar cheese constitutive model`; `mozzarella Zapas rheology model data`; recent sources citing Sharma/Bast | Song 2025 fractional/BKZ test added as a **Cheddar** model test. Dahl 2024 anisotropy/LAOS and 2025 freezing study added. This reset the saturation count. |
| Follow-up pass 4 | Song references → Dahl 2024; `Dahl 109456 data rheology repository`; `Sharma Mozzarella 2016 rheology supplementary data`; `Muliawan mozzarella dataset supplementary`; `Wang Gunasekaran Lodge data cheese rheology` | Dahl full paper inspected; raw data available on request, which is outside scope. Recent freezing papers remain different material histories/cohorts. No new qualifying comparison dataset or directly tested model family beyond the inventory. |
| Follow-up pass 5 | `109456 mozzarella constitutive`; `S0963996926003765 data supplementary`; `112450 cheddar constitutive 2026`; mozzarella/FENE-P, mozzarella/Giesekus/PTT, mozzarella/Saramito queries | Duplicate source lineages, unrelated polymer literature, or inaccessible publisher material. No new qualifying comparison dataset or directly evaluated cheese model family. Stop after these two successive passes with no additions to the qualified set. |

A final bibliographic/access check recovered a CONICET copy of the **already
inventoried** Olivares 2009 paper and an alternate Melbourne repository copy of
the **already inventoried** freezing study. These are access improvements, not
independent replications or new model families. The stopping rule concerns this
bounded audited set; it does not imply that every figure in every paper has been
digitized.

## Access and extraction checks

- Sharma 2016: complete 268-page PDF downloaded from Massey. SHA-256 recorded.
  Printed methods, composition table, storage conditions, captions and actual
  figures inspected. Selected Fig. 5.2a and Fig. 8.4 passed the conditional data
  gate. They concern the same manufacturing run but **different temperatures and
  conditioning**, so parameters are not shared across those experiments.
- The selected panel represents the low-work material state. Other work levels,
  nonfat and citrate-added formulations are not replicates or holdout curves.
- Figure 5.2 uses colored symbols for observations and black lines for power-law
  regressions. The prose and annotations disagree about some exponents; no fit
  equation was used to regenerate observations.
- Figure 8.4 contains 12 iso-strain values taken from three transient tests. The
  four values at a given rate are grouped together for training or holdout. They
  are never treated as four experimental replicates.
- Digitization initially captured antialiased pieces of neighboring green markers.
  Overlay inspection caught this; per-symbol vertical windows were added, then
  both final overlays were checked. Only the corrected data are included.
- Wang: the ETH `-extract.pdf` has only printed pages 312, 318, 319, **not the
  methods pages**. Publisher full PDF was indexed by the web tool but repeated
  direct retrieval did not yield a PDF. It is qualitative model evidence here;
  no spectrum fitted by the authors is relabeled as experimental data.
- Ak 1999 university PDF request returned zero bytes. Metadata/abstract are not a
  quantitative control. Ma 2012 Bath PDF direct request returned HTTP 403; the
  indexed manuscript was sufficient to classify the hook observable, not to fit
  a homogeneous extension model.
- Zhu 2013: complete thesis downloaded. The four-minute descending logarithmic
  rate ramp has a specified history. Treating its apparent viscosity curve as
  independent steady states would discard that history; no such fit is made here.
- Dahl 2024 and Song 2025: full primary PDFs inspected; both say data are available
  on request. Dahl's high-temperature visualization does not by itself supply a
  matched absolute-stress, same-history uniaxial extension control. Song is Cheddar.
- 2026 freezing-fluctuation paper: publisher search preview indicates LMPS
  mozzarella and 55°C nonlinear testing. Full publisher opening failed. It is
  not target whole-milk calibration and no digitization is claimed.

See [sources.json](sources.json) for stable URLs, cohort labels and decisions.
Remaining controlled experiments are specified in the decision report. No
absence of a public dataset is used as evidence that a constitutive model is true.


## Expanded investigation, 2026-09-05

Followed Song's fractional-BKZ references and searched for fractional cheese
models, Faber/Jaishankar/McKinley semi-hard cheese measurements, Jaishankar's
2014 fractional K-BKZ formulation, and the Muliawan UBC thesis.

- Re-read the complete Song PDF, including visually checking printed equations
  and Fig. 4. Corrected the earlier omission: the mutation extension succeeds
  at low rate; the broader rate comparison refits four coefficients. Recorded
  normalization and age-versus-memory-lag questions for reproduction.
- MIT primary author records article-248 and article-221 identify successful
  semi-hard cheese texture modeling and the fractional-BKZ method respectively.
  Linked PDF requests failed; no additional digitized measurements were accepted.
- Located UBC thesis DOI 10.14288/1.0058597. Its direct PDF endpoint returned
  4,935 bytes of HTML rather than the thesis. Access remains incomplete.
- Added 17 computational ablations on the existing qualified observations:
  broader discrete/continuous memory, whole-rate holdouts, and explicitly
  descriptive joint-spectrum fits. These are our experiments on the data,
  not additional published experimental observations.

This follow-up does not claim an exhaustive search or independent reproduction
of the published mutation model. See the expanded report for the revised
interpretation and remaining experimental gaps.
