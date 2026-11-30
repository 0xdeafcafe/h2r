//! h2r in the browser's heavy files (docs/apps/h2-web/web-play.md, "Heavy
//! files"): the deploy puts each one in R2 under `site/<sha256>`
//! (web/halo2/scripts/site-blobs.ts, crates/live/live-worker/deploy.sh), and the
//! page fetches it from `/halo2/blob/<sha256>`, same-origin, through the
//! manifest `/halo2/blobs.json`. Workers static assets refuse a file over
//! 25 MiB; R2 has no such limit.
//!
//! What is here is pure, so it is tested on this machine: which paths are
//! the route's, the object's key, the headers, the conditional and the
//! byte range. entry.rs reads the object and streams it. The route never
//! lists: a request names one hash, and anything else is a 404.
//!
//! `site/` is the deploy's own prefix in the bucket, beside
//! `live_server::blobs::PREFIXES` and the title files' `title/`; nothing
//! of the server's is under it, and `h2 live store copy` does not move it
//! (every deploy puts back what its build needs).

/// The route, under the page's base path. wrangler.toml's
/// `run_worker_first` sends `/halo2/blob/*` (only) to the Worker.
pub const ROUTE: &str = "/halo2/blob/";

/// The objects' key prefix in the `BLOBS` bucket.
pub const KEY_PREFIX: &str = "site/";

/// Content-addressed, so a year and never revalidated.
pub const CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// What a stored object without a content type is served as.
pub const DEFAULT_TYPE: &str = "application/octet-stream";

/// The hash `path` names, when it is exactly the route and 64 lowercase
/// hex digits; anything else is not the route's (and not a key to read).
pub fn hash_of(path: &str) -> Option<&str> {
    let hash = path.strip_prefix(ROUTE)?;
    (hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then_some(hash)
}

/// Whether `path` is under the route at all (a malformed hash is the
/// route's 404, not the hub's).
pub fn is_route(path: &str) -> bool {
    path.starts_with(ROUTE)
}

/// The object's key for `hash`.
pub fn key(hash: &str) -> String {
    format!("{KEY_PREFIX}{hash}")
}

/// The strong ETag for `hash`: the hash itself, quoted.
pub fn etag(hash: &str) -> String {
    format!("\"{hash}\"")
}

/// The headers on every answer for `hash`, a 304 included: the cache rule,
/// the ETag, and /halo2/'s isolation (web/public/_headers), which a
/// response from the Worker does not get from the assets' rules.
pub fn headers(hash: &str) -> Vec<(&'static str, String)> {
    vec![
        ("cache-control", CACHE_CONTROL.to_string()),
        ("etag", etag(hash)),
        ("accept-ranges", "bytes".to_string()),
        ("cross-origin-resource-policy", "same-origin".to_string()),
        ("cross-origin-opener-policy", "same-origin".to_string()),
        ("cross-origin-embedder-policy", "require-corp".to_string()),
        ("x-content-type-options", "nosniff".to_string()),
    ]
}

/// Whether `If-None-Match` already names this hash (or `*`): a 304, with
/// no read of the bucket, since the bytes behind a hash never change.
pub fn not_modified(if_none_match: Option<&str>, hash: &str) -> bool {
    let Some(header) = if_none_match else {
        return false;
    };
    header.split(',').map(str::trim).any(|tag| {
        let tag = tag.strip_prefix("W/").unwrap_or(tag);
        tag == "*" || tag.trim_matches('"') == hash
    })
}

/// What a `Range` header asks of an object of `size` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    /// No range, or one this route ignores (several ranges, another unit,
    /// a malformed one): the whole object, 200.
    Whole,
    /// Bytes `start..=end`, 206.
    Part { start: u64, end: u64 },
    /// A range that starts past the end, 416.
    Unsatisfiable,
}

impl ByteRange {
    /// `Content-Range` for a 206 or a 416.
    pub fn content_range(&self, size: u64) -> Option<String> {
        match self {
            ByteRange::Whole => None,
            ByteRange::Part { start, end } => Some(format!("bytes {start}-{end}/{size}")),
            ByteRange::Unsatisfiable => Some(format!("bytes */{size}")),
        }
    }
}

/// One `bytes=` range (RFC 9110 14.1.2) of an object of `size` bytes.
pub fn byte_range(header: Option<&str>, size: u64) -> ByteRange {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return ByteRange::Whole;
    };
    if spec.contains(',') {
        return ByteRange::Whole;
    }
    let Some((first, last)) = spec.split_once('-') else {
        return ByteRange::Whole;
    };
    let (first, last) = (first.trim(), last.trim());
    let number = |s: &str| -> Option<u64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    if first.is_empty() {
        // bytes=-N: the last N bytes.
        return match number(last) {
            None => ByteRange::Whole,
            Some(0) => ByteRange::Unsatisfiable,
            Some(_) if size == 0 => ByteRange::Unsatisfiable,
            Some(n) => ByteRange::Part {
                start: size.saturating_sub(n),
                end: size - 1,
            },
        };
    }
    // bytes=A- and bytes=A-B.
    let Some(start) = number(first) else {
        return ByteRange::Whole;
    };
    let last = match last {
        "" => None,
        b => match number(b) {
            Some(b) if b >= start => Some(b),
            _ => return ByteRange::Whole,
        },
    };
    if start >= size {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Part {
        start,
        end: last.map_or(size - 1, |b| b.min(size - 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn only_a_lowercase_sha256_is_a_key() {
        assert_eq!(hash_of(&format!("/halo2/blob/{HASH}")), Some(HASH));
        assert_eq!(key(HASH), format!("site/{HASH}"));
        for path in [
            "/halo2/blob/".to_string(),
            "/halo2/blob".to_string(),
            format!("/halo2/blob/{}", HASH.to_uppercase()),
            format!("/halo2/blob/{HASH}0"),
            format!("/halo2/blob/{}", &HASH[1..]),
            format!("/halo2/blob/{HASH}/"),
            format!("/halo2/blob/../{HASH}"),
            format!("/halo2/blob/{}g", &HASH[1..]),
            format!("/halo2/bloby/{HASH}"),
            format!("/blob/{HASH}"),
        ] {
            assert_eq!(hash_of(&path), None, "{path}");
        }
        assert!(is_route("/halo2/blob/x"));
        assert!(!is_route("/halo2/blobs.json"));
        assert!(!is_route("/halo2/"));
    }

    #[test]
    fn every_answer_is_immutable_isolated_and_tagged_by_its_hash() {
        let h: std::collections::HashMap<_, _> = headers(HASH).into_iter().collect();
        assert_eq!(h["cache-control"], "public, max-age=31536000, immutable");
        assert_eq!(h["etag"], format!("\"{HASH}\""));
        assert_eq!(h["cross-origin-resource-policy"], "same-origin");
        assert_eq!(h["cross-origin-opener-policy"], "same-origin");
        assert_eq!(h["cross-origin-embedder-policy"], "require-corp");
        assert_eq!(h["accept-ranges"], "bytes");
    }

    #[test]
    fn a_known_etag_is_a_304() {
        assert!(not_modified(Some(&format!("\"{HASH}\"")), HASH));
        assert!(not_modified(Some(&format!("\"x\", W/\"{HASH}\"")), HASH));
        assert!(not_modified(Some("*"), HASH));
        assert!(!not_modified(Some("\"other\""), HASH));
        assert!(!not_modified(None, HASH));
    }

    #[test]
    fn ranges() {
        let r = |h: &str| byte_range(Some(h), 1000);
        assert_eq!(byte_range(None, 1000), ByteRange::Whole);
        assert_eq!(r("bytes=0-99"), ByteRange::Part { start: 0, end: 99 });
        assert_eq!(
            r("bytes=900-"),
            ByteRange::Part {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            r("bytes=900-5000"),
            ByteRange::Part {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            r("bytes=-100"),
            ByteRange::Part {
                start: 900,
                end: 999
            }
        );
        assert_eq!(r("bytes=-5000"), ByteRange::Part { start: 0, end: 999 });
        assert_eq!(r("bytes=1000-"), ByteRange::Unsatisfiable);
        assert_eq!(r("bytes=-0"), ByteRange::Unsatisfiable);
        // Ignored: the whole object.
        for whole in [
            "bytes=0-1,5-9",
            "items=0-9",
            "bytes=9-1",
            "bytes=x-",
            "bytes=-",
            "bytes=1",
        ] {
            assert_eq!(r(whole), ByteRange::Whole, "{whole}");
        }
        assert_eq!(
            ByteRange::Part { start: 0, end: 99 }
                .content_range(1000)
                .as_deref(),
            Some("bytes 0-99/1000")
        );
        assert_eq!(
            ByteRange::Unsatisfiable.content_range(1000).as_deref(),
            Some("bytes */1000")
        );
        assert_eq!(byte_range(Some("bytes=0-"), 0), ByteRange::Unsatisfiable);
    }
}
