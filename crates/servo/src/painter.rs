//! The interface and the page share one GL context: Servo draws the page off screen, and the
//! painter puts it into the window together with the interface.

use std::rc::Rc;

use glow::HasContext;
use rustysearch_core::Painter;
use servo::{OffscreenRenderingContext, RenderingContext, WindowRenderingContext};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

#[derive(Clone)]
pub struct Screen {
    pub window: Rc<WindowRenderingContext>,
    pub page: Rc<OffscreenRenderingContext>,
}

impl Screen {
    pub fn new(event_loop: &ActiveEventLoop, window: &Window) -> Result<Self, String> {
        let display = event_loop.display_handle().map_err(|e| e.to_string())?;
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let window = WindowRenderingContext::new(display, handle, size)
            .map_err(|error| format!("no usable graphics driver ({error:?})"))?;
        let window = Rc::new(window);
        window.make_current().map_err(|e| format!("{e:?}"))?;
        let page = Rc::new(window.offscreen_context(size));
        Ok(Self { window, page })
    }
}

pub struct GlPainter {
    screen: Screen,
    size: (u32, u32),
    painter: egui_glow::Painter,
}

impl GlPainter {
    pub fn new(screen: Screen) -> Result<Self, String> {
        let gl = screen.window.glow_gl_api();
        Ok(Self {
            screen,
            size: (0, 0),
            painter: egui_glow::Painter::new(gl, "", None, false).map_err(|e| e.to_string())?,
        })
    }
}

impl Painter for GlPainter {
    fn paint(
        &mut self,
        size: (u32, u32),
        _rows: u32,
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        background: egui::Color32,
    ) {
        let window = &self.screen.window;
        if let Err(error) = window.make_current() {
            log::error!("could not use the graphics driver: {error:?}");
            return;
        }
        if self.size != size {
            self.size = size;
            window.resize(PhysicalSize::new(size.0, size.1));
        }
        window.prepare_for_rendering();
        let [red, green, blue, _] = background.to_normalized_gamma_f32();
        unsafe {
            let gl = self.painter.gl();
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(red, green, blue, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
        self.painter
            .paint_and_update_textures(size.into(), pixels_per_point, primitives, textures);
        window.present();
    }
}

impl Drop for GlPainter {
    fn drop(&mut self) {
        if self.screen.window.make_current().is_ok() {
            self.painter.destroy();
        }
    }
}
