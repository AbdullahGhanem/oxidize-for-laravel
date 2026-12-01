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

/// Reads PHP session payloads by session ID. Implementations never write.
pub trait PhpSessionStore: Send + Sync {
    fn read<'a>(
        &'a self,
        id: &'a str,
        context: &'a ReadContext<'a>,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, StoreError>>;
}

/// The cookies the browser sent, parsed the way PHP fills `$_COOKIE`: pairs split on `;`,
/// values URL-decoded with `+` as a space, and the first of two same-named cookies kept.
#[derive(Debug, Clone, Default)]
pub struct RequestCookies(HashMap<String, String>);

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
                let Some(value) = url_decode(value) else {
                    continue;
                };

                cookies.entry(name.to_owned()).or_insert(value);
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
}

/// `CacheBasedSessionHandler` over the `redis` cache store: the key is the phpredis prefix,
/// then the cache prefix, then the session ID. The value is the payload passed through PHP's
/// `serialize()` (`RedisStore::serialize`), and Redis expires it.
#[cfg(feature = "redis")]
pub struct RedisStore {
    /// The Rust-side connection Oxidize registers for the PHP app's Redis.
    pub connection: String,
    pub key_prefix: String,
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
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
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
}

/// `CookieSessionHandler`: an encrypted cookie named after the session ID, holding
/// `{"data": payload, "expires": unix}`.
pub struct CookieStore {
    pub encrypter: PhpEncrypter,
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
            let Ok(plaintext) = decrypt_php_cookie(&self.encrypter, id, value) else {
                return Ok(None);
            };

            #[derive(serde::Deserialize)]
            struct Cookie {
                data: String,
                expires: i64,
            }

            match serde_json::from_slice::<Cookie>(&plaintext) {
                Ok(cookie) if context.now <= cookie.expires => Ok(Some(cookie.data.into_bytes())),
                _ => Ok(None),
            }
        })
    }
}

/// The store couldn't be read, such as when the database is down.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("the PHP session store couldn't be read: {0}")]
    Framework(laravel::Error),
    #[error("the PHP session store couldn't be read: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl StoreError {
    pub fn backend(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Backend(Box::new(error))
    }
}
