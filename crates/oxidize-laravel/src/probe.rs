//! `GET /_oxidize/probe`, which `php artisan oxidize:doctor` calls to check the running Rust app.
//!
//! Without a signature it answers only `{"runtime":"rust","oxidize":"<version>"}`, so the doctor can
//! tell whether a public URL reaches Rust. With `X-Oxidize-Probe: <unix time>.<hex HMAC-SHA256 of
//! "oxidize-probe-v1\n<unix time>">`, keyed with the PHP app's `APP_KEY` as written and no older
//! than 60 seconds, it also reports how this app reads the PHP session the request carries: the
//! cookie name, whether the session was found and readable, the `_oxidize_probe` value and user
//! ID the doctor put in it, and the auth and queue settings. It never returns other session
//! values, and a wrong signature, which means the two apps' keys differ, gets a 403.
//!
//! The route runs outside the `web` and `api` middleware groups.

use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use laravel::config::Section;
use laravel::http::{Json, Request, Response, StatusCode};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::queue::PhpQueueConfig;
use crate::session::{ConfigSource, PhpSession, PhpSessionConfig};

/// The probe's path.
pub const PATH: &str = "/_oxidize/probe";

/// The session key the doctor's probe session holds.
const PROBE_KEY: &str = "_oxidize_probe";

static GUARDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Records a guard a `PhpAuthServiceProvider` registered, for the probe to report.
#[cfg_attr(not(feature = "database"), allow(dead_code))]
pub(crate) fn register_guard(guard: String) {
    let mut guards = GUARDS.lock().unwrap_or_else(PoisonError::into_inner);
    if !guards.contains(&guard) {
        guards.push(guard);
    }
}

/// The probe handler.
pub async fn probe(
    config: Section<PhpSessionConfig>,
    queue: Section<PhpQueueConfig>,
    cache: Section<crate::PhpCacheConfig>,
    request: Request,
) -> laravel::Result<Response> {
    let basic = json!({ "runtime": "rust", "oxidize": crate::VERSION });

    let Some(signature) = request.header("x-oxidize-probe") else {
        return Ok(Json(basic).into_response_with_header());
    };
    if !signature_is_valid(
        signature,
        config.app_key.as_deref().unwrap_or_default(),
        unix_now(),
    ) {
        return Ok(Response::new(Json(json!({
            "runtime": "rust",
            "oxidize": crate::VERSION,
            "error": "signature",
        })))
        .with_status(StatusCode::FORBIDDEN));
    }

    let cookie = config.cookie_name().unwrap_or_default();
    let found = PhpSession::cookies_of(&request).get(&cookie).is_some();
    let (readable, probe, user_id) = match PhpSession::of(&request).await {
        Ok(session) if session.exists() => (
            true,
            session
                .value(PROBE_KEY)
                .and_then(|value| value.to_json().ok()),
            session
                .user_id_for::<Value>(&config.auth_guard)
                .ok()
                .flatten(),
        ),
        _ => (false, None, None),
    };

    let manifest = match &config.source {
        ConfigSource::Manifest(path) => json!({ "path": path, "hash": manifest_hash(path) }),
        ConfigSource::Environment => Value::Null,
    };
    let guards = GUARDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();

    Ok(Json(json!({
        "runtime": "rust",
        "oxidize": crate::VERSION,
        "manifest": manifest,
        "deprecated": config.deprecated,
        "session": {
            "driver": config.driver,
            "cookie": cookie,
            "found": found,
            "readable": readable,
            "probe": probe,
            "user_id": user_id,
        },
        "auth": { "guard": config.auth_guard, "registered": guards },
        "cache": {
            "default": cache.default,
            "limiter": cache.limiter_store(),
            "prefix": match &cache.prefix {
                Some(prefix) => Some(prefix.clone()),
                None => config.cache_prefix().ok(),
            },
            "stores": cache.stores.keys().collect::<Vec<_>>(),
        },
        "queue": {
            "php_connection": queue.php_connection,
            "rust_driver": queue.rust_driver,
            "rust_table": queue.rust_table,
        },
    }))
    .into_response_with_header())
}

trait WithRuntimeHeader {
    fn into_response_with_header(self) -> Response;
}

impl WithRuntimeHeader for Json<Value> {
    fn into_response_with_header(self) -> Response {
        let mut response = Response::new(self);
        response.headers_mut().insert(
            "cache-control",
            laravel::http::HeaderValue::from_static("no-store"),
        );
        response
    }
}

fn manifest_hash(path: &std::path::Path) -> Option<String> {
    crate::manifest::Manifest::read(path)
        .ok()
        .map(|manifest| manifest.hash)
}

/// Checks `<time>.<hex HMAC>` in constant time, within 60 seconds of `now`.
pub fn signature_is_valid(signature: &str, key: &str, now: i64) -> bool {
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
    expected.update(format!("oxidize-probe-v1\n{time}").as_bytes());
    expected.verify_slice(&mac).is_ok()
}

/// A signature for `now`, as the PHP doctor sends it.
pub fn sign(key: &str, now: i64) -> String {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(format!("oxidize-probe-v1\n{now}").as_bytes());

    format!("{now}.{}", hex::encode(mac.finalize().into_bytes()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
        })
}
