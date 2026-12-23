//! A Redis connection that gives every command and pipeline of a request or job
//! a client span. Commands are recorded by name only, never with their keys or
//! values.

use std::{io, sync::Arc, time::Duration};

use opentelemetry::KeyValue;
use redis::{
    Arg, Client, Cmd, ConnectionAddr, Pipeline, RedisError, RedisFuture, RedisResult, Value,
    aio::{ConnectionLike, ConnectionManager, ConnectionManagerConfig},
};
use tokio::time::{Instant, timeout_at};
use tracing::Instrument;

use crate::telemetry::{TracedCall, error_type};

/// A traced connection. Use it for every Redis client the application creates.
/// Clones share one connection.
#[derive(Clone)]
pub struct Connection<C = ConnectionManager> {
    inner: C,
    attributes: Arc<[KeyValue]>,
    deadline: Option<Instant>,
}

impl Connection {
    /// Connects, and reconnects whenever the connection is lost.
    ///
    /// # Errors
    ///
    /// Returns an error when Redis cannot be reached.
    pub async fn connect(client: Client) -> RedisResult<Self> {
        let attributes = attributes(&client);

        Ok(Self::new(ConnectionManager::new(client).await?, attributes))
    }

    /// Returns at once and connects with the first command. While Redis cannot be
    /// reached commands fail, and each one starts the next attempt to connect.
    ///
    /// # Errors
    ///
    /// Returns an error when the client's settings are invalid.
    pub fn lazy(client: Client) -> RedisResult<Self> {
        let attributes = attributes(&client);
        let manager =
            ConnectionManager::new_lazy_with_config(client, ConnectionManagerConfig::new())?;

        Ok(Self::new(manager, attributes))
    }
}

impl<C> Connection<C> {
    fn new(inner: C, attributes: Vec<KeyValue>) -> Self {
        Self {
            inner,
            attributes: attributes.into(),
            deadline: None,
        }
    }

    /// Gives all further commands of this handle `budget` together. A command
    /// that runs over fails with a timeout.
    #[must_use]
    pub fn within(mut self, budget: Duration) -> Self {
        self.deadline = Some(Instant::now() + budget);
        self
    }

    fn start(&self, name: &str, batch_size: Option<usize>) -> TracedCall {
        let batch_size = batch_size.map(|size| {
            KeyValue::new(
                "db.operation.batch.size",
                i64::try_from(size).unwrap_or(i64::MAX),
            )
        });

        TracedCall::client(
            name,
            self.attributes
                .iter()
                .cloned()
                .chain([KeyValue::new("db.operation.name", name.to_owned())])
                .chain(batch_size),
        )
    }
}

impl<C: ConnectionLike + Send> ConnectionLike for Connection<C> {
    fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> RedisFuture<'a, Value> {
        let call = self.start(&command_name(cmd), None);
        let reply = within(self.deadline, self.inner.req_packed_command(cmd));

        Box::pin(async move {
            let reply = reply.instrument(call.span().clone()).await;
            finish(call, reply.as_ref().map(std::slice::from_ref));

            reply
        })
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        pipeline: &'a Pipeline,
        offset: usize,
        count: usize,
    ) -> RedisFuture<'a, Vec<Value>> {
        let (name, size) = pipeline_name(pipeline);
        let call = self.start(&name, Some(size));
        let replies = within(
            self.deadline,
            self.inner.req_packed_commands(pipeline, offset, count),
        );

        Box::pin(async move {
            let replies = replies.instrument(call.span().clone()).await;
            finish(call, replies.as_ref().map(Vec::as_slice));

            replies
        })
    }

    fn get_db(&self) -> i64 {
        self.inner.get_db()
    }
}

async fn within<T>(deadline: Option<Instant>, reply: RedisFuture<'_, T>) -> RedisResult<T> {
    match deadline {
        None => reply.await,
        Some(deadline) => timeout_at(deadline, reply)
            .await
            .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "timed out").into())),
    }
}

/// Ends a call. A missing key is an answer, not a failure.
fn finish(call: TracedCall, replies: Result<&[Value], &RedisError>) {
    let (code, error_type) = match replies {
        Ok(replies) => {
            // Redis answered, so an error is one of the replies.
            let Some(error) = replies.iter().find_map(|reply| match reply {
                Value::ServerError(error) => Some(error),
                _ => None,
            }) else {
                return call.succeed();
            };
            (error_code(error.code()), "_OTHER")
        }
        Err(error) if error.is_timeout() => (None, "timeout"),
        Err(error) => (error.code().and_then(error_code), error_type(error)),
    };

    match code {
        Some(code) => {
            call.set_attribute(KeyValue::new("db.response.status_code", code.clone()));
            call.fail(code);
        }
        None => call.fail(error_type),
    }
}

/// The prefix of an error reply, such as `WRONGTYPE`. Anything else could repeat
/// keys or values.
fn error_code(code: &str) -> Option<String> {
    let valid = !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_uppercase());

    valid.then(|| code.to_owned())
}

fn command_name(cmd: &Cmd) -> String {
    match cmd.args_iter().next() {
        Some(Arg::Simple(name)) => String::from_utf8_lossy(name).to_uppercase(),
        _ => String::new(),
    }
}

/// Names a pipeline after its commands when they are all the same, and counts
/// them.
fn pipeline_name(pipeline: &Pipeline) -> (String, usize) {
    let kind = if pipeline.is_transaction() {
        "MULTI"
    } else {
        "PIPELINE"
    };
    let mut names: Vec<_> = pipeline.cmd_iter().map(command_name).collect();
    let size = names.len();
    names.dedup();

    match names.as_slice() {
        [name] => (format!("{kind} {name}"), size),
        _ => (kind.to_owned(), size),
    }
}

fn attributes(client: &Client) -> Vec<KeyValue> {
    let info = client.get_connection_info();
    let mut attributes = vec![
        KeyValue::new("db.system.name", "redis"),
        KeyValue::new("db.namespace", info.redis_settings().db().to_string()),
    ];
    match info.addr() {
        ConnectionAddr::Tcp(host, port) | ConnectionAddr::TcpTls { host, port, .. } => {
            attributes.push(KeyValue::new("server.address", host.clone()));
            attributes.push(KeyValue::new("server.port", i64::from(*port)));
        }
        ConnectionAddr::Unix(path) => {
            attributes.push(KeyValue::new("server.address", path.display().to_string()));
        }
        _ => {}
    }

    attributes
}

#[cfg(test)]
mod tests {
    use opentelemetry::trace::Status;

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    /// Answers everything with one prepared reply, or never.
    struct Fake(Option<RedisResult<Value>>);

    impl ConnectionLike for Fake {
        fn req_packed_command<'a>(&'a mut self, _: &'a Cmd) -> RedisFuture<'a, Value> {
            let reply = self.0.clone();
            Box::pin(async move {
                match reply {
                    Some(reply) => reply,
                    None => std::future::pending().await,
                }
            })
        }

        fn req_packed_commands<'a>(
            &'a mut self,
            _: &'a Pipeline,
            _: usize,
            count: usize,
        ) -> RedisFuture<'a, Vec<Value>> {
            Box::pin(async move { Ok(vec![Value::Array(vec![Value::Okay; 2]); count]) })
        }

        fn get_db(&self) -> i64 {
            0
        }
    }

    fn connection(reply: Option<RedisResult<Value>>) -> Connection<Fake> {
        let client = Client::open("redis://:secret@cache.internal/2").expect("URL");

        Connection::new(Fake(reply), attributes(&client))
    }

    fn server_error(line: &str) -> Value {
        redis::parse_redis_value(format!("-{line}\r\n").as_bytes()).expect("an error reply")
    }

    async fn get(connection: &mut Connection<Fake>) -> RedisResult<Option<String>> {
        redis::cmd("get")
            .arg("user:planted")
            .query_async(connection)
            .await
    }

    #[tokio::test]
    async fn a_command_is_recorded_by_name_without_its_key() {
        let recorder = Recorder::install();

        let missing = recorder
            .in_request(async { get(&mut connection(Some(Ok(Value::Nil)))).await })
            .await;

        assert_eq!(missing.expect("reply"), None);
        let span = recorder.only_client_span();
        assert_eq!(span.name, "GET");
        assert_eq!(span.status, Status::Unset);
        for (key, value) in [
            ("db.system.name", "redis"),
            ("db.namespace", "2"),
            ("db.operation.name", "GET"),
            ("server.address", "cache.internal"),
            ("server.port", "6379"),
        ] {
            assert_eq!(attribute(&span, key).as_deref(), Some(value), "{key}");
        }
        let exported = format!("{span:?}");
        assert!(!exported.contains("planted") && !exported.contains("secret"));
    }

    #[tokio::test]
    async fn error_replies_are_recorded_by_prefix() {
        let recorder = Recorder::install();

        for (line, code, error_type) in [
            ("WRONGTYPE planted", Some("WRONGTYPE"), "WRONGTYPE"),
            ("NOSCRIPT planted", Some("NOSCRIPT"), "NOSCRIPT"),
            ("CUSTOM planted", Some("CUSTOM"), "CUSTOM"),
            ("key:planted is bad", None, "_OTHER"),
        ] {
            let reply = recorder
                .in_request(async { get(&mut connection(Some(Ok(server_error(line))))).await })
                .await;
            assert!(reply.is_err());

            let span = recorder.client_spans().pop().expect("a span");
            assert_eq!(span.status, Status::error(""));
            assert_eq!(attribute(&span, "db.response.status_code").as_deref(), code);
            assert_eq!(attribute(&span, "error.type").as_deref(), Some(error_type));
            assert!(!format!("{span:?}").contains("planted"));
        }
    }

    #[tokio::test]
    async fn a_command_over_its_budget_is_a_timeout() {
        let recorder = Recorder::install();

        let reply = recorder
            .in_request(async { get(&mut connection(None).within(Duration::from_millis(1))).await })
            .await;

        assert!(reply.expect_err("no reply").is_timeout());
        let span = recorder.only_client_span();
        assert_eq!(attribute(&span, "error.type").as_deref(), Some("timeout"));
    }

    #[tokio::test]
    async fn a_lost_connection_is_an_error_without_a_code() {
        let recorder = Recorder::install();
        let lost = RedisError::from(io::Error::from(io::ErrorKind::ConnectionReset));

        let reply = recorder
            .in_request(async { get(&mut connection(Some(Err(lost)))).await })
            .await;

        assert!(reply.is_err());
        let span = recorder.only_client_span();
        assert_eq!(attribute(&span, "db.response.status_code"), None);
        assert_eq!(attribute(&span, "error.type").as_deref(), Some("_OTHER"));
    }

    #[test]
    fn pipelines_are_named_after_equal_commands() {
        let mut same = redis::pipe();
        same.set("a", 1).set("b", 2);
        let mut different = redis::pipe();
        different.atomic().set("a", 1).get("a");
        let mut transaction = redis::pipe();
        transaction.atomic().set("a", 1);

        assert_eq!(pipeline_name(&same), ("PIPELINE SET".to_owned(), 2));
        assert_eq!(pipeline_name(&different), ("MULTI".to_owned(), 2));
        assert_eq!(pipeline_name(&transaction), ("MULTI SET".to_owned(), 1));
    }

    #[tokio::test]
    async fn a_pipeline_is_one_span_with_its_size() {
        let recorder = Recorder::install();

        recorder
            .in_request(async {
                let mut pipeline = redis::pipe();
                pipeline.atomic().set("a", 1).set("b", 2);
                pipeline.exec_async(&mut connection(None)).await
            })
            .await
            .expect("replies");

        let span = recorder.only_client_span();
        assert_eq!(span.name, "MULTI SET");
        assert_eq!(
            attribute(&span, "db.operation.batch.size").as_deref(),
            Some("2")
        );
    }
}
