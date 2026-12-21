//! The log baseline: one JSON object per line on stdout with `time` (RFC 3339,
//! UTC), `level`, `msg`, `service`, `env`, and `version`, plus the fields of
//! the event and of every span it happens in. The request span carries
//! `request_id`, so every line written during a request carries it too.
//! `APP_ENV=development` uses a readable console format instead.

use std::{
    fmt,
    io::{IsTerminal, Write},
};

use serde_json::{Map, Value};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{
    EnvFilter, Layer,
    fmt::{
        MakeWriter,
        format::Writer,
        time::{FormatTime, SystemTime},
    },
    layer::{Context, SubscriberExt},
    registry::LookupSpan,
    util::SubscriberInitExt,
};

use crate::config::Config;

/// Release version reported on every line.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Installs the process-wide subscriber for `config`.
pub fn init(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let filter = EnvFilter::try_new(config.log_level.to_ascii_lowercase())?;

    if config.app_env == "development" {
        tracing_subscriber::registry()
            .with(filter)
            .with(
                tracing_subscriber::fmt::layer()
                    .compact()
                    .with_ansi(std::io::stdout().is_terminal()),
            )
            .try_init()?;
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(JsonLines::new(config, std::io::stdout))
            .try_init()?;
    }

    Ok(())
}

/// Writes each event as one JSON line in the shared log baseline format.
pub struct JsonLines<W> {
    base: Map<String, Value>,
    writer: W,
}

impl<W> JsonLines<W> {
    /// Builds the layer; `writer` receives one complete line per event.
    pub fn new(config: &Config, writer: W) -> Self {
        let mut base = Map::new();
        base.insert("service".to_owned(), config.service_name.clone().into());
        base.insert("env".to_owned(), config.app_env.clone().into());
        base.insert("version".to_owned(), VERSION.into());

        Self { base, writer }
    }
}

/// Fields recorded on a span or an event.
#[derive(Default)]
struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), value.into());
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0
            .insert(field.name().to_owned(), value.to_string().into());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0
            .insert(field.name().to_owned(), format!("{value:?}").into());
    }
}

impl<S, W> Layer<S> for JsonLines<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut fields = Fields::default();
        attributes.record(&mut fields);

        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(fields);
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(fields) = span.extensions_mut().get_mut::<Fields>()
        {
            values.record(fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut line = Map::new();

        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(fields) = span.extensions().get::<Fields>() {
                    line.extend(fields.0.clone());
                }
            }
        }

        let mut fields = Fields::default();
        event.record(&mut fields);
        let message = fields.0.remove("message").unwrap_or_default();
        line.extend(fields.0);

        let mut time = String::new();
        if SystemTime.format_time(&mut Writer::new(&mut time)).is_err() {
            return;
        }

        // The baseline fields are written last so no event field replaces them.
        line.insert("time".to_owned(), time.into());
        line.insert(
            "level".to_owned(),
            event
                .metadata()
                .level()
                .as_str()
                .to_ascii_lowercase()
                .into(),
        );
        line.insert("msg".to_owned(), message);
        line.insert("target".to_owned(), event.metadata().target().into());
        line.extend(self.base.clone());

        let Ok(mut bytes) = serde_json::to_vec(&line) else {
            return;
        };
        bytes.push(b'\n');
        // A failed write cannot be logged; dropping the line is the only option.
        let _ = self.writer.make_writer().write_all(&bytes);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("buffer lock").write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn lines(write: impl FnOnce()) -> Vec<Value> {
        let buffer = Buffer::default();
        let config = Config {
            app_env: "staging".to_owned(),
            service_name: "orders".to_owned(),
            ..Config::default()
        };
        let subscriber =
            tracing_subscriber::registry().with(JsonLines::new(&config, buffer.clone()));
        tracing::subscriber::with_default(subscriber, write);

        let output = buffer.0.lock().expect("buffer lock").clone();
        String::from_utf8(output)
            .expect("utf-8 output")
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect()
    }

    #[test]
    fn every_line_has_the_baseline_fields() {
        let lines = lines(|| tracing::warn!(route = "/items", "slow request"));

        let line = &lines[0];
        assert_eq!(line["level"], "warn");
        assert_eq!(line["msg"], "slow request");
        assert_eq!(line["service"], "orders");
        assert_eq!(line["env"], "staging");
        assert_eq!(line["version"], VERSION);
        assert_eq!(line["route"], "/items");

        let time = line["time"].as_str().expect("time is a string");
        assert!(time.ends_with('Z') && time.contains('T'), "time = {time}");
    }

    #[test]
    fn lines_inside_a_span_carry_its_fields() {
        let lines = lines(|| {
            let span = tracing::error_span!("request", request_id = "client-id");
            let _entered = span.enter();
            tracing::info!("inside");
        });

        assert_eq!(lines[0]["request_id"], "client-id");
    }

    #[test]
    fn event_fields_cannot_replace_baseline_fields() {
        let lines = lines(|| tracing::info!(service = "spoofed", "hello"));

        assert_eq!(lines[0]["service"], "orders");
    }
}
