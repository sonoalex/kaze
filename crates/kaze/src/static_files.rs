//! Static file serving (like Hono's `serveStatic`), registered with `App::serve_static`.
//!
//! Security rules (each one has a test in `tests/responses.rs`):
//! - the root directory is canonicalized when the app is built, and a missing root panics;
//! - the request path is resolved after percent-decoding, and `..`, dotfiles (`.env`, `.git`)
//!   and backslashes are rejected;
//! - the final path is canonicalized again, so a symlink cannot escape the root;
//! - anything rejected returns a plain 404, so outsiders cannot probe which files exist.

use crate::body::Body;
use crate::context::{empty_response, plain_response, Ctx, Response};
use bytes::Bytes;
use http::{header, HeaderValue, StatusCode};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tokio::io::AsyncReadExt;

const CHUNK_SIZE: usize = 64 * 1024;

/// Canonical root directory. Panics at startup if it does not exist.
pub(crate) fn canonical_root(dir: &Path) -> PathBuf {
    let root = std::fs::canonicalize(dir).unwrap_or_else(|e| {
        panic!(
            "Kaze: serve_static directory `{}` is not usable: {e}",
            dir.display()
        )
    });
    assert!(
        root.is_dir(),
        "Kaze: serve_static path `{}` is not a directory",
        root.display()
    );
    root
}

/// Turns a decoded request path into a relative path, or `None` if it is not allowed.
fn sanitize(rel: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for segment in rel.split('/') {
        match segment {
            "" | "." => continue,
            ".." => return None,
            s if s.starts_with('.') || s.contains('\\') || s.contains('\0') => return None,
            s => out.push(s),
        }
    }
    Some(out)
}

pub(crate) async fn serve(root: &Path, rel: &str, ctx: &Ctx) -> Response {
    match resolve(root, rel).await {
        Some((path, meta)) => send_file(&path, &meta, ctx).await,
        None => plain_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

async fn resolve(root: &Path, rel: &str) -> Option<(PathBuf, std::fs::Metadata)> {
    let mut path = root.join(sanitize(rel)?);
    if tokio::fs::metadata(&path).await.ok()?.is_dir() {
        path.push("index.html");
    }
    // Follows symlinks, then checks the real location is still inside the root.
    let real = tokio::fs::canonicalize(&path).await.ok()?;
    if !real.starts_with(root) {
        return None;
    }
    let meta = tokio::fs::metadata(&real).await.ok()?;
    meta.is_file().then_some((real, meta))
}

async fn send_file(path: &Path, meta: &std::fs::Metadata, ctx: &Ctx) -> Response {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let etag = format!("W/\"{:x}-{:x}\"", meta.len(), modified);

    if ctx
        .header("if-none-match")
        .is_some_and(|v| etag_matches(v, &etag))
    {
        let mut res = empty_response(StatusCode::NOT_MODIFIED);
        set(&mut res, header::ETAG, &etag);
        return res;
    }

    let file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(_) => return plain_response(StatusCode::NOT_FOUND, "Not Found"),
    };

    let body = Body::from_stream(futures_util::stream::try_unfold(
        file,
        |mut file| async move {
            let mut buf = vec![0u8; CHUNK_SIZE];
            let n = file.read(&mut buf).await?;
            if n == 0 {
                return Ok::<_, std::io::Error>(None);
            }
            buf.truncate(n);
            Ok(Some((Bytes::from(buf), file)))
        },
    ));

    let mut res = Response::new(body);
    set(&mut res, header::CONTENT_TYPE, content_type(path));
    set(&mut res, header::CONTENT_LENGTH, &meta.len().to_string());
    set(&mut res, header::ETAG, &etag);
    set(&mut res, header::CACHE_CONTROL, "no-cache"); // always revalidate, served cheaply via 304
    set(&mut res, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    res
}

fn set(res: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, value);
    }
}

fn etag_matches(header_value: &str, etag: &str) -> bool {
    header_value
        .split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate == etag)
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_rejects_traversal_dotfiles_and_backslashes() {
        assert_eq!(sanitize("css/app.css"), Some(PathBuf::from("css/app.css")));
        assert_eq!(sanitize("./a//b/"), Some(PathBuf::from("a/b")));
        assert_eq!(sanitize(""), Some(PathBuf::new()));
        assert_eq!(sanitize("../etc/passwd"), None);
        assert_eq!(sanitize("a/../../b"), None);
        assert_eq!(sanitize(".env"), None);
        assert_eq!(sanitize("a/.git/config"), None);
        assert_eq!(sanitize("..\\windows"), None);
    }

    #[test]
    fn content_types() {
        assert_eq!(
            content_type(Path::new("a/INDEX.HTML")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            content_type(Path::new("app.js")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("blob")), "application/octet-stream");
    }

    #[test]
    fn etag_matching() {
        assert!(etag_matches("W/\"a-b\"", "W/\"a-b\""));
        assert!(etag_matches("\"x\", W/\"a-b\"", "W/\"a-b\""));
        assert!(etag_matches("*", "W/\"a-b\""));
        assert!(!etag_matches("W/\"other\"", "W/\"a-b\""));
    }
}
