//! Payloads shared by the Kaze and axum benchmark servers, so both do identical work.

pub mod apps {
    pub mod axum_app;
    pub mod kaze_app;
}

use serde::{Deserialize, Serialize};

pub const HELLO: &str = "Hello, World!";

/// Body sent to `POST /echo` (about 100 bytes of JSON).
pub const ECHO_BODY: &str =
    r#"{"name":"kaze","tags":["fast","small","safe"],"count":42,"nested":{"ok":true,"ratio":0.5}}"#;

#[derive(Serialize)]
pub struct Message {
    pub message: &'static str,
}

#[derive(Serialize)]
pub struct User {
    pub id: u64,
    pub name: &'static str,
}

#[derive(Serialize, Deserialize)]
pub struct Payload {
    pub name: String,
    pub tags: Vec<String>,
    pub count: u64,
    pub nested: Nested,
}

#[derive(Serialize, Deserialize)]
pub struct Nested {
    pub ok: bool,
    pub ratio: f64,
}

pub fn port() -> u16 {
    std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3000)
}
