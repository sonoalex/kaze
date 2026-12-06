use kaze_benchmarks::{apps::kaze_app, port};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    kaze_app::app().serve(([0, 0, 0, 0], port())).await
}
