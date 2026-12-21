//! The seat's `zwp_text_input_v3` object. The protocol's state is in [`crate::ime`].

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{
            Connection, QueueHandle,
            globals::GlobalList,
            protocol::{wl_seat, wl_surface},
        },
        protocols::wp::text_input::zv3::client::{
            zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
            zwp_text_input_v3::{self, ContentHint, ContentPurpose, ZwpTextInputV3},
        },
    },
};

use crate::app::App;
use crate::ime::{Edit, Request, Session};

/// The seat's link to the input method.
pub(crate) struct TextInput {
    proxy: ZwpTextInputV3,
    pub session: Session,
    /// The surface with text-input focus, if it's ours.
    pub surface: Option<wl_surface::WlSurface>,
}

/// `None` if the compositor doesn't support input methods.
pub(crate) fn bind_manager(
    globals: &GlobalList,
    qh: &QueueHandle<App>,
) -> Option<ZwpTextInputManagerV3> {
    // Version 2 holds the cursor rectangle back until the next surface commit. Nothing here
    // needs it, and version 1 applies the rectangle at once.
    globals
        .bind(qh, 1..=1, TextInputData)
        .inspect_err(|err| tracing::info!("no input method support: {err}"))
        .ok()
}

impl TextInput {
    pub fn new(
        manager: &ZwpTextInputManagerV3,
        seat: &wl_seat::WlSeat,
        qh: &QueueHandle<App>,
    ) -> Self {
        Self {
            proxy: manager.get_text_input(seat, qh, TextInputData),
            session: Session::default(),
            surface: None,
        }
    }

    pub fn leave(&mut self) {
        self.surface = None;
        self.session.leave();
    }

    pub fn destroy(self) {
        self.proxy.destroy();
    }

    pub fn send(&self, request: Request) {
        let proxy = &self.proxy;
        match request {
            Request::Enable => proxy.enable(),
            Request::Disable => proxy.disable(),
            Request::SurroundingText((text, cursor, anchor)) => {
                proxy.set_surrounding_text(text, cursor, anchor)
            }
            Request::ChangedByOther => {
                proxy.set_text_change_cause(zwp_text_input_v3::ChangeCause::Other)
            }
            Request::Password => proxy.set_content_type(
                ContentHint::HiddenText | ContentHint::SensitiveData,
                ContentPurpose::Password,
            ),
            Request::CursorRectangle(x, y, width, height) => {
                proxy.set_cursor_rectangle(x, y, width, height)
            }
            Request::Commit => proxy.commit(),
        }
    }
}

struct TextInputData;

impl Dispatch2<ZwpTextInputManagerV3, App> for TextInputData {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<ZwpTextInputV3, App> for TextInputData {
    fn event(
        &self,
        app: &mut App,
        proxy: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        use zwp_text_input_v3::Event;
        if let Event::Leave { .. } = event {
            // The field loses its preedit while the surface is still known.
            app.apply_ime(&Edit::default());
        }
        let entered = match &event {
            Event::Enter { surface } => app.surface_index(surface).map(|_| surface.clone()),
            _ => None,
        };
        let Some(text_input) = app.text_input.as_mut().filter(|t| t.proxy == *proxy) else {
            return;
        };
        let session = &mut text_input.session;
        match event {
            Event::Enter { .. } => {
                match entered {
                    Some(_) => session.enter(),
                    None => session.leave(),
                }
                text_input.surface = entered;
            }
            Event::Leave { .. } => text_input.leave(),
            Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => session.pending.set_preedit(text, cursor_begin, cursor_end),
            Event::CommitString { text } => session.pending.commit = text.unwrap_or_default(),
            Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                session.pending.delete_before = before_length as usize;
                session.pending.delete_after = after_length as usize;
            }
            Event::Done { serial } => {
                let edit = session.done(serial);
                app.apply_ime(&edit);
            }
            _ => {}
        }
    }
}
