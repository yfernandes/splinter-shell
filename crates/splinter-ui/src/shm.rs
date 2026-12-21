//! A Vello CPU window renderer that keeps alpha. softbuffer presents `Xrgb8888`, which
//! would turn a transparent surface into an opaque box.

use anyrender::ImageRenderer;
use anyrender_vello_cpu::{VelloCpuImageRenderer, VelloCpuScenePainter};
use smithay_client_toolkit::{
    reexports::client::protocol::{wl_shm::Format, wl_surface::WlSurface},
    shm::{Shm, slot::SlotPool},
};

pub struct ShmRenderer {
    surface: WlSurface,
    pool: SlotPool,
    renderer: VelloCpuImageRenderer,
    width: u32,
    height: u32,
}

impl ShmRenderer {
    pub fn new(shm: &Shm, surface: WlSurface) -> Self {
        Self {
            surface,
            // Grows to fit the first buffer.
            pool: SlotPool::new(4096, shm).expect("wl_shm pool"),
            renderer: VelloCpuImageRenderer::new(1, 1),
            width: 0,
            height: 0,
        }
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width, height);
        self.renderer.resize(width, height);
    }

    pub fn is_active(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    pub fn render(&mut self, draw: impl FnOnce(&mut VelloCpuScenePainter)) {
        let (width, height) = (self.width as i32, self.height as i32);
        let (buffer, canvas) = self
            .pool
            .create_buffer(width, height, width * 4, Format::Argb8888)
            .expect("wl_shm buffer");
        self.renderer.reset();
        self.renderer
            .render(draw, &mut canvas[..(width * height * 4) as usize]);
        rgba_to_argb8888(canvas);
        buffer.attach_to(&self.surface).expect("attach wl_buffer");
        self.surface.damage_buffer(0, 0, width, height);
        self.surface.commit();
    }
}

/// Both sides are premultiplied. `Argb8888` is a little-endian word: B, G, R, A in memory.
fn rgba_to_argb8888(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}
