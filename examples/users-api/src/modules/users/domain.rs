use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub name: String,
}

#[derive(Debug)]
pub enum UserError {
    NotFound(i64),
    AlreadyExists(i64),
    InvalidName,
    Database(String),
}

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn find_by_id(&mut self, id: i64) -> Result<Option<User>, UserError>;
    /// Inserts a new user. Returns `AlreadyExists` if the id is already taken.
    async fn insert(&mut self, user: &User) -> Result<(), UserError>;
}

#[async_trait]
pub trait AuditRepository: Send + Sync {
    async fn record(&mut self, action: &str) -> Result<(), UserError>;
}

#[async_trait]
pub trait UnitOfWork: Send {
    fn users(&mut self) -> &mut dyn UserRepository;
    fn audit(&mut self) -> &mut dyn AuditRepository;
    async fn commit(self: Box<Self>) -> Result<(), UserError>;
}

#[async_trait]
pub trait UnitOfWorkFactory: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn UnitOfWork>, UserError>;
}
