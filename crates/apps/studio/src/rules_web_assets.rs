//! Immutable resources for Studio's disposable Rules child. The URL is never a disk path.

use std::borrow::Cow;
use wry::http::{Method, Request, Response, StatusCode};

pub(crate) const ENTRY: &str = "h2studio://rules/index.html";

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    font-src 'self'; img-src 'self' data:; connect-src 'none'; worker-src 'none'; \
    frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

macro_rules! assets {
    ($($name:literal => $mime:literal),+ $(,)?) => {
        fn lookup(url: &str) -> Option<(&'static str, &'static [u8])> {
            match url {
                $(concat!("h2studio://rules/", $name) => {
                    Some(($mime, include_bytes!(concat!("../web/rules/", $name))))
                },)+
                _ => None,
            }
        }
    };
}

assets! {
    "index.html" => "text/html; charset=utf-8",
    "spike.css" => "text/css; charset=utf-8",
    "spike.js" => "text/javascript; charset=utf-8",
    "monaco-0.58.0/loader.js" => "text/javascript; charset=utf-8",
    "monaco-0.58.0/editor-CG9c2pE-.js" => "text/javascript; charset=utf-8",
    "monaco-0.58.0/toggleHighContrast-CmI6H2gJ.js" => "text/javascript; charset=utf-8",
    "monaco-0.58.0/editor.main.css" => "text/css; charset=utf-8",
    "monaco-0.58.0/codicon.ttf" => "font/ttf",
    "monaco-0.58.0/LICENSE" => "text/plain; charset=utf-8",
    "monaco-0.58.0/ThirdPartyNotices.txt" => "text/plain; charset=utf-8",
    "monaco-0.58.0/NOTICE.txt" => "text/plain; charset=utf-8",
}

pub(crate) fn response(req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (status, mime, bytes) = if req.method() != Method::GET {
        (StatusCode::METHOD_NOT_ALLOWED, "text/plain", &[][..])
    } else if let Some((mime, bytes)) = lookup(&req.uri().to_string()) {
        (StatusCode::OK, mime, bytes)
    } else {
        (StatusCode::NOT_FOUND, "text/plain", &[][..])
    };
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Security-Policy", CSP)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(Cow::Borrowed(bytes))
        .expect("static Rules asset response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_exact_get_urls_with_offline_csp() {
        let request = |method, url| {
            Request::builder()
                .method(method)
                .uri(url)
                .body(vec![])
                .unwrap()
        };
        let entry = response(request(Method::GET, ENTRY));
        assert_eq!(entry.status(), StatusCode::OK);
        assert_eq!(entry.headers()["Content-Security-Policy"], CSP);
        assert_eq!(
            response(request(Method::POST, ENTRY)).status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
        for url in [
            "h2studio://another/index.html",
            "h2studio://user@rules/index.html",
            "h2studio://rules:80/index.html",
            "h2studio://rules/index.html?version=1",
            "h2studio://rules/%69ndex.html",
            "h2studio://rules/../index.html",
            "h2studio://rules/",
        ] {
            assert_eq!(
                response(request(Method::GET, url)).status(),
                StatusCode::NOT_FOUND,
                "{url}"
            );
        }
    }
}
