//! What the seat holds down, and on which surface.

use blitz_traits::events::{MouseEventButton, MouseEventButtons};
use keyboard_types::Modifiers;
use smithay_client_toolkit::seat::keyboard::KeyEvent;

/// Buttons and keys whose release we may never see: the compositor only reports it to the
/// surface that has the focus. Everything held is forgotten when that focus ends.
///
/// `S` identifies a surface.
pub(crate) struct SeatInput<S> {
    pointer_on: Option<S>,
    buttons: MouseEventButtons,
    keyboard_on: Option<S>,
    mods: Modifiers,
    last_press: Option<KeyEvent>,
}

impl<S: PartialEq> SeatInput<S> {
    pub fn new() -> Self {
        Self {
            pointer_on: None,
            buttons: MouseEventButtons::None,
            keyboard_on: None,
            mods: Modifiers::empty(),
            last_press: None,
        }
    }

    pub fn buttons(&self) -> MouseEventButtons {
        self.buttons
    }

    pub fn mods(&self) -> Modifiers {
        self.mods
    }

    pub fn last_press(&self) -> Option<&KeyEvent> {
        self.last_press.as_ref()
    }

    /// The surface with keyboard focus, if it's ours.
    pub fn keyboard_on(&self) -> Option<&S> {
        self.keyboard_on.as_ref()
    }

    pub fn pointer_enter(&mut self, surface: S) {
        self.pointer_on = Some(surface);
    }

    pub fn button_down(&mut self, button: MouseEventButton) {
        self.buttons |= button.into();
    }

    pub fn button_up(&mut self, button: MouseEventButton) {
        self.buttons -= button.into();
    }

    /// The pointer left its surface, or is gone. Dragging out of a surface isn't leaving it:
    /// the compositor keeps the focus there until the last button is up.
    pub fn pointer_leave(&mut self) {
        self.pointer_on = None;
        self.buttons = MouseEventButtons::None;
    }

    pub fn keyboard_enter(&mut self, surface: Option<S>) {
        self.keyboard_on = surface;
    }

    pub fn set_mods(&mut self, mods: Modifiers) {
        self.mods = mods;
    }

    pub fn key_down(&mut self, event: KeyEvent) {
        self.last_press = Some(event);
    }

    /// The keyboard left its surface, or is gone. The compositor sends the modifiers again on
    /// the next enter.
    pub fn keyboard_leave(&mut self) {
        self.keyboard_on = None;
        self.mods = Modifiers::empty();
        self.last_press = None;
    }

    /// We destroyed `surface`, so no leave will arrive for it.
    pub fn surface_removed(&mut self, surface: &S) {
        if self.pointer_on.as_ref() == Some(surface) {
            self.pointer_leave();
        }
        if self.keyboard_on.as_ref() == Some(surface) {
            self.keyboard_leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay_client_toolkit::seat::keyboard::Keysym;

    use super::*;

    /// Surface 1 has both focuses, with a button, a key and Ctrl held.
    fn held() -> SeatInput<u32> {
        let mut input = SeatInput::new();
        input.pointer_enter(1);
        input.button_down(MouseEventButton::Main);
        input.keyboard_enter(Some(1));
        input.set_mods(Modifiers::CONTROL);
        input.key_down(KeyEvent {
            time: 0,
            raw_code: 30,
            keysym: Keysym::a,
            utf8: Some("a".into()),
        });
        input
    }

    fn keyboard_is_clear(input: &SeatInput<u32>) -> bool {
        input.keyboard_on().is_none() && input.mods().is_empty() && input.last_press().is_none()
    }

    #[test]
    fn removing_the_focused_surface_forgets_what_is_held() {
        let mut input = held();
        input.surface_removed(&1);
        assert!(input.buttons().is_empty());
        assert!(keyboard_is_clear(&input));
    }

    #[test]
    fn removing_another_surface_changes_nothing() {
        let mut input = held();
        input.surface_removed(&2);
        assert!(!input.buttons().is_empty());
        assert_eq!(input.keyboard_on(), Some(&1));
        assert_eq!(input.mods(), Modifiers::CONTROL);
        assert!(input.last_press().is_some());
    }

    #[test]
    fn each_focus_ends_on_its_own() {
        let mut input = held();
        input.keyboard_leave();
        assert!(keyboard_is_clear(&input));
        assert!(!input.buttons().is_empty());

        let mut input = held();
        input.pointer_leave();
        assert!(input.buttons().is_empty());
        assert!(!keyboard_is_clear(&input));
    }
}
