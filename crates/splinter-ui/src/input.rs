//! Translate SCTK seat input into Blitz `UiEvent`s, and give Blitz a
//! `ShellProvider` so it can ask the host for redraws and cursor changes.
//!
//! Hit-testing, `:hover`, `:active`, focus and `click` synthesis all stay inside
//! Blitz's `EventDriver`; this module only converts coordinates, buttons and keys.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use blitz_traits::SmolStr;
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent,
    BlitzWheelPhase, BlitzWheelSource, KeyState, MouseEventButton, MouseEventButtons, Point,
    PointerCoords, PointerDetails,
};
use blitz_traits::shell::ShellProvider;
use blitz_traits::time::Timestamp;
use keyboard_types::{Code, Key, Location, Modifiers, NamedKey};
use smithay_client_toolkit::seat::{
    keyboard::{KeyEvent, Keysym, Modifiers as SctkModifiers},
    pointer::AxisScroll,
};

pub use cursor_icon::CursorIcon;

/// One clock for event timestamps, frames, CSS animations and JS timers, starting at
/// process start. Tests drive it by hand.
pub enum Clock {
    Real(Instant),
    #[cfg(test)]
    Manual(std::cell::Cell<Duration>),
}

impl Clock {
    pub fn new(origin: Instant) -> Self {
        Self::Real(origin)
    }

    pub fn elapsed(&self) -> Duration {
        match self {
            Self::Real(origin) => origin.elapsed(),
            #[cfg(test)]
            Self::Manual(now) => now.get(),
        }
    }

    pub fn now(&self) -> Timestamp {
        Timestamp::from_duration(self.elapsed())
    }
}

/// The host side of Blitz's `ShellProvider`. Blitz calls it from inside event
/// dispatch, so it only records requests; the Wayland loop acts on them afterwards.
#[derive(Default)]
pub struct ShellBridge {
    redraw: AtomicBool,
    /// `Some` once Blitz asks for a cursor the host hasn't applied yet.
    cursor: Mutex<Option<Option<CursorIcon>>>,
}

impl ShellBridge {
    pub fn take_redraw(&self) -> bool {
        self.redraw.swap(false, Ordering::Relaxed)
    }

    pub fn take_cursor(&self) -> Option<Option<CursorIcon>> {
        self.cursor.lock().unwrap().take()
    }
}

impl ShellProvider for ShellBridge {
    fn request_redraw(&self) {
        self.redraw.store(true, Ordering::Relaxed);
    }

    fn set_cursor(&self, icon: Option<CursorIcon>) {
        *self.cursor.lock().unwrap() = Some(icon);
    }
}

/// Linux evdev button codes (`linux/input-event-codes.h`) as DOM buttons.
pub fn mouse_button(code: u32) -> Option<MouseEventButton> {
    Some(match code {
        0x110 => MouseEventButton::Main,      // BTN_LEFT
        0x111 => MouseEventButton::Secondary, // BTN_RIGHT
        0x112 => MouseEventButton::Auxiliary, // BTN_MIDDLE
        0x113 => MouseEventButton::Fourth,    // BTN_SIDE
        0x114 => MouseEventButton::Fifth,     // BTN_EXTRA
        _ => return None,
    })
}

/// Surface-local position in logical pixels. At scale 1 with no document scroll
/// (a surface never scrolls) page, client and screen coordinates are all the same.
fn coords(x: f64, y: f64) -> PointerCoords {
    let (x, y) = (x as f32, y as f32);
    PointerCoords {
        page_x: x,
        page_y: y,
        screen_x: x,
        screen_y: y,
        client_x: x,
        client_y: y,
    }
}

pub fn pointer_event(
    (x, y): (f64, f64),
    button: MouseEventButton,
    buttons: MouseEventButtons,
    mods: Modifiers,
) -> BlitzPointerEvent {
    BlitzPointerEvent {
        id: BlitzPointerId::MOUSE,
        is_primary: true,
        coords: coords(x, y),
        button,
        buttons,
        mods,
        details: PointerDetails {
            pressure: if buttons.is_empty() { 0.0 } else { 0.5 },
            ..Default::default()
        },
        // Filled in per target by the EventDriver.
        element: Point::default(),
        // Only used for touch lists; a mouse has none.
        active_pointers: Default::default(),
    }
}

/// Wayland axis values grow downwards and rightwards; Blitz (like winit) takes
/// positive deltas as scrolling up and left, so both axes flip sign.
pub fn wheel_event(
    pos: (f64, f64),
    horizontal: AxisScroll,
    vertical: AxisScroll,
    buttons: MouseEventButtons,
    mods: Modifiers,
) -> Option<BlitzWheelEvent> {
    if horizontal.is_none() && vertical.is_none() {
        return None;
    }
    // A wheel with click stops reports `value120`; a touchpad reports only pixels.
    let notched = horizontal.value120 != 0 || vertical.value120 != 0;
    let (delta, source) = if notched {
        let lines = |a: AxisScroll| -(a.value120 as f64) / 120.0;
        (
            BlitzWheelDelta::Lines(lines(horizontal), lines(vertical)),
            BlitzWheelSource::Wheel,
        )
    } else {
        (
            BlitzWheelDelta::Pixels(-horizontal.absolute, -vertical.absolute),
            BlitzWheelSource::Finger,
        )
    };
    Some(BlitzWheelEvent {
        delta,
        phase: BlitzWheelPhase::Moved,
        source,
        coords: coords(pos.0, pos.1),
        buttons,
        mods,
        element: Point::default(),
    })
}

pub fn modifiers(m: &SctkModifiers) -> Modifiers {
    let mut out = Modifiers::empty();
    out.set(Modifiers::CONTROL, m.ctrl);
    out.set(Modifiers::ALT, m.alt);
    out.set(Modifiers::SHIFT, m.shift);
    out.set(Modifiers::META, m.logo);
    out.set(Modifiers::CAPS_LOCK, m.caps_lock);
    out.set(Modifiers::NUM_LOCK, m.num_lock);
    out
}

pub fn key_event(event: &KeyEvent, state: KeyState, mods: Modifiers) -> BlitzKeyEvent {
    let mut key = key_from_keysym(event.keysym, event.utf8.as_deref());
    // A press without `utf8` is a step of an unfinished compose or dead-key sequence. Its
    // keysym still names a character, which must not be typed.
    if state == KeyState::Pressed && event.utf8.is_none() && matches!(key, Key::Character(_)) {
        key = Key::Named(NamedKey::Dead);
    }
    // Text is only produced on press, and never for control characters.
    let text = match (&key, state) {
        (Key::Character(s), KeyState::Pressed) => Some(SmolStr::new(s)),
        _ => None,
    };
    BlitzKeyEvent {
        key,
        // Physical key codes are not mapped yet; no shell has needed them.
        code: Code::Unidentified,
        modifiers: mods,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state,
        text,
    }
}

/// Give a held key's repeat the text its press had. SCTK leaves `utf8` out of repeats the
/// compositor sends (wl_seat 10), which would look like a compose step.
pub fn repeated(mut repeat: KeyEvent, press: Option<&KeyEvent>) -> KeyEvent {
    if repeat.utf8.is_none()
        && let Some(press) = press.filter(|press| press.raw_code == repeat.raw_code)
    {
        repeat.utf8 = press.utf8.clone();
    }
    repeat
}

/// Named keys by keysym; everything else is the character xkb produced. On release
/// SCTK gives no `utf8`, so fall back to the keysym's own character.
pub fn key_from_keysym(sym: Keysym, utf8: Option<&str>) -> Key {
    let named = match sym {
        Keysym::Return | Keysym::KP_Enter => NamedKey::Enter,
        Keysym::Escape => NamedKey::Escape,
        Keysym::Tab | Keysym::ISO_Left_Tab => NamedKey::Tab,
        Keysym::BackSpace => NamedKey::Backspace,
        Keysym::Delete | Keysym::KP_Delete => NamedKey::Delete,
        Keysym::Insert => NamedKey::Insert,
        Keysym::Left | Keysym::KP_Left => NamedKey::ArrowLeft,
        Keysym::Right | Keysym::KP_Right => NamedKey::ArrowRight,
        Keysym::Up | Keysym::KP_Up => NamedKey::ArrowUp,
        Keysym::Down | Keysym::KP_Down => NamedKey::ArrowDown,
        Keysym::Home | Keysym::KP_Home => NamedKey::Home,
        Keysym::End | Keysym::KP_End => NamedKey::End,
        Keysym::Page_Up | Keysym::KP_Page_Up => NamedKey::PageUp,
        Keysym::Page_Down | Keysym::KP_Page_Down => NamedKey::PageDown,
        Keysym::Shift_L | Keysym::Shift_R => NamedKey::Shift,
        Keysym::Control_L | Keysym::Control_R => NamedKey::Control,
        Keysym::Alt_L | Keysym::Alt_R => NamedKey::Alt,
        Keysym::Super_L | Keysym::Super_R => NamedKey::Meta,
        Keysym::Caps_Lock => NamedKey::CapsLock,
        _ => {
            let text = utf8
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                .map(str::to_owned)
                .or_else(|| sym.key_char().filter(|c| !c.is_control()).map(String::from));
            return text.map_or(Key::Named(NamedKey::Unidentified), Key::Character);
        }
    };
    Key::Named(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_buttons_map_to_dom_buttons() {
        assert_eq!(mouse_button(0x110), Some(MouseEventButton::Main));
        assert_eq!(mouse_button(0x111), Some(MouseEventButton::Secondary));
        assert_eq!(mouse_button(0x112), Some(MouseEventButton::Auxiliary));
        assert_eq!(mouse_button(0x1), None);
    }

    #[test]
    fn keysyms_map_to_named_keys_or_characters() {
        assert_eq!(
            key_from_keysym(Keysym::Return, Some("\r")),
            Key::Named(NamedKey::Enter)
        );
        assert_eq!(
            key_from_keysym(Keysym::a, Some("a")),
            Key::Character("a".into())
        );
        // Release events carry no utf8.
        assert_eq!(key_from_keysym(Keysym::a, None), Key::Character("a".into()));
        assert_eq!(
            key_from_keysym(Keysym::F13, None),
            Key::Named(NamedKey::Unidentified)
        );
        // xkb gives keys without text an empty string, which would replace a selection.
        assert_eq!(
            key_from_keysym(Keysym::F5, Some("")),
            Key::Named(NamedKey::Unidentified)
        );
    }

    #[test]
    fn compositor_repeats_type_what_the_press_typed() {
        let event = |raw_code, utf8: Option<&str>| KeyEvent {
            time: 0,
            raw_code,
            keysym: Keysym::e,
            utf8: utf8.map(str::to_owned),
        };
        // The press ended a compose sequence, so the keysym alone would be wrong.
        let press = event(18, Some("é"));
        let repeat = repeated(event(18, None), Some(&press));
        assert_eq!(repeat.utf8.as_deref(), Some("é"));
        assert_eq!(repeated(event(19, None), Some(&press)).utf8, None);
    }

    /// Compose, `'`, `e`: SCTK reports the first two presses without text.
    #[test]
    fn unfinished_compose_steps_type_nothing() {
        let press = |keysym, utf8: Option<&str>| {
            let event = KeyEvent {
                time: 0,
                raw_code: 0,
                keysym,
                utf8: utf8.map(str::to_owned),
            };
            key_event(&event, KeyState::Pressed, Modifiers::empty())
        };
        let step = press(Keysym::apostrophe, None);
        assert_eq!((step.key, step.text), (Key::Named(NamedKey::Dead), None));
        assert_eq!(press(Keysym::e, Some("é")).key, Key::Character("é".into()));
        // Ctrl+A produces a control character, so the key comes from its keysym.
        let ctrl_a = press(Keysym::a, Some("\u{1}"));
        assert_eq!(ctrl_a.key, Key::Character("a".into()));
    }

    #[test]
    fn wayland_scroll_down_is_a_negative_blitz_delta() {
        let down = AxisScroll {
            absolute: 15.0,
            discrete: 1,
            value120: 120,
            relative_direction: None,
            stop: false,
        };
        let ev = wheel_event(
            (0.0, 0.0),
            AxisScroll::default(),
            down,
            MouseEventButtons::None,
            Modifiers::empty(),
        )
        .unwrap();
        assert!(matches!(ev.delta, BlitzWheelDelta::Lines(x, y) if x == 0.0 && y == -1.0));
    }
}
