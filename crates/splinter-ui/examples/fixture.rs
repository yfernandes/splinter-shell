//! Shows one surface of the test fixture (`tests/fixture`) on the running compositor.
//!
//! ```sh
//! cargo run -p splinter-ui --example fixture -- [rail|osd|search] [--gpu] [--seconds N] [--reserve] [--frame-stats]
//! ```
//!
//! - `rail` (default): a bar on the left edge. The numbers take the wheel, "more" takes clicks.
//! - `osd`: slides in while the pointer is at the middle of the right screen edge. Clicks beside
//!   it reach the window below.
//! - `search`: a text field that takes the keyboard. Escape closes it.
//!
//! `--gpu` draws with Vello GPU instead of Vello CPU. `--reserve` makes windows give way to the
//! surface. Without `--seconds` it runs until the surface closes or Ctrl+C.

use std::{cell::Cell, error::Error, fs, path::Path, rc::Rc, time::Duration};

use calloop::{
    EventLoop,
    timer::{TimeoutAction, Timer},
};
use splinter_ui::{
    Anchor, App, AppConfig, Bundle, InputRegion, KeyboardInteractivity, Layer, Renderer,
    SurfaceSpec, font_context,
};

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt().init();

    let mut surface = "rail".to_owned();
    let mut renderer = Renderer::default();
    let mut seconds = None;
    let (mut reserve, mut frame_stats) = (false, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--cpu" => renderer = Renderer::Cpu,
            "--gpu" => renderer = Renderer::Gpu,
            "--seconds" => seconds = Some(args.next().ok_or("--seconds needs a number")?.parse()?),
            "--reserve" => reserve = true,
            "--frame-stats" => frame_stats = true,
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}").into()),
            _ => surface = arg,
        }
    }
    let spec = spec(&surface, reserve)?;

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
    let config = AppConfig {
        bundle: Bundle {
            js: fs::read_to_string(fixture.join("bundle.js"))?,
            css: fs::read_to_string(fixture.join("style.css"))?,
        },
        fonts: Some(font_context([fs::read(fixture.join("icons.ttf"))?])?),
        renderer,
        frame_stats,
    };

    let mut event_loop = EventLoop::try_new()?;
    let mut app = App::new(event_loop.handle(), config)?;
    app.add_surface(spec, None)?;

    let expired = Rc::new(Cell::new(false));
    if let Some(seconds) = seconds {
        let expired = expired.clone();
        let timer = Timer::from_duration(Duration::from_secs(seconds));
        event_loop.handle().insert_source(timer, move |_, _, _| {
            expired.set(true);
            TimeoutAction::Drop
        })?;
    }

    let (mut turns, mut frames) = (0u64, 0);
    while app.has_surfaces() && !expired.get() {
        event_loop.dispatch(app.timeout(), &mut app)?;
        app.after_dispatch();
        turns += 1;
        if app.frames() != frames {
            frames = app.frames();
            tracing::info!("frame {frames}, loop turn {turns}");
        }
    }
    tracing::info!("done: {frames} frames, {turns} loop turns");
    Ok(())
}

fn spec(surface: &str, reserve: bool) -> Result<SurfaceSpec, String> {
    let vertical = Anchor::TOP | Anchor::BOTTOM;
    let (anchor, width, height) = match surface {
        "rail" => (Anchor::LEFT | vertical, 48, 0),
        "osd" => (Anchor::RIGHT, 68, 404),
        "search" => (Anchor::BOTTOM, 630, 400),
        _ => return Err(format!("no surface named {surface}")),
    };
    Ok(SurfaceSpec {
        name: surface.into(),
        namespace: "splinter-fixture".into(),
        layer: Layer::Top,
        anchor,
        width,
        height,
        exclusive_zone: match (reserve, surface) {
            (true, "search") => height as i32,
            (true, _) => width as i32,
            (false, _) => 0,
        },
        keyboard: match surface {
            // Not `Exclusive`: a hang must not lock up the keyboard.
            "search" => KeyboardInteractivity::OnDemand,
            _ => KeyboardInteractivity::None,
        },
        input: match surface {
            "osd" => InputRegion::Elements(".edge, .panel".into()),
            _ => InputRegion::Full,
        },
    })
}
