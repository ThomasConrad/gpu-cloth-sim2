//! Window, input and frame pacing.

use gpu_cloth_sim::{
    cloth::Cloth,
    gpu::Gpu,
    render::{Camera, Renderer},
    sim::Simulation,
};
use std::{error::Error, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

const FRAME_DT: f32 = 1.0 / 60.0;
/// Caps catch-up work after a stall.
const MAX_STEPS_PER_FRAME: f32 = 4.0;
const DEFAULT_RESOLUTION: u32 = 64;
const WIND: [f32; 3] = [1.0, 0.0, -4.0];

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    sim: Simulation,
    renderer: Renderer,
    last_frame: Instant,
    pending_time: f32,
}

impl State {
    fn new(event_loop: &ActiveEventLoop, resolution: u32) -> Result<Self, Box<dyn Error>> {
        let title = "GPU cloth: space pause, W wind, R reset, drag orbit, scroll zoom";
        let attributes = Window::default_attributes().with_title(title);
        let window = Arc::new(event_loop.create_window(attributes)?);
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ));
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        let size = window.inner_size();
        let config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface is not supported by the adapter")?;
        surface.configure(&gpu.device, &config);
        let sim = Simulation::new(&gpu, &Cloth::hanging(resolution));
        let renderer = Renderer::new(&gpu, &sim, config.format);
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            sim,
            renderer,
            last_frame: Instant::now(),
            pending_time: 0.0,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    fn frame(&mut self, camera: &Camera, paused: bool) {
        // Fixed timestep, so speed does not depend on the display refresh rate.
        let now = Instant::now();
        if !paused {
            self.pending_time += (now - self.last_frame).as_secs_f32();
            self.pending_time = self.pending_time.min(MAX_STEPS_PER_FRAME * FRAME_DT);
        }
        self.last_frame = now;
        while self.pending_time >= FRAME_DT {
            self.sim.step(&self.gpu, FRAME_DT);
            self.pending_time -= FRAME_DT;
        }

        use wgpu::CurrentSurfaceTexture as Current;
        match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => {
                self.renderer
                    .draw(&self.gpu, &self.sim, camera, &frame.texture);
                self.gpu.queue.present(frame);
            }
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.gpu.device, &self.config)
            }
            Current::Timeout | Current::Occluded => {}
            Current::Validation => eprintln!("surface validation error; frame skipped"),
        }
    }
}

struct App {
    resolution: u32,
    state: Option<State>,
    camera: Camera,
    paused: bool,
    dragging: bool,
    cursor: Option<(f64, f64)>,
    error: Option<Box<dyn Error>>,
}

impl App {
    fn key(&mut self, event_loop: &ActiveEventLoop, code: KeyCode) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match code {
            KeyCode::Escape => event_loop.exit(),
            KeyCode::Space => self.paused = !self.paused,
            KeyCode::KeyR => state.sim.reset(&state.gpu),
            KeyCode::KeyW => {
                let on = state.sim.params.wind[..3] != [0.0; 3];
                let wind = if on { [0.0; 3] } else { WIND };
                state.sim.params.wind[..3].copy_from_slice(&wind);
            }
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            match State::new(event_loop, self.resolution) {
                Ok(state) => self.state = Some(state),
                Err(error) => {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(state) = self.state.as_mut() {
                    state.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(state) = self.state.as_mut() {
                    state.frame(&self.camera, self.paused);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => self.key(event_loop, code),
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                self.dragging = state == ElementState::Pressed;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let (true, Some((x, y))) = (self.dragging, self.cursor) {
                    let dx = (position.x - x) as f32;
                    let dy = (position.y - y) as f32;
                    self.camera.orbit(-dx * 0.005, dy * 0.005);
                }
                self.cursor = Some((position.x, position.y));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.camera.zoom(0.9f32.powf(lines));
            }
            _ => {}
        }
    }
}

/// Parses the optional particles-per-side argument.
fn resolution(arg: Option<String>) -> Result<u32, String> {
    match arg {
        None => Ok(DEFAULT_RESOLUTION),
        Some(text) => text
            .parse()
            .ok()
            .filter(|n| (2..=512).contains(n))
            .ok_or_else(|| format!("resolution must be 2..=512, got {text:?}")),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut app = App {
        resolution: resolution(std::env::args().nth(1))?,
        state: None,
        camera: Camera::default(),
        paused: false,
        dragging: false,
        cursor: None,
        error: None,
    };
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_argument_is_validated() {
        assert_eq!(resolution(None), Ok(DEFAULT_RESOLUTION));
        assert_eq!(resolution(Some("100".into())), Ok(100));
        for bad in ["1", "513", "-4", "abc"] {
            assert!(resolution(Some(bad.into())).is_err(), "{bad} accepted");
        }
    }
}
