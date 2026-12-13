use anyhow::{Context, Result};
use sim_core::continuum::{
    Simulation,
    render::{Camera, RenderSettings, Renderer},
};
use std::{sync::Arc, time::Instant};
use winit::{
    dpi::PhysicalSize,
    event::*,
    event_loop::{ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowBuilder},
};
struct App {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    sim: Simulation,
    worker: sim_core::continuum::worker::SimulationWorker,
    generation: u64,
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
    error: Option<String>,
    temperature_overlay: bool,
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
                    label: Some("continuum cheese"),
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
        let renderer = Renderer::new(&device, config.width, config.height, config.format);
        let egui = egui::Context::default();
        let egui_state =
            egui_winit::State::new(egui.clone(), egui::ViewportId::ROOT, event_loop, None, None);
        let egui_renderer = egui_wgpu::Renderer::new(&device, config.format, None, 1);
        let sim = Simulation::new(0.024, 40, false);
        let worker = sim_core::continuum::worker::SimulationWorker::new(sim.clone());
        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            sim,
            worker,
            generation: 0,
            renderer,
            camera: Camera::default(),
            egui,
            egui_state,
            egui_renderer,
            paused: false,
            dragging: false,
            orbiting: false,
            shift: false,
            pointer: [0.; 2],
            last: Instant::now(),
            frame_ms: 16.67,
            simulation_rate: 1.,
            error: None,
            temperature_overlay: false,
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
        self.renderer = Renderer::new(&self.device, size.width, size.height, self.config.format);
    }
    fn reset(&mut self) {
        self.sim.reset();
        self.generation = self.worker.reset(&self.sim, self.paused);
        self.error = None;
        self.dragging = false;
    }
    fn move_target(&mut self) {
        let ndc = [
            (self.pointer[0] / self.config.width as f64 * 2. - 1.) as f32,
            (1. - self.pointer[1] / self.config.height as f64 * 2.) as f32,
        ];
        if let Some(p) = self.camera.pick(
            ndc,
            self.config.width as f32 / self.config.height as f32,
            self.sim.spoon.target.z,
        ) {
            self.sim.spoon.target.x = p.x;
            self.sim.spoon.target.y = p.y;
        }
    }
    fn render(&mut self) -> Result<()> {
        self.worker.configure(&self.sim, self.paused);
        let snapshot = self.worker.snapshot();
        let material = self.sim.material.clone();
        let thermal = self.sim.thermal;
        let target = self.sim.spoon.target;
        let tilt = self.sim.spoon.target_tilt;
        let grip = self.sim.grip_extension;
        if snapshot.generation >= self.generation {
            self.sim = (*snapshot.simulation).clone();
        }
        self.sim.material = material;
        self.sim.thermal = thermal;
        self.sim.spoon.target = target;
        self.sim.spoon.target_tilt = tilt;
        self.sim.grip_extension = grip;
        if snapshot.generation >= self.generation {
            self.error = snapshot.error;
        }
        self.simulation_rate = snapshot.real_time_fraction;
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f64().min(0.1);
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
        let mut tensile = self.sim.tensile;
        let mut spacing = self.sim.spacing;
        let input = self.egui_state.take_egui_input(&self.window);
        let ui = self.egui.run(input, |ctx| {
            egui::Window::new("Cooling mozzarella")
                .default_width(265.)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{:.1} ms · {:.0} fps",
                        self.frame_ms,
                        1000. / self.frame_ms.max(0.1)
                    ));
                    ui.label(format!(
                        "Simulation {:.0}% real time",
                        self.simulation_rate * 100.
                    ));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.paused, "Paused");
                        reset = ui.button("Reset").clicked();
                    });
                    ui.checkbox(&mut tensile, "Tensile specimen");
                    if !tensile {
                        egui::ComboBox::from_label("Detail (resets pan)")
                            .selected_text(if spacing > 0.02 {
                                "Coarse"
                            } else if spacing > 0.015 {
                                "Medium"
                            } else {
                                "Fine"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut spacing, 0.024, "Coarse");
                                ui.selectable_value(&mut spacing, 0.018, "Medium");
                                ui.selectable_value(&mut spacing, 0.012, "Fine");
                            });
                    }
                    let mass: f64 = self.sim.mesh.nodes.iter().map(|n| n.mass).sum();
                    let temp = self
                        .sim
                        .mesh
                        .nodes
                        .iter()
                        .map(|n| n.mass * n.temperature)
                        .sum::<f64>()
                        / mass;
                    ui.label(format!(
                        "Cheese {temp:.1}°C · pan {:.1}°C",
                        self.sim.pan.temperature
                    ));
                    ui.checkbox(&mut self.sim.thermal.hold, "Hold temperature");
                    ui.add(
                        egui::Slider::new(&mut self.sim.thermal.speed, 1.0..=20.0)
                            .text("Cooling speed"),
                    );
                    if tensile {
                        ui.add(
                            egui::Slider::new(&mut self.sim.grip_extension, 0.0..=0.035)
                                .text("Grip extension (m)"),
                        );
                    } else {
                        ui.add(
                            egui::Slider::new(&mut self.sim.spoon.target.z, 0.0015..=0.16)
                                .text("Spoon height (m)"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.sim.spoon.target_tilt, -1.1..=1.1)
                                .text("Pour tilt"),
                        );
                        ui.label(
                            "Drag: move spoon · wheel: lift\nShift-wheel: pour · right-drag: view",
                        );
                    }
                    if ui.button("Overhead view").clicked() {
                        self.camera = Camera::default();
                    }
                    ui.collapsing("Material laboratory", |ui| {
                        ui.checkbox(&mut self.temperature_overlay, "Temperature overlay");
                        ui.add(
                            egui::Slider::new(&mut self.sim.material.viscosity, 1.0..=200.0)
                                .logarithmic(true)
                                .text("Solvent viscosity (Pa s)"),
                        );
                        for (i, m) in self.sim.material.modes.iter_mut().enumerate() {
                            ui.label(format!("Mode {} at 70°C", i + 1));
                            ui.add(
                                egui::Slider::new(&mut m.modulus, 10.0..=2000.0)
                                    .logarithmic(true)
                                    .text("Modulus (Pa)"),
                            );
                            ui.add(
                                egui::Slider::new(&mut m.relaxation, 0.001..=20.0)
                                    .logarithmic(true)
                                    .text("Relaxation (s)"),
                            );
                        }
                        ui.label(format!(
                            "Volume error {:.2}% · retries {}",
                            self.sim.diagnostics.volume_error * 100.,
                            self.sim.diagnostics.retries
                        ));
                        ui.label(format!(
                            "Local volume RMS {:.1}% · max {:.1}%",
                            self.sim.diagnostics.local_volume_rms * 100.,
                            self.sim.diagnostics.local_volume_max * 100.
                        ));
                        ui.label(format!(
                            "Contact correction {:.2} mm",
                            self.sim.diagnostics.max_contact * 1000.
                        ));
                        ui.label(format!(
                            "{} nodes · {} elements",
                            self.sim.mesh.nodes.len(),
                            self.sim.mesh.elements.len()
                        ));
                    });
                    if let Some(error) = &self.error {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                });
        });
        self.egui_state
            .handle_platform_output(&self.window, ui.platform_output);
        if tensile != self.sim.tensile {
            self.sim = Simulation::new(
                if tensile { 0.008 } else { 0.024 },
                if tensile { 0 } else { 40 },
                tensile,
            );
            reset = true;
        } else if !tensile && spacing != self.sim.spacing {
            self.sim.spacing = spacing;
            reset = true;
        }
        if reset {
            self.reset();
        }
        self.worker.configure(&self.sim, self.paused);
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut render_state = self.sim.clone();
        let alpha = (snapshot.published.elapsed().as_secs_f64() * snapshot.real_time_fraction
            / self.sim.diagnostics.step.max(1e-6))
        .clamp(0., 1.);
        if !self.paused {
            for n in &mut render_state.mesh.nodes {
                n.position = n.previous.lerp(n.position, alpha);
            }
            render_state.spoon.position = render_state
                .spoon
                .previous
                .lerp(render_state.spoon.position, alpha);
        }
        self.renderer.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            &render_state,
            RenderSettings {
                camera: self.camera,
                aspect: self.config.width as f32 / self.config.height as f32,
                temperature: self.temperature_overlay,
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
                label: Some("continuum controls"),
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
            .with_title("Cooling mozzarella")
            .with_inner_size(PhysicalSize::new(1280, 900))
            .build(&event_loop)?,
    );
    let mut app = pollster::block_on(App::new(window.clone(), &event_loop))?;
    let mut frames = 0;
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
                                .clamp(0., 1.2);
                        }
                        if app.dragging {
                            app.move_target();
                        }
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        let active = state == ElementState::Pressed && !response.consumed;
                        if button == MouseButton::Left {
                            app.dragging = active;
                            if active {
                                app.move_target();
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
                        if app.shift {
                            app.sim.spoon.target_tilt =
                                (app.sim.spoon.target_tilt + y * 0.1).clamp(-1.1, 1.1);
                        } else {
                            app.sim.spoon.target.z =
                                (app.sim.spoon.target.z + y * 0.003).clamp(0.0015, 0.16);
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
                                16 => app.paused = false,
                                24 => {
                                    app.sim.spoon.target.z = 0.006;
                                    app.sim.spoon.target_tilt = -0.55;
                                }
                                48 => {
                                    app.sim.spoon.target.z = 0.08;
                                    app.sim.spoon.target_tilt = 0.;
                                }
                                64 => {
                                    app.sim = Simulation::new(0.008, 0, true);
                                    app.reset();
                                }
                                80 => app.sim.grip_extension = 0.005,
                                96 => app.reset(),
                                _ => {}
                            }
                        }
                        if let Err(e) = app.render() {
                            eprintln!("{e:#}");
                            target.exit();
                        }
                        if smoke.is_some_and(|n| frames >= n) {
                            println!(
                                "Native smoke: {:.2} ms/frame, simulation {:.0}%, error={:?}",
                                app.frame_ms,
                                app.simulation_rate * 100.,
                                app.error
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
    Ok(())
}
