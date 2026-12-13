use anyhow::{Context, Result};
use glam::Vec3;
use sim_core::{Config, DT, GpuSimulation, Renderer, Scene, Tool};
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
    sim: GpuSimulation,
    renderer: Renderer,
    tool: Tool,
    cursor: Vec3,
    paused: bool,
    last: Instant,
    accumulator: f32,
    frame_ms: f32,
    egui: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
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
            .context("no compatible GPU")?;
        log::info!("GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("corn cheese"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                },
                None,
            )
            .await?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface configuration unavailable")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&device, &config);
        let sim = GpuSimulation::new(&device, Config::default());
        let renderer = Renderer::new(&device, &sim, config.width, config.height, config.format);
        let egui = egui::Context::default();
        let egui_state =
            egui_winit::State::new(egui.clone(), egui::ViewportId::ROOT, event_loop, None, None);
        let egui_renderer = egui_wgpu::Renderer::new(&device, config.format, None, 1);
        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            sim,
            renderer,
            tool: Tool::default(),
            cursor: Vec3::new(0.0, 0.0, 0.055),
            paused: false,
            last: Instant::now(),
            accumulator: 0.0,
            frame_ms: 16.67,
            egui,
            egui_state,
            egui_renderer,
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
        self.rebuild_renderer();
    }
    fn rebuild_renderer(&mut self) {
        self.renderer = Renderer::new(
            &self.device,
            &self.sim,
            self.config.width,
            self.config.height,
            self.config.format,
        );
    }
    fn reset(&mut self) {
        self.sim.reset(&self.device);
        self.rebuild_renderer();
        self.accumulator = 0.0;
        self.tool.active = false;
        if self.sim.config.scene == Scene::Tensile {
            self.tool.position = glam::Vec3::new(0.30, 0.0, 0.055);
            self.tool.previous = self.tool.position;
            self.cursor = self.tool.position;
        }
    }
    fn simulation_tool(&self) -> Tool {
        let mut tool = self.tool;
        if self.sim.config.scene == Scene::Tensile {
            tool.active = true;
        }
        tool
    }
    fn render(&mut self) -> Result<()> {
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        if self.minimized {
            return Ok(());
        }
        self.frame_ms = self.frame_ms * 0.95 + elapsed * 1000.0 * 0.05;
        let output = match self.surface.get_current_texture() {
            Ok(v) => v,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut reset = false;
        let mut scene = self.sim.config.scene;
        let input = self.egui_state.take_egui_input(&self.window);
        let ui=self.egui.run(input,|ctx|{
            egui::Window::new("Corn cheese").default_width(245.0).show(ctx,|ui|{
                ui.label(format!("{:.1} ms / frame · {:.0} FPS",self.frame_ms,1000.0/self.frame_ms.max(0.1)));
                ui.label(format!("{} cheese particles · {} kernels",self.sim.cheese_count,self.sim.body_count));
                ui.horizontal(|ui|{ui.checkbox(&mut self.paused,"Paused");reset=ui.button("Reset").clicked();});
                egui::ComboBox::from_label("Scene").selected_text(scene.name()).show_ui(ui,|ui|{for s in Scene::ALL{ui.selectable_value(&mut scene,s,s.name());}});
                if scene != Scene::Tensile {
                ui.add(egui::Slider::new(&mut self.tool.radius,0.04..=0.14).text("Spoon size"));
                ui.add(egui::Slider::new(&mut self.cursor.z,0.025..=0.40).text("Spoon height"));
                }
                ui.collapsing("Cheese material",|ui|{
                    let m=&mut self.sim.material;
                    ui.add(egui::Slider::new(&mut m.viscosity,0.0..=100.0).text("Viscosity"));
                    ui.add(egui::Slider::new(&mut m.compliance,0.000001..=0.003).logarithmic(true).text("Elastic compliance"));
                    ui.add(egui::Slider::new(&mut m.relaxation_time,0.1..=8.0).text("Relaxation seconds"));
                    ui.add(egui::Slider::new(&mut m.break_ratio,1.5..=5.0).text("Break stretch"));
                    ui.add(egui::Slider::new(&mut m.adhesion,0.0..=1.0).text("Spoon adhesion"));
                    ui.add(egui::Slider::new(&mut m.cohesion,0.0..=1.0).text("Cohesion"));
                });
                ui.separator();
                ui.label(if scene == Scene::Tensile {"Drag right to separate the grips.\nRelease holds their position.\nSpace: pause · R: reset"} else {"Drag left mouse to stir.\nScroll to lift / lower the spoon.\nSpace: pause · R: reset"});
            });
        });
        self.egui_state
            .handle_platform_output(&self.window, ui.platform_output);
        if scene != self.sim.config.scene {
            self.sim.config.scene = scene;
            reset = true;
        }
        if reset {
            self.reset();
        }
        if self.paused {
            self.accumulator = 0.0;
        } else {
            self.accumulator = (self.accumulator + elapsed).min(DT * 2.0);
        }
        while self.accumulator >= DT {
            self.tool.previous = self.tool.position;
            // Bound pointer travel independently of event rate, and sweep each fixed substep.
            if self.sim.config.scene == Scene::Tensile {
                if self.tool.active {
                    self.tool.position.x += (self.cursor.x.clamp(0.30, 0.72)
                        - self.tool.position.x)
                        .clamp(-2.0 * DT, 2.0 * DT);
                }
            } else {
                self.tool.position += (self.cursor - self.tool.position).clamp_length_max(2.0 * DT);
            }
            let mut encoder = self.device.create_command_encoder(&Default::default());
            self.sim
                .encode_tick(&self.queue, &mut encoder, self.simulation_tool());
            self.queue.submit(Some(encoder.finish()));
            self.accumulator -= DT;
        }
        let view = output.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer.encode(
            &self.queue,
            &mut encoder,
            &self.sim,
            &view,
            self.simulation_tool(),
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
                label: Some("controls"),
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
        output.present();
        for id in ui.textures_delta.free {
            self.egui_renderer.free_texture(&id);
        }
        Ok(())
    }
}
pub fn run() -> Result<()> {
    env_logger::init();
    let args: Vec<_> = std::env::args().collect();
    let smoke_frames: Option<u32> = args
        .windows(2)
        .find(|a| a[0] == "--smoke-frames")
        .map(|a| a[1].parse())
        .transpose()?;
    let mut frames = 0u32;
    let event_loop = EventLoop::new()?;
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Corn cheese · shallow 3D")
            .with_inner_size(PhysicalSize::new(1280, 900))
            .build(&event_loop)?,
    );
    let mut app = pollster::block_on(App::new(window.clone(), &event_loop))?;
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
                    WindowEvent::Focused(false) => app.tool.active = false,
                    WindowEvent::CursorMoved { position, .. } => {
                        let scale = Renderer::world_scale(app.config.width, app.config.height);
                        app.cursor.x =
                            (position.x as f32 / app.config.width as f32 * 2.0 - 1.0) / scale[0];
                        app.cursor.y =
                            (1.0 - position.y as f32 / app.config.height as f32 * 2.0) / scale[1];
                    }
                    WindowEvent::MouseInput {
                        state,
                        button: MouseButton::Left,
                        ..
                    } => {
                        if state == ElementState::Released {
                            app.tool.active = false;
                        } else if !response.consumed {
                            app.tool.active = true;
                            if app.sim.config.scene != Scene::Tensile {
                                app.tool.position = app.cursor;
                                app.tool.previous = app.cursor;
                            }
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } if !response.consumed => {
                        let amount = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y * 0.015,
                            MouseScrollDelta::PixelDelta(p) => p.y as f32 * 0.0004,
                        };
                        app.cursor.z = (app.cursor.z + amount).clamp(0.025, 0.40);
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
                        if smoke_frames.is_some() && frames == 4 {
                            let _ = window.request_inner_size(PhysicalSize::new(900, 700));
                        }
                        if smoke_frames.is_some() && frames == 7 {
                            app.sim.config.scene = Scene::Tensile;
                            app.reset();
                        }
                        if let Err(e) = app.render() {
                            log::error!("{e:#}");
                            target.exit();
                        }
                        if smoke_frames.is_some_and(|limit| frames >= limit) {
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
