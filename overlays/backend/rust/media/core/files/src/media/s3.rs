use hmac::{Hmac, KeyInit, Mac};
use opentelemetry::KeyValue;
use reqwest::{
    Client, Method, StatusCode, Url,
    header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap},
};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, macros::format_description};
use tracing::Instrument;

use crate::{
    config::Config,
    error::AppError,
    telemetry::{TracedCall, error_type, server_attributes},
};

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const UNSIGNED: &str = "UNSIGNED-PAYLOAD";

pub struct S3 {
    internal: Url,
    public: Url,
    bucket: String,
    region: String,
    access: String,
    secret: String,
    client: Client,
}

impl S3 {
    pub fn new(config: &Config) -> Result<Self, AppError> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(config.media_timeout_seconds))
            .build()
            .map_err(|_| AppError::internal("could not create media HTTP client"))?;

        Ok(Self {
            internal: Url::parse(&config.media_s3_endpoint)
                .map_err(|_| AppError::internal("MEDIA_S3_ENDPOINT is invalid"))?,
            public: Url::parse(&config.media_s3_public_endpoint)
                .map_err(|_| AppError::internal("MEDIA_S3_PUBLIC_ENDPOINT is invalid"))?,
            bucket: config.media_s3_bucket.clone(),
            region: config.media_s3_region.clone(),
            access: config.media_s3_access_key.clone(),
            secret: config.media_s3_secret_key.clone(),
            client,
        })
    }

    pub fn presign_put(&self, key: &str, ttl: u64) -> Result<String, AppError> {
        self.presign(Method::PUT, key, ttl, &self.public)
    }

    pub fn presign_get(&self, key: &str, ttl: u64) -> Result<String, AppError> {
        self.presign(Method::GET, key, ttl, &self.public)
    }

    pub async fn head(&self, key: &str) -> Result<(i64, String), AppError> {
        let request = self.signed_request(Method::HEAD, key)?;
        let (status, headers) = self
            .call("HeadObject", request)
            .await
            .map_err(|_| AppError::internal("could not inspect media object"))?;

        if status == StatusCode::NOT_FOUND {
            return Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "upload_incomplete",
                "Upload incomplete",
                "The uploaded object does not exist.",
            ));
        }

        if !status.is_success() {
            return Err(AppError::internal("could not inspect media object"));
        }

        // The size of the object, not of this response, which has no body.
        let size = headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_owned();

        Ok((size, content_type))
    }

    pub async fn delete(&self, key: &str) -> Result<(), AppError> {
        let request = self.signed_request(Method::DELETE, key)?;
        let (status, _) = self
            .call("DeleteObject", request)
            .await
            .map_err(|_| AppError::internal("could not delete media object"))?;

        if !status.is_success() && status != StatusCode::NOT_FOUND {
            return Err(AppError::internal("could not delete media object"));
        }

        Ok(())
    }

    /// Sends a request in a client span named after the S3 operation. The object
    /// key is not recorded: it holds the owner's ID.
    async fn call(
        &self,
        operation: &'static str,
        request: reqwest::Request,
    ) -> Result<(StatusCode, HeaderMap), reqwest::Error> {
        let mut attributes = server_attributes(&self.internal);
        attributes.extend([
            KeyValue::new("rpc.system.name", "aws-api"),
            KeyValue::new("rpc.method", operation),
            KeyValue::new("aws.s3.bucket", self.bucket.clone()),
            KeyValue::new("cloud.region", self.region.clone()),
        ]);
        let call = TracedCall::client(&format!("S3.{operation}"), attributes);

        let exchange = async {
            let mut response = self.client.execute(request).await?;
            let status = response.status();
            let headers = std::mem::take(response.headers_mut());
            let failure = if status.is_success() {
                None
            } else {
                Some(error_code(status, &response.text().await?))
            };

            Ok((status, headers, failure))
        };

        match exchange.instrument(call.span().clone()).await {
            Ok((status, headers, failure)) => {
                match failure {
                    None => call.succeed(),
                    Some(code) => call.fail(code),
                }

                Ok((status, headers))
            }
            Err(error) => {
                call.fail(error_type(&error));

                Err(error)
            }
        }
    }

    fn signed_request(&self, method: Method, key: &str) -> Result<reqwest::Request, AppError> {
        let mut url = self.internal.clone();
        url.set_path(&format!("/{}/{}", self.bucket, key));
        let host = host_header(&url);
        let now = OffsetDateTime::now_utc();
        let amz_date = now
            .format(format_description!(
                "[year][month][day]T[hour][minute][second]Z"
            ))
            .map_err(|_| AppError::internal("could not format signing time"))?;
        let date = now
            .format(format_description!("[year][month][day]"))
            .map_err(|_| AppError::internal("could not format signing date"))?;
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let headers =
            format!("host:{host}\nx-amz-content-sha256:{UNSIGNED}\nx-amz-date:{amz_date}\n");
        let signed = "host;x-amz-content-sha256;x-amz-date";
        let canonical = format!(
            "{method}\n{}\n\n{headers}\n{signed}\n{UNSIGNED}",
            url.path()
        );
        let string = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            hex_sha256(&canonical)
        );
        let signature = self.sign(&date, &string)?;
        let authorization = format!(
            "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}",
            self.access
        );

        self.client
            .request(method, url)
            .header("authorization", authorization)
            .header("x-amz-content-sha256", UNSIGNED)
            .header("x-amz-date", amz_date)
            .build()
            .map_err(|_| AppError::internal("could not build media request"))
    }

    fn presign(&self, method: Method, key: &str, ttl: u64, base: &Url) -> Result<String, AppError> {
        let mut url = base.clone();
        url.set_path(&format!("/{}/{}", self.bucket, key));
        let host = host_header(&url);
        let now = OffsetDateTime::now_utc();
        let amz_date = now
            .format(format_description!(
                "[year][month][day]T[hour][minute][second]Z"
            ))
            .map_err(|_| AppError::internal("could not format signing time"))?;
        let date = now
            .format(format_description!("[year][month][day]"))
            .map_err(|_| AppError::internal("could not format signing date"))?;
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let credential = format!("{}/{scope}", self.access);
        let params = format!(
            "X-Amz-Algorithm={ALGORITHM}&X-Amz-Credential={}&X-Amz-Date={amz_date}&X-Amz-Expires={ttl}&X-Amz-SignedHeaders=host",
            percent(&credential)
        );
        let canonical = format!(
            "{method}\n{}\n{params}\nhost:{host}\n\nhost\n{UNSIGNED}",
            url.path()
        );
        let string = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            hex_sha256(&canonical)
        );
        let signature = self.sign(&date, &string)?;
        url.set_query(Some(&format!("{params}&X-Amz-Signature={signature}")));

        Ok(url.to_string())
    }

    fn sign(&self, date: &str, string: &str) -> Result<String, AppError> {
        let k_date = hmac(format!("AWS4{}", self.secret).as_bytes(), date.as_bytes())?;
        let k_region = hmac(&k_date, self.region.as_bytes())?;
        let k_service = hmac(&k_region, b"s3")?;
        let k_signing = hmac(&k_service, b"aws4_request")?;

        Ok(hex::encode(hmac(&k_signing, string.as_bytes())?))
    }
}

/// The code of an S3 error, such as `AccessDenied`. An answer without a body, as
/// to every `HeadObject`, has only a status: 404 becomes `NotFound`.
fn error_code(status: StatusCode, body: &str) -> String {
    let code = body
        .split_once("<Code>")
        .and_then(|(_, rest)| rest.split_once("</Code>"))
        .map(|(code, _)| code)
        .filter(|code| {
            (1..=64).contains(&code.len()) && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });

    match code {
        Some(code) => code.to_owned(),
        None => status
            .canonical_reason()
            .unwrap_or("UnknownError")
            .replace(' ', ""),
    }
}

/// The `Host` header that is sent, and so signed: with the port, unless it is
/// the scheme's default.
fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();

    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>, AppError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key)
        .map_err(|_| AppError::internal("media signing failed"))?;
    mac.update(data);

    Ok(mac.finalize().into_bytes().to_vec())
}

fn hex_sha256(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn percent(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::{
        Router,
        body::Body,
        http::{Request, Response},
        routing::any,
    };
    use opentelemetry::trace::Status;
    use tokio::net::TcpListener;

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    /// A storage server that gives every request the same answer.
    async fn storage(status: StatusCode, size: Option<u64>, body: &'static str) -> S3 {
        let answer = move |request: Request<Body>| async move {
            let port = request.headers()["host"].to_str().map(str::to_owned);
            assert!(port.expect("host").contains(':'));
            let mut response = Response::builder().status(status);
            if let Some(size) = size {
                response = response
                    .header(CONTENT_LENGTH, size)
                    .header(CONTENT_TYPE, "image/png");
            }
            response.body(Body::from(body)).expect("response")
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let endpoint = format!("http://{}", listener.local_addr().expect("address"));
        let router = Router::new().fallback(any(answer));
        tokio::spawn(async move { axum::serve(listener, router).await });

        client(&endpoint)
    }

    fn client(endpoint: &str) -> S3 {
        S3::new(&Config {
            media_s3_endpoint: endpoint.to_owned(),
            media_s3_public_endpoint: endpoint.to_owned(),
            media_s3_bucket: "media".to_owned(),
            media_s3_region: "eu-west-1".to_owned(),
            media_timeout_seconds: 1,
            ..Config::default()
        })
        .expect("client")
    }

    #[test]
    fn the_signed_host_is_the_one_that_is_sent() {
        for (url, host) in [
            ("http://localhost:9000/media", "localhost:9000"),
            ("https://s3.example.com/media", "s3.example.com"),
            ("https://s3.example.com:443/media", "s3.example.com"),
        ] {
            assert_eq!(host_header(&url.parse().expect("URL")), host);
        }
    }

    #[test]
    fn error_codes_come_from_the_body_or_the_status() {
        for (status, body, code) in [
            (404, "", "NotFound"),
            (
                403,
                "<Error><Code>AccessDenied</Code></Error>",
                "AccessDenied",
            ),
            (
                400,
                "<Error><Code>users/1 is bad</Code></Error>",
                "BadRequest",
            ),
            (599, "", "UnknownError"),
        ] {
            let status = StatusCode::from_u16(status).expect("status");
            assert_eq!(error_code(status, body), code);
        }
    }

    #[tokio::test]
    async fn head_reads_the_object_size_and_records_no_key() {
        let recorder = Recorder::install();
        let s3 = storage(StatusCode::OK, Some(12), "123456789012").await;

        let object = recorder.in_request(s3.head("users/planted/a.png")).await;

        assert_eq!(object.expect("object"), (12, "image/png".to_owned()));
        let span = recorder.only_client_span();
        assert_eq!(span.name, "S3.HeadObject");
        assert_eq!(span.status, Status::Unset);
        let port = s3.internal.port().map(|port| port.to_string());
        for (key, value) in [
            ("rpc.system.name", Some("aws-api")),
            ("rpc.method", Some("HeadObject")),
            ("aws.s3.bucket", Some("media")),
            ("cloud.region", Some("eu-west-1")),
            ("server.address", Some("127.0.0.1")),
            ("server.port", port.as_deref()),
        ] {
            assert_eq!(attribute(&span, key).as_deref(), value, "{key}");
        }
        assert!(!format!("{span:?}").contains("planted"));
    }

    #[tokio::test]
    async fn failures_carry_the_s3_error_code() {
        let recorder = Recorder::install();

        let missing = storage(StatusCode::NOT_FOUND, None, "").await;
        let head = recorder.in_request(missing.head("key")).await;
        assert!(head.is_err());
        let denied = storage(
            StatusCode::FORBIDDEN,
            None,
            "<Error><Code>AccessDenied</Code><Message>planted</Message></Error>",
        )
        .await;
        let delete = recorder.in_request(denied.delete("key")).await;
        assert!(delete.is_err());

        let spans = recorder.client_spans();
        let failures: Vec<_> = spans
            .iter()
            .map(|span| (span.name.as_ref(), attribute(span, "error.type")))
            .collect();
        assert_eq!(
            failures,
            [
                ("S3.HeadObject", Some("NotFound".to_owned())),
                ("S3.DeleteObject", Some("AccessDenied".to_owned())),
            ]
        );
        assert!(!format!("{spans:?}").contains("planted"));
    }

    #[tokio::test]
    async fn a_silent_server_is_a_timeout() {
        let recorder = Recorder::install();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let s3 = client(&format!(
            "http://{}",
            listener.local_addr().expect("address")
        ));

        let result = recorder
            .in_request(tokio::time::timeout(
                Duration::from_secs(5),
                s3.delete("key"),
            ))
            .await;

        assert!(result.expect("the client gives up first").is_err());
        assert_eq!(
            attribute(&recorder.only_client_span(), "error.type").as_deref(),
            Some("timeout")
        );
    }
}
