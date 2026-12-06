use super::domain::{UnitOfWorkFactory, User, UserError};
use std::sync::Arc;

pub struct UserService {
    uow_factory: Arc<dyn UnitOfWorkFactory>,
}

impl UserService {
    pub fn new(uow_factory: Arc<dyn UnitOfWorkFactory>) -> Self {
        Self { uow_factory }
    }

    pub async fn get_user(&self, id: i64) -> Result<User, UserError> {
        let mut uow = self.uow_factory.begin().await?;
        uow.users()
            .find_by_id(id)
            .await?
            .ok_or(UserError::NotFound(id))
    }

    pub async fn create_user(&self, user: User) -> Result<User, UserError> {
        if user.name.trim().is_empty() {
            return Err(UserError::InvalidName);
        }

        let mut uow = self.uow_factory.begin().await?;
        uow.users().insert(&user).await?;
        uow.audit()
            .record(&format!("USER_CREATED:{}", user.id))
            .await?;
        uow.commit().await?;

        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::users::domain::{AuditRepository, UnitOfWork, UserRepository};
    use async_trait::async_trait;
    use std::sync::Mutex;

    struct MockState {
        users: Vec<User>,
        audits: Vec<String>,
        committed: bool,
    }

    struct MockUowFactory {
        state: Arc<Mutex<MockState>>,
    }

    struct MockUow {
        state: Arc<Mutex<MockState>>,
    }

    #[async_trait]
    impl UserRepository for MockUow {
        async fn find_by_id(&mut self, id: i64) -> Result<Option<User>, UserError> {
            Ok(self
                .state
                .lock()
                .unwrap()
                .users
                .iter()
                .find(|u| u.id == id)
                .cloned())
        }

        async fn insert(&mut self, user: &User) -> Result<(), UserError> {
            let mut state = self.state.lock().unwrap();
            if state.users.iter().any(|u| u.id == user.id) {
                return Err(UserError::AlreadyExists(user.id));
            }
            state.users.push(user.clone());
            Ok(())
        }
    }

    #[async_trait]
    impl AuditRepository for MockUow {
        async fn record(&mut self, action: &str) -> Result<(), UserError> {
            self.state.lock().unwrap().audits.push(action.to_string());
            Ok(())
        }
    }

    #[async_trait]
    impl UnitOfWork for MockUow {
        fn users(&mut self) -> &mut dyn UserRepository {
            self
        }

        fn audit(&mut self) -> &mut dyn AuditRepository {
            self
        }

        async fn commit(self: Box<Self>) -> Result<(), UserError> {
            self.state.lock().unwrap().committed = true;
            Ok(())
        }
    }

    #[async_trait]
    impl UnitOfWorkFactory for MockUowFactory {
        async fn begin(&self) -> Result<Box<dyn UnitOfWork>, UserError> {
            Ok(Box::new(MockUow {
                state: Arc::clone(&self.state),
            }))
        }
    }

    #[tokio::test]
    async fn create_user_rejects_empty_name_without_touching_db() {
        let state = Arc::new(Mutex::new(MockState {
            users: vec![],
            audits: vec![],
            committed: false,
        }));
        let service = UserService::new(Arc::new(MockUowFactory {
            state: Arc::clone(&state),
        }));

        let res = service
            .create_user(User {
                id: 1,
                name: "   ".into(),
            })
            .await;

        assert!(matches!(res, Err(UserError::InvalidName)));
        assert!(!state.lock().unwrap().committed);
    }

    #[tokio::test]
    async fn create_user_saves_user_and_audit_atomically() {
        let state = Arc::new(Mutex::new(MockState {
            users: vec![],
            audits: vec![],
            committed: false,
        }));
        let service = UserService::new(Arc::new(MockUowFactory {
            state: Arc::clone(&state),
        }));

        let user = service
            .create_user(User {
                id: 42,
                name: "Ada".into(),
            })
            .await
            .unwrap();

        assert_eq!(user.name, "Ada");
        let guard = state.lock().unwrap();
        assert!(guard.committed);
        assert_eq!(guard.users.len(), 1);
        assert_eq!(guard.audits, vec!["USER_CREATED:42"]);
    }

    #[tokio::test]
    async fn create_user_rejects_duplicate_id_without_committing() {
        let state = Arc::new(Mutex::new(MockState {
            users: vec![User {
                id: 7,
                name: "Ada".into(),
            }],
            audits: vec![],
            committed: false,
        }));
        let service = UserService::new(Arc::new(MockUowFactory {
            state: Arc::clone(&state),
        }));

        let res = service
            .create_user(User {
                id: 7,
                name: "Grace".into(),
            })
            .await;

        assert!(matches!(res, Err(UserError::AlreadyExists(7))));
        let guard = state.lock().unwrap();
        assert!(!guard.committed);
        assert_eq!(guard.users[0].name, "Ada");
        assert!(guard.audits.is_empty());
    }
}
