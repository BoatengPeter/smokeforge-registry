-- The login of the postgres-exporter service: pg_monitor may read PostgreSQL's
-- statistics and settings, and no application table. PostgreSQL's image runs this
-- file when it creates a new database cluster. It is safe to run again, which sets the
-- password: see "The exporter's database role" in
-- docs/runbooks/postgres-backup-and-restore.md.
\set ON_ERROR_STOP on
\getenv password POSTGRES_EXPORTER_PASSWORD

SELECT 'CREATE ROLE postgres_exporter'
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'postgres_exporter')
\gexec

ALTER ROLE postgres_exporter
  LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS
  PASSWORD :'password';
GRANT pg_monitor TO postgres_exporter;
