use super::application::UserService;
use super::domain::{
    AuditRepository, UnitOfWork, UnitOfWorkFactory, User, UserError, UserRepository,
};
use async_trait::async_trait;
use http::StatusCode;
use kaze::{json_response, Ctx, Inject, IntoResponse, Json, Path, Response};
use sqlx::{PgPool, Postgres, Row, Transaction};

// --- PostgreSQL Unit of Work ---

pub struct PgUnitOfWorkFactory {
    pool: PgPool,
}

impl PgUnitOfWorkFactory {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UnitOfWorkFactory for PgUnitOfWorkFactory {
    async fn begin(&self) -> Result<Box<dyn UnitOfWork>, UserError> {
        let tx = self
            .pool
            .begin()
            .await
            .map_err(|e| UserError::Database(e.to_string()))?;
        Ok(Box::new(PgUnitOfWork { tx }))
    }
}

pub struct PgUnitOfWork {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl UserRepository for PgUnitOfWork {
    async fn find_by_id(&mut self, id: i64) -> Result<Option<User>, UserError> {
        let row = sqlx::query("SELECT id, name FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(|e| UserError::Database(e.to_string()))?;

        Ok(row.map(|r| User {
            id: r.get("id"),
            name: r.get("name"),
        }))
    }

    async fn insert(&mut self, user: &User) -> Result<(), UserError> {
        let result = sqlx::query(
            "INSERT INTO users (id, name) VALUES ($1, $2)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(user.id)
        .bind(&user.name)
        .execute(&mut *self.tx)
        .await
        .map_err(|e| UserError::Database(e.to_string()))?;

        if result.rows_affected() == 0 {
            return Err(UserError::AlreadyExists(user.id));
        }
        Ok(())
    }
}

#[async_trait]
impl AuditRepository for PgUnitOfWork {
    async fn record(&mut self, action: &str) -> Result<(), UserError> {
        sqlx::query("INSERT INTO audit_logs (action) VALUES ($1)")
            .bind(action)
            .execute(&mut *self.tx)
            .await
            .map_err(|e| UserError::Database(e.to_string()))?;

        Ok(())
    }
}

#[async_trait]
impl UnitOfWork for PgUnitOfWork {
    fn users(&mut self) -> &mut dyn UserRepository {
        self
    }

    fn audit(&mut self) -> &mut dyn AuditRepository {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), UserError> {
        self.tx
            .commit()
            .await
            .map_err(|e| UserError::Database(e.to_string()))
    }
}

// --- Mapping errors to HTTP ---

impl IntoResponse for UserError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            UserError::NotFound(id) => (StatusCode::NOT_FOUND, format!("User {id} not found")),
            UserError::AlreadyExists(id) => {
                (StatusCode::CONFLICT, format!("User {id} already exists"))
            }
            UserError::InvalidName => (StatusCode::BAD_REQUEST, "Name must not be empty".into()),
            UserError::Database(err) => {
                tracing::error!(error = %err, "database error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal database error".into(),
                )
            }
        };

        json_response(status, &serde_json::json!({ "error": msg }))
    }
}

// --- Controllers ---

pub async fn get_user_handler(
    ctx: Ctx,
    Path(id): Path<i64>,
    Inject(service): Inject<UserService>,
) -> Result<Response, UserError> {
    let user = service.get_user(id).await?;
    Ok(ctx.json(&user))
}

pub async fn create_user_handler(
    ctx: Ctx,
    Inject(service): Inject<UserService>,
    Json(payload): Json<User>,
) -> Result<Response, UserError> {
    let created = service.create_user(payload).await?;
    Ok(ctx.status_json(StatusCode::CREATED, &created))
}
