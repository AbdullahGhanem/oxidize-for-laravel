//! Read-only ports of Laravel's session handlers. Each `read` returns what the PHP handler's
//! `read()` returns: the stored payload string, or nothing when the session is missing or
//! expired. Decryption and unserializing happen in [`super::PhpSessions`], as in PHP's `Store`.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::UNIX_EPOCH;

use crate::cookie::decrypt_php_cookie;
use crate::encryption::PhpEncrypter;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a store may need from the current request.
pub struct ReadContext<'a> {
    pub cookies: &'a RequestCookies,
    /// The current time, in seconds since the Unix epoch.
    pub now: i64,
}

/// What a store needs to write a session back.
pub struct WriteContext {
    /// The current time, in seconds since the Unix epoch.
    pub now: i64,
}

/// The result of writing a session back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    Written,
    /// The session no longer exists, so nothing was written. Oxidize never creates sessions.
    Missing,
    /// The cookie driver's write: a `Set-Cookie` header value to send.
    Cookie(String),
}

/// Reads PHP session payloads by session ID, and writes them back when writes are enabled.
pub trait PhpSessionStore: Send + Sync {
    fn read<'a>(
        &'a self,
        id: &'a str,
        context: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>>;

    /// Replaces the stored payload of an existing session, as the PHP handler's `write()` does,
    /// but never creates one.
    fn write<'a>(
        &'a self,
        _id: &'a str,
        _payload: &'a [u8],
        _context: &'a WriteContext,
    ) -> BoxFuture<'a, Result<WriteOutcome, StoreError>> {
        Box::pin(async {
            Err(StoreError::backend(std::io::Error::other(
                "this session store can't write",
            )))
        })
    }
}

/// The cookies the browser sent, parsed the way PHP fills `$_COOKIE`: pairs split on `;`,
/// values URL-decoded with `+` as a space, and the first of two same-named cookies kept.
#[derive(Clone, Default)]
pub struct RequestCookies(HashMap<String, String>);

impl std::fmt::Debug for RequestCookies {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RequestCookies")
            .finish_non_exhaustive()
    }
}

impl RequestCookies {
    pub fn from_headers(headers: &laravel::axum::http::HeaderMap) -> Self {
        let mut cookies = HashMap::new();

        for header in headers.get_all(laravel::axum::http::header::COOKIE) {
            let Ok(header) = header.to_str() else {
                continue;
            };

            for pair in header.split(';') {
                let Some((name, value)) = pair.trim_start().split_once('=') else {
                    continue;
                };
                cookies
                    .entry(name.to_owned())
                    .or_insert_with(|| url_decode(value).unwrap_or_default());
            }
        }

        Self(cookies)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// PHP's `urldecode()`, failing on results that aren't UTF-8.
fn url_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        let hex = |offset: usize| {
            bytes
                .get(index + offset)
                .and_then(|byte| (*byte as char).to_digit(16))
        };

        match (bytes[index], hex(1), hex(2)) {
            (b'+', _, _) => decoded.push(b' '),
            (b'%', Some(high), Some(low)) => {
                decoded.push((high * 16 + low) as u8);
                index += 2;
            }
            (byte, _, _) => decoded.push(byte),
        }
        index += 1;
    }

    String::from_utf8(decoded).ok()
}

/// `DatabaseSessionHandler`: the `payload` column, base64-encoded, of a row whose
/// `last_activity` is within the lifetime.
#[cfg(feature = "database")]
pub struct DatabaseStore {
    pub connection: Option<String>,
    pub table: String,
    pub lifetime_minutes: i64,
}

#[cfg(feature = "database")]
impl PhpSessionStore for DatabaseStore {
    fn read<'a>(
        &'a self,
        id: &'a str,
        context: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            use laravel::db::{self, col};

            let mut query = db::table(self.table.clone())
                .select(["payload", "last_activity"])
                .filter(col("id").eq(id.to_owned()));
            if let Some(connection) = &self.connection {
                query = query.connection(connection.clone());
            }

            let Some((payload, last_activity)) = query
                .first::<(String, i64)>()
                .await
                .map_err(StoreError::Framework)?
            else {
                return Ok(None);
            };

            // DatabaseSessionHandler::expired()...
            if last_activity < context.now - self.lifetime_minutes * 60 {
                return Ok(None);
            }

            // base64_decode() isn't strict, but PHP always writes canonical base64...
            use base64::Engine;
            Ok(base64::engine::general_purpose::STANDARD
                .decode(payload.trim())
                .ok())
        })
    }

    /// `DatabaseSessionHandler::performUpdate()`, limited to `payload` and `last_activity`. The
    /// row's `user_id`, `ip_address` and `user_agent` stay as PHP last wrote them.
    fn write<'a>(
        &'a self,
        id: &'a str,
        payload: &'a [u8],
        context: &'a WriteContext,
    ) -> BoxFuture<'a, Result<WriteOutcome, StoreError>> {
        Box::pin(async move {
            use base64::Engine;
            use laravel::db::{self, col, values};

            let mut query = db::table(self.table.clone()).filter(col("id").eq(id.to_owned()));
            if let Some(connection) = &self.connection {
                query = query.connection(connection.clone());
            }

            let updated = query
                .update(values! {
                    payload: base64::engine::general_purpose::STANDARD.encode(payload),
                    last_activity: context.now,
                })
                .await
                .map_err(StoreError::Framework)?;

            Ok(if updated == 0 {
                WriteOutcome::Missing
            } else {
                WriteOutcome::Written
            })
        })
    }
}

/// `CacheBasedSessionHandler` over the `redis` cache store: the key is the phpredis prefix,
/// then the cache prefix, then the session ID. The value is the payload passed through PHP's
/// `serialize()` (`RedisStore::serialize`), and Redis expires it.
#[cfg(feature = "redis")]
pub struct RedisStore {
    /// The Rust-side connection Oxidize registers for the PHP app's Redis.
    pub connection: String,
    pub key_prefix: String,
    pub lifetime_minutes: i64,
}

#[cfg(feature = "redis")]
impl PhpSessionStore for RedisStore {
    fn read<'a>(
        &'a self,
        id: &'a str,
        _: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            use laravel::redis::client::AsyncCommands;

            let mut connection =
                laravel::redis::connection(&self.connection).map_err(StoreError::Framework)?;
            let key = format!("{}{id}", self.key_prefix);
            let value: Option<Vec<u8>> = AsyncCommands::get(&mut connection, key)
                .await
                .map_err(StoreError::backend)?;

            // RedisStore::unserialize(): numeric values are stored as they are, anything else
            // is PHP-serialized. A session payload is never numeric...
            Ok(
                value.and_then(|value| match crate::php_serde::unserialize(&value) {
                    Ok(crate::PhpValue::String(payload)) => Some(payload),
                    _ => None,
                }),
            )
        })
    }

    /// `RedisStore::put()`: `SETEX` with the lifetime, here with `XX` so an expired or deleted
    /// session isn't brought back.
    fn write<'a>(
        &'a self,
        id: &'a str,
        payload: &'a [u8],
        _: &'a WriteContext,
    ) -> BoxFuture<'a, Result<WriteOutcome, StoreError>> {
        Box::pin(async move {
            let connection =
                laravel::redis::connection(&self.connection).map_err(StoreError::Framework)?;
            let value = crate::php_serde::serialize(&crate::PhpValue::String(payload.to_vec()));

            let reply: Option<String> = connection
                .command("SET")
                .arg(format!("{}{id}", self.key_prefix))
                .arg(value)
                .arg("EX")
                .arg((self.lifetime_minutes * 60).max(1))
                .arg("XX")
                .await
                .map_err(StoreError::Framework)?;

            Ok(if reply.is_some() {
                WriteOutcome::Written
            } else {
                WriteOutcome::Missing
            })
        })
    }
}

/// `FileSessionHandler`: a file named after the session ID, modified within the lifetime.
pub struct FileStore {
    pub path: PathBuf,
    pub lifetime_minutes: i64,
}

impl PhpSessionStore for FileStore {
    fn read<'a>(
        &'a self,
        id: &'a str,
        context: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            let path = self.path.join(id);

            let metadata = match tokio::fs::metadata(&path).await {
                Ok(metadata) if metadata.is_file() => metadata,
                Ok(_) => return Ok(None),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let directory = tokio::fs::metadata(&self.path)
                        .await
                        .map_err(StoreError::backend)?;
                    if directory.is_dir() {
                        return Ok(None);
                    }
                    return Err(StoreError::backend(error));
                }
                Err(error) => return Err(StoreError::backend(error)),
            };

            let modified = metadata
                .modified()
                .map_err(StoreError::backend)?
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| {
                    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
                });

            // lastModified($path) >= Carbon::now()->subMinutes($this->minutes)->getTimestamp()...
            if modified < context.now - self.lifetime_minutes * 60 {
                return Ok(None);
            }

            match tokio::fs::read(&path).await {
                Ok(payload) => Ok(Some(payload)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(StoreError::backend(error)),
            }
        })
    }

    /// `FileSessionHandler::write()` replaces the file in place under an exclusive lock. This
    /// writes a temporary file next to it and renames it over the session, so a PHP request
    /// reading at the same moment sees either the old or the new payload.
    fn write<'a>(
        &'a self,
        id: &'a str,
        payload: &'a [u8],
        _: &'a WriteContext,
    ) -> BoxFuture<'a, Result<WriteOutcome, StoreError>> {
        Box::pin(async move {
            let path = self.path.join(id);
            if !tokio::fs::metadata(&path)
                .await
                .is_ok_and(|metadata| metadata.is_file())
            {
                return Ok(WriteOutcome::Missing);
            }

            let temporary = self
                .path
                .join(format!(".{id}.oxidize-{}", std::process::id()));
            tokio::fs::write(&temporary, payload)
                .await
                .map_err(StoreError::backend)?;
            tokio::fs::rename(&temporary, &path)
                .await
                .map_err(StoreError::backend)?;

            Ok(WriteOutcome::Written)
        })
    }
}

/// `CookieSessionHandler`: an encrypted cookie named after the session ID, holding
/// `{"data": payload, "expires": unix}`.
pub struct CookieStore {
    pub encrypter: PhpEncrypter,
    pub lifetime_minutes: i64,
    pub attributes: super::config::CookieAttributes,
}

impl PhpSessionStore for CookieStore {
    fn read<'a>(
        &'a self,
        id: &'a str,
        context: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            let Some(value) = context.cookies.get(id) else {
                return Ok(None);
            };

            // EncryptCookies turns an undecryptable cookie into null, which reads as ''...
            let plaintext = decrypt_php_cookie(&self.encrypter, id, value)
                .map_err(|_| StoreError::InvalidCookie)?;

            #[derive(serde::Deserialize)]
            struct Cookie {
                data: String,
                expires: i64,
            }

            match serde_json::from_slice::<Cookie>(&plaintext) {
                Ok(cookie) if context.now <= cookie.expires => Ok(Some(cookie.data.into_bytes())),
                Ok(_) => Ok(None),
                Err(_) => Err(StoreError::InvalidCookie),
            }
        })
    }

    /// `CookieSessionHandler::write()` queues `{"data", "expires"}` under the session ID, and
    /// `EncryptCookies` encrypts it with the cookie's name prefix. The caller sends the header.
    fn write<'a>(
        &'a self,
        id: &'a str,
        payload: &'a [u8],
        context: &'a WriteContext,
    ) -> BoxFuture<'a, Result<WriteOutcome, StoreError>> {
        Box::pin(async move {
            let data = std::str::from_utf8(payload).map_err(StoreError::backend)?;
            let seconds = self.lifetime_minutes * 60;
            let json = serde_json::json!({ "data": data, "expires": context.now + seconds });

            let plaintext = format!(
                "{}{json}",
                crate::cookie::cookie_value_prefix(id, self.encrypter.key().current())
            );
            let value = self
                .encrypter
                .encrypt_string(plaintext)
                .map_err(StoreError::backend)?;

            Ok(WriteOutcome::Cookie(set_cookie(
                id,
                &value,
                &self.attributes,
                seconds,
                context.now,
            )))
        })
    }
}

/// A `Set-Cookie` value with the session cookie attributes, as Symfony's `Cookie` writes it:
/// the value URL-encoded, and `Expires` with `Max-Age` unless the cookie expires on close.
pub(crate) fn set_cookie(
    name: &str,
    value: &str,
    attributes: &super::config::CookieAttributes,
    seconds: i64,
    now: i64,
) -> String {
    use cookie::time::{Duration, OffsetDateTime};
    use cookie::{Cookie, SameSite};

    let mut cookie = Cookie::build((name.to_owned(), value.to_owned()))
        .path(attributes.path.clone())
        .secure(attributes.secure)
        .http_only(attributes.http_only)
        .partitioned(attributes.partitioned)
        .build();

    if let Some(domain) = &attributes.domain {
        cookie.set_domain(domain.clone());
    }
    cookie.set_same_site(match attributes.same_site.as_deref() {
        Some("strict") => Some(SameSite::Strict),
        Some("none") => Some(SameSite::None),
        Some("lax") => Some(SameSite::Lax),
        _ => None,
    });
    if !attributes.expire_on_close {
        cookie.set_max_age(Duration::seconds(seconds));
        if let Ok(expires) = OffsetDateTime::from_unix_timestamp(now + seconds) {
            cookie.set_expires(expires);
        }
    }

    cookie.encoded().to_string()
}

/// The store couldn't be read or written, such as when the database is down.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("the PHP session store failed")]
    Framework(laravel::Error),
    #[error("the PHP session store failed")]
    Backend(Box<dyn std::error::Error + Send + Sync>),
    #[error("the PHP session cookie is invalid")]
    InvalidCookie,
}

impl std::fmt::Debug for StoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, formatter)
    }
}

impl StoreError {
    pub fn backend(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Backend(Box::new(error))
    }
}
