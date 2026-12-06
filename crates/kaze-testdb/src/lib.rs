//! Throwaway PostgreSQL databases (one per test) and fixtures for seeding them.

use futures_util::FutureExt;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use std::future::Future;
use std::panic::{resume_unwind, AssertUnwindSafe};
use std::str::FromStr;
use uuid::Uuid;

/// Environment variable holding the URL of a user that can create and drop databases.
pub const ADMIN_URL_ENV: &str = "TEST_DATABASE_ADMIN_URL";
const DEFAULT_ADMIN_URL: &str = "postgres://postgres:postgres@localhost:5432/postgres";

// ==========================================
// Fixture trait for per-test seed data
// ==========================================

#[async_trait::async_trait]
pub trait Fixture {
    type Output;
    async fn apply(self, pool: &PgPool) -> Self::Output;
}

// ==========================================
// Throwaway database per test
// ==========================================

pub struct TestDb {
    pub pool: PgPool,
    db_name: String,
    admin: PgConnectOptions,
}

impl TestDb {
    /// Creates an isolated temporary database and runs the migrations.
    pub async fn new(migrator: &Migrator) -> Self {
        let admin_url = std::env::var(ADMIN_URL_ENV).unwrap_or_else(|_| DEFAULT_ADMIN_URL.into());
        // Parse the full URL so query params such as `?sslmode=require` are kept.
        let admin = PgConnectOptions::from_str(&admin_url)
            .unwrap_or_else(|e| panic!("{ADMIN_URL_ENV} is not a valid PostgreSQL URL: {e}"));

        let db_name = format!("kaze_test_{}", Uuid::new_v4().simple());

        let mut conn = admin
            .connect()
            .await
            .expect("Could not connect to the test PostgreSQL server");

        sqlx::query(&format!(r#"CREATE DATABASE "{}""#, db_name))
            .execute(&mut conn)
            .await
            .expect("Failed to create the test database");

        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(admin.clone().database(&db_name))
            .await
            .expect("Failed to connect to the test database");

        migrator
            .run(&pool)
            .await
            .expect("Failed to run migrations on the test database");

        Self {
            pool,
            db_name,
            admin,
        }
    }

    /// Closes all connections and drops the temporary database.
    pub async fn cleanup(self) {
        self.pool.close().await;

        let mut conn = self
            .admin
            .connect()
            .await
            .expect("Could not connect to drop the test database");

        sqlx::query(&format!(
            r#"DROP DATABASE IF EXISTS "{}" WITH (FORCE)"#,
            self.db_name
        ))
        .execute(&mut conn)
        .await
        .expect("Failed to drop the test database");
    }

    /// Creates the temporary database, runs the test, and drops the database even if the test panics.
    pub async fn run<F, Fut>(migrator: &Migrator, test_fn: F)
    where
        F: FnOnce(PgPool) -> Fut,
        Fut: Future<Output = ()>,
    {
        let db = Self::new(migrator).await;
        let pool = db.pool.clone();

        let result = AssertUnwindSafe(test_fn(pool)).catch_unwind().await;

        db.cleanup().await;

        if let Err(panic_payload) = result {
            resume_unwind(panic_payload);
        }
    }
}
