//! `wp_fractional_scale_v1` and `wp_viewporter` glue. The arithmetic is in [`crate::scale`].

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{Connection, QueueHandle, globals::GlobalList, protocol::wl_surface},
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1},
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{
                wp_viewport::{self, WpViewport},
                wp_viewporter::{self, WpViewporter},
            },
        },
    },
};

use crate::app::App;
use crate::scale::Scale;

/// Both globals, or neither: a fractional scale is only usable through a viewport.
pub(crate) struct FractionalGlobals {
    manager: WpFractionalScaleManagerV1,
    viewporter: WpViewporter,
}

impl FractionalGlobals {
    /// `None` if the compositor lacks either; surfaces then use the integer buffer scale.
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Self> {
        let manager = globals.bind(qh, 1..=1, ScaleData::Global);
        let viewporter = globals.bind(qh, 1..=1, ScaleData::Global);
        match (manager, viewporter) {
            (Ok(manager), Ok(viewporter)) => Some(Self {
                manager,
                viewporter,
            }),
            (manager, viewporter) => {
                tracing::info!(
                    "no fractional scaling (wp_fractional_scale_v1: {}, wp_viewporter: {}), \
                     using the integer buffer scale",
                    manager.is_ok(),
                    viewporter.is_ok()
                );
                None
            }
        }
    }

    pub fn attach(&self, surface: &wl_surface::WlSurface, qh: &QueueHandle<App>) -> SurfaceScale {
        SurfaceScale {
            fractional: self.manager.get_fractional_scale(
                surface,
                qh,
                ScaleData::Surface(surface.clone()),
            ),
            viewport: self.viewporter.get_viewport(surface, qh, ScaleData::Global),
        }
    }
}

/// A surface's fractional scale and viewport objects. Destroyed with the surface.
pub(crate) struct SurfaceScale {
    fractional: WpFractionalScaleV1,
    pub viewport: WpViewport,
}

impl Drop for SurfaceScale {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.fractional.destroy();
    }
}

pub(crate) enum ScaleData {
    Global,
    Surface(wl_surface::WlSurface),
}

impl Dispatch2<WpFractionalScaleManagerV1, App> for ScaleData {
    fn event(
        &self,
        _: &mut App,
        _: &WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpViewporter, App> for ScaleData {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewporter,
        _: wp_viewporter::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpViewport, App> for ScaleData {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewport,
        _: wp_viewport::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpFractionalScaleV1, App> for ScaleData {
    fn event(
        &self,
        app: &mut App,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let (wp_fractional_scale_v1::Event::PreferredScale { scale }, Self::Surface(surface)) =
            (event, self)
        {
            app.preferred_scale(surface, Scale::from_120ths(scale), true);
        }
    }
}
