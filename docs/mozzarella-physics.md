# What the simulation represents

Mozzarella is a hydrated casein-protein network containing fat and serum. Its manufacture creates a directional microstructure. Heating permits substantial rearrangement and flow without making the protein network disappear. Microscopy of low-moisture part-skim mozzarella found that melting reduced anisotropy and extension restored alignment in the direction of stretch. Fat morphology also changed during that process ([Yang et al., 2016](https://doi.org/10.1016/j.idairyj.2016.06.013)).

A visible cheese string is a macroscopic piece of this composite material. In the pan, differential motion between a utensil, kernels, and surrounding cheese stretches material bridges. The network carries tensile stress as the bridge elongates and its cross-section changes. This interpretation does not require stirring to synthesize new protein chains or create one molecular bond per visible string.

Controlled mozzarella experiments observe both neck thinning and neck propagation, including a stable neck followed by apparent strain hardening. Temperature, composition, calcium and manufacturing history materially affect the load-extension response ([Ma et al., 2012](https://researchportal.bath.ac.uk/files/6956984/Emanuelsson_Patterson_J_Dairy_Science_2012.pdf)). Calcium reduction also changes hydration and meltability ([Joshi et al., 2004](https://pubmed.ncbi.nlm.nih.gov/15328208/)).

## Mapping to the legacy implementation

The bond-based mapping below applies to `--legacy`. The default app now uses [the continuum implementation](continuum.md), with material tensors and mass-bearing thin geometry.

The particle network is a coarse numerical representation of material continuity and stress memory. Edges are not literal molecular bonds, and the 0.15-second contact dwell is an engineering parameter, not a measured mozzarella association rate. Formation after sustained contact approximates material joining; breaking an edge approximates loss of load-bearing continuity at a scale much larger than a protein molecule.

The constitutive approximation currently combines density resistance, viscosity, compliant tensile constraints, plastic rest-length evolution, and damage. Stretch-dependent edge compliance models geometrical thinning; it is not a complete molecular or continuum model of mozzarella strain hardening. The network can reorient as particles move, but there is no separately calibrated protein-orientation tensor or explicit fat/water phase.

The controlled tensile scene uses a dog-bone-shaped specimen with two prescribed grips. It is a numerical diagnostic, with an intentional narrow gauge region, and is not a reproduction of the molten-cheese hook experiment. The initial specimen is held for 0.25 seconds while its numerical network forms. Grip motion then loads the sample symmetrically. Thinning, connectivity loss, compression error, and bond reaction are measured independently of the renderer.

The reported neck area is particle volume divided by bin width in the central gauge region. It is resolution-dependent and does not prove exact volume conservation. The reported grip force includes elastic bond contributions only, uses normalized simulation mass, and must not be interpreted as a measured force in newtons or a calibrated total grip load.

## Boundaries that remain

- No temperature field, moisture loss, fat migration, or cooling skin.
- No calibration against a specified mozzarella product or cooking recipe.
- No molecular association kinetics or calibrated relaxation spectrum.
- No resolved micron-scale fibres or independent adaptive physical strand chains.
- No validation of stable neck propagation and strain hardening against a measured mozzarella load-extension curve.

Correct constraint equations and a plausible qualitative tensile sequence improve the simulator, but they do not establish a predictive model of real mozzarella.
