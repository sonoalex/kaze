mod fixtures;

use fixtures::users::{AuditLogFixture, UserFixture};
use http::StatusCode;
use kaze::testing::TestClient;
use kaze::App;
use kaze_testdb::{Fixture, TestDb};
use users_api::modules::users::domain::User;
use users_api::modules::users::UsersModule;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[tokio::test]
async fn e2e_get_user_isolated_from_post_endpoint() {
    TestDb::run(&MIGRATOR, |pool| async move {
        let target = UserFixture::new().with_name("Ada").apply(&pool).await;
        let _others = UserFixture::create_many(&pool, 3).await;
        AuditLogFixture::create(&pool, format!("USER_CREATED:{}", target.id)).await;

        let mut app = App::new();
        app.import(UsersModule::new(pool.clone()));
        let client = TestClient::new(app);

        let res = client
            .get(&format!("/api/v1/users/{}", target.id))
            .send()
            .await;

        assert_eq!(res.status(), StatusCode::OK);
        let body: User = res.json().await;
        assert_eq!(body.id, target.id);
        assert_eq!(body.name, "Ada");
    })
    .await;
}

#[tokio::test]
async fn e2e_create_user_persists_user_and_audit_log() {
    TestDb::run(&MIGRATOR, |pool| async move {
        let mut app = App::new();
        app.import(UsersModule::new(pool.clone()));
        let client = TestClient::new(app);

        let payload = User {
            id: 999,
            name: "Grace".into(),
        };

        let res = client.post("/api/v1/users").json(&payload).send().await;
        assert_eq!(res.status(), StatusCode::CREATED);

        let (saved_name,): (String,) = sqlx::query_as("SELECT name FROM users WHERE id = $1")
            .bind(999_i64)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(saved_name, "Grace");

        let (audit_count,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM audit_logs WHERE action = 'USER_CREATED:999'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(audit_count, 1);
    })
    .await;
}

#[tokio::test]
async fn e2e_returns_404_when_user_not_found() {
    TestDb::run(&MIGRATOR, |pool| async move {
        let mut app = App::new();
        app.import(UsersModule::new(pool.clone()));
        let client = TestClient::new(app);

        let res = client.get("/api/v1/users/12345").send().await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
async fn e2e_create_user_with_existing_id_returns_409_and_does_not_overwrite() {
    TestDb::run(&MIGRATOR, |pool| async move {
        let existing = UserFixture::new().with_name("Ada").apply(&pool).await;

        let mut app = App::new();
        app.import(UsersModule::new(pool.clone()));
        let client = TestClient::new(app);

        let payload = User {
            id: existing.id,
            name: "Impostor".into(),
        };
        let res = client.post("/api/v1/users").json(&payload).send().await;
        assert_eq!(res.status(), StatusCode::CONFLICT);

        let (name,): (String,) = sqlx::query_as("SELECT name FROM users WHERE id = $1")
            .bind(existing.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(name, "Ada");

        let (audits,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM audit_logs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audits, 0);
    })
    .await;
}
