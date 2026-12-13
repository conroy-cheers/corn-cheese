use anyhow::{Context, Result};
use sim_core::{
    bowl::*,
    continuum::render::{Camera, RenderSettings, Renderer},
};
use std::{sync::Arc, time::Instant};
use winit::{
    dpi::PhysicalSize,
    event::*,
    event_loop::{ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowBuilder},
};
/// Retain brief stalls across redraws without building an unbounded input
/// delay. Time is measured in seconds and the simulation always ticks at 60 Hz.
#[derive(Default)]
struct Clock {
    pending: f64,
    dropped: f64,
}

impl Clock {
    fn advance(&mut self, elapsed: f64, paused: bool) -> u32 {
        if paused {
            return 0;
        }
        let due = self.pending + elapsed;
        self.dropped += (due - 0.1).max(0.);
        self.pending = due.min(0.1);
        let ticks = ((self.pending * 60.).floor() as u32).min(2);
        self.pending -= ticks as f64 / 60.;
        ticks
    }
}

// Presets move the motor target at the simulation rate. XY remains under
// pointer control and the solver alone decides what the spoon carries.
#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Dip,
    Lift,
    Pour,
}

fn approach(value: &mut f32, goal: f32, step: f32) {
    *value += (goal - *value).clamp(-step, step);
}

impl Gesture {
    fn step(self, pose: &mut Pose) -> bool {
        let (height, pitch) = match self {
            Self::Dip => (0.004, -0.53),
            Self::Lift => (0.11, 0.),
            Self::Pour => (pose.center.z, -1.95),
        };
        approach(&mut pose.pitch, pitch, 2. / 60.);
        // Level a loaded spoon before it leaves the bed.
        if self != Self::Lift || pose.pitch.abs() < 0.12 {
            approach(&mut pose.center.z, height, 0.060 / 60.);
        }
        (pose.center.z - height).abs() < 1e-6 && (pose.pitch - pitch).abs() < 1e-6
    }
}

struct App {
    gesture: Option<Gesture>,
    hide_controls: bool,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    sim: Bowl,
    input: Controls,
    clock: Clock,
    surface_mode: Option<(bool, bool, bool, Coating, f32)>,
    ticks: u64,
    demo: Option<&'static str>,
    recording: Vec<Pose>,
    message: String,
    renderer: Renderer,
    camera: Camera,
    egui: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    paused: bool,
    dragging: bool,
    orbiting: bool,
    shift: bool,
    pointer: [f64; 2],
    last: Instant,
    frame_ms: f64,
    simulation_rate: f64,
    rate_window: [f64; 2],
    stats: Option<[f32; 32]>,
    telemetry: Option<std::sync::mpsc::Receiver<[f32; 32]>>,
    last_sample: u64,
    minimized: bool,
}
impl App {
    async fn new(window: Arc<Window>, event_loop: &EventLoop<()>) -> Result<Self> {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .context("GPU unavailable")?;
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("Corn cheese"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                },
                None,
            )
            .await?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface unavailable")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&device, &config);
        let renderer = Renderer::bowl(&device, config.width, config.height, config.format);
        let egui = egui::Context::default();
        egui.style_mut(|style| {
            let cream = egui::Color32::from_rgb(239, 234, 220);
            style.visuals.widgets.inactive.fg_stroke.color = cream;
            style.visuals.widgets.noninteractive.fg_stroke.color = cream;
            style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(60, 64, 61);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(116, 75, 15);
        });
        let egui_state =
            egui_winit::State::new(egui.clone(), egui::ViewportId::ROOT, event_loop, None, None);
        let egui_renderer = egui_wgpu::Renderer::new(&device, config.format, None, 1);
        let sim = Bowl::new(&device, Config::default());
        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            sim,
            input: Controls::default(),
            clock: Clock::default(),
            surface_mode: None,
            ticks: 0,
            demo: None,
            recording: vec![],
            message: String::new(),
            renderer,
            camera: Camera {
                tilt: 0.78,
                yaw: 0.67,
                zoom: 1.5,
            },
            egui,
            egui_state,
            egui_renderer,
            gesture: None,
            hide_controls: false,
            paused: false,
            dragging: false,
            orbiting: false,
            shift: false,
            pointer: [0.; 2],
            last: Instant::now(),
            frame_ms: 16.67,
            simulation_rate: 1.,
            rate_window: [0.; 2],
            stats: None,
            telemetry: None,
            last_sample: 0,
            minimized: false,
        })
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.minimized = size.width == 0 || size.height == 0;
        if self.minimized {
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.renderer = Renderer::bowl(&self.device, size.width, size.height, self.config.format);
    }
    fn reset(&mut self) {
        self.sim.reset(&self.queue);
        self.clock = Clock::default();
        self.surface_mode = None;
        self.ticks = 0;
        self.last_sample = 0;
        self.telemetry = None;
        self.stats = None;
        self.rate_window = [0.; 2];
        self.input.pose = Pose::default();
        self.recording.clear();
        self.gesture = None;
        self.message.clear();
        self.dragging = false;
    }
    fn start_gesture(&mut self, gesture: Gesture) {
        self.demo = None;
        self.gesture = Some(gesture);
    }

    fn fitted_camera(&self) -> Camera {
        // Size the bowl against the short edge. Use exactly the same
        // projection for cursor picking and world-space drawing.
        let aspect = self.config.width as f32 / self.config.height as f32;
        Camera {
            zoom: self.camera.zoom * (aspect * 1.12).min(1.),
            ..self.camera
        }
    }
    fn drag(&mut self, old: Option<[f64; 2]>) {
        let camera = self.fitted_camera();
        self.demo = None;
        let pose = &mut self.input.pose;
        if self.shift {
            self.gesture = None;
            if let Some(last) = old {
                let scale = 0.33 / (camera.zoom * self.config.height as f32);
                pose.center.z =
                    (pose.center.z + (last[1] - self.pointer[1]) as f32 * scale).clamp(0., 0.16);
                pose.pitch = (pose.pitch + (last[0] - self.pointer[0]) as f32 * scale * 24.)
                    .clamp(-2.2, 1.2);
            }
            return;
        }
        let pick = |xy: [f64; 2]| {
            let ndc = [
                (xy[0] / self.config.width as f64 * 2. - 1.) as f32,
                (1. - xy[1] / self.config.height as f64 * 2.) as f32,
            ];
            camera
                .pick(
                    ndc,
                    self.config.width as f32 / self.config.height as f32,
                    pose.center.z as f64,
                )
                .map(|p| p.as_vec3())
        };
        if let Some(p) = pick(self.pointer) {
            // Relative motion keeps the spoon in place when the height or
            // modifier changes mid-drag, even in a nearly side-on view.
            let target = old
                .and_then(pick)
                .map_or(p, |before| pose.center + p - before);
            pose.center.x = target.x.clamp(-0.094, 0.094);
            pose.center.y = target.y.clamp(-0.094, 0.094);
        }
    }
    fn render(&mut self) -> Result<()> {
        if let Some(rx) = self.telemetry.take() {
            match rx.try_recv() {
                Ok(status) => {
                    self.stats = Some(status);
                    if status[27].to_bits() != 0 {
                        self.paused = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.telemetry = Some(rx),
                Err(_) => anyhow::bail!("telemetry buffer could not be mapped"),
            }
        }
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f64();
        self.last = now;
        self.frame_ms = 0.9 * self.frame_ms + 0.1 * elapsed * 1000.;
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.resize(self.window.inner_size());
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut reset = false;
        let mut config = self.sim.config;
        let input = self.egui_state.take_egui_input(&self.window);
        let ui = self.egui.clone().run(input, |ctx| {
            if self.hide_controls && self.stats.is_none_or(|m| m[27].to_bits() == 0) {
                return;
            }
            let accent = egui::Color32::from_rgb(255, 195, 82);
            let panel = egui::Frame::window(&ctx.style())
                .fill(egui::Color32::from_rgba_unmultiplied(27, 29, 28, 244))
                .inner_margin(14.)
                .rounding(12.);
            egui::Window::new("Corn cheese")
                .frame(panel)
                .default_width(240.)
                .default_pos([18., 18.])
                .resizable(false)
                .vscroll(true)
                .max_height((ctx.screen_rect().height() - 85.).max(120.))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8., 7.);
                    ui.spacing_mut().interact_size.y = 23.;
                    ui.spacing_mut().slider_width = 108.;
                    ui.horizontal(|ui| {
                        let replay = if self.demo.is_some() {
                            "Take control"
                        } else {
                            "Replay scoop"
                        };
                        let button = egui::Button::new(
                            egui::RichText::new(replay)
                                .strong()
                                .color(egui::Color32::from_rgb(48, 32, 14)),
                        )
                        .fill(accent);
                        if ui.add_sized([110., 28.], button).clicked() {
                            self.demo = self.demo.is_none().then_some("scoop");
                            self.gesture = None;
                            reset = self.demo.is_some();
                            self.paused = false;
                        }
                        if ui
                            .button(if self.paused { "Resume" } else { "Pause" })
                            .clicked()
                        {
                            self.paused = !self.paused;
                        }
                        reset |= ui.button("Reset").clicked();
                    });
                    if ui
                        .button("Replay cheese pull")
                        .on_hover_text(
                            "Close-up of a slower lift and hold based on reference footage",
                        )
                        .clicked()
                    {
                        self.demo = Some("pull");
                        self.camera = pull_camera();
                        self.paused = false;
                        reset = true;
                    }
                    if let Some(stats) = self.stats {
                        let invalid = stats[27].to_bits();
                        if invalid != 0 {
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                format!(
                                    "Stopped at {:.3} s · invalid ID {}. Reset to recover.",
                                    stats[20],
                                    invalid - 1
                                ),
                            );
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        for (gesture, label) in [
                            (Gesture::Dip, "Dip  D"),
                            (Gesture::Lift, "Lift  L"),
                            (Gesture::Pour, "Pour  P"),
                        ] {
                            if ui
                                .add_sized(
                                    [71., 26.],
                                    egui::SelectableLabel::new(
                                        self.gesture == Some(gesture),
                                        label,
                                    ),
                                )
                                .clicked()
                            {
                                self.start_gesture(gesture);
                            }
                        }
                    });
                    ui.label("Drag to move  ·  Scroll to lift");
                    ui.label("Shift + drag to lift and tilt");
                    ui.label("Right drag to orbit  ·  H to hide");
                    if let Some(stats) = self.stats {
                        ui.separator();
                        egui::Grid::new("measurements")
                            .num_columns(2)
                            .spacing([16., 5.])
                            .show(ui, |ui| {
                                ui.label("Spoon height");
                                ui.monospace(format!(
                                    "{:.0} / {:.0} mm",
                                    stats[2] * 1000.,
                                    self.input.pose.center.z * 1000.
                                ))
                                .on_hover_text("Actual / requested");
                                ui.end_row();
                                ui.label("Longest strand");
                                ui.colored_label(
                                    accent,
                                    egui::RichText::new(format!("{:.1} mm", stats[22] * 1000.))
                                        .monospace(),
                                );
                                ui.end_row();
                            });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Top").clicked() {
                            self.camera.tilt = 0.;
                            self.camera.yaw = 0.;
                        }
                        if ui.button("Side").clicked() {
                            self.camera.tilt = 1.4;
                            self.camera.yaw = 1.57;
                        }
                        if ui.button("Oblique").clicked() {
                            self.camera.tilt = 0.78;
                            self.camera.yaw = 0.67;
                        }
                    });
                    ui.add(egui::Slider::new(&mut self.camera.zoom, 0.8..=5.0).text("Zoom"));
                    ui.collapsing("Spoon", |ui| {
                        let mut height = self.input.pose.center.z * 1000.;
                        let mut pitch = self.input.pose.pitch.to_degrees();
                        let mut yaw = self.input.pose.yaw.to_degrees();
                        let mut changed = ui
                            .add(
                                egui::Slider::new(&mut height, 0.0..=160.)
                                    .suffix(" mm")
                                    .text("Height"),
                            )
                            .changed();
                        changed |= ui
                            .add(
                                egui::Slider::new(&mut pitch, -126.0..=69.)
                                    .suffix("°")
                                    .text("Pitch"),
                            )
                            .changed();
                        changed |= ui
                            .add(
                                egui::Slider::new(&mut yaw, -180.0..=180.)
                                    .suffix("°")
                                    .text("Yaw"),
                            )
                            .changed();
                        if changed {
                            self.gesture = None;
                            self.demo = None;
                            self.input.pose.center.z = height * 0.001;
                            self.input.pose.pitch = pitch.to_radians();
                            self.input.pose.yaw = yaw.to_radians();
                        }
                    });
                    ui.collapsing("Ingredients", |ui| {
                        ui.checkbox(&mut config.dry, "Dry corn");
                        egui::ComboBox::from_label("Spacing")
                            .selected_text(format!("{:.1} mm", config.spacing * 1000.))
                            .show_ui(ui, |ui| {
                                for h in [0.003, 0.0025, 0.002] {
                                    ui.selectable_value(
                                        &mut config.spacing,
                                        h,
                                        format!("{:.1} mm", h * 1000.),
                                    );
                                }
                            });
                        ui.add(
                            egui::Slider::new(&mut self.input.cooling, 0.0..=20.).text("Cooling ×"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.input.wetting, 0.0..=2.).text("Wetting"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.input.viscosity, 0.0..=1.)
                                .text("Viscosity"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.input.elasticity, 0.0..=2.)
                                .text("Elasticity"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.input.cohesion, 0.0..=2.).text("Cohesion"),
                        );
                    });
                    ui.collapsing("Diagnostics", |ui| {
                        ui.label(format!(
                            "{:.1} ms · {:.0} fps · {:.0}% real time",
                            self.frame_ms,
                            1000. / self.frame_ms.max(0.1),
                            self.simulation_rate * 100.
                        ));
                        ui.label(format!(
                            "{:.1} s · {:.2} s discarded",
                            self.ticks as f64 / 60.,
                            self.clock.dropped
                        ));
                        ui.label(format!(
                            "{} kernels · {} cheese parcels",
                            self.sim.config.kernels, self.sim.cheese
                        ));
                        if let Some(stats) = self.stats {
                            ui.label(format!(
                                "{} threads · {} over 30 mm",
                                stats[24].to_bits().saturating_sub(stats[26].to_bits()),
                                stats[23].to_bits()
                            ));
                            ui.label(format!("{} breaks", stats[25].to_bits()));
                            ui.label(format!(
                                "Bowl {:.1} °C · spoon {:.1} °C",
                                stats[29], stats[28]
                            ));
                        }
                        ui.checkbox(&mut self.input.thermal_view, "Temperature colors");
                        ui.checkbox(&mut self.input.points, "Particle view");
                        ui.checkbox(&mut self.input.temporal, "Temporal filtering")
                            .on_hover_text("Reduce shimmer on the cheese and corn. Particle and temperature views bypass the filter.");
                        ui.add_enabled(self.input.temporal, egui::Checkbox::new(&mut self.input.strand_motion, "Strand motion vectors"))
                            .on_hover_text("Track highlights along moving cheese strands during temporal filtering.");
                        ui.add_enabled(self.input.temporal, egui::Checkbox::new(&mut self.input.fluid_motion, "Fluid motion vectors"))
                            .on_hover_text("Follow cheese as it slides across the spoon and pours back into the bowl.");
                        ui.checkbox(&mut self.input.show_coating, "Show cheese coating")
                            .on_hover_text(
                                "Toggle the film and meniscus without changing the simulation.",
                            );
                        ui.horizontal(|ui| {
                            ui.label("Coating");
                            ui.selectable_value(&mut self.input.coating, Coating::Hybrid, "Hybrid")
                                .on_hover_text(
                                    "Screen-space contacts and wetness that rolls with the corn",
                                );
                            ui.selectable_value(&mut self.input.coating, Coating::Mesh, "Mesh")
                                .on_hover_text("Original film simulated on the kernel surface");
                        });
                        if ui.button("Save input trace").clicked() {
                            let name = format!(
                                "bowl-{}.csv",
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_millis()
                            );
                            self.message = match save_trace(name.as_ref(), &self.recording) {
                                Ok(()) => name,
                                Err(e) => e.to_string(),
                            };
                        }
                        if !self.message.is_empty() {
                            ui.label(&self.message);
                        }
                    });
                });
        });
        self.egui_state
            .handle_platform_output(&self.window, ui.platform_output);
        if config.dry != self.sim.config.dry || config.spacing != self.sim.config.spacing {
            self.sim = Bowl::new(&self.device, config);
            reset = true;
        }
        if reset {
            self.reset();
        }
        let advanced = self.clock.advance(elapsed, self.paused);
        for _ in 0..advanced {
            if let Some(scene) = self.demo {
                self.input.pose = trace(scene, self.ticks as f32 / 60.);
            }
            if let Some(action) = self.gesture
                && action.step(&mut self.input.pose)
            {
                self.gesture = None;
            }
            self.sim.controls(&self.queue, self.input);
            let mut step = self.device.create_command_encoder(&Default::default());
            self.sim.tick(&mut step);
            self.queue.submit(Some(step.finish()));
            self.ticks += 1;
            if self.recording.len() < 36000 {
                self.recording.push(self.input.pose);
            }
        }
        self.rate_window[0] += elapsed;
        self.rate_window[1] += advanced as f64 / 60.;
        if self.rate_window[0] >= 0.5 {
            self.simulation_rate = self.rate_window[1] / self.rate_window[0];
            self.rate_window = [0.; 2];
        }
        if self.telemetry.is_none() && self.ticks >= self.last_sample + 6 {
            self.last_sample = self.ticks;
            self.telemetry = Some(self.sim.telemetry(&self.device, &self.queue));
        }
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // World-space meshes remain valid across camera-only redraws.
        let mode = (
            self.input.thermal_view,
            self.input.points,
            self.input.show_coating,
            self.input.coating,
            self.input.wetting,
        );
        if advanced == 0 {
            // The temporal filter can be toggled without rebuilding the mesh.
            self.sim.controls(&self.queue, self.input);
        }
        if advanced > 0 || self.surface_mode != Some(mode) {
            self.sim.reconstruct(&mut encoder);
            self.surface_mode = Some(mode);
        }
        self.sim.draw(
            &self.queue,
            &mut encoder,
            &self.renderer,
            &view,
            RenderSettings {
                camera: self.fitted_camera(),
                aspect: self.config.width as f32 / self.config.height as f32,
                temperature: false,
            },
        );
        let jobs = self.egui.tessellate(ui.shapes, ui.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ui.pixels_per_point,
        };
        for (id, delta) in ui.textures_delta.set {
            self.egui_renderer
                .update_texture(&self.device, &self.queue, id, &delta);
        }
        let callbacks = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &jobs,
            &screen,
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Bowl controls"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.egui_renderer.render(&mut pass, &jobs, &screen);
        }
        self.queue
            .submit(callbacks.into_iter().chain(Some(encoder.finish())));
        frame.present();
        for id in ui.textures_delta.free {
            self.egui_renderer.free_texture(&id);
        }
        Ok(())
    }
}
pub fn run() -> Result<()> {
    env_logger::init();
    let args: Vec<_> = std::env::args().collect();
    let smoke: Option<u32> = args
        .windows(2)
        .find(|w| w[0] == "--smoke-frames")
        .map(|w| w[1].parse())
        .transpose()?;
    let event_loop = EventLoop::new()?;
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Corn cheese")
            .with_inner_size(PhysicalSize::new(1280, 900))
            .build(&event_loop)?,
    );
    let mut app = pollster::block_on(App::new(window.clone(), &event_loop))?;
    let mut frames = 0;
    let mut smoke_start = Instant::now();
    let error = std::rc::Rc::new(std::cell::RefCell::new(None));
    let failure = error.clone();
    event_loop.run(move |event, target| {
        target.set_control_flow(if app.minimized {
            ControlFlow::Wait
        } else {
            ControlFlow::Poll
        });
        match event {
            Event::WindowEvent { event, window_id } if window_id == window.id() => {
                let response = app.egui_state.on_window_event(&window, &event);
                match event {
                    WindowEvent::CloseRequested => target.exit(),
                    WindowEvent::Resized(size) => app.resize(size),
                    WindowEvent::ScaleFactorChanged { .. } => app.resize(window.inner_size()),
                    WindowEvent::Focused(false) => {
                        app.dragging = false;
                        app.orbiting = false;
                    }
                    WindowEvent::ModifiersChanged(m) => app.shift = m.state().shift_key(),
                    WindowEvent::CursorMoved { position, .. } => {
                        let old = app.pointer;
                        app.pointer = [position.x, position.y];
                        if app.orbiting {
                            app.camera.yaw -= (position.x - old[0]) as f32 * 0.006;
                            app.camera.tilt = (app.camera.tilt
                                + (position.y - old[1]) as f32 * 0.006)
                                .clamp(0., 1.53);
                        }
                        if app.dragging {
                            app.drag(Some(old));
                        }
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        let active = state == ElementState::Pressed && !response.consumed;
                        if button == MouseButton::Left {
                            app.dragging = active;
                            if active {
                                app.drag(None);
                            }
                        }
                        if button == MouseButton::Right {
                            app.orbiting = active;
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } if !response.consumed => {
                        let y = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y as f64,
                            MouseScrollDelta::PixelDelta(p) => p.y / 40.,
                        };
                        app.demo = None;
                        app.gesture = None;
                        if app.shift {
                            app.input.pose.pitch =
                                (app.input.pose.pitch + y as f32 * 0.1).clamp(-2.2, 1.2);
                        } else {
                            app.input.pose.center.z =
                                (app.input.pose.center.z + y as f32 * 0.003).clamp(0., 0.16);
                        }
                    }
                    WindowEvent::KeyboardInput { event, .. }
                        if !response.consumed
                            && event.state == ElementState::Pressed
                            && !event.repeat =>
                    {
                        match event.physical_key {
                            PhysicalKey::Code(KeyCode::Space) => app.paused = !app.paused,
                            PhysicalKey::Code(KeyCode::KeyR) => app.reset(),
                            PhysicalKey::Code(KeyCode::KeyD) => app.start_gesture(Gesture::Dip),
                            PhysicalKey::Code(KeyCode::KeyL) => app.start_gesture(Gesture::Lift),
                            PhysicalKey::Code(KeyCode::KeyP) => app.start_gesture(Gesture::Pour),
                            PhysicalKey::Code(KeyCode::KeyH) => {
                                app.hide_controls = !app.hide_controls
                            }
                            _ => {}
                        }
                    }
                    WindowEvent::RedrawRequested => {
                        frames += 1;
                        if smoke.is_some() && frames == 4 {
                            let _ = window.request_inner_size(PhysicalSize::new(900, 700));
                            app.camera.tilt = 0.6;
                        }
                        if smoke.is_some() {
                            match frames {
                                12 => app.paused = true,
                                13 => {
                                    app.input.temporal = false;
                                    app.input.show_coating = false;
                                    app.camera.zoom = 4.;
                                }
                                14 => {
                                    app.input.temporal = true;
                                    app.input.strand_motion = false;
                                    app.input.fluid_motion = false;
                                }
                                15 => {
                                    app.input.show_coating = true;
                                    app.input.coating = Coating::Mesh;
                                }
                                16 => {
                                    app.camera.zoom = 1.5;
                                    app.paused = false;
                                }
                                18 => {
                                    app.input.coating = Coating::Hybrid;
                                    app.input.strand_motion = true;
                                    app.input.fluid_motion = true;
                                    app.start_gesture(Gesture::Dip);
                                }
                                24 => app.start_gesture(Gesture::Lift),
                                36 => app.start_gesture(Gesture::Pour),
                                48 => {
                                    app.demo = Some("scoop");
                                    app.gesture = None;
                                }
                                64 => app.camera.tilt = 1.4,
                                96 => {
                                    app.reset();
                                    smoke_start = Instant::now();
                                }
                                _ => {}
                            }
                        }
                        if let Err(e) = app.render() {
                            *failure.borrow_mut() = Some(e);
                            target.exit();
                        }
                        if smoke.is_some() && app.stats.is_some_and(|m| m[27].to_bits() != 0) {
                            *failure.borrow_mut() =
                                Some(anyhow::anyhow!("GPU solver stopped during smoke test"));
                            target.exit();
                        }
                        if smoke.is_some_and(|n| frames >= n) {
                            if frames > 96 {
                                let wall = smoke_start.elapsed().as_secs_f64();
                                println!(
                                    "Since reset {:.2} s wall, {:.3}x real time, {:.3} s discarded",
                                    wall,
                                    app.ticks as f64 / (60. * wall),
                                    app.clock.dropped
                                );
                            }
                            println!(
                                "Native smoke: {:.2} ms/frame, simulation {:.0}%, ticks={}",
                                app.frame_ms,
                                app.simulation_rate * 100.,
                                app.ticks
                            );
                            target.exit();
                        }
                    }
                    _ => {}
                }
            }
            Event::AboutToWait if !app.minimized => window.request_redraw(),
            _ => {}
        }
    })?;
    if let Some(e) = error.take() {
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Clock, Gesture, Pose};

    #[test]
    fn spoon_presets_preserve_horizontal_control() {
        let mut pose = Pose::default();
        let start = pose.center.truncate();
        for action in [Gesture::Dip, Gesture::Lift, Gesture::Pour] {
            assert!((0..180).any(|_| action.step(&mut pose)));
            assert_eq!(pose.center.truncate(), start);
            match action {
                Gesture::Dip => assert!(pose.center.z <= 0.005 && pose.pitch < -0.5),
                Gesture::Lift => assert!(pose.center.z >= 0.1 && pose.pitch.abs() < 1e-6),
                Gesture::Pour => assert!(pose.pitch < -1.8 && pose.center.z >= 0.1),
            }
        }
    }

    #[test]
    fn short_stall_is_recovered_without_advancing_during_pause() {
        let mut clock = Clock::default();
        assert_eq!(clock.advance(0.075, false), 2);
        assert_eq!(clock.advance(2., true), 0);
        assert_eq!(clock.advance(0.010, false), 2);
        assert_eq!(clock.advance(0.010, false), 1);
        assert_eq!(clock.dropped, 0.);
        assert!((clock.pending + 5. / 60. - 0.095).abs() < 1e-10);
    }

    #[test]
    fn prolonged_stall_is_bounded_and_accounted_for() {
        let mut clock = Clock::default();
        let ticks = clock.advance(1., false);
        assert_eq!(ticks, 2);
        assert_eq!(clock.dropped, 0.9);
        assert!((clock.pending + ticks as f64 / 60. - 0.1).abs() < 1e-10);
    }
}
