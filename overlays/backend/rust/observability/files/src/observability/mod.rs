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

/// `OTEL_RESOURCE_ATTRIBUTES`, then the attributes every stack sets.
fn resource(config: &Config) -> Resource {
    Resource::builder()
        .with_schema_url(
            [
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
