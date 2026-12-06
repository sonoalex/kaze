use async_trait::async_trait;
use kaze_testdb::Fixture;
use sqlx::PgPool;
use std::sync::atomic::{AtomicI64, Ordering};
use users_api::modules::users::domain::User;

static NEXT_USER_ID: AtomicI64 = AtomicI64::new(1);

pub struct UserFixture {
    id: i64,
    name: String,
}

impl Default for UserFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl UserFixture {
    pub fn new() -> Self {
        let id = NEXT_USER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            id,
            name: format!("User {id}"),
        }
    }

    #[allow(dead_code)] // for tests that need a specific id
    pub fn with_id(mut self, id: i64) -> Self {
        self.id = id;
        self
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub async fn create(pool: &PgPool) -> User {
        Self::new().apply(pool).await
    }

    pub async fn create_many(pool: &PgPool, count: usize) -> Vec<User> {
        let mut users = Vec::with_capacity(count);
        for _ in 0..count {
            users.push(Self::create(pool).await);
        }
        users
    }
}

#[async_trait]
impl Fixture for UserFixture {
    type Output = User;

    async fn apply(self, pool: &PgPool) -> User {
        sqlx::query("INSERT INTO users (id, name) VALUES ($1, $2)")
            .bind(self.id)
            .bind(&self.name)
            .execute(pool)
            .await
            .expect("Failed to insert UserFixture");

        User {
            id: self.id,
            name: self.name,
        }
    }
}

pub struct AuditLogFixture {
    action: String,
}

impl AuditLogFixture {
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
        }
    }

    pub async fn create(pool: &PgPool, action: impl Into<String>) {
        Self::new(action).apply(pool).await;
    }
}

#[async_trait]
impl Fixture for AuditLogFixture {
    type Output = ();

    async fn apply(self, pool: &PgPool) {
        sqlx::query("INSERT INTO audit_logs (action) VALUES ($1)")
            .bind(&self.action)
            .execute(pool)
            .await
            .expect("Failed to insert AuditLogFixture");
    }
}
