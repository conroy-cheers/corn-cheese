mod assisted;
mod diagnostics;
use anyhow::{Context, Result};
use assisted::Assisted;
use diagnostics::Diagnostics;
use sim_core::{
    bowl::*,
    continuum::render::{BowlQuality, BowlSampling, Camera, RenderSettings, Renderer},
};
use std::{sync::Arc, time::Duration};
use web_time::Instant;
#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::ControlFlow;
use winit::{
    dpi::PhysicalSize,
    event::*,
    event_loop::EventLoop,
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    window::{Window, WindowBuilder},
};

#[derive(Default)]
struct Clock {
    simulated: Duration,
    dropped: Duration,
    frames: u64,
}

impl Clock {
    fn advance(&mut self, elapsed: Duration, paused: bool, limit: Duration) -> Option<Duration> {
        if paused {
            return None;
        }
        let dt = frame_duration(elapsed.min(limit));
        self.dropped += elapsed.saturating_sub(dt);
        self.simulated += dt;
        self.frames += 1;
        Some(dt)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Dip,
    Lift,
    Pour,
}

fn approach(value: &mut f32, goal: f32, step: f32) {
    *value += (goal - *value).clamp(-step, step);
}

// The canvas fills the viewport in CSS. Keep its backing textures bounded
// on high-DPI touch screens, independently of the input coordinate space.
fn backing_size(size: PhysicalSize<u32>, touch: bool) -> PhysicalSize<u32> {
    let pixels = f64::from(size.width) * f64::from(size.height);
    if !touch || pixels <= 390_000. {
        return size;
    }
    let scale = (390_000. / pixels).sqrt();
    PhysicalSize::new(
        (f64::from(size.width) * scale).round().max(1.) as u32,
        (f64::from(size.height) * scale).round().max(1.) as u32,
    )
}

struct App {
    touch_display: bool,
    viewport: PhysicalSize<u32>,
    assisted: Assisted,
    touch: Option<u64>,
    hide_controls: bool,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    sim: Bowl,
    input: Controls,
    clock: Clock,
    surface_mode: Option<MeshSettings>,
    demo: Option<&'static str>,
    #[cfg(not(target_arch = "wasm32"))]
    recording: Vec<(TraceSample, Duration)>,
    message: String,
    renderer: Renderer,
    diagnostics: Diagnostics,
    camera: Camera,
    egui: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    paused: bool,
    dragging: Option<MouseButton>,
    orbiting: Option<MouseButton>,
    modifiers: ModifiersState,
    pointer: [f64; 2],
    pointing: bool,
    intro_start: Option<Instant>,
    last: Instant,
    frame_ms: f64,
    simulation_rate: f64,
    rate_window: [f64; 2],
    stats: Option<[f32; 32]>,
    telemetry: Option<std::sync::mpsc::Receiver<BowlTelemetry>>,
    culled: Option<u32>,
    last_sample: Instant,
    minimized: bool,
}
impl App {
    async fn new(
        window: Arc<Window>,
        event_loop: &EventLoop<()>,
        bowl: Config,
        quality: BowlQuality,
        screen_fluid: bool,
    ) -> Result<Self> {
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
        #[cfg(target_arch = "wasm32")]
        let touch_display = web_sys::window().is_some_and(|w| w.navigator().max_touch_points() > 0);
        #[cfg(not(target_arch = "wasm32"))]
        let touch_display = false;
        let bowl = if touch_display {
            Config::mobile()
        } else {
            bowl
        };
        let quality = if touch_display {
            BowlQuality::Fast
        } else {
            quality
        };
        let viewport = window.inner_size();
        let size = backing_size(viewport, touch_display);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface unavailable")?;
        config.present_mode = if bowl.hz >= 400 {
            wgpu::PresentMode::AutoNoVsync
        } else {
            wgpu::PresentMode::Fifo
        };
        if bowl.hz == 1000 {
            config.desired_maximum_frame_latency = 3;
        }
        // Browser canvases expose an unorm swapchain. Render through its
        // sRGB view, as on a native sRGB swapchain.
        let color_format = config.format.add_srgb_suffix();
        if color_format != config.format {
            config.view_formats.push(color_format);
        }
        surface.configure(&device, &config);
        let mut diagnostics = Diagnostics::new(
            quality,
            BowlSampling::supported(&device, color_format),
            screen_fluid,
        );
        if touch_display {
            diagnostics.sampling.contact_msaa = false;
        }
        let renderer = Renderer::bowl_with_quality(
            &device,
            config.width,
            config.height,
            color_format,
            diagnostics.sampling,
        );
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
        let egui_renderer = egui_wgpu::Renderer::new(&device, color_format, None, 1);
        let sim = Bowl::new(&device, bowl);
        Ok(Self {
            touch_display,
            viewport,
            window,
            surface,
            device,
            queue,
            config,
            sim,
            input: Controls {
                visuals: diagnostics.sampling.initial_visuals(),
                ..Default::default()
            },
            clock: Clock::default(),
            surface_mode: None,
            demo: None,
            #[cfg(not(target_arch = "wasm32"))]
            recording: vec![],
            message: String::new(),
            renderer,
            diagnostics,
            camera: skillet_camera(),
            egui,
            egui_state,
            egui_renderer,
            assisted: Assisted::new(Pose::default()),
            touch: None,
            hide_controls: true,
            paused: false,
            dragging: None,
            orbiting: None,
            modifiers: ModifiersState::empty(),
            pointer: [0.; 2],
            pointing: false,
            intro_start: None,
            last: Instant::now(),
            frame_ms: 16.67,
            simulation_rate: 1.,
            rate_window: [0.; 2],
            stats: None,
            telemetry: None,
            culled: None,
            last_sample: Instant::now(),
            minimized: false,
        })
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.minimized = size.width == 0 || size.height == 0;
        if self.minimized {
            return;
        }
        self.viewport = size;
        let size = backing_size(size, self.touch_display);
        let changed = size.width != self.config.width || size.height != self.config.height;
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        if changed {
            self.rebuild_renderer();
        }
    }
    fn rebuild_renderer(&mut self) {
        self.renderer = Renderer::bowl_with_quality(
            &self.device,
            self.config.width,
            self.config.height,
            self.config.format.add_srgb_suffix(),
            self.diagnostics.sampling,
        );
    }
    fn reset(&mut self) {
        self.sim.reset(&self.queue);
        self.clock = Clock::default();
        self.surface_mode = None;
        self.last_sample = Instant::now();
        self.telemetry = None;
        self.culled = None;
        self.stats = None;
        self.rate_window = [0.; 2];
        self.input.pose = Pose::default();
        #[cfg(not(target_arch = "wasm32"))]
        self.recording.clear();
        self.cancel_drag();
        self.assisted = Assisted::new(self.input.pose);
        self.message.clear();
    }

    fn take_control(&mut self) {
        if self.demo.take().is_some() {
            self.cancel_drag();
            self.assisted = Assisted::new(self.input.pose);
        }
    }

    fn cancel_drag(&mut self) {
        // Losing focus must never turn an interrupted stir into a scoop.
        match self.dragging.take() {
            Some(MouseButton::Left) => self.assisted.hover(),
            Some(MouseButton::Right) => self.assisted.end_pour(),
            _ => {}
        }
        self.touch = None;
        self.orbiting = None;
    }

    fn start_gesture(&mut self, gesture: Gesture) {
        self.take_control();
        self.assisted.command(gesture);
    }

    fn mouse_button(&mut self, button: MouseButton, state: ElementState, consumed: bool) {
        use MouseButton::*;
        // The button that started a drag owns its release, even over the UI.
        if state == ElementState::Released {
            if self.orbiting == Some(button) {
                self.orbiting = None;
            }
            if self.dragging == Some(button) {
                self.dragging = None;
                match button {
                    Left => self.assisted.release(),
                    Right => self.assisted.end_pour(),
                    _ => {}
                }
            }
            return;
        }
        if consumed || self.orbiting.is_some() || self.dragging.is_some() {
            return;
        }
        if button == Middle || (button == Left && self.modifiers.shift_key()) {
            self.orbiting = Some(button);
        } else if button == Left {
            self.take_control();
            self.dragging = Some(Left);
            self.pointing = true;
            self.assisted.dip();
        } else if button == Right && self.assisted.can_pour() {
            self.start_gesture(Gesture::Pour);
            self.dragging = Some(Right);
        }
    }

    fn fitted_camera(&self) -> Camera {
        // Leave room for the grip on narrower screens. Use the same
        // projection for cursor picking and world-space drawing.
        let aspect = self.config.width as f32 / self.config.height as f32;
        Camera {
            zoom: self.camera.zoom * (aspect * 0.71).min(1.),
            ..self.camera
        }
    }
    fn spoon_controls(&mut self, ui: &mut egui::Ui, accent: egui::Color32) {
        let pouring = self.assisted.pouring();
        ui.horizontal(|ui| {
            for (gesture, label) in [
                (Gesture::Dip, "Hover  D"),
                (Gesture::Lift, "Scoop  L"),
                (Gesture::Pour, if pouring { "Stop  P" } else { "Pour  P" }),
            ] {
                let enabled = gesture != Gesture::Pour || self.assisted.can_pour();
                if ui
                    .add_enabled_ui(enabled, |ui| {
                        ui.add_sized(
                            [71., 26.],
                            egui::SelectableLabel::new(gesture == Gesture::Pour && pouring, label),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.start_gesture(gesture);
                }
            }
        });
        let (phase, hint) = if self.demo.is_some() {
            ("Replay", "Drag to take control")
        } else {
            self.assisted.hint()
        };
        ui.colored_label(accent, phase);
        ui.label(hint);
        ui.label("Scroll up to scoop  ·  Down to hover");
        ui.label("Shift-drag to orbit  ·  H to hide");
    }

    fn input_event(&mut self, event: WindowEvent, fixed: Option<PhysicalSize<u32>>) {
        let consumed = !self.hide_controls
            && self
                .egui_state
                .on_window_event(&self.window, &event)
                .consumed;
        match event {
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::ScaleFactorChanged {
                mut inner_size_writer,
                ..
            } => {
                // --size specifies physical pixels even when the compositor
                // reports the display scale after creating the window.
                if let Some(pixels) = fixed {
                    self.window.set_min_inner_size(Some(pixels));
                    self.window.set_max_inner_size(Some(pixels));
                    let _ = inner_size_writer.request_inner_size(pixels);
                }
                self.resize(self.window.inner_size());
            }
            WindowEvent::CursorLeft { .. } => self.pointing = false,
            WindowEvent::Focused(false) => {
                self.pointing = false;
                self.cancel_drag();
                self.modifiers = ModifiersState::empty();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                let old = self.pointer;
                self.pointer = [position.x, position.y];
                self.pointing = self.orbiting.is_none();
                if self.orbiting.is_some() {
                    self.camera.yaw -= (position.x - old[0]) as f32 * 0.006;
                    self.camera.tilt =
                        (self.camera.tilt + (position.y - old[1]) as f32 * 0.006).clamp(0., 1.53);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.mouse_button(button, state, consumed);
            }
            WindowEvent::MouseWheel { delta, .. } if !consumed => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.,
                };
                if y < 0. {
                    self.start_gesture(Gesture::Dip);
                } else if y > 0. {
                    self.start_gesture(Gesture::Lift);
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if !consumed && event.state == ElementState::Pressed && !event.repeat =>
            {
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Space) => self.paused = !self.paused,
                    PhysicalKey::Code(KeyCode::KeyR) => self.reset(),
                    PhysicalKey::Code(KeyCode::KeyD) => self.start_gesture(Gesture::Dip),
                    PhysicalKey::Code(KeyCode::KeyL) => self.start_gesture(Gesture::Lift),
                    PhysicalKey::Code(KeyCode::KeyP) => self.start_gesture(Gesture::Pour),
                    PhysicalKey::Code(KeyCode::KeyH) => self.hide_controls = !self.hide_controls,
                    _ => {}
                }
            }

            WindowEvent::Touch(t) => match t.phase {
                TouchPhase::Started
                    if !consumed
                        && self.touch.is_none()
                        && self.dragging.is_none()
                        && self.orbiting.is_none() =>
                {
                    self.pointer = [t.location.x, t.location.y];
                    self.mouse_button(MouseButton::Left, ElementState::Pressed, false);
                    self.touch = Some(t.id);
                }
                TouchPhase::Moved | TouchPhase::Ended if self.touch == Some(t.id) => {
                    self.pointer = [t.location.x, t.location.y];
                    if t.phase == TouchPhase::Ended {
                        self.touch = None;
                        self.mouse_button(MouseButton::Left, ElementState::Released, false);
                    }
                }
                TouchPhase::Cancelled if self.touch == Some(t.id) => self.cancel_drag(),
                _ => {}
            },
            _ => {}
        }
    }
    fn render(&mut self) -> Result<()> {
        if let Some(rx) = self.telemetry.take() {
            match rx.try_recv() {
                Ok(BowlTelemetry {
                    motor: status,
                    culled,
                }) => {
                    // This readback completes after the first rendered frame.
                    // Exclude pipeline compilation from the opening animation.
                    self.intro_start.get_or_insert_with(|| {
                        #[cfg(target_arch = "wasm32")]
                        if let Some(opening) = web_sys::window()
                            .and_then(|w| w.document())
                            .and_then(|d| d.get_element_by_id("opening"))
                        {
                            opening.set_class_name("ready");
                        }
                        Instant::now()
                    });
                    self.culled = culled;
                    self.stats = Some(status);
                    if status[27].to_bits() != 0 {
                        self.paused = true;
                        self.hide_controls = false;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.telemetry = Some(rx),
                Err(_) => anyhow::bail!("telemetry buffer could not be mapped"),
            }
        }
        // Don't let slow mobile GPUs accumulate stale spoon input. The
        // telemetry copy is ordered after the render it samples.
        // Keep just one frame in flight while the browser compiles pipelines.
        let booting = cfg!(target_arch = "wasm32") && self.intro_start.is_none();
        if (booting || self.touch_display) && self.telemetry.is_some() {
            return Ok(());
        }
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.resize(self.window.inner_size());
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let now = Instant::now();
        let intro_time = self
            .intro_start
            .map_or(0., |start| now.duration_since(start).as_secs_f32());
        let elapsed = now.duration_since(self.last);
        self.last = now;
        self.frame_ms = 0.9 * self.frame_ms + 0.1 * elapsed.as_secs_f64() * 1000.;
        let mut reset = false;
        let mut config = self.sim.config;
        let sampling = self.diagnostics.sampling;
        let ui = (!self.hide_controls).then(|| {
            let input = self.egui_state.take_egui_input(&self.window);
            self.egui.clone().run(input, |ctx| {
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
                                if self.demo.is_some() {
                                    self.take_control();
                                } else {
                                    self.demo = Some("scoop");
                                    reset = true;
                                }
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
                        self.spoon_controls(ui, accent);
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
                                self.camera.tilt = skillet_camera().tilt;
                                self.camera.yaw = skillet_camera().yaw;
                            }
                        });
                        ui.add(egui::Slider::new(&mut self.camera.zoom, 0.8..=5.0).text("Zoom"));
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
                                egui::Slider::new(&mut self.input.cooling, 0.0..=20.)
                                    .text("Cooling ×"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.input.wetting, 0.0..=2.)
                                    .text("Wetting"),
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
                                egui::Slider::new(&mut self.input.cohesion, 0.0..=2.)
                                    .text("Cohesion"),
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
                                "{} frames · {:.1} s · {:.2} s discarded",
                                self.clock.frames,
                                self.clock.simulated.as_secs_f64(),
                                self.clock.dropped.as_secs_f64()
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
                                    "Skillet {:.1} °C · spoon {:.1} °C",
                                    stats[29], stats[28]
                                ));
                            }
                            if self.input.visuals.enabled(Effect::KernelCulling)
                                && self.input.visuals.enabled(Effect::Kernels)
                                && let Some(culled) = self.culled
                            {
                                ui.label(format!("{culled} kernels culled from view"));
                            }
                            self.diagnostics.show(ui, &mut self.input, config);
                            #[cfg(not(target_arch = "wasm32"))]
                            if ui.button("Save input trace").clicked() {
                                let name = format!(
                                    "bowl-{}.csv",
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_millis()
                                );
                                self.message =
                                    match save_frame_trace(name.as_ref(), &self.recording) {
                                        Ok(()) => name,
                                        Err(e) => e.to_string(),
                                    };
                            }
                            if !self.message.is_empty() {
                                ui.label(&self.message);
                            }
                        });
                    });
            })
        });
        if sampling != self.diagnostics.sampling {
            self.rebuild_renderer();
        }
        if config.dry != self.sim.config.dry || config.spacing != self.sim.config.spacing {
            config = config.with_spacing(config.spacing);
            self.sim = Bowl::new(&self.device, config);
            reset = true;
        }
        if self
            .sim
            .set_screen_fluid(&self.device, &self.queue, self.diagnostics.screen_fluid)
        {
            self.surface_mode = None;
        }
        if reset {
            self.reset();
        }
        // Sample once per redraw, after egui has identified the controls
        // under the cursor. An active stir may cross the panel.
        if self.pointing
            && self.demo.is_none()
            && self.orbiting.is_none()
            && (self.hide_controls || self.dragging.is_some() || !self.egui.is_pointer_over_area())
        {
            let camera = self.fitted_camera();
            self.assisted.point(
                self.pointer,
                camera,
                self.viewport.width,
                self.viewport.height,
            );
        }
        let start = self.clock.simulated;
        let delta = self
            .clock
            .advance(elapsed, self.paused, self.sim.config.frame_limit());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(dt) = delta {
            self.input.direct_xy = self.demo.is_none();
            if let Some(scene) = self.demo {
                self.input.pose = trace(scene, start.as_secs_f32());
            } else if !cfg!(target_arch = "wasm32") || self.pointing || intro_time >= 0.1 {
                // Keep the spoon in the saved pose during the 100 ms handoff
                // unless the user is already steering it.
                self.assisted
                    .step(&mut self.input.pose, dt.as_secs_f32(), self.camera.yaw);
            }
            self.input.grip = if self.input.direct_xy {
                self.assisted.grip()
            } else {
                None
            };
            self.sim
                .advance_frame(&self.queue, &mut encoder, self.input, dt);
            #[cfg(not(target_arch = "wasm32"))]
            if start < Duration::from_secs(600) {
                self.recording.push((
                    TraceSample {
                        pose: self.input.pose,
                        direct_xy: self.input.direct_xy,
                        grip: self.input.grip,
                    },
                    dt,
                ));
            }
        } else {
            self.sim.controls(&self.queue, self.input);
        }
        self.rate_window[0] += elapsed.as_secs_f64();
        self.rate_window[1] += delta.unwrap_or_default().as_secs_f64();
        if self.rate_window[0] >= 0.5 {
            self.simulation_rate = self.rate_window[1] / self.rate_window[0];
            self.rate_window = [0.; 2];
        }
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.config.format.add_srgb_suffix()),
            ..Default::default()
        });
        // World-space meshes remain valid across camera-only redraws.
        let mode = self.input.mesh_settings();
        if delta.is_some() || self.surface_mode != Some(mode) {
            self.sim.reconstruct(&mut encoder);
            self.surface_mode = Some(mode);
        }
        self.renderer.set_intro_time(intro_time);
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
        if let Some(ui) = ui {
            self.egui_state
                .handle_platform_output(&self.window, ui.platform_output);
            let jobs = self.egui.tessellate(ui.shapes, ui.pixels_per_point);
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [self.config.width, self.config.height],
                pixels_per_point: ui.pixels_per_point * self.config.width as f32
                    / self.viewport.width.max(1) as f32,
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
            for id in ui.textures_delta.free {
                self.egui_renderer.free_texture(&id);
            }
        } else {
            self.queue.submit(Some(encoder.finish()));
        }
        frame.present();
        // Orbiting a paused bowl also changes visibility. Sample on wall
        // time so a paused, uncapped window does not submit readbacks per frame.
        let sample_due = if self.touch_display && !self.paused {
            self.clock.frames.is_multiple_of(2)
        } else {
            now.duration_since(self.last_sample) >= Duration::from_millis(100)
                && (!self.paused || self.input.visuals.enabled(Effect::KernelCulling))
        };
        if self.telemetry.is_none() && (self.intro_start.is_none() || sample_due) {
            self.last_sample = now;
            self.telemetry = Some(self.sim.render_telemetry(&self.device, &self.queue));
        }

        Ok(())
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> Result<()> {
    env_logger::init();
    let args: Vec<_> = std::env::args().collect();
    let hz = match args.iter().position(|a| a == "--hz") {
        Some(i) => args.get(i + 1).context("missing --hz value")?.parse()?,
        None => 60,
    };
    let mut config = Config::for_hz(hz)?;
    if let Some(i) = args.iter().position(|a| a == "--spacing") {
        let spacing = args
            .get(i + 1)
            .context("missing --spacing value")?
            .parse()?;
        config = config.with_spacing(spacing);
        anyhow::ensure!(
            config.valid(),
            "use --spacing in metres between 0.002 and 0.0035"
        );
    }
    let smoke: Option<u32> = args
        .windows(2)
        .find(|w| w[0] == "--smoke-frames")
        .map(|w| w[1].parse())
        .transpose()?;
    let event_loop = EventLoop::new()?;
    let size = render_size(&args)?;
    let (width, height) = size.unwrap_or((1280, 900));
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Corn cheese")
            .with_inner_size(PhysicalSize::new(width, height))
            .with_resizable(size.is_none())
            .build(&event_loop)?,
    );
    let fix_size = move |window: &Window| {
        let pixels = PhysicalSize::new(width, height);
        window.set_min_inner_size(Some(pixels));
        window.set_max_inner_size(Some(pixels));
        pixels
    };
    if size.is_some() {
        let _ = window.request_inner_size(fix_size(&window));
    }
    let quality = BowlQuality::for_rate(hz, args.iter().any(|a| a == "--single-sample"));
    let screen_fluid = args.iter().any(|a| a == "--screen-fluid");
    let mut app = pollster::block_on(App::new(
        window.clone(),
        &event_loop,
        config,
        quality,
        screen_fluid,
    ))?;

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
                match event {
                    WindowEvent::CloseRequested => target.exit(),
                    WindowEvent::RedrawRequested if !app.minimized => {
                        frames += 1;
                        if smoke.is_some() && frames == 4 && size.is_none() {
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
                                48 => app.demo = Some("scoop"),
                                64 => app.camera.tilt = 1.4,
                                96 => {
                                    app.reset();
                                    app.device.poll(wgpu::Maintain::Wait);
                                    smoke_start = Instant::now();
                                    app.last = smoke_start;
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
                                app.device.poll(wgpu::Maintain::Wait);
                                let wall = smoke_start.elapsed().as_secs_f64();
                                println!(
                                    "Since reset {}x{}, {:.2} s wall, {:.1} redraws/s, {:.1} physics updates/s, {:.3}x real time, {:.3} s discarded",
                                    app.config.width,
                                    app.config.height,
                                    wall,
                                    f64::from(frames - 95) / wall,
                                    app.clock.frames as f64 / wall,
                                    app.clock.simulated.as_secs_f64() / wall,
                                    app.clock.dropped.as_secs_f64()
                                );
                            }
                            println!(
                                "Native smoke: {:.2} ms/frame, simulation {:.0}%, updates={}",
                                app.frame_ms,
                                app.simulation_rate * 100.,
                                app.clock.frames
                            );
                            target.exit();
                        }
                    }
                    event => app.input_event(event, size.map(|(w, h)| PhysicalSize::new(w, h))),
                }
            }
            Event::AboutToWait if !app.minimized => {
                window.request_redraw();
            }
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
    use super::{Clock, Duration};

    #[test]
    fn one_step_per_frame_with_no_catch_up_or_pause_debt() {
        let mut clock = Clock::default();
        let ms = Duration::from_millis;
        for dt in [ms(6), ms(17), ms(8), Duration::from_micros(650)] {
            assert_eq!(clock.advance(dt, false, Duration::MAX), Some(dt));
        }
        assert_eq!(clock.advance(ms(500), true, Duration::MAX), None);
        assert_eq!(clock.simulated, Duration::from_micros(31650));
        let stalled = clock.advance(ms(200), false, Duration::MAX).unwrap();
        assert!(stalled < ms(34));
        assert_eq!(clock.advance(ms(3), false, Duration::MAX), Some(ms(3)));
        assert_eq!(clock.simulated, Duration::from_micros(34650) + stalled);
        assert_eq!(clock.frames, 6);
        assert_eq!(clock.dropped, ms(200) - stalled);
    }
}

#[cfg(target_arch = "wasm32")]
pub fn web_error(message: &str) {
    web_sys::console::error_1(&message.into());
    if let Some(status) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("status"))
        && status.text_content().unwrap_or_default().is_empty()
    {
        status.set_text_content(Some(message));
    }
}

#[cfg(target_arch = "wasm32")]
pub async fn run_web() -> Result<()> {
    use wasm_bindgen::JsCast;
    use winit::platform::web::{EventLoopExtWebSys, WindowBuilderExtWebSys};
    let document = web_sys::window()
        .and_then(|w| w.document())
        .context("Missing document")?;
    let canvas = document
        .get_element_by_id("skillet")
        .and_then(|el| el.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .context("Missing skillet canvas")?;
    let event_loop = EventLoop::new()?;
    let window = Arc::new(
        WindowBuilder::new()
            .with_canvas(Some(canvas.clone()))
            .build(&event_loop)?,
    );
    let mut app = App::new(
        window.clone(),
        &event_loop,
        Config::default(),
        BowlQuality::SingleSample,
        true,
    )
    .await?;
    let _ = canvas.focus();
    event_loop.spawn(move |event, target| match event {
        Event::WindowEvent { event, .. } => match event {
            WindowEvent::CloseRequested => target.exit(),
            WindowEvent::RedrawRequested if !app.minimized => {
                if let Err(error) = app.render() {
                    web_error(&format!("{error:#}"));
                    target.exit();
                }
            }
            event => app.input_event(event, None),
        },
        Event::AboutToWait if !app.minimized => window.request_redraw(),
        _ => {}
    });
    Ok(())
}
