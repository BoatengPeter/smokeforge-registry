//! The OpenTelemetry SDK for the `observability` feature. The rest of the API
//! instruments against the OpenTelemetry API only; see docs/OBSERVABILITY.md.

mod export;
mod process;

use std::{sync::mpsc, thread, time::Duration};

use opentelemetry::{
    KeyValue, global, metrics::MeterProvider, propagation::TextMapCompositePropagator,
};
use opentelemetry_otlp::{
    ExporterBuildError, MetricExporter, Protocol, SpanExporter, WithExportConfig,
};
use opentelemetry_sdk::{
    Resource,
    metrics::SdkMeterProvider,
    propagation::{BaggagePropagator, TraceContextPropagator},
    trace::{Sampler, SdkTracerProvider},
};
use uuid::Uuid;

use crate::{
    config::Config, metrics::INSTRUMENTATION_SCOPE, observability::export::ReportFailures,
    telemetry::VERSION,
};

/// Semantic conventions the resource attributes follow.
const SCHEMA_URL: &str = "https://opentelemetry.io/schemas/1.45.0";

/// Whether this process exports telemetry, and what to flush when it stops.
#[derive(Debug)]
#[must_use = "call `log_state` once logging works and `stop` on shutdown"]
pub struct Observability(State);

#[derive(Debug)]
enum State {
    Disabled {
        reason: &'static str,
    },
    Enabled {
        tracer_provider: SdkTracerProvider,
        meter_provider: SdkMeterProvider,
        service_name: String,
        sampler: String,
        sampler_arg: f64,
    },
}

impl Observability {
    /// Installs the SDK as the global tracer provider, meter provider, and
    /// propagator, and starts the process metrics. Traces and metrics are pushed
    /// over OTLP/HTTP; logs stay on stdout.
    ///
    /// Export stays off, and the globals stay no-ops, while
    /// `OTEL_EXPORTER_OTLP_ENDPOINT` is empty or `OTEL_SDK_DISABLED` is true.
    /// The exporters read the other `OTEL_EXPORTER_OTLP_*` settings (headers,
    /// timeouts, per-signal endpoints) from the environment themselves.
    ///
    /// `telemetry::start` calls it before it installs the subscriber and before
    /// any client or the router is built: they take what they need from the
    /// global providers once.
    ///
    /// # Errors
    ///
    /// Returns an error when an exporter setting is invalid.
    pub fn install(config: &Config) -> Result<Self, ExporterBuildError> {
        if let Some(reason) = disabled_reason(config) {
            return Ok(Self(State::Disabled { reason }));
        }

        let resource = resource(config);
        let spans = SpanExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .build()?;
        let metrics = MetricExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .build()?;

        let tracer_provider = SdkTracerProvider::builder()
            .with_resource(resource.clone())
            .with_sampler(sampler(config))
            .with_batch_exporter(ReportFailures(spans))
            .build();
        let meter_provider = SdkMeterProvider::builder()
            .with_resource(resource)
            .with_periodic_exporter(ReportFailures(metrics))
            .build();

        process::observe(&meter_provider.meter(INSTRUMENTATION_SCOPE));
        global::set_tracer_provider(tracer_provider.clone());
        global::set_meter_provider(meter_provider.clone());
        global::set_text_map_propagator(TextMapCompositePropagator::new(vec![
            Box::new(TraceContextPropagator::new()),
            Box::new(BaggagePropagator::new()),
        ]));

        Ok(Self(State::Enabled {
            tracer_provider,
            meter_provider,
            service_name: config.telemetry_service_name().to_owned(),
            sampler: config.otel_traces_sampler.clone(),
            sampler_arg: config.otel_traces_sampler_arg,
        }))
    }

    /// Writes the one startup line that says whether telemetry is exported.
    pub fn log_state(&self) {
        match &self.0 {
            State::Disabled { reason } => tracing::info!(reason, "telemetry export disabled"),
            State::Enabled {
                service_name,
                sampler,
                sampler_arg,
                ..
            } => tracing::info!(
                service.name = service_name,
                sampler,
                sampler_arg,
                "telemetry export enabled"
            ),
        }
    }

    /// Flushes pending spans and metrics and shuts the SDK down, waiting at most
    /// `timeout`. It blocks, so call it last, after the server has stopped.
    pub fn stop(self, timeout: Duration) {
        let State::Enabled {
            tracer_provider,
            meter_provider,
            ..
        } = self.0
        else {
            return;
        };

        // The SDK does not bound the final metric export, so it runs on a
        // thread this process does not wait for past the timeout.
        let (done, finished) = mpsc::channel();
        thread::spawn(move || {
            let spans = tracer_provider.shutdown_with_timeout(timeout);
            let metrics = meter_provider.shutdown_with_timeout(timeout);
            // Nobody listens after the timeout.
            let _ = done.send(spans.and(metrics));
        });

        match finished.recv_timeout(timeout) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "telemetry shutdown failed"),
            Err(error) => tracing::warn!(%error, "telemetry shutdown failed"),
        }
    }
}

fn disabled_reason(config: &Config) -> Option<&'static str> {
    if config.otel_sdk_disabled {
        Some("OTEL_SDK_DISABLED is true")
    } else if config.otel_exporter_otlp_endpoint.is_empty() {
        Some("OTEL_EXPORTER_OTLP_ENDPOINT is not set")
    } else {
        None
    }
}

/// Describes this process on every span and metric. Attributes passed with the
/// schema URL rank below `OTEL_RESOURCE_ATTRIBUTES`, which can therefore replace
/// the random `service.instance.id` that keeps the metrics of replicas apart.
fn resource(config: &Config) -> Resource {
    Resource::builder()
        .with_schema_url(
            [
                KeyValue::new("service.instance.id", Uuid::new_v4().to_string()),
                KeyValue::new("service.version", VERSION),
                KeyValue::new("deployment.environment.name", config.app_env.clone()),
            ],
            SCHEMA_URL,
        )
        .with_service_name(config.telemetry_service_name().to_owned())
        .build()
}

/// Builds `OTEL_TRACES_SAMPLER` with `OTEL_TRACES_SAMPLER_ARG` as the ratio.
/// Config validation has already rejected any other name.
fn sampler(config: &Config) -> Sampler {
    let ratio = Sampler::TraceIdRatioBased(config.otel_traces_sampler_arg);

    match config.otel_traces_sampler.as_str() {
        "always_on" => Sampler::AlwaysOn,
        "always_off" => Sampler::AlwaysOff,
        "traceidratio" => ratio,
        "parentbased_always_on" => Sampler::ParentBased(Box::new(Sampler::AlwaysOn)),
        "parentbased_always_off" => Sampler::ParentBased(Box::new(Sampler::AlwaysOff)),
        _ => Sampler::ParentBased(Box::new(ratio)),
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process::Command};

    use opentelemetry::Key;

    use super::*;

    #[test]
    fn export_is_off_without_an_endpoint_or_when_disabled() {
        let mut config = Config::default();
        assert_eq!(
            disabled_reason(&config),
            Some("OTEL_EXPORTER_OTLP_ENDPOINT is not set")
        );

        config.otel_exporter_otlp_endpoint = "http://127.0.0.1:4318".to_owned();
        assert_eq!(disabled_reason(&config), None);

        config.otel_sdk_disabled = true;
        assert_eq!(disabled_reason(&config), Some("OTEL_SDK_DISABLED is true"));
    }

    #[test]
    fn samplers_follow_the_settings() {
        for (name, expected) in [
            (
                "parentbased_traceidratio",
                "ParentBased(TraceIdRatioBased(0.25))",
            ),
            ("parentbased_always_on", "ParentBased(AlwaysOn)"),
            ("parentbased_always_off", "ParentBased(AlwaysOff)"),
            ("traceidratio", "TraceIdRatioBased(0.25)"),
            ("always_on", "AlwaysOn"),
            ("always_off", "AlwaysOff"),
        ] {
            let config = Config {
                otel_traces_sampler: name.to_owned(),
                otel_traces_sampler_arg: 0.25,
                ..Config::default()
            };

            assert_eq!(format!("{:?}", sampler(&config)), expected, "{name}");
        }
    }

    #[test]
    fn each_resource_has_its_own_random_instance_id() {
        let instance_id = || {
            let id = resource(&Config::default()).get(&Key::new("service.instance.id"));
            Uuid::parse_str(&id.expect("service.instance.id is set").as_str())
                .expect("service.instance.id is a UUID")
        };
        let first = instance_id();

        assert_eq!(first.get_version_num(), 4);
        assert_ne!(first, instance_id());
    }

    /// The SDK reads the process environment, which a test cannot change safely
    /// while others run, so this test runs itself again in a child process.
    #[test]
    fn the_environment_replaces_the_instance_id() {
        const ATTRIBUTES: (&str, &str) =
            ("OTEL_RESOURCE_ATTRIBUTES", "service.instance.id=replica-7");
        const NAME: &str = "observability::tests::the_environment_replaces_the_instance_id";

        if env::var(ATTRIBUTES.0).is_ok_and(|value| value == ATTRIBUTES.1) {
            let id = resource(&Config::default()).get(&Key::new("service.instance.id"));
            assert_eq!(id, Some("replica-7".into()));
            return;
        }

        let child = Command::new(env::current_exe().expect("the test binary has a path"))
            .args(["--exact", NAME])
            .env(ATTRIBUTES.0, ATTRIBUTES.1)
            .output()
            .expect("the test binary runs again");
        let output = String::from_utf8_lossy(&child.stdout);

        assert!(output.contains("1 passed"), "{output}");
    }

    #[test]
    fn the_resource_names_service_version_and_environment() {
        let config = Config {
            app_env: "staging".to_owned(),
            otel_service_name: "orders-api".to_owned(),
            ..Config::default()
        };
        let resource = resource(&config);
        let value = |key| resource.get(&Key::new(key)).map(|value| value.to_string());

        assert_eq!(value("service.name").as_deref(), Some("orders-api"));
        assert_eq!(value("service.version").as_deref(), Some(VERSION));
        assert_eq!(
            value("deployment.environment.name").as_deref(),
            Some("staging")
        );
    }
}
