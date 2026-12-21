use super::{Config, ConfigError};

/// The `OTEL_TRACES_SAMPLER` values the API understands.
const SAMPLERS: [&str; 6] = [
    "parentbased_traceidratio",
    "parentbased_always_on",
    "parentbased_always_off",
    "traceidratio",
    "always_on",
    "always_off",
];

impl Config {
    /// Rejects export settings the OTLP/HTTP exporters would misread. An empty
    /// endpoint is valid: export is off until one is set.
    pub(super) fn validate_observability(&self) -> Result<(), ConfigError> {
        let endpoint = &self.otel_exporter_otlp_endpoint;
        let is_http = |url: reqwest::Url| matches!(url.scheme(), "http" | "https");
        if !endpoint.is_empty() && !reqwest::Url::parse(endpoint).is_ok_and(is_http) {
            return Err(ConfigError::Invalid(format!(
                "OTEL_EXPORTER_OTLP_ENDPOINT {endpoint:?} must be an http or https URL"
            )));
        }

        if self.otel_exporter_otlp_protocol != "http/protobuf" {
            return Err(ConfigError::Invalid(format!(
                "OTEL_EXPORTER_OTLP_PROTOCOL {:?} must be http/protobuf",
                self.otel_exporter_otlp_protocol
            )));
        }

        if !SAMPLERS.contains(&self.otel_traces_sampler.as_str()) {
            return Err(ConfigError::Invalid(format!(
                "OTEL_TRACES_SAMPLER {:?} must be one of {}",
                self.otel_traces_sampler,
                SAMPLERS.join(", ")
            )));
        }

        if !(0.0..=1.0).contains(&self.otel_traces_sampler_arg) {
            return Err(ConfigError::Invalid(format!(
                "OTEL_TRACES_SAMPLER_ARG {} must be between 0 and 1",
                self.otel_traces_sampler_arg
            )));
        }

        Ok(())
    }

    /// The `service.name` of exported telemetry: `OTEL_SERVICE_NAME` when set,
    /// otherwise `SERVICE_NAME`, which defaults to the project name.
    #[must_use]
    pub fn telemetry_service_name(&self) -> &str {
        match self.otel_service_name.trim() {
            "" => &self.service_name,
            name => name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Change = fn(&mut Config);

    fn validate(change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = Config::default();
        change(&mut config);
        config
            .validate_observability()
            .map_err(|error| error.to_string())
    }

    #[test]
    fn valid_settings_are_accepted() {
        assert_eq!(validate(|_| {}), Ok(()));
        for endpoint in ["http://localhost:4318", "https://otlp.example.com/otlp"] {
            assert_eq!(
                validate(|config| config.otel_exporter_otlp_endpoint = endpoint.to_owned()),
                Ok(())
            );
        }
    }

    #[test]
    fn invalid_settings_are_named() {
        let invalid: [(&str, Change); 6] = [
            ("OTEL_EXPORTER_OTLP_ENDPOINT", |config| {
                config.otel_exporter_otlp_endpoint = "localhost:4318".to_owned();
            }),
            ("OTEL_EXPORTER_OTLP_PROTOCOL", |config| {
                config.otel_exporter_otlp_protocol = "grpc".to_owned();
            }),
            ("OTEL_TRACES_SAMPLER", |config| {
                config.otel_traces_sampler = "jaeger_remote".to_owned();
            }),
            ("OTEL_TRACES_SAMPLER_ARG", |config| {
                config.otel_traces_sampler_arg = 1.5;
            }),
            ("OTEL_TRACES_SAMPLER_ARG", |config| {
                config.otel_traces_sampler_arg = -0.1;
            }),
            ("OTEL_TRACES_SAMPLER_ARG", |config| {
                config.otel_traces_sampler_arg = f64::NAN;
            }),
        ];

        for (setting, change) in invalid {
            let error = validate(change).expect_err(setting);
            assert!(error.contains(setting), "{error}");
        }
    }

    #[test]
    fn otel_service_name_wins_over_service_name() {
        let mut config = Config {
            service_name: "orders".to_owned(),
            ..Config::default()
        };
        assert_eq!(config.telemetry_service_name(), "orders");

        config.otel_service_name = "orders-api".to_owned();
        assert_eq!(config.telemetry_service_name(), "orders-api");
    }
}
