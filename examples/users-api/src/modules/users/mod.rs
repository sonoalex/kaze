pub mod application;
pub mod domain;
pub mod infrastructure;

use application::UserService;
use domain::UnitOfWorkFactory;
use infrastructure::{create_user_handler, get_user_handler, PgUnitOfWorkFactory};
use kaze::{App, Module};
use sqlx::PgPool;
use std::sync::Arc;

pub struct UsersModule {
    pool: PgPool,
}

impl UsersModule {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl Module for UsersModule {
    fn prefix(&self) -> &str {
        "/api/v1/users"
    }

    fn configure(&self, app: &mut App) {
        let uow_factory: Arc<dyn UnitOfWorkFactory> =
            Arc::new(PgUnitOfWorkFactory::new(self.pool.clone()));
        let service = UserService::new(Arc::clone(&uow_factory));

        app.provide_arc(uow_factory)
            .provide(service)
            .get("/:id", get_user_handler)
            .post("/", create_user_handler);
    }
}
