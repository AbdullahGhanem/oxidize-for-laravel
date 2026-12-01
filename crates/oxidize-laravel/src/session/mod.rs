//! Reading the PHP app's Laravel sessions from Rust.
//!
//! [`PhpSessions`] finds the session ID in the PHP session cookie, reads the payload from the
//! PHP app's driver, decrypts it when `SESSION_ENCRYPT` is on, and unserializes it, the way
//! `Illuminate\Session\Store::start()` does. Handlers take a [`PhpSession`]. Nothing is
//! written back: PHP stays the owner of its sessions.
//!
//! # Configuration
//!
//! [`PhpSessionConfig`] reads the PHP app's variables with Laravel 13's defaults. **The Rust app
//! has its own session cookie and its own `SESSION_*` settings**, which use the same names. So
//! every variable can also be given with an `OXIDIZE_` prefix, which wins over the plain name.
//! Whenever the two apps differ, set the PHP app's value with the prefix:
//!
//! | Variable | PHP default | Used for |
//! | --- | --- | --- |
//! | `OXIDIZE_APP_KEY` / `APP_KEY` | required | Decrypting the PHP cookies and encrypted sessions |
//! | `OXIDIZE_APP_PREVIOUS_KEYS` / `APP_PREVIOUS_KEYS` | none | Keys from before a rotation |
//! | `OXIDIZE_APP_CIPHER` only | `AES-256-CBC` | PHP has no `APP_CIPHER`; the Rust one is the Rust app's |
//! | `OXIDIZE_APP_NAME` / `APP_NAME` | `laravel` | Deriving the cookie name and Redis prefixes |
//! | `OXIDIZE_SESSION_DRIVER` / `SESSION_DRIVER` | `database` | `database`, `redis`, `file` or `cookie` |
//! | `OXIDIZE_SESSION_COOKIE` / `SESSION_COOKIE` | `Str::slug(APP_NAME).'-session'` | The PHP session cookie |
//! | `OXIDIZE_SESSION_LIFETIME` / `SESSION_LIFETIME` | `120` | Expiry, in minutes |
//! | `OXIDIZE_SESSION_ENCRYPT` / `SESSION_ENCRYPT` | `false` | Encrypted session payloads |
//! | `OXIDIZE_SESSION_TABLE` / `SESSION_TABLE` | `sessions` | The database driver's table |
//! | `OXIDIZE_SESSION_CONNECTION` / `SESSION_CONNECTION` | none | The Rust database connection, or the PHP Redis connection (`default` or `cache`) |
//! | `OXIDIZE_SESSION_STORE` / `SESSION_STORE` | none | Only `redis` is supported |
//! | `OXIDIZE_REDIS_URL`, `_HOST`, `_PORT`, `_USERNAME`, `_PASSWORD`, `_DB`, `_CACHE_DB` | `127.0.0.1:6379`, db 0 and 1 | The PHP app's Redis |
//! | `OXIDIZE_REDIS_PREFIX` / `REDIS_PREFIX` | `Str::slug(APP_NAME).'-database-'` | phpredis key prefix |
//! | `OXIDIZE_CACHE_PREFIX` / `CACHE_PREFIX` | `Str::slug(APP_NAME).'-cache-'` | Cache key prefix |
//! | `OXIDIZE_SESSION_FILES` only | none | The PHP app's `storage/framework/sessions`, for the file driver |
//! | `OXIDIZE_SESSION_SERIALIZATION` only | auto-detected | `php` or `json` (`session.serialization`) |
//!
//! A typical Rust app sets at least `OXIDIZE_APP_KEY`, `OXIDIZE_APP_NAME`,
//! `OXIDIZE_SESSION_DRIVER` and `OXIDIZE_SESSION_COOKIE`, because its own `APP_KEY`,
//! `APP_NAME`, `SESSION_DRIVER` and `SESSION_COOKIE` describe the Rust app. If `APP_NAME` uses
//! a script other than Latin or Cyrillic, set `OXIDIZE_SESSION_COOKIE` (and the prefixes for
//! Redis) explicitly, since Oxidize won't guess PHP's transliteration.
//!
//! The database driver needs one of the `database-sqlite`, `database-mysql` or
//! `database-postgres` features, and the redis driver the `redis` feature (on by default).
//! The application refuses to boot when the configuration can't work.

pub mod config;
pub mod store;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::digest::Digest;
use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::container::Inject;
use laravel::http::{Next, Request, Response, middleware};
use serde::de::DeserializeOwned;

pub use config::{ConfigError, PhpRedisConfig, PhpSessionConfig, Serialization};
pub use store::{PhpSessionStore, ReadContext, RequestCookies, StoreError};

use crate::cookie::decrypt_php_cookie;
use crate::encryption::{AppKey, PhpEncrypter};
use crate::php_serde::{self, PhpKey, PhpValue};

/// The name of the Redis connection Oxidize registers for the PHP app's Redis.
pub const REDIS_CONNECTION: &str = "oxidize.php-sessions";

/// `Store::SESSION_ID_LENGTH`.
const SESSION_ID_LENGTH: usize = 40;

/// Reads PHP sessions. Registered as a singleton by [`crate::OxidizeServiceProvider`].
pub struct PhpSessions {
    cookie: String,
    encrypter: PhpEncrypter,
    encrypt: bool,
    serialization: Serialization,
    store: Box<dyn PhpSessionStore>,
}

impl PhpSessions {
    /// Builds the reader from the configuration, checking it the way PHP would fail at runtime.
    pub fn new(config: &PhpSessionConfig) -> Result<Self, ConfigError> {
        let key = AppKey::from_env(
            config.app_key.as_deref().unwrap_or_default(),
            config.app_cipher.as_deref(),
            config.app_previous_keys.as_deref(),
        )?;
        let encrypter = PhpEncrypter::new(key);

        let store: Box<dyn PhpSessionStore> = match config.driver.as_str() {
            "database" => database_store(config)?,
            "redis" => redis_store(config)?,
            "file" => Box::new(store::FileStore {
                path: config.files.clone().ok_or(ConfigError::MissingFilesPath)?,
                lifetime_minutes: config.lifetime,
            }),
            "cookie" => Box::new(store::CookieStore {
                encrypter: encrypter.clone(),
            }),
            driver => return Err(ConfigError::UnsupportedDriver(driver.to_owned())),
        };

        Self::with_store(config, encrypter, store)
    }

    /// Builds the reader around a store of your own.
    pub fn with_store(
        config: &PhpSessionConfig,
        encrypter: PhpEncrypter,
        store: Box<dyn PhpSessionStore>,
    ) -> Result<Self, ConfigError> {
        Ok(Self {
            cookie: config.cookie_name()?,
            encrypter,
            encrypt: config.encrypt,
            serialization: config.serialization,
            store,
        })
    }

    /// The session cookie's name.
    pub fn cookie_name(&self) -> &str {
        &self.cookie
    }

    /// Loads the session the request's cookies point to. A missing, invalid or expired session
    /// is empty, as PHP would start a fresh one. Only a failing store is an error.
    pub async fn load(&self, cookies: &RequestCookies) -> Result<PhpSession, StoreError> {
        self.load_at(cookies, unix_now()).await
    }

    /// [`load`](Self::load) at a given time, in seconds since the Unix epoch.
    pub async fn load_at(
        &self,
        cookies: &RequestCookies,
        now: i64,
    ) -> Result<PhpSession, StoreError> {
        let Some(id) = self.session_id(cookies) else {
            return Ok(PhpSession::empty(None));
        };

        let context = ReadContext { cookies, now };
        let Some(payload) = self.store.read(&id, &context).await? else {
            return Ok(PhpSession::empty(Some(id)));
        };

        let attributes = self.attributes(&payload).unwrap_or_default();

        Ok(PhpSession(Arc::new(SessionData {
            id: Some(id),
            attributes,
        })))
    }

    /// `StartSession` reads the ID from the session cookie, and `Store::setId()` rejects
    /// anything that isn't 40 alphanumeric characters.
    fn session_id(&self, cookies: &RequestCookies) -> Option<String> {
        let value = cookies.get(&self.cookie)?;
        let id = String::from_utf8(decrypt_php_cookie(&self.encrypter, &self.cookie, value).ok()?)
            .ok()?;

        (id.len() == SESSION_ID_LENGTH && id.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .then_some(id)
    }

    /// `Store::readFromHandler()`: anything that doesn't decode to an array is an empty session.
    fn attributes(&self, payload: &[u8]) -> Option<Vec<(PhpKey, PhpValue)>> {
        // EncryptedStore::prepareForUnserialize() is $encrypter->decrypt($data), which also
        // unserializes, so the plaintext is the payload as a PHP string...
        let decrypted;
        let payload = if self.encrypt {
            let PhpValue::String(bytes) = self
                .encrypter
                .decrypt(std::str::from_utf8(payload).ok()?)
                .ok()?
            else {
                return None;
            };
            decrypted = bytes;
            &decrypted
        } else {
            payload
        };

        let is_json = match self.serialization {
            Serialization::Json => true,
            Serialization::Php => false,
            Serialization::Auto => matches!(payload.first(), Some(b'{' | b'[')),
        };

        let value = if is_json {
            PhpValue::from_json(&serde_json::from_slice(payload).ok()?).ok()?
        } else {
            php_serde::unserialize(payload).ok()?
        };

        match value {
            PhpValue::Array(attributes) => Some(attributes),
            _ => None,
        }
    }
}

#[cfg(feature = "database")]
fn database_store(config: &PhpSessionConfig) -> Result<Box<dyn PhpSessionStore>, ConfigError> {
    Ok(Box::new(store::DatabaseStore {
        connection: config.connection.clone(),
        table: config.table.clone(),
        lifetime_minutes: config.lifetime,
    }))
}

#[cfg(not(feature = "database"))]
fn database_store(_: &PhpSessionConfig) -> Result<Box<dyn PhpSessionStore>, ConfigError> {
    Err(ConfigError::MissingFeature {
        driver: "database",
        features: "`database-sqlite`, `database-mysql` or `database-postgres`",
    })
}

#[cfg(feature = "redis")]
fn redis_store(config: &PhpSessionConfig) -> Result<Box<dyn PhpSessionStore>, ConfigError> {
    if let Some(store) = config.store.as_deref().filter(|store| *store != "redis") {
        return Err(ConfigError::UnsupportedStore(store.to_owned()));
    }

    Ok(Box::new(store::RedisStore {
        connection: REDIS_CONNECTION.to_owned(),
        key_prefix: format!("{}{}", config.redis_prefix()?, config.cache_prefix()?),
    }))
}

#[cfg(not(feature = "redis"))]
fn redis_store(_: &PhpSessionConfig) -> Result<Box<dyn PhpSessionStore>, ConfigError> {
    Err(ConfigError::MissingFeature {
        driver: "redis",
        features: "`redis`",
    })
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// The PHP session of the current request, read-only. Loaded once per request.
#[derive(Debug, Clone)]
pub struct PhpSession(Arc<SessionData>);

#[derive(Debug)]
struct SessionData {
    id: Option<String>,
    attributes: Vec<(PhpKey, PhpValue)>,
}

impl PhpSession {
    pub fn empty(id: Option<String>) -> Self {
        Self(Arc::new(SessionData {
            id,
            attributes: Vec::new(),
        }))
    }

    /// The session ID from the cookie, if it was a valid one.
    pub fn id(&self) -> Option<&str> {
        self.0.id.as_deref()
    }

    /// Whether the session has no attributes, such as for a visitor without a PHP session.
    pub fn is_empty(&self) -> bool {
        self.0.attributes.is_empty()
    }

    /// Every attribute, in PHP's order.
    pub fn all(&self) -> &[(PhpKey, PhpValue)] {
        &self.0.attributes
    }

    /// `session()->get($key)` with dot notation, as the raw PHP value.
    pub fn value(&self, key: &str) -> Option<&PhpValue> {
        arr_get(&self.0.attributes, key)
    }

    /// `session()->get($key)` with dot notation, deserialized into `T` through its JSON form.
    /// Objects such as a flashed `ViewErrorBag` in PHP-serialized sessions have no JSON form;
    /// read those with [`value`](Self::value).
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, SessionValueError> {
        let Some(value) = self.value(key) else {
            return Ok(None);
        };

        let json = value.to_json()?;
        Ok(Some(serde_json::from_value(json)?))
    }

    /// `session()->has($key)`: the key exists and isn't null.
    pub fn has(&self, key: &str) -> bool {
        self.value(key)
            .is_some_and(|value| *value != PhpValue::Null)
    }

    /// The CSRF token, `_token`.
    pub fn csrf_token(&self) -> Option<&str> {
        match self.value("_token")? {
            PhpValue::String(token) => std::str::from_utf8(token).ok(),
            _ => None,
        }
    }

    /// The logged-in user's ID on the `web` guard.
    ///
    /// This trusts the session as it is. A PHP app using `AuthenticateSession` also logs users
    /// out when their password changes; that check happens on the PHP app's next request.
    pub fn user_id<T: DeserializeOwned>(&self) -> Result<Option<T>, SessionValueError> {
        self.user_id_for("web")
    }

    /// The logged-in user's ID on a session guard: `login_{guard}_{sha1(SessionGuard::class)}`
    /// (`SessionGuard::getName()`).
    pub fn user_id_for<T: DeserializeOwned>(
        &self,
        guard: &str,
    ) -> Result<Option<T>, SessionValueError> {
        self.get(&login_key(guard))
    }
}

/// `SessionGuard::getName()`.
pub fn login_key(guard: &str) -> String {
    let class = sha1::Sha1::digest(b"Illuminate\\Auth\\SessionGuard");

    format!("login_{guard}_{}", hex::encode(class))
}

/// `Arr::get()`: the exact key first, then the dot-separated path through nested arrays.
fn arr_get<'a>(attributes: &'a [(PhpKey, PhpValue)], key: &str) -> Option<&'a PhpValue> {
    if let Some(value) = find(attributes, key) {
        return Some(value);
    }
    if !key.contains('.') {
        return None;
    }

    let mut entries = attributes;
    let mut found = None;
    for segment in key.split('.') {
        let value = find(entries, segment)?;
        found = Some(value);
        entries = match value {
            PhpValue::Array(nested) => nested,
            _ => &[],
        };
    }

    found
}

/// `array_key_exists()`: PHP stores integer-like string keys as integers.
fn find<'a>(entries: &'a [(PhpKey, PhpValue)], key: &str) -> Option<&'a PhpValue> {
    let wanted = php_serde::array_key(key);

    entries
        .iter()
        .find(|(entry, _)| *entry == wanted || normalized(entry).as_ref() == Some(&wanted))
        .map(|(_, value)| value)
}

fn normalized(key: &PhpKey) -> Option<PhpKey> {
    match key {
        PhpKey::String(bytes) => std::str::from_utf8(bytes).ok().map(php_serde::array_key),
        PhpKey::Int(_) => None,
    }
}

/// A session value can't be read as the type asked for.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SessionValueError {
    #[error("the session value has no JSON form: {0}")]
    NotJson(#[from] php_serde::JsonError),
    #[error("the session value doesn't match the requested type: {0}")]
    Type(#[from] serde_json::Error),
}

impl<S: Send + Sync> FromRequestParts<S> for PhpSession {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(session) = parts.extensions.get::<Self>() {
            return Ok(session.clone());
        }

        let sessions = Inject::<PhpSessions>::from_request_parts(parts, state).await?;

        let session = match parts.extensions.get::<OriginalCookies>() {
            Some(OriginalCookies(cookies)) => sessions.load(cookies).await?,
            None => {
                sessions
                    .load(&RequestCookies::from_headers(&parts.headers))
                    .await?
            }
        };

        parts.extensions.insert(session.clone());

        Ok(session)
    }
}

/// The cookies as the browser sent them, before the Rust app's `EncryptCookies` rewrites the
/// `Cookie` header and drops the PHP app's cookies it can't decrypt.
#[derive(Debug, Clone)]
struct OriginalCookies(RequestCookies);

/// Global middleware that keeps the original cookies for [`PhpSession`].
#[middleware]
pub async fn keep_php_cookies(mut request: Request, next: Next) -> Response {
    let cookies = RequestCookies::from_headers(request.headers());
    request.extensions_mut().insert(OriginalCookies(cookies));

    next.run(request).await
}
