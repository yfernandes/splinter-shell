//! The renderers a surface can use, and the raw handles they draw through.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use anyrender::WindowRenderer;
use anyrender_vello::{VelloRendererOptions, VelloWindowRenderer};
use blitz_dom::BaseDocument;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle, WindowHandle,
};
use smithay_client_toolkit::{reexports::client::protocol::wl_surface, shm::Shm};

use crate::shm::{ShmRenderer, buffer_layout};

/// What paints the surfaces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Renderer {
    /// Vello CPU, into `wl_shm` buffers.
    #[default]
    Cpu,
    /// Vello on wgpu. Experimental: about 200 MiB per surface.
    Gpu,
}

impl Renderer {
    /// Whether it can draw a surface of this size. The compositor picks sizes, and the renderers
    /// panic on ones they can't handle.
    pub(crate) fn supports(self, width: u32, height: u32) -> bool {
        match self {
            Renderer::Cpu => buffer_layout(width, height).is_some(),
            Renderer::Gpu => {
                // `anyrender_vello` creates its device with the default limits.
                let max = wgpu::Limits::default().max_texture_dimension_2d;
                (1..=max).contains(&width) && (1..=max).contains(&height)
            }
        }
    }
}

/// Raw Wayland pointers for the renderer's surface. The `LayerSurface` in `ShellSurface` and
/// the `Connection` in `App` outlive the renderer, which is dropped first.
pub(crate) struct SurfaceHandle {
    pub display: NonNull<c_void>,
    pub surface: NonNull<c_void>,
}

// SAFETY: the pointers are libwayland objects owned by `App`; wgpu only uses them to create
// its surface, on the thread that dispatches the queue.
unsafe impl Send for SurfaceHandle {}
unsafe impl Sync for SurfaceHandle {}

impl HasWindowHandle for SurfaceHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Wayland(WaylandWindowHandle::new(self.surface));
        // SAFETY: the surface outlives the renderer holding this handle.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for SurfaceHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(self.display));
        // SAFETY: the connection outlives the renderer holding this handle.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

/// One surface's renderer, kept for the surface's lifetime. Both keep alpha.
// There is one per surface, so the size difference doesn't matter.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Backend {
    Gpu(VelloWindowRenderer),
    Cpu(ShmRenderer),
}

impl Backend {
    pub fn new(renderer: Renderer, shm: &Shm, surface: &wl_surface::WlSurface) -> Self {
        match renderer {
            Renderer::Cpu => Backend::Cpu(ShmRenderer::new(shm, surface.clone())),
            Renderer::Gpu => {
                let mut options = VelloRendererOptions::new();
                options.base_color = options.base_color.with_alpha(0.0);
                options.composite_alpha_mode = anyrender::CompositeAlphaMode::Transparent;
                Backend::Gpu(VelloWindowRenderer::with_options(options))
            }
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Backend::Gpu(_) => "vello (wgpu)",
            Backend::Cpu(_) => "vello_cpu (wl_shm)",
        }
    }

    pub fn is_active(&self) -> bool {
        match self {
            Backend::Gpu(r) => r.is_active(),
            Backend::Cpu(r) => r.is_active(),
        }
    }

    /// Native `resume` blocks until the device is ready; `complete_resume` moves the
    /// renderer from Pending to Active. `render` is a silent no-op until then.
    pub fn resume(&mut self, handle: SurfaceHandle, width: u32, height: u32) {
        match self {
            Backend::Gpu(r) => {
                r.resume(Arc::new(handle), width, height, || {});
                r.complete_resume();
            }
            Backend::Cpu(r) => r.set_size(width, height),
        }
        assert!(
            self.is_active(),
            "renderer did not become active after resume"
        );
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        match self {
            Backend::Gpu(r) => r.set_size(width, height),
            Backend::Cpu(r) => r.set_size(width, height),
        }
    }

    pub fn render(&mut self, doc: &mut BaseDocument, scale: f64, width: u32, height: u32) {
        macro_rules! paint {
            ($r:expr) => {
                $r.render(|scene| blitz_paint::paint_scene(scene, doc, scale, width, height, 0, 0))
            };
        }
        match self {
            Backend::Gpu(r) => paint!(r),
            Backend::Cpu(r) => paint!(r),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_a_renderer_would_panic_on_are_unsupported() {
        for renderer in [Renderer::Cpu, Renderer::Gpu] {
            assert!(renderer.supports(1920, 1200));
            assert!(!renderer.supports(0, 1200));
            assert!(!renderer.supports(1920, u32::MAX));
        }
        assert!(!Renderer::Gpu.supports(8193, 10));
    }
}
