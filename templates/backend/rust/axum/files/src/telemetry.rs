//! The log baseline: one JSON object per line on stdout with `time` (RFC 3339,
//! UTC), `level`, `msg`, `service`, `env`, and `version`, plus the fields of
//! the event and of every span it happens in. The request span carries
//! `request_id` and, while a trace is active, `trace_id` and `span_id`, so every
//! line written during a request carries them too.
//! `APP_ENV=development` uses a readable console format instead.
//!
//! Both formats are redacted: fields named after credential headers
//! (`authorization`, `cookie`, `set-cookie`, `x-api-key`,
//! `proxy-authorization`) are dropped, and secret-looking keys (`password`,
//! `token`, `access_token`, `refresh_token`, `secret`, `otp`, `api_key`) are
//! censored, in any case and at any depth. A dotted key such as
//! `user.password` matches on its last segment, and `-` matches `_`. This covers
//! log fields, not serialised JSON: a JSON text in one field is a plain string.
//! Never log query strings or request and response bodies.
//!
//! [`spans`] is the other half of the subscriber: it hands `tracing` spans to
//! OpenTelemetry. Log events never leave through it. [`TracedCall`] is the span
//! of a call to a dependency.

mod call;
#[cfg(test)]
pub(crate) mod recorder;

pub use call::{TracedCall, error_type, recorded_url, send, server_attributes};

use std::{backtrace::Backtrace, fmt, io::Write};

use opentelemetry::{
    global,
    trace::{TraceContextExt, Tracer},
};
use serde_json::{Map, Value};
use tracing::{
    Event, Level, Metadata, Span, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
    subscriber::Interest,
};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::{
    EnvFilter, Layer, Registry,
    filter::dynamic_filter_fn,
    fmt::{
        MakeWriter,
        format::Writer,
        time::{FormatTime, SystemTime},
    },
    layer::{Context, SubscriberExt},
    registry::LookupSpan,
    util::SubscriberInitExt,
};

use crate::{
    config::Config,
    error_tracking::{self, Failure},
    metrics::INSTRUMENTATION_SCOPE,
};

/// Release version reported on every line.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Replaces the value of a secret-looking field.
pub const CENSORED: &str = "[REDACTED]";

/// Credential headers: a field with one of these names is left out.
const DROPPED: [&str; 5] = [
    "authorization",
    "cookie",
    "set_cookie",
    "x_api_key",
    "proxy_authorization",
];

/// Secret-looking keys: the key stays, the value becomes [`CENSORED`].
const SECRETS: [&str; 7] = [
    "password",
    "token",
    "access_token",
    "refresh_token",
    "secret",
    "otp",
    "api_key",
];

/// Target of spans that stay out of traces, such as probe requests.
pub const UNTRACED: &str = "untraced";

/// Logging and telemetry of a running process.
#[derive(Debug)]
#[must_use = "call `stop` last, or pending spans and metrics are lost"]
pub struct Telemetry {
    // smokeforge:anchor telemetry-fields
}

/// Starts logging, and exporting when the `observability` feature is present.
/// Every binary calls it once, before it connects to anything: clients take
/// what they need from the global OpenTelemetry providers when they are built.
///
/// # Errors
///
/// Returns an error when a logging or export setting is invalid.
pub fn start(config: &Config) -> Result<Telemetry, Box<dyn std::error::Error>> {
    // smokeforge:anchor telemetry-sdk
    init(config)?;
    // smokeforge:anchor telemetry-started

    Ok(Telemetry {
        // smokeforge:anchor telemetry-values
    })
}

impl Telemetry {
    /// Flushes what is pending. It can block for the shutdown timeout, so call
    /// it after everything else has stopped.
    pub fn stop(self) {
        // smokeforge:anchor telemetry-stop
    }
}

/// Installs the process-wide subscriber for `config` and logs panics.
///
/// Install an OpenTelemetry SDK before this call: spans go to the tracer
/// provider that is global now, a no-op by default.
pub fn init(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let filter = EnvFilter::try_new(config.log_level.to_ascii_lowercase())?;

    tracing_subscriber::registry()
        // LOG_LEVEL filters log lines only, never traces.
        .with(JsonLines::new(config, std::io::stdout).with_filter(filter))
        .with(spans(global::tracer(INSTRUMENTATION_SCOPE)))
        .try_init()?;
    log_panics();

    Ok(())
}

/// The layer that exports `tracing` spans at INFO and above through `tracer`.
///
/// It ignores events: log lines go to stdout only, and their redaction does
/// not apply to spans. It also adds no attributes of its own, so a span holds
/// exactly the fields and attributes the code gives it.
pub fn spans<S, T>(tracer: T) -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    T: Tracer + Send + Sync + 'static,
    T::Span: Send + Sync,
{
    tracing_opentelemetry::layer()
        .with_tracer(tracer)
        .with_location(false)
        .with_threads(false)
        .with_target(false)
        .with_level(false)
        .with_tracked_inactivity(false)
        .with_filter(
            dynamic_filter_fn(|metadata, _| is_exported(metadata)).with_callsite_filter(
                // Never `always`: the filters then skip the span and reuse the
                // answer of the last `tracing::enabled!` on this thread. Clients
                // such as sqlx ask that before they log, and the next span
                // would be lost.
                |metadata| {
                    if is_exported(metadata) {
                        Interest::sometimes()
                    } else {
                        Interest::never()
                    }
                },
            ),
        )
}

fn is_exported(metadata: &Metadata<'_>) -> bool {
    metadata.is_span() && *metadata.level() <= Level::INFO && metadata.target() != UNTRACED
}

/// Adds a field to every log line written inside `span`. Unlike a `tracing`
/// field it stays out of the exported span.
pub(crate) fn set_log_field(span: &Span, key: &str, value: impl Into<Value>) {
    span.with_subscriber(|(id, subscriber)| {
        if let Some(span) = subscriber
            .downcast_ref::<Registry>()
            .and_then(|registry| registry.span(id))
            && let Some(fields) = span.extensions_mut().get_mut::<Fields>()
        {
            fields.0.insert(key.to_owned(), value.into());
        }
    });
}

/// Puts the `trace_id` and `span_id` of `span` on every log line written inside
/// it. Reading them starts the exported span, so its parent is final.
pub(crate) fn log_trace_ids(span: &Span) {
    let context = span.context();
    let trace = context.span().span_context().clone();
    if trace.is_valid() {
        set_log_field(span, "trace_id", trace.trace_id().to_string());
        set_log_field(span, "span_id", trace.span_id().to_string());
    }
}

/// Replaces the panic hook so every panic is logged at error level with its
/// message, location, and stack. A panic inside a request happens inside the
/// request span, so the line is `panic recovered` and carries `request_id`;
/// `CatchPanicLayer` then answers with the standard error contract. Any other
/// panic is logged as `panic`. Every panic also goes to error tracking.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload();
        let panic = payload
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_owned());
        let location = info.location().map(ToString::to_string);
        let stack = Backtrace::force_capture();

        if tracing::Span::current().is_none() {
            tracing::error!(%panic, location = location.as_deref(), stack = %stack, "panic");
        } else {
            tracing::error!(
                %panic,
                location = location.as_deref(),
                stack = %stack,
                "panic recovered"
            );
        }

        error_tracking::report(Failure::Panic(&panic));
    }));
}

/// Redacts `value` in place: credential headers are removed and secret
/// values replaced with [`CENSORED`], at every depth.
pub fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => redact_map(map),
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

fn redact_map(map: &mut Map<String, Value>) {
    map.retain(|key, _| !DROPPED.contains(&last_segment(key).as_str()));

    for (key, value) in map.iter_mut() {
        if SECRETS.contains(&last_segment(key).as_str()) {
            *value = CENSORED.into();
        } else {
            redact(value);
        }
    }
}

/// The part of `key` that is matched: its last dotted segment, lowercase,
/// with `-` read as `_`.
fn last_segment(key: &str) -> String {
    key.rsplit('.')
        .next()
        .unwrap_or(key)
        .to_ascii_lowercase()
        .replace('-', "_")
}

/// How [`JsonLines`] writes a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Json,
    /// `HH:MM:SS.mmm LEVEL msg key=value ...`, for `APP_ENV=development`.
    Console,
}

/// Writes each event as one redacted line in the shared log baseline format.
pub struct JsonLines<W> {
    base: Map<String, Value>,
    format: Format,
    writer: W,
}

impl<W> JsonLines<W> {
    /// Builds the layer; `writer` receives one complete line per event.
    /// `APP_ENV=development` selects the console format.
    pub fn new(config: &Config, writer: W) -> Self {
        let mut base = Map::new();
        base.insert("service".to_owned(), config.service_name.clone().into());
        base.insert("env".to_owned(), config.app_env.clone().into());
        base.insert("version".to_owned(), VERSION.into());
        let format = if config.app_env == "development" {
            Format::Console
        } else {
            Format::Json
        };

        Self {
            base,
            format,
            writer,
        }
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

        // These configure the exported span; they are not log fields.
        line.retain(|key, _| !key.starts_with("otel."));

        let mut fields = Fields::default();
        event.record(&mut fields);
        // Some libraries log fields without a message; their target says
        // where the line came from.
        let message = fields
            .0
            .remove("message")
            .unwrap_or_else(|| event.metadata().target().into());
        line.extend(fields.0);
        redact_map(&mut line);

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

        let mut bytes = match self.format {
            Format::Json => match serde_json::to_vec(&line) {
                Ok(bytes) => bytes,
                Err(_) => return,
            },
            Format::Console => console_line(&line).into_bytes(),
        };
        bytes.push(b'\n');
        // A failed write cannot be logged; dropping the line is the only option.
        let _ = self.writer.make_writer().write_all(&bytes);
    }
}

/// Fields the console format shows in its prefix or leaves out.
const CONSOLE_PREFIX: [&str; 6] = ["time", "level", "msg", "service", "env", "version"];

fn console_line(line: &Map<String, Value>) -> String {
    let text = |key: &str| match line.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(value) => value.to_string(),
        None => String::new(),
    };
    let time = text("time");
    let clock = time.get(11..23).unwrap_or(&time);
    let mut output = format!(
        "{clock} {:<5} {}",
        text("level").to_ascii_uppercase(),
        text("msg")
    );

    for key in line.keys() {
        if CONSOLE_PREFIX.contains(&key.as_str()) {
            continue;
        }

        output.push_str(&format!(" {key}={}", text(key)));
    }

    output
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

    fn output(app_env: &str, write: impl FnOnce()) -> String {
        let buffer = Buffer::default();
        let config = Config {
            app_env: app_env.to_owned(),
            service_name: "orders".to_owned(),
            ..Config::default()
        };
        let subscriber =
            tracing_subscriber::registry().with(JsonLines::new(&config, buffer.clone()));
        tracing::subscriber::with_default(subscriber, write);

        let output = buffer.0.lock().expect("buffer lock").clone();
        String::from_utf8(output).expect("utf-8 output")
    }

    fn lines(write: impl FnOnce()) -> Vec<Value> {
        output("staging", write)
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect()
    }

    #[tokio::test]
    async fn a_level_probe_does_not_drop_the_next_span() {
        let recorder = recorder::Recorder::install();

        recorder
            .in_request(async {
                // Database and HTTP clients ask this before they log.
                assert!(tracing::enabled!(Level::INFO));
                TracedCall::client("GET", []).succeed();
            })
            .await;

        assert_eq!(recorder.only_client_span().name, "GET");
    }

    const PLANTED: &str = "planted-credential-value";

    fn log_secrets() {
        let span = tracing::error_span!("request", Refresh_Token = PLANTED);
        let _entered = span.enter();
        tracing::info!(
            authorization = PLANTED,
            x_api_key = PLANTED,
            PassWord = PLANTED,
            user.token = PLANTED,
            route = "/items",
            "login"
        );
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
    fn secret_fields_are_censored_and_credential_headers_dropped() {
        let lines = lines(log_secrets);

        let line = &lines[0];
        assert_eq!(line["PassWord"], CENSORED);
        assert_eq!(line["user.token"], CENSORED);
        assert_eq!(line["Refresh_Token"], CENSORED);
        assert_eq!(line["route"], "/items");
        assert!(line.get("authorization").is_none(), "{line}");
        assert!(!line.to_string().contains(PLANTED), "{line}");
    }

    #[test]
    fn nested_json_values_are_redacted() {
        let mut value = serde_json::json!({
            "Profile": {"OTP": PLANTED, "items": [{"API_KEY": PLANTED}], "name": "kept"},
            "Set-Cookie": PLANTED,
        });
        redact(&mut value);

        assert_eq!(
            value,
            serde_json::json!({
                "Profile": {"OTP": CENSORED, "items": [{"API_KEY": CENSORED}], "name": "kept"},
            })
        );
    }

    #[test]
    fn development_console_lines_are_redacted() {
        let output = output("development", log_secrets);

        assert!(output.contains("login"), "{output}");
        assert!(
            serde_json::from_str::<Value>(output.trim()).is_err(),
            "{output}"
        );
        assert!(!output.contains(PLANTED), "{output}");
    }

    #[test]
    fn panics_outside_a_request_are_logged_as_panic() {
        log_panics();
        let lines = lines(|| {
            let _ = std::panic::catch_unwind(|| panic!("outside"));
        });

        let line = lines
            .iter()
            .find(|line| line["panic"] == "outside")
            .expect("a panic line");
        assert_eq!(line["msg"], "panic");
        assert_eq!(line["level"], "error");
        assert!(line["stack"].is_string(), "{line}");
    }

    #[test]
    fn events_without_a_message_use_their_target() {
        let lines = lines(|| tracing::debug!(target: "sqlx::query", rows = 1));

        assert_eq!(lines[0]["msg"], "sqlx::query");
    }

    #[test]
    fn event_fields_cannot_replace_baseline_fields() {
        let lines = lines(|| tracing::info!(service = "spoofed", "hello"));

        assert_eq!(lines[0]["service"], "orders");
    }
}
