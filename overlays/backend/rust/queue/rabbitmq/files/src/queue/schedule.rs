//! Scheduled runs.

use opentelemetry::KeyValue;

use super::QueueError;
use crate::{
    error_tracking::{self, Failure, JobInfo},
    telemetry::{TracedCall, error_type},
};

/// Runs one scheduled job in a root span named `run {kind}`, so everything it
/// does belongs to one trace. `schedule` is written like a cron schedule, for
/// example `@every 60s`. A failed run is reported to error tracking once.
///
/// # Errors
///
/// Returns the error of `work`.
pub async fn run_scheduled<T>(
    kind: &str,
    schedule: &str,
    work: impl Future<Output = Result<T, QueueError>>,
) -> Result<T, QueueError> {
    let call = TracedCall::new(tracing::info_span!(
        parent: None,
        "run",
        otel.name = format!("run {kind}"),
        otel.kind = "internal"
    ));
    call.set_attribute(KeyValue::new("app.job.type", kind.to_owned()));
    call.set_attribute(KeyValue::new("app.job.schedule", schedule.to_owned()));
    crate::telemetry::log_trace_ids(call.span());
    error_tracking::set_job(
        call.span(),
        JobInfo {
            kind: kind.to_owned(),
            attempt: 0,
        },
    );

    let work = async {
        let result = work.await;
        if let Err(error) = &result {
            error_tracking::report(Failure::Job(&error.to_string()));
        }

        result
    };

    call.run(work, |error| error_type(error)).await
}

#[cfg(test)]
mod tests {
    use opentelemetry::trace::{SpanId, SpanKind, Status};

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    #[tokio::test]
    async fn a_scheduled_run_is_a_trace_of_its_own() {
        let recorder = Recorder::install();

        run_scheduled("system.heartbeat", "@every 60s", async {
            TracedCall::client("SET", []).succeed();
            Ok(())
        })
        .await
        .expect("run");
        let failed = run_scheduled("system.heartbeat", "@every 60s", async {
            Err::<(), _>(QueueError::Message("planted".to_owned()))
        })
        .await;
        assert!(failed.is_err());

        let spans = recorder.finished();
        let [client, run, failed] = spans.as_slice() else {
            panic!("want three spans, got {spans:?}");
        };
        assert_eq!(client.parent_span_id, run.span_context.span_id());
        assert_eq!(run.name, "run system.heartbeat");
        assert_eq!(run.span_kind, SpanKind::Internal);
        assert_eq!(run.parent_span_id, SpanId::INVALID);
        assert_eq!(
            attribute(run, "app.job.type").as_deref(),
            Some("system.heartbeat")
        );
        assert_eq!(
            attribute(run, "app.job.schedule").as_deref(),
            Some("@every 60s")
        );
        assert_eq!(failed.status, Status::error(""));
        assert_eq!(attribute(failed, "error.type").as_deref(), Some("_OTHER"));
        assert!(!format!("{spans:?}").contains("planted"));
    }
}
