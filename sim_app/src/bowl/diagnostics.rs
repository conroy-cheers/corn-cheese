//! Rendering controls for the skillet. Solo only overrides scene layers.
//! Edits to lighting, coating, etc. survive switching or leaving solo.
use egui::{Checkbox, Ui};
use sim_core::{
    bowl::{Coating, Config, Controls, Effect, Visuals},
    continuum::render::{BowlQuality, BowlSampling},
};

const LAYERS: [(Effect, &str); 8] = [
    (Effect::Fluid, "Cheese fluid"),
    (Effect::LooseDrops, "Loose drops"),
    (Effect::Strands, "Strands"),
    (Effect::Webs, "Webbing"),
    (Effect::Kernels, "Corn kernels"),
    (Effect::Spoon, "Spoon"),
    (Effect::Bowl, "Skillet"),
    (Effect::Table, "Table"),
];

pub(super) struct Diagnostics {
    pub screen_fluid: bool,
    pub sampling: BowlSampling,
    startup: BowlSampling,
    startup_screen_fluid: bool,
    supported: BowlSampling,
    solo: Option<(Effect, Visuals)>,
}

impl Diagnostics {
    pub fn new(quality: BowlQuality, supported: BowlSampling, screen_fluid: bool) -> Self {
        let mut startup = BowlSampling::from(quality);
        startup.msaa &= supported.msaa;
        startup.contact_msaa &= supported.contact_msaa;
        Self {
            screen_fluid,
            startup_screen_fluid: screen_fluid,
            sampling: startup,
            startup,
            supported,
            solo: None,
        }
    }

    fn restore(&mut self, u: &mut Controls) {
        self.screen_fluid = self.startup_screen_fluid;
        self.sampling = self.startup;
        self.solo = None;
        *u = Controls {
            visuals: self.startup.initial_visuals(),
            pose: u.pose,
            cooling: u.cooling,
            viscosity: u.viscosity,
            wetting: u.wetting,
            elasticity: u.elasticity,
            cohesion: u.cohesion,
            ..Controls::default()
        };
    }

    fn toggle_solo(&mut self, v: &mut Visuals, layer: Effect) {
        let saved = self.solo.map_or(*v, |(_, previous)| previous);
        let restore = self.solo.is_some_and(|(active, _)| active == layer);
        self.solo = (!restore).then_some((layer, saved));
        for (id, _) in LAYERS {
            v.set(
                id,
                if restore {
                    saved.enabled(id)
                } else {
                    id == layer
                },
            );
        }
    }

    fn layers(&mut self, ui: &mut Ui, v: &mut Visuals) {
        ui.horizontal(|ui| {
            for (label, show) in [("Show all", true), ("Hide all", false)] {
                if ui.button(label).clicked() {
                    self.solo = None;
                    for (id, _) in LAYERS {
                        v.set(id, show);
                    }
                }
            }
        });
        egui::Grid::new("bowl_layers")
            .num_columns(2)
            .min_col_width(48.)
            .show(ui, |ui| {
                for (id, label) in LAYERS {
                    let mut on = v.enabled(id);
                    let checkbox = ui.checkbox(&mut on, label);
                    if checkbox.changed() {
                        self.solo = None;
                        v.set(id, on);
                    }
                    if id == Effect::LooseDrops {
                        checkbox.on_hover_text(
                            "Reconstructed cheese outside the main grid, including spills on the counter.",
                        );
                    }
                    let solo = self.solo.is_some_and(|(active, _)| active == id);
                    if ui
                        .selectable_label(solo, "Solo")
                        .on_hover_text("Click again to restore your previous layer mix.")
                        .clicked()
                    {
                        self.toggle_solo(v, id);
                    }
                    ui.end_row();
                }
            });
    }

    pub fn show(&mut self, ui: &mut Ui, u: &mut Controls, config: Config) {
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .button("Restore visuals")
                .on_hover_text(
                    "Restore the launch preset. Keep the camera, spoon, ingredients and time.",
                )
                .clicked()
            {
                self.restore(u);
            }
            if let Some((id, _)) = self.solo
                && ui.button("Exit solo").clicked()
            {
                self.toggle_solo(&mut u.visuals, id);
            }
        });
        ui.spacing_mut().item_spacing.y = 3.;
        let visible = LAYERS
            .iter()
            .filter(|(id, _)| u.visuals.enabled(*id))
            .count();
        egui::CollapsingHeader::new(format!("Scene layers   {visible}/{}", LAYERS.len()))
            .id_source("scene_layers")
            .show(ui, |ui| self.layers(ui, &mut u.visuals));
        ui.collapsing("Lighting & materials", |ui| lighting(ui, &mut u.visuals));
        ui.collapsing("Cheese surfaces", |ui| {
            ui.add_enabled(!config.dry && !u.points && !u.thermal_view,
                Checkbox::new(&mut self.screen_fluid, "Screen-space fluid (experimental)"))
                .on_hover_text("Project the pool from above. Keep the spoonful, drips and strands in 3D. Physics stays the same.");
            surfaces(ui, &mut u.visuals);
        });
        ui.collapsing("Coating", |ui| coating(ui, u, config));
        ui.collapsing("Sampling & motion", |ui| self.sampling(ui, u, config));
        ui.checkbox(&mut u.thermal_view, "Temperature colors");
        ui.checkbox(&mut u.points, "Particle view");
        ui.separator();
    }

    fn sampling(&mut self, ui: &mut Ui, u: &mut Controls, config: Config) {
        let shaded = !u.points && !u.thermal_view;
        ui.add_enabled(shaded, Checkbox::new(&mut u.temporal, "Temporal filtering"))
            .on_disabled_hover_text("Bypassed in particle and temperature views.");
        ui.add_enabled_ui(shaded && u.temporal, |ui| {
            ui.checkbox(&mut u.strand_motion, "Strand motion vectors")
                .on_hover_text("Follow strands as they stretch during a lift.");
            ui.checkbox(&mut u.fluid_motion, "Fluid motion vectors")
                .on_hover_text("Track cheese sliding off the spoon during a pour.");
        });
        ui.add_enabled(
            self.supported.msaa,
            Checkbox::new(&mut self.sampling.msaa, "4× scene MSAA"),
        )
        .on_hover_text("Use four samples per pixel for scene color, depth and motion.")
        .on_disabled_hover_text("4× sampling is unavailable for this window format.");
        ui.add_enabled(
            self.supported.contact_msaa,
            Checkbox::new(&mut self.sampling.contact_msaa, "4× contact MSAA"),
        )
        .on_hover_text("Coverage samples for the Hybrid coating mask only.")
        .on_disabled_hover_text("4× sampling is unavailable for the contact mask format.");
        switch(
            ui,
            &mut u.visuals,
            Effect::KernelCulling,
            "Kernel occlusion culling",
            "Test kernels against this frame’s depth before shading. Shadows and the coating mask still use every kernel.",
        );
        if config.mesh_interval() > 1 {
            switch(
                ui,
                &mut u.visuals,
                Effect::Refit,
                "Reuse cheese mesh",
                "Move the previous mesh with the cheese between rebuilds. Turn off to rebuild every frame.",
            );
        }
        if self.sampling.fast {
            ui.separator();
            ui.strong("Fast rendering");
            switches(
                ui,
                &mut u.visuals,
                &[
                    (
                        Effect::StrandWidth,
                        "Widen thin strands",
                        "Give subpixel fibers a minimum width in the camera view.",
                    ),
                    (
                        Effect::CoarseKernels,
                        "Coarser corn mesh",
                        "Use every second ring and sector on each kernel.",
                    ),
                    (
                        Effect::FastShadows,
                        "Fewer shadow taps",
                        "Use 6 blocker and 12 lighting samples instead of 12 and 24.",
                    ),
                    (
                        Effect::FastContacts,
                        "Fewer contact taps",
                        "Use 16 samples around Hybrid contacts instead of 64.",
                    ),
                ],
            );
        }
    }
}

fn switch(ui: &mut Ui, v: &mut Visuals, id: Effect, label: &str, tip: &str) {
    let mut on = v.enabled(id);
    if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
        v.set(id, on);
    }
}

fn switches(ui: &mut Ui, v: &mut Visuals, items: &[(Effect, &str, &str)]) {
    for &(id, label, tip) in items {
        switch(ui, v, id, label, tip);
    }
}

fn lighting(ui: &mut Ui, v: &mut Visuals) {
    use Effect::*;
    switch(
        ui,
        v,
        Lighting,
        "Surface lighting",
        "Turn off to inspect base colors and coating without lights or reflections. Contact occlusion is independent.",
    );
    ui.add_enabled_ui(v.enabled(Lighting), |ui| {
        switch(
            ui,
            v,
            Shadows,
            "Shadow map",
            "Cast and receive shadows from the main light.",
        );
        ui.add_enabled_ui(v.enabled(Shadows), |ui| {
            switch(
                ui,
                v,
                SoftShadows,
                "Soft shadows",
                "Turn off to use one depth comparison with no blocker search.",
            );
        });
        switches(
            ui,
            v,
            &[
                (
                    Specular,
                    "Specular highlights",
                    "Direct light glints on food, cast iron and steel.",
                ),
                (
                    Reflections,
                    "Reflections",
                    "Window, light strips and reflected surroundings on the spoon.",
                ),
                (
                    Fresnel,
                    "Fresnel rim",
                    "Extra reflectance at grazing angles.",
                ),
                (
                    Transmission,
                    "Light through cheese",
                    "Warm backlighting through thin cheese.",
                ),
                (
                    Grooves,
                    "Strand grooves",
                    "Fine ripples in the normals of exposed fibers.",
                ),
                (
                    FiberGlints,
                    "Strand glints",
                    "Directional highlights along fibers, independent of the other highlights.",
                ),
            ],
        );
    });
    ui.separator();
    switches(
        ui,
        v,
        &[
            (
                Occlusion,
                "Ambient occlusion",
                "Local darkening from nearby corn, fluid and strands.",
            ),
            (
                Browning,
                "Cheese browning",
                "Toasted pigment and reduced gloss on exposed cheese.",
            ),
            (
                KernelPigment,
                "Kernel coloring",
                "Individual color, germ and crease shading.",
            ),
            (
                CastIron,
                "Cast-iron texture",
                "Sand-cast relief, uneven seasoning and wear on the lip and grip.",
            ),
            (
                TableTexture,
                "Cork and marble",
                "Cork flecks and marble veins on the table.",
            ),
        ],
    );
}

fn surfaces(ui: &mut Ui, v: &mut Visuals) {
    use Effect::*;
    switches(
        ui,
        v,
        &[
            (
                DensityFilter,
                "Density smoothing",
                "Filter the fluid field before extracting its surface.",
            ),
            (
                SmoothNormals,
                "Smooth fluid normals",
                "Blend neighboring gradients for shading.",
            ),
            (
                Relaxation,
                "Mesh relaxation",
                "Smooth adjacent surface vertices after extraction.",
            ),
            (
                SpoonMantle,
                "Spoon lip buildup",
                "Extra liquid around the raised edge of the spoon.",
            ),
            (
                RootFlares,
                "Strand root flares",
                "Thicken the fluid at the base of a strand.",
            ),
            (
                StrandLift,
                "Fluid rise at strands",
                "Pull nearby fluid up around a strand.",
            ),
            (
                SurfaceJoin,
                "Blend joins",
                "Blend strands and webbing into the nearby liquid.",
            ),
            (
                Forks,
                "Split fibers",
                "Draw a second, finer fiber on split strands.",
            ),
            (
                Caps,
                "Strand end caps",
                "Round off attached and broken ends.",
            ),
        ],
    );
}

fn coating(ui: &mut Ui, u: &mut Controls, config: Config) {
    ui.checkbox(&mut u.show_coating, "Show cheese coating")
        .on_hover_text("Toggle film and meniscus together. Wetness continues to evolve.");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut u.coating, Coating::Hybrid, "Hybrid")
            .on_hover_text("Screen-space contacts and wetness that rolls with the corn.");
        ui.selectable_value(&mut u.coating, Coating::Mesh, "Mesh")
            .on_hover_text("Original film simulated on the kernel surface.");
    });
    let active = !config.dry && !u.points && !u.thermal_view && u.wetting > 0.;
    if !active {
        ui.weak("Coating is inactive in this view.");
    }
    ui.add_enabled_ui(active && u.show_coating, |ui| {
        let v = &mut u.visuals;
        switch(
            ui,
            v,
            Effect::SpoonFilm,
            "Spoon film",
            "Thin wet layer on the steel.",
        );
        switch(
            ui,
            v,
            Effect::Meniscus,
            "Corn meniscus",
            "Rise of the fluid around kernels.",
        );
        switch(
            ui,
            v,
            Effect::RetainedFilm,
            "Retained glaze",
            "Film already clinging to the corn.",
        );
        let hybrid = u.coating != Coating::Mesh;
        switch(
            ui,
            v,
            Effect::ContactFilm,
            if hybrid {
                "Screen-space film"
            } else {
                "Mesh contact film"
            },
            "Fresh cheese at the contact with the liquid.",
        );
        if hybrid {
            ui.add_enabled_ui(v.enabled(Effect::ContactFilm), |ui| {
                switch(
                    ui,
                    v,
                    Effect::ContactNormals,
                    "Contact normals",
                    "Round the edge of the film toward nearby cheese.",
                );
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_preserves_layer_mix_and_independent_shading_edits() {
        let mut menu = Diagnostics::new(BowlQuality::Fast, BowlQuality::Multisample.into(), false);
        let mut v = Visuals::default();
        v.set(Effect::Table, false);
        menu.toggle_solo(&mut v, Effect::Strands);
        v.set(Effect::Shadows, false);
        menu.toggle_solo(&mut v, Effect::Webs);
        for (id, _) in LAYERS {
            assert_eq!(v.enabled(id), id == Effect::Webs);
        }
        menu.toggle_solo(&mut v, Effect::Webs);
        for (id, _) in LAYERS {
            assert_eq!(v.enabled(id), id != Effect::Table);
        }
        assert!(!v.enabled(Effect::Shadows));
    }

    #[test]
    fn launch_preset_controls_culling_until_manually_changed() {
        for quality in [
            BowlQuality::Fast,
            BowlQuality::SingleSample,
            BowlQuality::Multisample,
        ] {
            let mut menu = Diagnostics::new(quality, BowlQuality::Multisample.into(), true);
            let mut u = Controls::default();
            menu.sampling.msaa = !menu.sampling.msaa;
            menu.screen_fluid = false;
            menu.restore(&mut u);
            assert!(menu.screen_fluid);
            assert_eq!(
                u.visuals.enabled(Effect::KernelCulling),
                quality != BowlQuality::Multisample
            );
        }
    }

    #[test]
    fn diagnostics_clicks_and_restore_leave_inputs_intact() {
        use egui::{Event, PointerButton, RawInput, Shape};
        let ctx = egui::Context::default();
        ctx.memory_mut(|m| m.set_everything_is_visible(true));
        ctx.style_mut(|s| s.animation_time = 0.);
        let config = Config::for_hz(1000).unwrap();
        let mut menu = Diagnostics::new(BowlQuality::Fast, BowlQuality::Multisample.into(), false);
        let mut u = Controls {
            cooling: 3.,
            viscosity: 1.2,
            wetting: 0.3,
            cohesion: 0.5,
            elasticity: 1.4,
            ..Default::default()
        };
        u.pose.pitch = -0.6;
        let original = u;
        let mut frame = |events| {
            let output = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_width(216.);
                        menu.show(ui, &mut u, config);
                    });
                },
            );
            (output.shapes, u, menu.sampling)
        };
        frame(Vec::new());
        let mut click = |label: &str| {
            let pos = frame(Vec::new())
                .0
                .into_iter()
                .find_map(|shape| match shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![Event::PointerMoved(pos), button(true)]);
            let (_, input, sampling) = frame(vec![button(false)]);
            (input, sampling)
        };
        assert!(!click("Spoon").0.visuals.enabled(Effect::Spoon));
        assert!(!click("Shadow map").0.visuals.enabled(Effect::Shadows));
        assert!(!click("Blend joins").0.visuals.enabled(Effect::SurfaceJoin));
        assert!(
            !click("Screen-space film")
                .0
                .visuals
                .enabled(Effect::ContactFilm)
        );
        assert!(
            !click("Kernel occlusion culling")
                .0
                .visuals
                .enabled(Effect::KernelCulling)
        );
        assert!(!click("Reuse cheese mesh").0.visuals.enabled(Effect::Refit));
        assert!(click("4× scene MSAA").1.msaa);
        assert!(!click("4× contact MSAA").1.contact_msaa);
        assert!(!click("Temporal filtering").0.temporal);
        let (restored, sampling) = click("Restore visuals");
        assert_eq!(sampling, BowlQuality::Fast.into());
        assert!(restored.temporal);
        assert_eq!(restored.visuals, original.visuals);
        assert_eq!(restored.pose, original.pose);
        assert_eq!(restored.wetting, original.wetting);
        assert_eq!(restored.cooling, original.cooling);
        assert_eq!(restored.viscosity, original.viscosity);
        assert_eq!(restored.cohesion, original.cohesion);
        assert_eq!(restored.elasticity, original.elasticity);
    }
}
