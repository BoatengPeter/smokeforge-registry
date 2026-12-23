//! What every span and metric says about this process.

use opentelemetry::KeyValue;
use opentelemetry_sdk::{Resource, resource::TelemetryResourceDetector};
use uuid::Uuid;

use crate::{config::Config, telemetry::VERSION};

/// Semantic conventions the resource attributes follow.
const SCHEMA_URL: &str = "https://opentelemetry.io/schemas/1.45.0";

/// An entry of `OTEL_RESOURCE_ATTRIBUTES` that was skipped. It gives the
/// position, from 1, and not the text.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Malformed {
    pub(super) position: usize,
    pub(super) reason: &'static str,
}

/// Describes this process. Later attributes win: the random
/// `service.instance.id` keeps the metrics of replicas apart, and
/// `from_environment` can replace it, but nothing else set here.
pub(super) fn build(config: &Config, from_environment: Vec<KeyValue>) -> Resource {
    // `Resource::builder` would read the environment itself, and by other rules.
    Resource::builder_empty()
        .with_schema_url(
            [KeyValue::new(
                "service.instance.id",
                Uuid::new_v4().to_string(),
            )],
            SCHEMA_URL,
        )
        .with_attributes(from_environment)
        .with_detector(Box::new(TelemetryResourceDetector))
        .with_attributes([
            KeyValue::new("service.name", config.telemetry_service_name().to_owned()),
            KeyValue::new("service.version", VERSION),
            KeyValue::new("deployment.environment.name", config.app_env.clone()),
        ])
        .build()
}

/// Parses `key=value,key=value` with percent-encoded values. A malformed entry is
/// skipped: one typo must not stop the application or lose the other attributes.
pub(super) fn parse(list: &str) -> (Vec<KeyValue>, Vec<Malformed>) {
    let mut attributes = Vec::new();
    let mut malformed = Vec::new();

    for (index, entry) in list.split(',').enumerate() {
        if entry.trim().is_empty() {
            continue;
        }

        match attribute(entry) {
            Ok(attribute) => attributes.push(attribute),
            Err(reason) => malformed.push(Malformed {
                position: index + 1,
                reason,
            }),
        }
    }

    (attributes, malformed)
}

fn attribute(entry: &str) -> Result<KeyValue, &'static str> {
    let (key, value) = entry
        .split_once('=')
        .map(|(key, value)| (key.trim(), value.trim()))
        .filter(|(key, _)| !key.is_empty())
        .ok_or("not key=value")?;
    let value = percent_decode(value).ok_or("invalid percent-encoding")?;

    Ok(KeyValue::new(key.to_owned(), value))
}

/// Returns `None` unless every `%` starts two hex digits and the result is UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();

    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            (hex(bytes.next()?)? << 4) | hex(bytes.next()?)?
        } else {
            byte
        });
    }

    String::from_utf8(decoded).ok()
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

#[cfg(test)]
mod tests {
    use opentelemetry::Key;

    use super::*;

    fn value(resource: &Resource, key: &'static str) -> Option<String> {
        resource.get(&Key::new(key)).map(|value| value.to_string())
    }

    fn with_environment(list: &str) -> Resource {
        let config = Config {
            app_env: "staging".to_owned(),
            otel_service_name: "orders-api".to_owned(),
            ..Config::default()
        };

        build(&config, parse(list).0)
    }

    #[test]
    fn each_resource_has_its_own_random_instance_id() {
        let instance_id = || {
            let id = value(&with_environment(""), "service.instance.id");
            Uuid::parse_str(&id.expect("service.instance.id is set"))
                .expect("service.instance.id is a UUID")
        };
        let first = instance_id();

        assert_eq!(first.get_version_num(), 4);
        assert_ne!(first, instance_id());
    }

    #[test]
    fn the_environment_replaces_the_instance_id_also_with_an_empty_one() {
        for id in ["replica-7", ""] {
            let resource = with_environment(&format!("service.instance.id={id}"));

            assert_eq!(value(&resource, "service.instance.id").as_deref(), Some(id));
        }
    }

    #[test]
    fn the_environment_replaces_nothing_else() {
        let resource = with_environment(
            "service.name=x,service.version=x,deployment.environment.name=x,telemetry.sdk.name=x,team=core",
        );

        for (key, expected) in [
            ("service.name", "orders-api"),
            ("service.version", VERSION),
            ("deployment.environment.name", "staging"),
            ("telemetry.sdk.name", "opentelemetry"),
            ("team", "core"),
        ] {
            assert_eq!(value(&resource, key).as_deref(), Some(expected), "{key}");
        }
        assert_eq!(resource.schema_url(), Some(SCHEMA_URL));
    }

    #[test]
    fn values_are_percent_decoded_and_the_last_duplicate_wins() {
        let resource = with_environment("team=first, city = S%C3%A3o%20Paulo ,sum=a=b,,team=last,");

        assert_eq!(value(&resource, "city").as_deref(), Some("São Paulo"));
        assert_eq!(value(&resource, "sum").as_deref(), Some("a=b"));
        assert_eq!(value(&resource, "team").as_deref(), Some("last"));
    }

    #[test]
    fn only_malformed_entries_are_skipped() {
        let (attributes, malformed) =
            parse("team=core,novalue,=empty,bad=%zz,cut=%4,latin=%ff,zone=a");

        assert_eq!(
            attributes,
            [KeyValue::new("team", "core"), KeyValue::new("zone", "a")]
        );
        let encoding = "invalid percent-encoding";
        assert_eq!(
            malformed,
            [
                (2, "not key=value"),
                (3, "not key=value"),
                (4, encoding),
                (5, encoding),
                (6, encoding),
            ]
            .map(|(position, reason)| Malformed { position, reason })
        );
    }
}
