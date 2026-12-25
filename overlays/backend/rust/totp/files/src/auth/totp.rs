//! TOTP enrollment, recovery codes, and second-factor verification.

mod cipher;

use std::sync::Arc;

use async_trait::async_trait;
use axum::{
    Extension, Json, Router,
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use utoipa::OpenApi;
use uuid::Uuid;

use self::cipher::SecretCipher;
use super::{AuthService, CurrentUser, SecondFactor};
use crate::{
    config::Config,
    db::{Database, Pool, Transaction},
    error::AppError,
    json::ValidJson,
};

const DIGITS: u32 = 6;
const PERIOD: u64 = 30;
const RECOVERY_CODE_COUNT: usize = 10;
const RECOVERY_CODE_BYTES: usize = 5;
const ISSUER: &str = "smokeforge";

/// TOTP routes and persistence.
pub struct TotpService {
    pool: Pool,
    cipher: SecretCipher,
}

/// Encrypts the secrets that were stored before encryption existed, and returns how
/// many. The `migrate` program runs it after the SQL migrations, which cannot see
/// the key.
pub async fn migrate(config: &Config) -> Result<u64, AppError> {
    let database = Database::connect(config).await?;

    TotpService::new(database.pool().clone(), config)
        .encrypt_stored_secrets()
        .await
}

/// Builds the TOTP router.
pub fn router(totp: Arc<TotpService>, auth: Arc<AuthService>) -> Router {
    Router::new()
        .route("/api/v1/auth/totp/status", get(status))
        .route("/api/v1/auth/totp/setup", post(setup))
        .route("/api/v1/auth/totp/enable", post(enable))
        .route("/api/v1/auth/totp/disable", post(disable))
        .route("/api/v1/auth/totp/verify", post(verify))
        .layer(Extension(totp))
        .layer(Extension(auth))
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SetupResponse {
    pub secret: String,
    pub otpauth_url: String,
    pub digits: u32,
    pub period: u64,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EnableResponse {
    pub codes: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StatusResponse {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CodeRequest {
    pub code: String,
}

impl TotpService {
    /// Creates a TOTP service backed by the shared database pool.
    pub fn new(pool: impl Into<Pool>, config: &Config) -> Self {
        Self {
            pool: pool.into(),
            cipher: SecretCipher::new(&config.totp_encryption_key),
        }
    }

    /// Safe to repeat, and to run on several instances at once.
    async fn encrypt_stored_secrets(&self) -> Result<u64, AppError> {
        let failed = |_: sqlx::Error| AppError::internal("could not encrypt the TOTP secrets");
        let mut encrypted = 0;

        loop {
            let rows: Vec<(Uuid, String)> = sqlx::query_as(
                "SELECT user_id, secret
                 FROM user_totp
                 WHERE secret NOT LIKE 'enc:%'
                 ORDER BY user_id
                 LIMIT 500",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(failed)?;

            if rows.is_empty() {
                return Ok(encrypted);
            }

            for (user_id, secret) in rows {
                // A secret that changed in the meantime is left for the next round.
                encrypted += sqlx::query(
                    "UPDATE user_totp SET secret = $3 WHERE user_id = $1 AND secret = $2",
                )
                .bind(user_id)
                .bind(&secret)
                .bind(self.cipher.encrypt(user_id, &secret)?)
                .execute(&self.pool)
                .await
                .map_err(failed)?
                .rows_affected();
            }
        }
    }

    async fn status(&self, user_id: Uuid) -> Result<bool, AppError> {
        sqlx::query_scalar!("SELECT enabled FROM user_totp WHERE user_id = $1", user_id)
            .fetch_optional(&self.pool)
            .await
            .map(|value| value.unwrap_or(false))
            .map_err(|_| AppError::internal("could not load TOTP state"))
    }

    async fn setup(&self, user_id: Uuid, email: &str) -> Result<SetupResponse, AppError> {
        if self.status(user_id).await? {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "totp_enabled",
                "TOTP already enabled",
                "Disable TOTP before starting a new enrollment.",
            ));
        }

        let secret = generate_secret();
        let stored = self.cipher.encrypt(user_id, &secret)?;
        let otpauth_url = format!(
            "otpauth://totp/{ISSUER}:{email}?secret={secret}&issuer={ISSUER}&digits={DIGITS}&period={PERIOD}"
        );

        sqlx::query!(
            "INSERT INTO user_totp (user_id, secret, enabled)
             VALUES ($1, $2, false)
             ON CONFLICT (user_id) DO UPDATE SET secret = EXCLUDED.secret, enabled = false",
            user_id,
            &stored
        )
        .execute(&self.pool)
        .await
        .map_err(|_| AppError::internal("could not store TOTP secret"))?;

        Ok(SetupResponse {
            secret,
            otpauth_url,
            digits: DIGITS,
            period: PERIOD,
        })
    }

    async fn enable(&self, user_id: Uuid, code: &str) -> Result<Vec<String>, AppError> {
        let state = sqlx::query!(
            "SELECT secret, enabled FROM user_totp WHERE user_id = $1",
            user_id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| AppError::internal("could not load TOTP state"))?
        .map(|row| (row.secret, row.enabled));

        let (stored, enabled) = state.ok_or_else(|| {
            AppError::new(
                StatusCode::CONFLICT,
                "setup_required",
                "TOTP setup required",
                "Start TOTP setup before enabling it.",
            )
        })?;

        if enabled {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "totp_enabled",
                "TOTP already enabled",
                "TOTP is already enabled for this account.",
            ));
        }

        let secret = self.cipher.decrypt(user_id, &stored)?;
        if !verify_code(&secret, code, unix_time())? {
            return Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_code",
                "Invalid code",
                "The verification code is invalid.",
            ));
        }

        let codes = recovery_codes();
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| AppError::internal("could not start TOTP transaction"))?;

        set_enabled(&mut tx, user_id, true).await?;
        clear_recovery_codes(&mut tx, user_id).await?;
        store_recovery_codes(&mut tx, user_id, &codes).await?;

        tx.commit()
            .await
            .map_err(|_| AppError::internal("could not commit TOTP enrollment"))?;

        Ok(codes)
    }

    async fn disable(&self, user_id: Uuid, code: &str) -> Result<(), AppError> {
        if !self.status(user_id).await? {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "totp_not_enabled",
                "TOTP not enabled",
                "TOTP is not enabled for this account.",
            ));
        }

        self.verify(user_id, code).await?;

        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| AppError::internal("could not start TOTP transaction"))?;

        set_enabled(&mut tx, user_id, false).await?;
        clear_recovery_codes(&mut tx, user_id).await?;
        tx.commit()
            .await
            .map_err(|_| AppError::internal("could not disable TOTP"))?;

        Ok(())
    }

    async fn verify(&self, user_id: Uuid, code: &str) -> Result<(), AppError> {
        let stored = sqlx::query_scalar!(
            "SELECT secret FROM user_totp WHERE user_id = $1 AND enabled = true",
            user_id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| AppError::internal("could not load TOTP secret"))?;

        let stored = stored.ok_or_else(|| {
            AppError::new(
                StatusCode::CONFLICT,
                "totp_not_enabled",
                "TOTP not enabled",
                "TOTP is not enabled for this account.",
            )
        })?;

        if let Some(recovery_id) = consume_recovery_code(&self.pool, user_id, code).await? {
            tracing::info!(%recovery_id, %user_id, "consumed a TOTP recovery code");
            return Ok(());
        }

        // Only now: a recovery code must work without the key.
        let secret = self.cipher.decrypt(user_id, &stored)?;
        if !verify_code(&secret, code, unix_time())? {
            return Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_code",
                "Invalid code",
                "The verification code is invalid.",
            ));
        }

        Ok(())
    }
}

#[async_trait]
impl SecondFactor for TotpService {
    async fn required(&self, user_id: Uuid) -> Result<bool, AppError> {
        self.status(user_id).await
    }

    /// Records stay for an hour after the challenge expires, in case the clocks of
    /// the API and the database disagree. A concurrent request that removes the
    /// same records is not waited for.
    async fn consume_challenge(
        &self,
        id: Uuid,
        expires_at: OffsetDateTime,
    ) -> Result<bool, AppError> {
        sqlx::query!(
            "WITH expired AS (
                 DELETE FROM totp_used_challenges
                 WHERE id IN (
                     SELECT old.id
                     FROM totp_used_challenges AS old
                     WHERE old.expires_at < now() - interval '1 hour'
                     ORDER BY old.expires_at
                     LIMIT 100
                     FOR UPDATE SKIP LOCKED
                 )
             )
             INSERT INTO totp_used_challenges (id, expires_at)
             VALUES ($1, $2)
             ON CONFLICT (id) DO NOTHING",
            id,
            expires_at
        )
        .execute(&self.pool)
        .await
        .map(|result| result.rows_affected() == 1)
        .map_err(|_| AppError::internal("could not record the TOTP challenge"))
    }

    async fn verify(&self, user_id: Uuid, code: &str) -> Result<(), AppError> {
        self.verify(user_id, code).await
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/totp/status",
    responses(
        (status = 200, body = StatusResponse),
        (status = 401, body = crate::response::ProblemDetails)
    )
)]
async fn status(
    Extension(service): Extension<Arc<AuthService>>,
    Extension(totp): Extension<Arc<TotpService>>,
    headers: HeaderMap,
) -> Result<Json<StatusResponse>, AppError> {
    let user = service.current_user(bearer(&headers)?).await?;

    Ok(Json(StatusResponse {
        enabled: totp.status(user.id).await?,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/totp/setup",
    responses(
        (status = 200, body = SetupResponse),
        (status = 401, body = crate::response::ProblemDetails),
        (status = 409, body = crate::response::ProblemDetails)
    )
)]
async fn setup(
    Extension(service): Extension<Arc<AuthService>>,
    Extension(totp): Extension<Arc<TotpService>>,
    headers: HeaderMap,
) -> Result<Json<SetupResponse>, AppError> {
    let user = service.current_user(bearer(&headers)?).await?;

    Ok(Json(totp.setup(user.id, &user.email).await?))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/totp/enable",
    request_body = CodeRequest,
    responses(
        (status = 200, body = EnableResponse),
        (status = 401, body = crate::response::ProblemDetails),
        (status = 409, body = crate::response::ProblemDetails),
        (status = 422, body = crate::response::ProblemDetails)
    )
)]
async fn enable(
    CurrentUser(user): CurrentUser,
    Extension(totp): Extension<Arc<TotpService>>,
    ValidJson(input): ValidJson<CodeRequest>,
) -> Result<Json<EnableResponse>, AppError> {
    Ok(Json(EnableResponse {
        codes: totp.enable(user.id, &input.code).await?,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/totp/disable",
    request_body = CodeRequest,
    responses(
        (status = 204),
        (status = 401, body = crate::response::ProblemDetails),
        (status = 409, body = crate::response::ProblemDetails),
        (status = 422, body = crate::response::ProblemDetails)
    )
)]
async fn disable(
    CurrentUser(user): CurrentUser,
    Extension(totp): Extension<Arc<TotpService>>,
    ValidJson(input): ValidJson<CodeRequest>,
) -> Result<StatusCode, AppError> {
    totp.disable(user.id, &input.code).await?;

    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/totp/verify",
    request_body = CodeRequest,
    responses(
        (status = 204),
        (status = 401, body = crate::response::ProblemDetails),
        (status = 409, body = crate::response::ProblemDetails),
        (status = 422, body = crate::response::ProblemDetails)
    )
)]
async fn verify(
    CurrentUser(user): CurrentUser,
    Extension(totp): Extension<Arc<TotpService>>,
    ValidJson(input): ValidJson<CodeRequest>,
) -> Result<StatusCode, AppError> {
    totp.verify(user.id, &input.code).await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn set_enabled(tx: &mut Transaction, user_id: Uuid, enabled: bool) -> Result<(), AppError> {
    sqlx::query!(
        "UPDATE user_totp SET enabled = $2, updated_at = now() WHERE user_id = $1",
        user_id,
        enabled
    )
    .execute(&mut *tx)
    .await
    .map_err(|_| AppError::internal("could not update TOTP state"))?;

    Ok(())
}

async fn clear_recovery_codes(tx: &mut Transaction, user_id: Uuid) -> Result<(), AppError> {
    sqlx::query!(
        "DELETE FROM user_totp_recovery_codes WHERE user_id = $1",
        user_id
    )
    .execute(&mut *tx)
    .await
    .map_err(|_| AppError::internal("could not clear recovery codes"))?;

    Ok(())
}

async fn store_recovery_codes(
    tx: &mut Transaction,
    user_id: Uuid,
    codes: &[String],
) -> Result<(), AppError> {
    for code in codes {
        sqlx::query!(
            "INSERT INTO user_totp_recovery_codes (id, user_id, code_hash)
             VALUES ($1, $2, $3)",
            Uuid::new_v4(),
            user_id,
            hash_recovery_code(code)
        )
        .execute(&mut *tx)
        .await
        .map_err(|_| AppError::internal("could not store recovery code"))?;
    }

    Ok(())
}

async fn consume_recovery_code(
    pool: &Pool,
    user_id: Uuid,
    code: &str,
) -> Result<Option<Uuid>, AppError> {
    sqlx::query_scalar!(
        "UPDATE user_totp_recovery_codes
         SET used_at = now()
         WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL
         RETURNING id",
        user_id,
        hash_recovery_code(code)
    )
    .fetch_optional(pool)
    .await
    .map_err(|_| AppError::internal("could not consume recovery code"))
}

fn bearer(headers: &HeaderMap) -> Result<&str, AppError> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
        .ok_or_else(|| AppError::unauthorized("A valid access token is required."))
}

fn recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODE_COUNT)
        .map(|_| new_recovery_code())
        .collect()
}

fn new_recovery_code() -> String {
    let bytes = Uuid::new_v4();
    hex::encode(&bytes.as_bytes()[..RECOVERY_CODE_BYTES])
}

fn hash_recovery_code(code: &str) -> String {
    hex::encode(Sha256::digest(code.as_bytes()))
}

fn generate_secret() -> String {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let mut bytes = [0_u8; 20];
    bytes[..16].copy_from_slice(first.as_bytes());
    bytes[16..].copy_from_slice(&second.as_bytes()[..4]);

    base32_encode(&bytes)
}

fn verify_code(secret: &str, code: &str, now: u64) -> Result<bool, AppError> {
    if code.len() != DIGITS as usize || !code.chars().all(|value| value.is_ascii_digit()) {
        return Ok(false);
    }

    let counter = now / PERIOD;
    for offset in [-1_i64, 0, 1] {
        let step = counter.saturating_add_signed(offset);
        let expected = hotp(secret, step)?;

        if expected == code {
            return Ok(true);
        }
    }

    Ok(false)
}

fn hotp(secret: &str, counter: u64) -> Result<String, AppError> {
    let key =
        base32_decode(secret).ok_or_else(|| AppError::internal("stored TOTP secret is invalid"))?;
    let mut mac = Hmac::<Sha1>::new_from_slice(&key)
        .map_err(|_| AppError::internal("TOTP key is invalid"))?;
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let binary = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | digest[offset + 3] as u32;
    let value = binary % 10_u32.pow(DIGITS);

    Ok(format!("{value:0width$}", width = DIGITS as usize))
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn base32_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut output = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer = 0_u32;
    let mut bits = 0_u8;

    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;

        while bits >= 5 {
            bits -= 5;
            output.push(ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
        }
    }

    if bits > 0 {
        output.push(ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }

    output
}

fn base32_decode(value: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(value.len() * 5 / 8);
    let mut buffer = 0_u32;
    let mut bits = 0_u8;

    for character in value.bytes() {
        let digit = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a',
            b'2'..=b'7' => character - b'2' + 26,
            b'=' => break,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(digit);
        bits += 5;

        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xff) as u8);
        }
    }

    Some(output)
}

/// OpenAPI document for TOTP routes.
#[derive(OpenApi)]
#[openapi(
    paths(status, setup, enable, disable, verify),
    components(schemas(SetupResponse, EnableResponse, StatusResponse, CodeRequest))
)]
pub struct TotpApi;

/// Returns the TOTP OpenAPI document.
pub fn document() -> utoipa::openapi::OpenApi {
    TotpApi::openapi()
}

#[cfg(test)]
mod tests {
    use axum::response::IntoResponse;
    use sqlx::postgres::PgPoolOptions;
    use time::Duration;

    use super::*;
    use crate::auth::LoginOutcome;

    /// A migrated database, or `None` without `TEST_DATABASE_URL`.
    async fn database() -> Option<sqlx::PgPool> {
        let url = std::env::var("TEST_DATABASE_URL").ok()?;
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect(&url)
            .await
            .expect("database");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("migrations");

        Some(pool)
    }

    #[tokio::test]
    async fn a_challenge_cannot_be_replayed_after_any_checked_code() {
        let Some(pool) = database().await else {
            return;
        };
        let service = AuthService::new(pool.clone(), &Config::default());
        let totp = Arc::new(TotpService::new(pool.clone(), &Config::default()));
        service.set_second_factor(totp.clone());

        let email = format!("totp-{}@example.com", Uuid::new_v4());
        let password = "password-1234".to_owned();
        let user = service
            .register(email.clone(), password.clone())
            .await
            .expect("register");
        let secret = totp.setup(user.id, &email).await.expect("setup").secret;
        let right = || hotp(&secret, unix_time() / PERIOD).expect("code");
        totp.enable(user.id, &right()).await.expect("enable");

        // "ABCDEF" is neither a TOTP nor a recovery code.
        for (first, accepted) in [(right(), true), ("ABCDEF".to_owned(), false)] {
            let login = service.login(email.clone(), password.clone()).await;
            let Ok(LoginOutcome::Challenge { challenge, .. }) = login else {
                panic!("want a challenge");
            };

            let result = service.complete_mfa(challenge.clone(), first).await;
            assert_eq!(result.is_ok(), accepted);

            let replayed = service
                .complete_mfa(challenge, right())
                .await
                .expect_err("the challenge is used");
            assert_eq!(
                replayed.into_response().status(),
                StatusCode::UNAUTHORIZED,
                "accepted first: {accepted}"
            );
        }

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user.id)
            .execute(&pool)
            .await
            .expect("clean up");
    }

    #[tokio::test]
    async fn secrets_are_encrypted_and_older_ones_are_migrated() {
        let Some(pool) = database().await else {
            return;
        };
        let config = Config::default();
        let totp = TotpService::new(pool.clone(), &config);
        let email = format!("totp-{}@example.com", Uuid::new_v4());
        let user = AuthService::new(pool.clone(), &config)
            .register(email.clone(), "password-1234".to_owned())
            .await
            .expect("register");
        let stored = || async {
            sqlx::query_scalar::<_, String>("SELECT secret FROM user_totp WHERE user_id = $1")
                .bind(user.id)
                .fetch_one(&pool)
                .await
                .expect("stored secret")
        };

        let secret = totp.setup(user.id, &email).await.expect("setup").secret;
        assert!(stored().await.starts_with("enc:v1:"));

        // A secret stored before encryption existed works before and after it is migrated.
        sqlx::query("UPDATE user_totp SET secret = $2 WHERE user_id = $1")
            .bind(user.id)
            .bind(&secret)
            .execute(&pool)
            .await
            .expect("store a readable secret");
        let code = || hotp(&secret, unix_time() / PERIOD).expect("code");
        let recovery = totp.enable(user.id, &code()).await.expect("enable");
        assert!(totp.encrypt_stored_secrets().await.expect("migrate") >= 1);
        assert!(stored().await.starts_with("enc:v1:"));
        totp.verify(user.id, &code()).await.expect("verify");

        // Without the key only a recovery code gets the user in.
        let other = Config {
            totp_encryption_key: "another-key-another-key-another-key".to_owned(),
            ..config
        };
        let other = TotpService::new(pool.clone(), &other);
        assert!(other.verify(user.id, &code()).await.is_err());
        other
            .verify(user.id, &recovery[0])
            .await
            .expect("recovery code");

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user.id)
            .execute(&pool)
            .await
            .expect("clean up");
    }

    #[tokio::test]
    async fn one_of_many_concurrent_uses_wins_and_old_records_go() {
        let Some(pool) = database().await else {
            return;
        };
        let totp = TotpService::new(pool.clone(), &Config::default());
        let now = OffsetDateTime::now_utc();

        let id = Uuid::new_v4();
        let uses = (0..8).map(|_| totp.consume_challenge(id, now + Duration::minutes(5)));
        let won = futures_util::future::join_all(uses)
            .await
            .into_iter()
            .filter(|used| *used.as_ref().expect("record"))
            .count();
        assert_eq!(won, 1);

        let (expired, recent) = (Uuid::new_v4(), Uuid::new_v4());
        for (id, expires_at) in [
            (expired, now - Duration::hours(2)),
            (recent, now - Duration::minutes(1)),
            (Uuid::new_v4(), now),
        ] {
            assert!(
                totp.consume_challenge(id, expires_at)
                    .await
                    .expect("record")
            );
        }
        for (id, count) in [(expired, 0), (recent, 1)] {
            let found: i64 =
                sqlx::query_scalar("SELECT count(*) FROM totp_used_challenges WHERE id = $1")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .expect("count");
            assert_eq!(found, count);
        }
    }

    #[test]
    fn rfc_totp_vector() {
        assert_eq!(
            hotp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 1).unwrap(),
            "287082"
        );
        assert!(verify_code("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "287082", 59).unwrap());
    }

    #[test]
    fn generated_secret_is_base32() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 32);
        assert!(base32_decode(&secret).is_some());
    }

    #[test]
    fn recovery_codes_are_unique_and_hashed() {
        let codes = recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        assert_ne!(codes[0], codes[1]);
        assert_ne!(codes[0], hash_recovery_code(&codes[0]));
    }
}
