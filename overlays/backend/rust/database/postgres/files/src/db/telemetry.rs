//! The application's PostgreSQL pool. It turns statements into client spans and
//! `db.client.operation.duration` measurements. Query text is recorded with its
//! placeholders; bound values never are.

use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
    time::Instant,
};

use futures_util::{
    StreamExt,
    future::{self, BoxFuture},
    stream::{self, BoxStream, Stream},
};
use opentelemetry::{
    KeyValue, global,
    metrics::{Histogram, Meter},
};
use sqlx::{
    Arguments, Describe, Either, Error, Execute, Executor, PgConnection, PgPool, Postgres,
    SqlSafeStr, SqlStr,
    error::BoxDynError,
    postgres::{PgArguments, PgQueryResult, PgRow, PgStatement, PgTypeInfo},
};
use tokio::sync::mpsc;

use crate::{
    metrics::INSTRUMENTATION_SCOPE,
    telemetry::{TracedCall, error_type},
};

/// Buckets of `db.client.operation.duration`, in seconds, from the
/// OpenTelemetry semantic conventions.
const DURATION_BUCKETS: [f64; 9] = [0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0];

/// The operation names that are recorded. Anything else has no
/// `db.operation.name`, so odd SQL cannot grow the number of metric series.
const STATEMENT_KEYWORDS: [&str; 25] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "WITH",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "RELEASE",
    "SET",
    "SHOW",
    "CALL",
    "COPY",
    "LOCK",
    "LISTEN",
    "NOTIFY",
    "UNLISTEN",
    "TRUNCATE",
    "REFRESH",
    "EXPLAIN",
    "CREATE",
    "ALTER",
    "DROP",
];

/// A traced connection pool. Pass `&pool` to a query, like a [`PgPool`]. Waiting
/// for a free connection is not part of a statement's span.
#[derive(Clone, Debug)]
pub struct Pool {
    connections: PgPool,
    telemetry: Arc<Telemetry>,
}

impl From<PgPool> for Pool {
    fn from(connections: PgPool) -> Self {
        Self::with_meter(connections, &global::meter(INSTRUMENTATION_SCOPE))
    }
}

impl Pool {
    fn with_meter(connections: PgPool, meter: &Meter) -> Self {
        let telemetry = Arc::new(Telemetry::new(&connections, meter));

        Self {
            connections,
            telemetry,
        }
    }

    /// Starts a transaction. Dropping it without a commit rolls it back.
    ///
    /// # Errors
    ///
    /// Returns an error when no connection is available or `BEGIN` fails.
    pub async fn begin(&self) -> Result<Transaction, Error> {
        let connection = self.connections.acquire().await?;
        let statement = self.telemetry.start("BEGIN", false);
        let connection = statement
            .run(sqlx::Transaction::begin(connection, None))
            .await?;

        Ok(Transaction {
            connection,
            telemetry: Arc::clone(&self.telemetry),
        })
    }

    /// Reports the size of the pool with every metric export. Call it once for
    /// each pool.
    pub(super) fn observe_connections(&self) {
        observe_connections(&global::meter(INSTRUMENTATION_SCOPE), &self.connections);
    }
}

/// A traced transaction. Pass `&mut transaction` to a query.
#[derive(Debug)]
#[must_use = "dropping a transaction rolls it back"]
pub struct Transaction {
    connection: sqlx::Transaction<'static, Postgres>,
    telemetry: Arc<Telemetry>,
}

impl Transaction {
    /// Commits the transaction.
    ///
    /// # Errors
    ///
    /// Returns the error of `COMMIT`.
    pub async fn commit(self) -> Result<(), Error> {
        self.telemetry
            .start("COMMIT", false)
            .run(self.connection.commit())
            .await
    }

    /// Rolls the transaction back.
    ///
    /// # Errors
    ///
    /// Returns the error of `ROLLBACK`.
    pub async fn rollback(self) -> Result<(), Error> {
        self.telemetry
            .start("ROLLBACK", false)
            .run(self.connection.rollback())
            .await
    }
}

type Step = Result<Either<PgQueryResult, PgRow>, Error>;

impl<'p> Executor<'p> for &'_ Pool {
    type Database = Postgres;

    fn execute<'e, 'q: 'e, E>(self, query: E) -> BoxFuture<'e, Result<PgQueryResult, Error>>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let pool = self.clone();
        let query = Query::new(query);

        Box::pin(async move {
            let mut connection = pool.connections.acquire().await?;
            let statement = pool.telemetry.statement(&query);

            statement.run(connection.execute(query)).await
        })
    }

    fn fetch_all<'e, 'q: 'e, E>(self, query: E) -> BoxFuture<'e, Result<Vec<PgRow>, Error>>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let pool = self.clone();
        let query = Query::new(query);

        Box::pin(async move {
            let mut connection = pool.connections.acquire().await?;
            let statement = pool.telemetry.statement(&query);

            statement.run(connection.fetch_all(query)).await
        })
    }

    fn fetch_optional<'e, 'q: 'e, E>(self, query: E) -> BoxFuture<'e, Result<Option<PgRow>, Error>>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let pool = self.clone();
        let query = Query::new(query);

        Box::pin(async move {
            let mut connection = pool.connections.acquire().await?;
            let statement = pool.telemetry.statement(&query);

            statement.run(connection.fetch_optional(query)).await
        })
    }

    fn fetch_many<'e, 'q: 'e, E>(self, query: E) -> BoxStream<'e, Step>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let pool = self.clone();
        let query = Query::new(query);
        let (sender, receiver) = mpsc::channel(1);

        // The rows borrow the connection, so one future owns both and hands the
        // rows over. It runs as part of the stream, not as a task of its own.
        let read = async move {
            let mut connection = match pool.connections.acquire().await {
                Ok(connection) => connection,
                Err(error) => {
                    // Nobody listens once the stream is dropped.
                    let _ = sender.send(Err(error)).await;
                    return;
                }
            };
            let statement = pool.telemetry.statement(&query);
            let mut rows = Rows::new(connection.fetch_many(query), statement);

            while let Some(step) = rows.next().await {
                if sender.send(step).await.is_err() {
                    return;
                }
            }
        };
        let rows = stream::unfold(receiver, |mut receiver| async move {
            receiver.recv().await.map(|step| (step, receiver))
        });

        stream::select(
            rows,
            stream::once(read).filter_map(|()| future::ready(None)),
        )
        .boxed()
    }

    fn prepare_with<'e>(
        self,
        sql: SqlStr,
        parameters: &'e [PgTypeInfo],
    ) -> BoxFuture<'e, Result<PgStatement, Error>>
    where
        'p: 'e,
    {
        (&self.connections).prepare_with(sql, parameters)
    }

    fn describe<'e>(self, sql: SqlStr) -> BoxFuture<'e, Result<Describe<Postgres>, Error>>
    where
        'p: 'e,
    {
        (&self.connections).describe(sql)
    }
}

impl<'t> Executor<'t> for &'t mut Transaction {
    type Database = Postgres;

    fn fetch_many<'e, 'q: 'e, E>(self, query: E) -> BoxStream<'e, Step>
    where
        't: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let query = Query::new(query);
        let statement = self.telemetry.statement(&query);
        let connection: &'t mut PgConnection = &mut self.connection;

        Rows::new(connection.fetch_many(query), statement).boxed()
    }

    fn fetch_optional<'e, 'q: 'e, E>(self, query: E) -> BoxFuture<'e, Result<Option<PgRow>, Error>>
    where
        't: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        let query = Query::new(query);

        Box::pin(async move {
            let statement = self.telemetry.statement(&query);

            statement.run(self.connection.fetch_optional(query)).await
        })
    }

    fn prepare_with<'e>(
        self,
        sql: SqlStr,
        parameters: &'e [PgTypeInfo],
    ) -> BoxFuture<'e, Result<PgStatement, Error>>
    where
        't: 'e,
    {
        let connection: &'t mut PgConnection = &mut self.connection;

        connection.prepare_with(sql, parameters)
    }

    fn describe<'e>(self, sql: SqlStr) -> BoxFuture<'e, Result<Describe<Postgres>, Error>>
    where
        't: 'e,
    {
        let connection: &'t mut PgConnection = &mut self.connection;

        connection.describe(sql)
    }
}

/// A query taken apart, because reading the SQL of an [`Execute`] consumes it.
struct Query {
    sql: SqlStr,
    arguments: Result<Option<PgArguments>, BoxDynError>,
    statement: Option<PgStatement>,
    persistent: bool,
}

impl Query {
    fn new<'q>(mut query: impl Execute<'q, Postgres>) -> Self {
        Self {
            arguments: query.take_arguments(),
            statement: query.statement().cloned(),
            persistent: query.persistent(),
            sql: query.sql(),
        }
    }

    fn has_parameters(&self) -> bool {
        matches!(&self.arguments, Ok(Some(arguments)) if arguments.len() > 0)
    }
}

impl Execute<'_, Postgres> for Query {
    fn sql(self) -> SqlStr {
        self.sql.into_sql_str()
    }

    fn statement(&self) -> Option<&PgStatement> {
        self.statement.as_ref()
    }

    fn take_arguments(&mut self) -> Result<Option<PgArguments>, BoxDynError> {
        std::mem::replace(&mut self.arguments, Ok(None))
    }

    fn persistent(&self) -> bool {
        self.persistent
    }
}

/// What every statement of a pool records.
#[derive(Debug)]
struct Telemetry {
    duration: Histogram<f64>,
    attributes: Vec<KeyValue>,
    database: String,
}

impl Telemetry {
    fn new(connections: &PgPool, meter: &Meter) -> Self {
        let options = connections.connect_options();
        let database = database_name(connections);

        Self {
            duration: meter
                .f64_histogram("db.client.operation.duration")
                .with_unit("s")
                .with_description("Duration of database client operations.")
                .with_boundaries(DURATION_BUCKETS.to_vec())
                .build(),
            attributes: vec![
                KeyValue::new("db.system.name", "postgresql"),
                KeyValue::new("db.namespace", database.clone()),
                KeyValue::new("server.address", options.get_host().to_owned()),
                KeyValue::new("server.port", i64::from(options.get_port())),
            ],
            database,
        }
    }

    fn statement(&self, query: &Query) -> Statement {
        self.start(query.sql.as_str(), query.has_parameters())
    }

    /// Starts a statement. Without parameters it may hold literal values, so its
    /// text is left out.
    fn start(&self, sql: &str, has_parameters: bool) -> Statement {
        let keyword = statement_keyword(sql);
        let mut attributes = self.attributes.clone();
        attributes.extend(keyword.map(|keyword| KeyValue::new("db.operation.name", keyword)));

        let text = has_parameters.then(|| KeyValue::new("db.query.text", sql.to_owned()));
        let call = TracedCall::client(
            keyword.unwrap_or(&self.database),
            attributes.iter().cloned().chain(text),
        );

        Statement {
            call: Some(call),
            started: Instant::now(),
            attributes,
            duration: self.duration.clone(),
        }
    }
}

/// A statement in flight. Dropping it early records it as `canceled`.
struct Statement {
    call: Option<TracedCall>,
    started: Instant,
    attributes: Vec<KeyValue>,
    duration: Histogram<f64>,
}

impl Statement {
    async fn run<T>(self, work: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
        let result = work.await;
        self.finish(result.as_ref().err());

        result
    }

    fn finish(mut self, error: Option<&Error>) {
        let Some(call) = self.call.take() else {
            return;
        };

        match error {
            None => call.succeed(),
            Some(error) => {
                let code = error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .map(std::borrow::Cow::into_owned);
                if let Some(code) = &code {
                    let status = KeyValue::new("db.response.status_code", code.clone());
                    self.attributes.push(status.clone());
                    call.set_attribute(status);
                }

                let error_type = code.unwrap_or_else(|| error_type(error).to_owned());
                self.attributes
                    .push(KeyValue::new("error.type", error_type.clone()));
                call.fail(error_type);
            }
        }

        self.measure();
    }

    fn measure(&self) {
        self.duration
            .record(self.started.elapsed().as_secs_f64(), &self.attributes);
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // Dropping the call ends its span the same way.
        if self.call.take().is_some() {
            self.attributes
                .push(KeyValue::new("error.type", "canceled"));
            self.measure();
        }
    }
}

/// The results of a statement, which ends with them. A caller that stops after
/// the first row has what it wanted, so that is not a cancellation.
struct Rows<'e> {
    steps: BoxStream<'e, Step>,
    statement: Option<Statement>,
    delivered: bool,
}

impl<'e> Rows<'e> {
    fn new(steps: BoxStream<'e, Step>, statement: Statement) -> Self {
        Self {
            steps,
            statement: Some(statement),
            delivered: false,
        }
    }

    fn finish(&mut self, error: Option<&Error>) {
        if let Some(statement) = self.statement.take() {
            statement.finish(error);
        }
    }
}

impl Stream for Rows<'_> {
    type Item = Step;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Step>> {
        let step = ready!(self.steps.poll_next_unpin(context));
        match &step {
            Some(Ok(_)) => self.delivered = true,
            Some(Err(error)) => self.finish(Some(error)),
            None => self.finish(None),
        }

        Poll::Ready(step)
    }
}

impl Drop for Rows<'_> {
    fn drop(&mut self) {
        if self.delivered {
            self.finish(None);
        }
    }
}

/// The database name. PostgreSQL falls back to the user name, too.
fn database_name(connections: &PgPool) -> String {
    let options = connections.connect_options();

    options
        .get_database()
        .unwrap_or_else(|| options.get_username())
        .to_owned()
}

/// Reports `db.client.connection.count` and `db.client.connection.limit`.
fn observe_connections(meter: &Meter, connections: &PgPool) {
    let pool = KeyValue::new("db.client.connection.pool.name", database_name(connections));
    let limit = i64::from(connections.options().get_max_connections());
    let limit_attributes = [pool.clone()];
    let idle_attributes = [
        pool.clone(),
        KeyValue::new("db.client.connection.state", "idle"),
    ];
    let used_attributes = [pool, KeyValue::new("db.client.connection.state", "used")];
    let connections = connections.clone();

    meter
        .i64_observable_up_down_counter("db.client.connection.count")
        .with_unit("{connection}")
        .with_description(
            "The number of connections that are currently in state described by the `state` attribute.",
        )
        .with_callback(move |observer| {
            let idle = i64::try_from(connections.num_idle()).unwrap_or(i64::MAX);
            let open = i64::from(connections.size());

            observer.observe(idle, &idle_attributes);
            observer.observe(open.saturating_sub(idle).max(0), &used_attributes);
        })
        .build();
    meter
        .i64_observable_up_down_counter("db.client.connection.limit")
        .with_unit("{connection}")
        .with_description("The maximum number of open connections allowed.")
        .with_callback(move |observer| observer.observe(limit, &limit_attributes))
        .build();
}

/// The leading SQL keyword in upper case, or `None` when it is not a known one.
/// It skips comments.
fn statement_keyword(sql: &str) -> Option<&'static str> {
    let mut sql = sql.trim_start();
    loop {
        let (_, rest) = if sql.starts_with("--") {
            sql.split_once('\n')?
        } else if sql.starts_with("/*") {
            sql.split_once("*/")?
        } else {
            break;
        };
        sql = rest.trim_start();
    }

    let end = sql
        .find(|character: char| !character.is_ascii_alphabetic())
        .unwrap_or(sql.len());

    STATEMENT_KEYWORDS
        .into_iter()
        .find(|keyword| keyword.eq_ignore_ascii_case(&sql[..end]))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::TryStreamExt;
    use opentelemetry::{metrics::MeterProvider, trace::Status};
    use opentelemetry_sdk::{
        metrics::{
            InMemoryMetricExporter, SdkMeterProvider,
            data::{AggregatedMetrics, MetricData},
        },
        trace::SpanData,
    };
    use sqlx::postgres::PgPoolOptions;

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    fn offline_pool() -> PgPool {
        PgPoolOptions::new()
            .max_connections(7)
            .connect_lazy("postgres://user:secret@db.internal/orders")
            .expect("URL")
    }

    struct Metrics {
        exporter: InMemoryMetricExporter,
        provider: SdkMeterProvider,
    }

    impl Metrics {
        fn new() -> Self {
            let exporter = InMemoryMetricExporter::default();
            let provider = SdkMeterProvider::builder()
                .with_periodic_exporter(exporter.clone())
                .build();

            Self { exporter, provider }
        }

        /// Attributes of every point of a metric, as sorted `key=value` text,
        /// with the value of a sum or the bounds of a histogram.
        fn points(&self, name: &str) -> Vec<(Vec<String>, String)> {
            self.provider.force_flush().expect("flush");
            let exports = self.exporter.get_finished_metrics().expect("metrics");
            let export = exports.last().expect("an export");
            let text = |attributes: &mut dyn Iterator<Item = &KeyValue>| {
                let mut text: Vec<_> = attributes
                    .map(|attribute| format!("{}={}", attribute.key, attribute.value))
                    .collect();
                text.sort();
                text
            };

            let mut points = Vec::new();
            for metric in export.scope_metrics().flat_map(|scope| scope.metrics()) {
                if metric.name() != name {
                    continue;
                }
                match metric.data() {
                    AggregatedMetrics::I64(MetricData::Sum(sum)) => {
                        points.extend(sum.data_points().map(|point| {
                            (text(&mut point.attributes()), point.value().to_string())
                        }));
                    }
                    AggregatedMetrics::F64(MetricData::Histogram(histogram)) => {
                        points.extend(histogram.data_points().map(|point| {
                            let bounds: Vec<_> = point.bounds().collect();
                            (text(&mut point.attributes()), format!("{bounds:?}"))
                        }));
                    }
                    other => panic!("unexpected data {other:?}"),
                }
            }
            points.sort();
            points
        }
    }

    #[test]
    fn only_known_keywords_name_an_operation() {
        for (sql, expected) in [
            ("SELECT 1", Some("SELECT")),
            ("  insert into items values ($1)", Some("INSERT")),
            ("-- name: Find\n/* a */ update items", Some("UPDATE")),
            ("BEGIN", Some("BEGIN")),
            ("SELECTED", None),
            ("-- nothing else", None),
            ("/* unfinished", None),
            ("(SELECT 1)", None),
            ("é", None),
            ("", None),
        ] {
            assert_eq!(statement_keyword(sql), expected, "{sql}");
        }
    }

    #[tokio::test]
    async fn a_statement_records_its_text_only_with_parameters() {
        let recorder = Recorder::install();
        let telemetry = Telemetry::new(&offline_pool(), &global::meter("test"));

        recorder
            .in_request(async {
                telemetry
                    .start("SELECT id FROM users WHERE id = $1", true)
                    .finish(None);
                telemetry.start("SELECT 'planted'", false).finish(None);
                telemetry.start("VACUUM", false).finish(None);
            })
            .await;

        let spans = recorder.client_spans();
        let names: Vec<_> = spans.iter().map(|span| span.name.as_ref()).collect();
        assert_eq!(names, ["SELECT", "SELECT", "orders"]);
        assert_eq!(
            attribute(&spans[0], "db.query.text").as_deref(),
            Some("SELECT id FROM users WHERE id = $1")
        );
        for (key, value) in [
            ("db.system.name", "postgresql"),
            ("db.namespace", "orders"),
            ("db.operation.name", "SELECT"),
            ("server.address", "db.internal"),
            ("server.port", "5432"),
        ] {
            assert_eq!(attribute(&spans[0], key).as_deref(), Some(value), "{key}");
        }
        assert_eq!(attribute(&spans[1], "db.query.text"), None);
        assert_eq!(attribute(&spans[2], "db.operation.name"), None);
        let exported = format!("{spans:?}");
        assert!(!exported.contains("planted") && !exported.contains("secret"));
    }

    #[tokio::test]
    async fn durations_are_measured_with_and_without_a_request() {
        let recorder = Recorder::install();
        let metrics = Metrics::new();
        let telemetry = Telemetry::new(&offline_pool(), &metrics.provider.meter("test"));

        telemetry.start("SELECT $1", true).finish(None);
        telemetry
            .start("DELETE", false)
            .finish(Some(&Error::Io(std::io::ErrorKind::TimedOut.into())));
        drop(telemetry.start("UPDATE", false));

        assert!(recorder.finished().is_empty());
        let common = [
            "db.namespace=orders",
            "db.system.name=postgresql",
            "server.address=db.internal",
            "server.port=5432",
        ];
        let expected = |details: &[&str]| {
            let mut attributes: Vec<_> = common
                .iter()
                .chain(details)
                .map(|s| (*s).to_owned())
                .collect();
            attributes.sort();
            (attributes, format!("{DURATION_BUCKETS:?}"))
        };
        assert_eq!(
            metrics.points("db.client.operation.duration"),
            [
                expected(&["db.operation.name=DELETE", "error.type=timeout"]),
                expected(&["db.operation.name=SELECT"]),
                expected(&["db.operation.name=UPDATE", "error.type=canceled"]),
            ]
        );
    }

    #[tokio::test]
    async fn the_pool_reports_its_connections() {
        let metrics = Metrics::new();
        observe_connections(&metrics.provider.meter("test"), &offline_pool());

        let pool = "db.client.connection.pool.name=orders".to_owned();
        let state = |state| format!("db.client.connection.state={state}");
        assert_eq!(
            metrics.points("db.client.connection.count"),
            [
                (vec![pool.clone(), state("idle")], "0".to_owned()),
                (vec![pool.clone(), state("used")], "0".to_owned()),
            ]
        );
        assert_eq!(
            metrics.points("db.client.connection.limit"),
            [(vec![pool], "7".to_owned())]
        );
    }

    fn summary(spans: &[SpanData]) -> Vec<(String, Option<String>)> {
        spans
            .iter()
            .map(|span| (span.name.to_string(), attribute(span, "error.type")))
            .collect()
    }

    #[tokio::test]
    async fn every_way_to_run_a_statement_is_traced() {
        let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
            return;
        };
        let connections = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .expect("database");
        let pool = Pool::from(connections);
        let recorder = Recorder::install();

        recorder
            .in_request(async {
                sqlx::query("SELECT $1::int").bind(1).execute(&pool).await?;
                sqlx::query("SELECT 1").fetch_one(&pool).await?;
                assert_eq!(
                    sqlx::query("SELECT generate_series(1, 3)")
                        .fetch_all(&pool)
                        .await?
                        .len(),
                    3
                );
                let rows: Vec<_> = sqlx::query("SELECT generate_series(1, 3)")
                    .fetch(&pool)
                    .try_collect()
                    .await?;
                assert_eq!(rows.len(), 3);
                // Stopping after the first row is not a failure.
                let mut rows = sqlx::query("SELECT generate_series(1, 3)").fetch(&pool);
                assert!(rows.try_next().await?.is_some());
                drop(rows);

                let mut transaction = pool.begin().await?;
                sqlx::query("SELECT 1").execute(&mut transaction).await?;
                sqlx::query("SELECT 1")
                    .fetch_optional(&mut transaction)
                    .await?;
                transaction.commit().await?;
                pool.begin().await?.rollback().await
            })
            .await
            .expect("statements");

        let select = || ("SELECT".to_owned(), None);
        let other = |name: &str| (name.to_owned(), None);
        assert_eq!(
            summary(&recorder.client_spans()),
            [
                select(),
                select(),
                select(),
                select(),
                select(),
                other("BEGIN"),
                select(),
                select(),
                other("COMMIT"),
                other("BEGIN"),
                other("ROLLBACK"),
            ]
        );
    }

    #[tokio::test]
    async fn database_errors_and_cancellation_are_recorded() {
        let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
            return;
        };
        let connections = PgPoolOptions::new()
            // The second query waits for this connection, not for a new one, which
            // could take longer than its deadline.
            .max_connections(1)
            .connect(&database_url)
            .await
            .expect("database");
        let pool = Pool::from(connections);
        let recorder = Recorder::install();

        recorder
            .in_request(async {
                let failed = sqlx::query("SELECT $1::text::int")
                    .bind("planted")
                    .fetch_one(&pool)
                    .await;
                assert!(failed.is_err());
                let slow = sqlx::query("SELECT pg_sleep(5)").execute(&pool);
                assert!(
                    tokio::time::timeout(Duration::from_millis(100), slow)
                        .await
                        .is_err()
                );
            })
            .await;

        let spans = recorder.client_spans();
        assert_eq!(
            summary(&spans),
            [
                ("SELECT".to_owned(), Some("22P02".to_owned())),
                ("SELECT".to_owned(), Some("canceled".to_owned())),
            ]
        );
        assert_eq!(
            attribute(&spans[0], "db.response.status_code").as_deref(),
            Some("22P02")
        );
        assert_eq!(spans[0].status, Status::error(""));
        assert!(!format!("{spans:?}").contains("planted"));
    }
}
