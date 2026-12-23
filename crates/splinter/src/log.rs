//! Process-wide log setup: one subscriber writing to stderr. The level comes from `log_level`
//! in config; `RUST_LOG` overrides it when set. Every line starts with `app_id=<id>`, so
//! output from every thread (services included) names the shell. Surface spans
//! (`surface{name=...}`) and module targets come from `tracing` as usual.
//! Port of `../zig-shell/src/core/log/log.zig`.

use std::fmt;
use std::io::{self, IsTerminal};

use tracing::{Event, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::format::{self, FormatEvent, FormatFields, Writer};
use tracing_subscriber::registry::LookupSpan;

use crate::config::LogLevel;

/// The filter directive: `rust_log` when it is set and not blank, else the config level.
pub fn filter_directive(config_level: LogLevel, rust_log: Option<&str>) -> String {
    match rust_log
        .map(str::trim)
        .filter(|directive| !directive.is_empty())
    {
        Some(directive) => directive.to_owned(),
        None => level_name(config_level).to_owned(),
    }
}

fn level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
    }
}

/// Installs the global subscriber. Call once, before anything logs. A `RUST_LOG` that does not
/// parse is reported on stderr and the config level is used instead.
pub fn init(config_level: LogLevel, app_id: &str) {
    let rust_log = std::env::var("RUST_LOG").ok();
    let directive = filter_directive(config_level, rust_log.as_deref());
    let filter = EnvFilter::try_new(directive.as_str()).unwrap_or_else(|err| {
        eprintln!(
            "splinter-shell: RUST_LOG={directive:?} is not a valid filter ({err}); using log_level"
        );
        EnvFilter::new(level_name(config_level))
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .event_format(AppLine {
            app_id: app_id.to_owned(),
            inner: format::Format::default(),
        })
        .init();
}

/// The default line format with `app_id=<id>` in front.
struct AppLine {
    app_id: String,
    inner: format::Format,
}

impl<S, N> FormatEvent<S, N> for AppLine
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        write!(writer, "app_id={} ", self.app_id)?;
        self.inner.format_event(ctx, writer, event)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing::level_filters::LevelFilter;

    use super::*;

    #[test]
    fn config_levels_map_to_tracing_levels() {
        let cases = [
            (LogLevel::Debug, LevelFilter::DEBUG),
            (LogLevel::Info, LevelFilter::INFO),
            (LogLevel::Warn, LevelFilter::WARN),
            (LogLevel::Error, LevelFilter::ERROR),
        ];
        for (level, expected) in cases {
            let directive = filter_directive(level, None);
            assert_eq!(
                directive.parse::<LevelFilter>().ok(),
                Some(expected),
                "{directive}"
            );
        }
    }

    #[test]
    fn rust_log_overrides_config_level() {
        assert_eq!(
            filter_directive(LogLevel::Warn, Some("splinter_ui=trace,info")),
            "splinter_ui=trace,info"
        );
        assert_eq!(filter_directive(LogLevel::Error, Some("debug")), "debug");
    }

    #[test]
    fn blank_rust_log_falls_back_to_config_level() {
        assert_eq!(filter_directive(LogLevel::Debug, Some("")), "debug");
        assert_eq!(filter_directive(LogLevel::Info, Some("  \t")), "info");
        assert_eq!(filter_directive(LogLevel::Warn, Some(" warn ")), "warn");
    }

    #[test]
    fn every_directive_is_a_valid_filter() {
        for level in [
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ] {
            let directive = filter_directive(level, None);
            assert!(EnvFilter::try_new(&directive).is_ok(), "{directive}");
        }
    }

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buffer {
        type Writer = Buffer;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn lines_carry_app_id_target_and_surface_span() {
        let out = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::new("info"))
            .with_writer(out.clone())
            .with_ansi(false)
            .event_format(AppLine {
                app_id: "demo".to_owned(),
                inner: format::Format::default(),
            })
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::error_span!("surface", name = "bar");
            span.in_scope(|| tracing::info!(target: "splinter_ui::js::console", "hello"));
        });
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        assert!(text.starts_with("app_id=demo "), "{text}");
        assert!(text.contains("splinter_ui::js::console"), "{text}");
        assert!(text.contains("surface{name=\"bar\"}"), "{text}");
        assert!(text.contains("hello"), "{text}");
    }
}
