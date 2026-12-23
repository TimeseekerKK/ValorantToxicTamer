use rust_embed::RustEmbed;
use std::borrow::Cow;
use wry::http::{Response, header::CONTENT_TYPE};

#[derive(RustEmbed)]
#[folder = "../webui/dist"]
pub struct Assets;

fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("");
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json; charset=utf-8",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

pub fn serve(raw_path: &str) -> Response<Cow<'static, [u8]>> {
    let trimmed = raw_path.trim_start_matches('/');
    let path = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    let (resolved, file) = match Assets::get(path) {
        Some(file) => (path, Some(file)),
        None => ("index.html", Assets::get("index.html")),
    };
    match file {
        Some(asset) => Response::builder()
            .status(200)
            .header(CONTENT_TYPE, mime_for(resolved))
            .header("Cache-Control", "no-store")
            .header("Content-Security-Policy", CSP)
            .header("X-Content-Type-Options", "nosniff")
            .body(asset.data)
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[]))),
        None => Response::builder()
            .status(404)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Cow::Borrowed(b"Not Found" as &[u8]))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[]))),
    }
}
