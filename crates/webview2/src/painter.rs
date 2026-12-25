//! Draws the interface on the CPU.
//!
//! The interface is small and rarely changes, so this is cheap, and it saves the memory a graphics
//! driver would take in this process. Web pages still use the GPU, inside WebView2's own processes.

use std::num::NonZeroU32;
use std::rc::Rc;

use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use rustysearch_core::Painter;
use winit::window::Window;

pub struct SoftwarePainter {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    renderer: EguiSoftwareRender,
    /// How many rows the last frame needed.
    rows: u32,
}

impl SoftwarePainter {
    pub fn new(window: Rc<Window>) -> Result<Self, String> {
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        Ok(Self {
            surface: softbuffer::Surface::new(&context, window).map_err(|e| e.to_string())?,
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra),
            // The first frame colours the whole window, because a page takes a moment to show.
            rows: u32::MAX,
        })
    }

    fn try_paint(
        &mut self,
        (width, height): (NonZeroU32, NonZeroU32),
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        background: egui::Color32,
    ) -> Result<(), softbuffer::SoftBufferError> {
        self.surface.resize(width, height)?;
        let mut buffer = self.surface.buffer_mut()?;
        let [r, g, b, _] = background.to_array();
        buffer.fill(u32::from_be_bytes([0, r, g, b]));
        let pixels: &mut [[u8; 4]] = bytemuck::cast_slice_mut(&mut buffer);
        let mut target = BufferMutRef::new(pixels, width.get() as usize, height.get() as usize);
        self.renderer
            .render(&mut target, primitives, textures, pixels_per_point);
        buffer.present()
    }
}

impl Painter for SoftwarePainter {
    fn paint(
        &mut self,
        (width, height): (u32, u32),
        rows: u32,
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        background: egui::Color32,
    ) {
        // Every row takes memory several times over, so rows behind the page are left out, once they
        // no longer hold something that was drawn before the page came.
        let needed = rows.clamp(1, height);
        let height = needed.max(self.rows).min(height);
        self.rows = needed;
        let (Some(width), Some(height)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return;
        };
        let size = (width, height);
        if let Err(error) = self.try_paint(size, pixels_per_point, primitives, textures, background)
        {
            log::error!("could not draw the window: {error}");
        }
    }
}
