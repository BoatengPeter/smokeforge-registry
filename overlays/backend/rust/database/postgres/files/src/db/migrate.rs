use std::time::Duration;

use sqlx::{
    Connection, PgConnection,
    migrate::{MigrateError, Migrator},
};
use thiserror::Error;

const LOCK_KEY: i64 = 0x736d_6f6b_6501;
const LOCK_WAIT: Duration = Duration::from_secs(600);
const LOCK_POLL: Duration = Duration::from_millis(500);

/// Migration failure.
#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("migration connection: {0}")]
    Connection(#[from] sqlx::Error),
    #[error("apply migrations: {0}")]
    Apply(#[from] MigrateError),
    #[error("timed out waiting for another instance to finish migrating")]
    LockTimeout,
}

/// Applies pending migrations, one instance at a time.
///
/// It polls `pg_try_advisory_lock` instead of using SQLx's blocking lock. A
/// blocked waiter holds a transaction open, and `CREATE INDEX CONCURRENTLY`
/// waits for every open transaction: a deadlock PostgreSQL cannot see.
pub async fn migrate(database_url: &str, mut migrator: Migrator) -> Result<(), MigrationError> {
    let mut lock = PgConnection::connect(database_url).await?;

    tokio::time::timeout(LOCK_WAIT, acquire(&mut lock))
        .await
        .map_err(|_| MigrationError::LockTimeout)??;

    migrator.set_locking(false);

    let mut connection = PgConnection::connect(database_url).await?;
    // `run` is not `Send` for a plain connection, so callers could not spawn this.
    migrator.run_direct(None, &mut connection, false).await?;
    connection.close().await?;

    // Closing the session releases the lock, as does a crash.
    lock.close().await?;

    Ok(())
}

async fn acquire(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    loop {
        let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(LOCK_KEY)
            .fetch_one(&mut *connection)
            .await?;

        if acquired {
            return Ok(());
        }

        tokio::time::sleep(LOCK_POLL).await;
    }
}
