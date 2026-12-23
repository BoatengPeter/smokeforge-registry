use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Breaker, Decision, Memory, Network, Policy, Store, StoreError, client_ip};
use crate::{
    budget::{self, BodyCap},
    config::{Config, list},
    error::AppError,
    metrics::Metrics,
};

/// Returns the authenticated caller of a request. The limiter calls it itself
/// because it runs before any route checks the token.
pub type IdentityResolver = Arc<dyn Fn(&HeaderMap) -> Option<String> + Send + Sync>;

/// Applies the named policies to requests.
pub struct Limiter {
    store: Breaker,
    identity: Option<IdentityResolver>,
    trusted_proxies: Vec<Network>,
    anonymous: Policy,
    user: Policy,
    write: Policy,
    login: Policy,
    login_routes: Vec<String>,
    exempt: Vec<String>,
    body_timeout: Duration,
    proxy_warned: AtomicBool,
    metrics: Metrics,
}

impl Limiter {
    /// Builds the limiter. Without a shared `store`, limits are per process.
    pub fn new(
        config: &Config,
        store: Option<Arc<dyn Store>>,
        identity: Option<IdentityResolver>,
        login_routes: Vec<String>,
        metrics: Metrics,
    ) -> Result<Self, String> {
        let policy = |name, per_second, burst| Policy {
            name,
            per_second,
            burst,
        };
        let mut exempt = list(&config.rate_limit_exempt_routes);
        exempt.extend(["/healthz".to_owned(), "/readyz".to_owned()]);

        Ok(Self {
            store: Breaker::new(store.unwrap_or_else(|| Arc::new(Memory::default()))),
            identity,
            trusted_proxies: config.trusted_networks()?,
            anonymous: policy(
                "anonymous",
                config.rate_limit_per_second,
                config.rate_limit_burst,
            ),
            user: policy(
                "user",
                config.rate_limit_user_per_second,
                config.rate_limit_user_burst,
            ),
            write: policy(
                "write",
                config.rate_limit_write_per_second,
                config.rate_limit_write_burst,
            ),
            login: policy(
                "login",
                config.rate_limit_login_per_second,
                config.rate_limit_login_burst,
            ),
            login_routes,
            exempt,
            body_timeout: Duration::from_secs(config.request_timeout_seconds),
            proxy_warned: AtomicBool::new(false),
            metrics,
        })
    }

    /// Reports, once, that requests come through a proxy the API does not trust:
    /// every anonymous client then shares the proxy's limit.
    fn warn_unconfigured_proxy(&self, headers: &HeaderMap) {
        if self.trusted_proxies.is_empty()
            && headers.contains_key("x-forwarded-for")
            && !self.proxy_warned.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                "requests arrive through a proxy but TRUSTED_PROXIES is not set; \
                 anonymous clients share one rate limit (see docs/DEPLOYMENT.md)"
            );
        }
    }

    fn caller(&self, request: &Request, address: &str) -> (&Policy, String) {
        match self
            .identity
            .as_ref()
            .and_then(|identity| identity(request.headers()))
        {
            Some(user) => (&self.user, format!("user:{user}")),
            None => (&self.anonymous, address.to_owned()),
        }
    }
}

/// Middleware that answers 429 when a policy is exhausted and lets requests
/// through when the store fails. A shared store that has not been reachable yet
/// decides with in-process limits.
pub async fn limit(
    State(limiter): State<Arc<Limiter>>,
    mut request: Request,
    next: Next,
) -> Response {
    limiter.warn_unconfigured_proxy(request.headers());

    let route = budget::route(&request);
    if limiter.exempt.contains(&route) {
        return next.run(request).await;
    }

    let address = client_ip(&request, &limiter.trusted_proxies)
        .map_or_else(|| "ip:unknown".to_owned(), |ip| format!("ip:{ip}"));
    let (policy, key) = limiter.caller(&request, &address);
    let mut checks = vec![(policy, key.clone())];

    if limiter.login_routes.contains(&route) {
        // The limiter runs outside the deadline so a 504 keeps its rate headers;
        // a slowly sent body is therefore bounded here.
        let read = tokio::time::timeout(limiter.body_timeout, account_key(request)).await;
        let (restored, account) = match read.unwrap_or_else(|_| Err(AppError::request_timeout())) {
            Ok(result) => result,
            Err(error) => return error.into_response(),
        };
        request = restored;
        checks.push((&limiter.login, format!("{address}:{route}:{account}")));
    } else if ![Method::GET, Method::HEAD, Method::OPTIONS].contains(request.method()) {
        checks.push((&limiter.write, key));
    }

    let mut tightest: Option<Decision> = None;

    for (policy, key) in checks {
        if !policy.enabled() {
            continue;
        }

        let decision = match limiter
            .store
            .take(&format!("{}:{key}", policy.name), policy)
            .await
        {
            Ok(decision) => decision,
            // The store says once in the log that it is not reachable.
            Err(StoreError::Fallback(decision)) => {
                limiter.metrics.count_rate_limit_store_error(policy.name);
                decision
            }
            Err(error) => {
                limiter.metrics.count_rate_limit_store_error(policy.name);
                // The failures that opened the breaker are already logged.
                if !matches!(error, StoreError::Unavailable) {
                    tracing::warn!(%error, policy = policy.name, "rate limit store failed; request allowed");
                }
                continue;
            }
        };

        limiter.metrics.count_rate_limit(
            policy.name,
            if decision.allowed {
                "allowed"
            } else {
                "limited"
            },
        );

        if !decision.allowed {
            let retry_after = seconds(decision.retry_after.max(Duration::from_secs(1)));
            let mut response = AppError::rate_limited(retry_after).into_response();
            write_headers(response.headers_mut(), &decision);

            return response;
        }

        if tightest.is_none_or(|current| decision.remaining < current.remaining) {
            tightest = Some(decision);
        }
    }

    let mut response = next.run(request).await;
    if let Some(decision) = tightest {
        write_headers(response.headers_mut(), &decision);
    }

    response
}

#[derive(Deserialize)]
struct Account {
    #[serde(default)]
    email: String,
}

/// Hashes the account named in a login body and restores the body.
async fn account_key(request: Request) -> Result<(Request, String), AppError> {
    let cap = request
        .extensions()
        .get::<BodyCap>()
        .map_or(64 * 1024, |cap| cap.0);
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, cap).await.map_err(|error| {
        let too_large = std::error::Error::source(&error)
            .is_some_and(|source| source.is::<http_body_util::LengthLimitError>());

        if too_large {
            AppError::request_too_large()
        } else {
            AppError::invalid_request("The request body could not be read.")
        }
    })?;
    let key = serde_json::from_slice::<Account>(&bytes)
        .map(|account| {
            Sha256::digest(account.email.trim().to_lowercase())
                .iter()
                .take(8)
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .unwrap_or_default();

    Ok((Request::from_parts(parts, Body::from(bytes)), key))
}

fn write_headers(headers: &mut HeaderMap, decision: &Decision) {
    for (name, value) in [
        ("ratelimit-limit", u64::from(decision.limit)),
        ("ratelimit-remaining", u64::from(decision.remaining)),
        ("ratelimit-reset", seconds(decision.reset_after)),
    ] {
        headers.insert(HeaderName::from_static(name), HeaderValue::from(value));
    }
}

fn seconds(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() > 0)
}
