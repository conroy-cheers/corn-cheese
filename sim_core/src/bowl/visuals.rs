//! Render-only switches. The first word affects reconstructed geometry or
//! vertex attributes. The second can change on a paused, already refitted mesh.
use super::{Coating, Controls};

// Keep the CPU switches and shader constants in one place. Each set bit
// disables one feature. BowlSampling sets the launch defaults.
macro_rules! effects {
    ($($name:ident = $index:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Effect { $($name = $index),+ }

        pub(crate) const WGSL: &str = concat!(
            $("const FX_", stringify!($name), " = ", stringify!($index), "u;\n",)+
            "fn enabled(id:u32)->bool { return (u.disabled[id/32u] & (1u << (id%32u))) == 0u; }\n"
        );
    };
}

effects! {
    Fluid = 0,
    Kernels = 1,
    Strands = 2,
    Webs = 3,
    Spoon = 4,
    Bowl = 5,
    Table = 6,
    LooseDrops = 7,
    Forks = 8,
    Caps = 9,
    RootFlares = 10,
    SurfaceJoin = 11,
    SpoonMantle = 12,
    SpoonFilm = 13,
    RetainedFilm = 14,
    ContactFilm = 15,
    Meniscus = 16,
    Occlusion = 17,
    DensityFilter = 18,
    Relaxation = 19,
    Refit = 20,
    CoarseKernels = 21,
    KernelPigment = 22,
    StrandLift = 23,
    SmoothNormals = 24,

    Shadows = 32,
    SoftShadows = 33,
    Specular = 34,
    Reflections = 35,
    Fresnel = 36,
    Transmission = 37,
    Browning = 38,
    Grooves = 39,
    FiberGlints = 40,
    CastIron = 41,
    TableTexture = 42,
    ContactNormals = 43,
    StrandWidth = 44,
    FastShadows = 45,
    FastContacts = 46,
    Lighting = 47,
    KernelCulling = 48,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visuals {
    disabled: [u32; 2],
}

impl Visuals {
    pub fn enabled(self, effect: Effect) -> bool {
        self.disabled[effect as usize / 32] & (1 << (effect as u8 % 32)) == 0
    }

    pub fn set(&mut self, effect: Effect, enabled: bool) {
        let word = &mut self.disabled[effect as usize / 32];
        let mask = 1 << (effect as u8 % 32);
        if enabled {
            *word &= !mask;
        } else {
            *word |= mask;
        }
    }

    pub(crate) fn uniform(self) -> [u32; 4] {
        [self.disabled[0], self.disabled[1], 0, 0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshSettings {
    thermal: bool,
    points: bool,
    coating: Coating,
    show: bool,
    wetting: f32,
    disabled: u32,
}

impl Controls {
    pub fn mesh_settings(self) -> MeshSettings {
        let mut disabled = self.visuals.disabled[0];
        // Hybrid fresh contact is entirely screen-space.
        if self.coating != Coating::Mesh {
            disabled &= !(1 << Effect::ContactFilm as u8);
        }
        MeshSettings {
            thermal: self.thermal_view,
            points: self.points,
            show: self.show_coating,
            coating: self.coating,
            wetting: self.wetting,
            disabled,
        }
    }
}
