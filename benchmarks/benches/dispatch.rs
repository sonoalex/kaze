//! In-process benchmarks: framework overhead only (routing, extractors, middleware,
//! serialization), with no sockets and no OS noise. Run with `cargo bench`.
//!
//! Each iteration builds the request, dispatches it and reads the whole response body,
//! the same way for Kaze (`CompiledApp::handle`) and axum (`Router::oneshot`).

use bytes::Bytes;
use criterion::{criterion_group, criterion_main, Criterion};
use http::{Method, Request};
use http_body_util::BodyExt;
use kaze_benchmarks::apps::{axum_app, kaze_app};
use kaze_benchmarks::ECHO_BODY;
use std::time::Duration;
use tower::ServiceExt;

struct Case {
    name: &'static str,
    method: Method,
    path: &'static str,
    body: &'static str,
}

fn cases() -> [Case; 5] {
    [
        Case { name: "plaintext", method: Method::GET, path: "/plaintext", body: "" },
        Case { name: "json", method: Method::GET, path: "/json", body: "" },
        Case { name: "path_param", method: Method::GET, path: "/users/42", body: "" },
        Case { name: "json_echo", method: Method::POST, path: "/echo", body: ECHO_BODY },
        Case { name: "5_middlewares", method: Method::GET, path: "/mw/hello", body: "" },
    ]
}

fn request<B>(case: &Case, body: B) -> Request<B> {
    Request::builder()
        .method(case.method.clone())
        .uri(case.path)
        .header("content-type", "application/json")
        .body(body)
        .unwrap()
}

fn dispatch(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let kaze = kaze_app::app().compile();
    let axum = axum_app::app();

    for case in cases() {
        let mut group = c.benchmark_group(case.name);
        group.measurement_time(Duration::from_secs(4));

        group.bench_function("kaze", |b| {
            let (kaze, case) = (&kaze, &case);
            b.to_async(&rt).iter(|| async move {
                let res = kaze.handle(request(case, Bytes::from_static(case.body.as_bytes()))).await;
                assert!(res.status().is_success());
                res.into_body().collect().await.unwrap().to_bytes()
            })
        });

        group.bench_function("axum", |b| {
            let (axum, case) = (&axum, &case);
            b.to_async(&rt).iter(|| async move {
                let res = axum
                    .clone()
                    .oneshot(request(case, axum::body::Body::from(case.body)))
                    .await
                    .unwrap();
                assert!(res.status().is_success());
                res.into_body().collect().await.unwrap().to_bytes()
            })
        });

        group.finish();
    }
}

criterion_group!(benches, dispatch);
criterion_main!(benches);
