//! Requests the PHP app copies to Rust with its `oxidize.shadow` middleware.
//!
//! PHP keeps answering the route and, after sending its response, sends the same `GET` request to
//! Rust with `X-Oxidize-Shadow: <unix time>.<hex HMAC-SHA256 of "oxidize-shadow-v1\n<time>\n<path
//! and query>">`, keyed with `APP_KEY` (`php/src/Shadow.php`). The client never sees Rust's
//! answer, so Rust shouldn't change anything for it either: a signed copy doesn't count against
//! [`PhpThrottle`](crate::PhpThrottle) limits, doesn't save PHP session changes, and doesn't
//! update a Sanctum token's `last_used_at`. Check [`is_shadow`] before other side effects, such
//! as dispatching a job.
//!
//! A header with a bad or old signature (more than 60 seconds) is ignored, and the request is
//! handled as a normal one.

use hmac::{Hmac, Mac};
use laravel::axum::http::{HeaderMap, Uri};
use laravel::http::Request;
use sha2::Sha256;

use crate::session::PhpSessionConfig;

/// The header PHP signs copied requests with.
pub const HEADER: &str = "x-oxidize-shadow";

/// Whether the request is a copy the PHP app sent with a valid signature.
pub fn is_shadow(request: &Request) -> bool {
    is_shadow_parts(request.uri(), request.headers())
}

pub(crate) fn is_shadow_parts(uri: &Uri, headers: &HeaderMap) -> bool {
    let Some(signature) = headers.get(HEADER).and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let config = laravel::config();
    let key = config
        .section::<PhpSessionConfig>()
        .app_key
        .clone()
        .unwrap_or_default();
    let path = uri
        .path_and_query()
        .map_or_else(|| uri.path().to_owned(), |path| path.as_str().to_owned());

    signature_is_valid(signature, &key, &path, unix_now())
}

/// Checks `<time>.<hex HMAC>` for the path and query, in constant time, within 60 seconds of
/// `now`.
pub fn signature_is_valid(signature: &str, key: &str, path_and_query: &str, now: i64) -> bool {
    let Some((time, mac)) = signature.split_once('.') else {
        return false;
    };
    let Ok(time) = time.parse::<i64>() else {
        return false;
    };
    if key.is_empty() || (now - time).abs() > 60 {
        return false;
    }
    let Ok(mac) = hex::decode(mac) else {
        return false;
    };

    let mut expected = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key.as_bytes())
        .expect("HMAC takes any key length");
    expected.update(format!("oxidize-shadow-v1\n{time}\n{path_and_query}").as_bytes());
    expected.verify_slice(&mac).is_ok()
}

/// A signature for `now`, as the PHP middleware sends it.
pub fn sign(key: &str, path_and_query: &str, now: i64) -> String {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(format!("oxidize-shadow-v1\n{now}\n{path_and_query}").as_bytes());

    format!("{now}.{}", hex::encode(mac.finalize().into_bytes()))
}

fn unix_now() -> i64 {
    crate::cache::unix_now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_path_key_and_age() {
        let signature = sign("key", "/search?q=mug", 1_000);

        assert!(signature_is_valid(
            &signature,
            "key",
            "/search?q=mug",
            1_030
        ));
        assert!(!signature_is_valid(
            &signature,
            "key",
            "/search?q=cup",
            1_030
        ));
        assert!(!signature_is_valid(
            &signature,
            "other",
            "/search?q=mug",
            1_030
        ));
        assert!(!signature_is_valid(
            &signature,
            "key",
            "/search?q=mug",
            1_061
        ));
        assert!(!signature_is_valid(&signature, "", "/search?q=mug", 1_000));
        assert!(!signature_is_valid(
            "1000.zz",
            "key",
            "/search?q=mug",
            1_000
        ));
    }

    #[test]
    fn signs_like_php() {
        // php -r 'echo "1000.".hash_hmac("sha256", "oxidize-shadow-v1\n1000\n/search?q=mug", "key");'
        assert_eq!(
            sign("key", "/search?q=mug", 1_000),
            "1000.7a587a30a26affc8862426b00d90c4422251f0b12c9ab354be8ea0e5098ab34b"
        );
    }
}
