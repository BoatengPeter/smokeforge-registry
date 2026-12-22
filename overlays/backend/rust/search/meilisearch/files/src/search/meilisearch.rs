use axum::body::Bytes;
use opentelemetry::KeyValue;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use tracing::Instrument;

use super::{Document, SearchError, SearchOptions, SearchResult};
use crate::telemetry::{TracedCall, error_type, recorded_url, server_attributes};

pub struct Meilisearch {
    base_url: String,
    index: String,
    api_key: String,
    client: Client,
}

impl Meilisearch {
    pub fn new(config: &crate::config::Config) -> Result<Self, SearchError> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(
                config.search_timeout_seconds,
            ))
            .build()
            .map_err(|error| SearchError::Unavailable(error.to_string()))?;

        Ok(Self {
            base_url: config.search_url.trim_end_matches('/').to_owned(),
            index: config.search_index.clone(),
            api_key: config.search_api_key.clone(),
            client,
        })
    }

    pub async fn search(
        &self,
        query: String,
        options: SearchOptions,
    ) -> Result<SearchResult, SearchError> {
        let payload = SearchRequest {
            q: query.clone(),
            limit: options.limit,
            offset: options.offset,
        };
        let (status, body) = self.post("search", "search", &payload).await?;

        if status == StatusCode::NOT_FOUND {
            return Ok(SearchResult {
                query,
                hits: Vec::new(),
                estimated_total_hits: 0,
                limit: options.limit,
                offset: options.offset,
                processing_time_ms: 0,
            });
        }

        expect_success(status)?;
        let body: SearchResponse = serde_json::from_slice(&body)
            .map_err(|error| SearchError::Unavailable(error.to_string()))?;

        Ok(SearchResult {
            query,
            hits: body.hits,
            estimated_total_hits: body.estimated_total_hits,
            limit: body.limit,
            offset: body.offset,
            processing_time_ms: body.processing_time_ms,
        })
    }

    pub async fn upsert(&self, documents: Vec<Document>) -> Result<(), SearchError> {
        let (status, _) = self
            .post("add_documents", "documents?primaryKey=id", &documents)
            .await?;

        expect_success(status)
    }

    pub async fn delete(&self, ids: Vec<String>) -> Result<(), SearchError> {
        let (status, _) = self
            .post("delete_documents", "documents/delete-batch", &ids)
            .await?;

        expect_success(status)
    }

    /// Sends one request about the index in a client span named
    /// `{operation} {index}`. The payload is not recorded.
    async fn post(
        &self,
        operation: &'static str,
        path: &str,
        payload: &(impl Serialize + Sync),
    ) -> Result<(StatusCode, Bytes), SearchError> {
        let url: Url = format!("{}/indexes/{}/{path}", self.base_url, self.index)
            .parse()
            .map_err(|error| SearchError::Unavailable(format!("search URL: {error}")))?;
        let mut attributes = server_attributes(&url);
        attributes.extend([
            KeyValue::new("db.system.name", "meilisearch"),
            KeyValue::new("db.operation.name", operation),
            KeyValue::new("db.collection.name", self.index.clone()),
            KeyValue::new("http.request.method", "POST"),
            KeyValue::new("url.full", recorded_url(&url)),
        ]);
        let request = self
            .client
            .post(url)
            .bearer_auth(&self.api_key)
            .json(payload);
        let call = TracedCall::client(&format!("{operation} {}", self.index), attributes);

        let exchange = async {
            let response = request.send().await?;
            let status = response.status();
            call.set_attribute(KeyValue::new(
                "db.response.status_code",
                status.as_str().to_owned(),
            ));

            Ok((status, response.bytes().await?))
        };
        let result: Result<_, reqwest::Error> = exchange.instrument(call.span().clone()).await;

        match &result {
            Ok((status, body)) if status.is_success() || is_missing_index(*status, body) => {
                call.succeed();
            }
            Ok((status, _)) => call.fail(status.as_str().to_owned()),
            Err(error) => call.fail(error_type(error)),
        }

        result.map_err(|error| SearchError::Unavailable(error.to_string()))
    }
}

fn expect_success(status: StatusCode) -> Result<(), SearchError> {
    if status.is_success() {
        Ok(())
    } else {
        Err(SearchError::Unavailable(format!("status {status}")))
    }
}

/// An index that nothing was added to yet does not exist, which is normal.
fn is_missing_index(status: StatusCode, body: &[u8]) -> bool {
    status == StatusCode::NOT_FOUND
        && serde_json::from_slice::<ErrorResponse>(body)
            .is_ok_and(|error| error.code == "index_not_found")
}

#[derive(Debug, Deserialize)]
struct ErrorResponse {
    code: String,
}

#[derive(Debug, Serialize)]
struct SearchRequest {
    q: String,
    limit: u64,
    offset: u64,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    hits: Vec<serde_json::Value>,
    #[serde(rename = "estimatedTotalHits", default)]
    estimated_total_hits: i64,
    #[serde(default)]
    limit: u64,
    #[serde(default)]
    offset: u64,
    #[serde(rename = "processingTimeMs", default)]
    processing_time_ms: i64,
}

#[cfg(test)]
mod tests {
    use axum::{Router, routing::any};
    use opentelemetry::trace::Status;
    use tokio::net::TcpListener;

    use super::*;
    use crate::{
        config::Config,
        telemetry::recorder::{Recorder, attribute},
    };

    /// A search engine that gives every request the same answer.
    async fn engine(status: StatusCode, body: &'static str) -> Meilisearch {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let search_url = format!("http://{}", listener.local_addr().expect("address"));
        let router = Router::new().fallback(any(move || async move { (status, body) }));
        tokio::spawn(async move { axum::serve(listener, router).await });

        Meilisearch::new(&Config {
            search_url,
            search_index: "documents".to_owned(),
            ..Config::default()
        })
        .expect("client")
    }

    const OPTIONS: SearchOptions = SearchOptions {
        limit: 20,
        offset: 0,
    };

    #[tokio::test]
    async fn each_request_is_a_span_without_its_payload() {
        let recorder = Recorder::install();
        let engine = engine(StatusCode::OK, "{}").await;

        recorder
            .in_request(async {
                engine.search("planted".to_owned(), OPTIONS).await?;
                engine.upsert(Vec::new()).await?;
                engine.delete(vec!["planted".to_owned()]).await
            })
            .await
            .expect("requests");

        let spans = recorder.client_spans();
        let names: Vec<_> = spans.iter().map(|span| span.name.as_ref()).collect();
        assert_eq!(
            names,
            [
                "search documents",
                "add_documents documents",
                "delete_documents documents",
            ]
        );
        for (key, value) in [
            ("db.system.name", "meilisearch"),
            ("db.operation.name", "add_documents"),
            ("db.collection.name", "documents"),
            ("http.request.method", "POST"),
            ("db.response.status_code", "200"),
            ("server.address", "127.0.0.1"),
        ] {
            assert_eq!(attribute(&spans[1], key).as_deref(), Some(value), "{key}");
        }
        assert_eq!(
            attribute(&spans[1], "url.full"),
            Some(format!("{}/indexes/documents/documents", engine.base_url))
        );
        assert!(!format!("{spans:?}").contains("planted"));
    }

    #[tokio::test]
    async fn only_a_missing_index_is_an_expected_404() {
        let recorder = Recorder::install();

        for (status, body, error_type) in [
            (StatusCode::NOT_FOUND, r#"{"code":"index_not_found"}"#, None),
            (StatusCode::NOT_FOUND, "no such page", Some("404")),
            (
                StatusCode::FORBIDDEN,
                r#"{"code":"invalid_api_key"}"#,
                Some("403"),
            ),
        ] {
            let engine = engine(status, body).await;
            // Only the span is of interest here.
            let _ = recorder
                .in_request(engine.search("term".to_owned(), OPTIONS))
                .await;

            let span = recorder.client_spans().pop().expect("a span");
            assert_eq!(attribute(&span, "error.type").as_deref(), error_type);
            let status = error_type.map_or(Status::Unset, |_| Status::error(""));
            assert_eq!(span.status, status);
        }
    }
}
