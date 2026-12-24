//! Kernel uevents for brightness devices, read from a netlink socket.
//!
//! The kernel sends a `change` uevent whenever a backlight or an LED changes its brightness, from
//! a hardware key as much as from a write to sysfs. That is the one source that needs no polling:
//! `inotify` on sysfs sees only userspace writes, and `amdgpu_bl*` doesn't notify `poll` on its
//! attributes. Group 1 of `NETLINK_KOBJECT_UEVENT` carries the kernel's own events, so no udev
//! daemon is involved.

use std::io;

use rustix::io::Errno;
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, recvfrom, socket_with};
use tokio::io::unix::AsyncFd;

/// The multicast group of events sent by the kernel itself.
const KERNEL_GROUP: u32 = 1;

/// Largest uevent that is read whole. The kernel's own limit is 2 KiB.
const BUFFER: usize = 8192;

/// The part of a uevent that decides whether brightness may have changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uevent<'a> {
    /// `SUBSYSTEM`, for example `backlight`.
    pub subsystem: &'a str,
    /// `DEVPATH`, without `/sys`.
    pub devpath: &'a str,
}

/// Parses a kernel uevent: `action@devpath`, then `KEY=value` pairs, all separated by NUL.
///
/// Returns `None` for anything else, such as a udev message (which starts with `libudev`) or text
/// that isn't UTF-8.
pub fn parse(message: &[u8]) -> Option<Uevent<'_>> {
    let text = std::str::from_utf8(message).ok()?;
    let mut parts = text.split('\0');
    let header = parts.next()?;
    if !header.contains('@') {
        return None;
    }
    let (mut subsystem, mut devpath) = (None, None);
    for pair in parts {
        match pair.split_once('=') {
            Some(("SUBSYSTEM", value)) => subsystem = Some(value),
            Some(("DEVPATH", value)) => devpath = Some(value),
            _ => {}
        }
    }
    Some(Uevent {
        subsystem: subsystem?,
        devpath: devpath?,
    })
}

/// Whether `event` is about a screen backlight or a keyboard backlight.
///
/// Other LEDs (caps lock, network activity) change all the time and don't matter here. Any action
/// counts: `add` and `remove` change which devices exist.
pub fn is_brightness(event: &Uevent<'_>) -> bool {
    match event.subsystem {
        "backlight" => true,
        "leds" => event
            .devpath
            .rsplit('/')
            .next()
            .is_some_and(|name| name.contains("kbd_backlight")),
        _ => false,
    }
}

/// A socket that wakes the service when a brightness device changes.
pub struct Uevents {
    fd: AsyncFd<std::os::fd::OwnedFd>,
}

impl Uevents {
    /// Opens the socket. Needs a tokio runtime. Open it before the first read of sysfs, so that a
    /// change in between is queued.
    pub fn open() -> io::Result<Self> {
        let fd = socket_with(
            AddressFamily::NETLINK,
            SocketType::DGRAM,
            SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
            Some(netlink::KOBJECT_UEVENT),
        )?;
        bind(&fd, &SocketAddrNetlink::new(0, KERNEL_GROUP))?;
        // SAFETY: `fd` is a socket this function just made. `AsyncFd` owns it from here on, so it
        // stays open and valid for as long as it is registered.
        let fd = unsafe { AsyncFd::register(fd) }?;
        Ok(Self { fd })
    }

    /// Waits until a brightness device may have changed, and empties the queue.
    ///
    /// Safe to use in `tokio::select!`: events are read only after the socket is ready, and
    /// nothing awaits after that.
    pub async fn changed(&self) -> io::Result<()> {
        let mut buffer = [0_u8; BUFFER];
        loop {
            let mut guard = self.fd.readable().await?;
            let mut relevant = false;
            // `Err` here only means "would block": the queue is empty and readiness is cleared.
            let drained = guard.try_io(|fd| drain(fd.get_ref(), &mut buffer, &mut relevant));
            if let Ok(result) = drained {
                result?;
            }
            if relevant {
                return Ok(());
            }
        }
    }
}

/// Reads queued messages until the socket would block, which is returned as an error.
///
/// Sets `relevant` when one of them was about brightness, or when messages were lost.
fn drain(
    fd: &std::os::fd::OwnedFd,
    buffer: &mut [u8; BUFFER],
    relevant: &mut bool,
) -> io::Result<()> {
    loop {
        match recvfrom(fd, &mut buffer[..], RecvFlags::empty()) {
            Ok((len, _, sender)) => {
                let data = &buffer[..len.min(BUFFER)];
                // Only the kernel (port 0) sends on this group; ignore anything else.
                let from_kernel = sender
                    .and_then(|addr| SocketAddrNetlink::try_from(addr).ok())
                    .is_some_and(|addr| addr.pid() == 0);
                if from_kernel && parse(data).is_some_and(|event| is_brightness(&event)) {
                    *relevant = true;
                }
            }
            // The queue overflowed: whatever was lost may have been ours.
            Err(Errno::NOBUFS) => *relevant = true,
            Err(Errno::INTR) => {}
            Err(err) => return Err(err.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(parts: &[&str]) -> Vec<u8> {
        parts.join("\0").into_bytes()
    }

    #[test]
    fn parses_a_backlight_change() {
        let bytes = message(&[
            "change@/devices/pci0000:00/card1/card1-eDP-1/amdgpu_bl1",
            "ACTION=change",
            "DEVPATH=/devices/pci0000:00/card1/card1-eDP-1/amdgpu_bl1",
            "SUBSYSTEM=backlight",
            "SEQNUM=1234",
        ]);
        let event = parse(&bytes).expect("a uevent");
        assert_eq!(event.subsystem, "backlight");
        assert!(event.devpath.ends_with("amdgpu_bl1"));
        assert!(is_brightness(&event));
    }

    #[test]
    fn rejects_udev_messages_and_garbage() {
        assert_eq!(parse(b"libudev\0\xfe\xed\xca\xfe"), None);
        assert_eq!(parse(b""), None);
        assert_eq!(parse(&[0xff, 0xfe, 0x00]), None);
        // A header without the fields that matter.
        assert_eq!(
            parse(&message(&["change@/devices/x", "ACTION=change"])),
            None
        );
    }

    #[test]
    fn only_keyboard_backlights_count_among_leds() {
        let keyboard = Uevent {
            subsystem: "leds",
            devpath: "/devices/platform/asus-nb-wmi/leds/asus::kbd_backlight",
        };
        let capslock = Uevent {
            subsystem: "leds",
            devpath: "/devices/pci0000:00/input/input3/input3::capslock",
        };
        let other = Uevent {
            subsystem: "power_supply",
            devpath: "/devices/ACPI/BAT0",
        };
        assert!(is_brightness(&keyboard));
        assert!(!is_brightness(&capslock));
        assert!(!is_brightness(&other));
    }
}
