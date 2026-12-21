//! A Vello CPU window renderer that keeps alpha. softbuffer presents `Xrgb8888`, which
//! would turn a transparent surface into an opaque box.

use anyrender::ImageRenderer;
use anyrender_vello_cpu::{VelloCpuImageRenderer, VelloCpuScenePainter};
use smithay_client_toolkit::{
    reexports::client::protocol::{wl_shm::Format, wl_surface::WlSurface},
    shm::{Shm, slot::SlotPool},
};

/// The largest buffer to draw, enough for an 8K output. `wl_shm` pool sizes are an `i32`, and the
/// pool holds several buffers and doubles when it grows.
const MAX_BUFFER: usize = 128 << 20;

/// The stride and length in bytes of a buffer, or `None` if it can't be drawn. Vello CPU takes
/// its size as `u16`.
pub fn buffer_layout(width: u32, height: u32) -> Option<(i32, usize)> {
    let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    let stride = i32::from(width).checked_mul(4)?;
    let len = usize::try_from(stride).ok()?.checked_mul(height.into())?;
    (len > 0 && len <= MAX_BUFFER).then_some((stride, len))
}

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
        let (stride, len) =
            buffer_layout(self.width, self.height).expect("checked by Renderer::supports");
        let (width, height) = (self.width as i32, self.height as i32);
        let (buffer, canvas) = self
            .pool
            .create_buffer(width, height, stride, Format::Argb8888)
            .expect("wl_shm buffer");
        self.renderer.reset();
        self.renderer.render(draw, &mut canvas[..len]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_the_renderer_or_the_pool_cannot_hold_have_no_layout() {
        assert_eq!(buffer_layout(48, 1200), Some((192, 230_400)));
        assert!(buffer_layout(7680, 4320).is_some());
        // Past `u16`, past the pool, and past `u32` once multiplied.
        assert_eq!(buffer_layout(65_536, 1), None);
        assert_eq!(buffer_layout(65_535, 65_535), None);
        assert_eq!(buffer_layout(u32::MAX, u32::MAX), None);
        assert_eq!(buffer_layout(0, 10), None);
    }
}
