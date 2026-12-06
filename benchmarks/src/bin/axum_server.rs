use kaze_benchmarks::{apps::axum_app, port};

#[tokio::main]
async fn main() {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port())).await.unwrap();
    axum::serve(listener, axum_app::app()).await.unwrap();
}
