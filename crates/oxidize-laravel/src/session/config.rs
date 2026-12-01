//! How the PHP application stores its sessions, read from the same environment variables and
//! with the same defaults as a Laravel 13 app's `config/session.php`, `config/cache.php` and
//! `config/database.php`.
//!
//! Every variable can be overridden with an `OXIDIZE_` prefix, which wins over the plain name.
//! The Rust app reads `SESSION_*`, `APP_NAME` and `REDIS_*` for its own session and Redis, so
//! whenever the two apps differ, set the PHP app's values as `OXIDIZE_SESSION_DRIVER`,
//! `OXIDIZE_SESSION_COOKIE`, and so on.

use std::fmt;
use std::path::PathBuf;

use laravel::str::Str;

/// Reads a variable: `OXIDIZE_{name}` first, then `{name}`.
struct Vars<'a>(&'a dyn Fn(&str) -> Option<String>);

impl Vars<'_> {
    /// PHP's `env()`: "null" and "(null)" mean unset, "empty" and "(empty)" mean "".
    fn get(&self, name: &str) -> Option<String> {
        let value = (self.0)(&format!("OXIDIZE_{name}")).or_else(|| (self.0)(name))?;

        match value.to_ascii_lowercase().as_str() {
            "null" | "(null)" => None,
            "empty" | "(empty)" => Some(String::new()),
            _ => Some(value),
        }
    }

    /// Variables only Oxidize reads, with no PHP equivalent.
    fn oxidize_only(&self, name: &str) -> Option<String> {
        (self.0)(&format!("OXIDIZE_{name}"))
    }

    /// PHP truthiness of an `env()` value: "true"/"false" are booleans, "", "0" are false.
    fn bool(&self, name: &str, default: bool) -> bool {
        self.get(name).map_or(default, |value| php_truthy(&value))
    }

    /// PHP's `(int)` cast: leading digits with an optional sign, 0 when there are none.
    fn int(&self, name: &str, default: i64) -> i64 {
        self.get(name).map_or(default, |value| php_int(&value))
    }
}

/// PHP truthiness of an `env()` value: "true"/"false" are booleans, "" and "0" are false.
fn php_truthy(value: &str) -> bool {
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "" | "0" | "false" | "(false)" | "empty" | "(empty)" | "null" | "(null)"
    )
}

fn php_int(value: &str) -> i64 {
    let value = value.trim_start();
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());

    digits[..end]
        .parse::<i64>()
        .map_or(0, |number| sign * number)
}

/// Where and how the PHP app stores sessions.
#[derive(Clone)]
pub struct PhpSessionConfig {
    /// `SESSION_DRIVER`, default `database`.
    pub driver: String,
    /// `SESSION_LIFETIME` in minutes, default 120.
    pub lifetime: i64,
    /// `SESSION_ENCRYPT`, default false.
    pub encrypt: bool,
    /// `SESSION_COOKIE`. `None` means the default derived from `APP_NAME`.
    pub cookie: Option<String>,
    /// `SESSION_TABLE`, default `sessions`.
    pub table: String,
    /// `SESSION_CONNECTION`: the PHP app's database or Redis connection name.
    pub connection: Option<String>,
    /// `SESSION_STORE`: the cache store for cache-based drivers.
    pub store: Option<String>,
    /// `APP_NAME`, default `laravel`.
    pub app_name: String,
    /// `REDIS_PREFIX`. `None` means the default derived from `APP_NAME`.
    pub redis_prefix: Option<String>,
    /// `CACHE_PREFIX`. `None` means the default derived from `APP_NAME`.
    pub cache_prefix: Option<String>,
    pub redis: PhpRedisConfig,
    /// `OXIDIZE_SESSION_FILES`: the PHP app's `storage/framework/sessions` directory. PHP has
    /// no variable for it (`storage_path('framework/sessions')`), so the file driver needs it.
    pub files: Option<PathBuf>,
    /// `OXIDIZE_SESSION_SERIALIZATION`: `php`, `json`, or `auto` (the default). PHP sets it in
    /// `config/session.php` with no variable.
    pub serialization: Serialization,
    /// `APP_KEY`.
    pub app_key: Option<String>,
    /// `APP_PREVIOUS_KEYS`, comma separated.
    pub app_previous_keys: Option<String>,
    /// `OXIDIZE_APP_CIPHER`. PHP has no `APP_CIPHER` (Laravel 13 hardcodes AES-256-CBC), and the
    /// Rust app's `APP_CIPHER` is its own, so only the prefixed name is read.
    pub app_cipher: Option<String>,
    /// `SESSION_EXPIRE_ON_CLOSE`, `SESSION_PATH`, `SESSION_DOMAIN`, `SESSION_SECURE_COOKIE`,
    /// `SESSION_HTTP_ONLY`, `SESSION_SAME_SITE` and `SESSION_PARTITIONED_COOKIE`: the attributes
    /// of cookies Oxidize sets, which only the cookie driver's writes do.
    pub cookie_attributes: CookieAttributes,
    /// `OXIDIZE_SESSION_WRITES`, default false: let Rust change PHP sessions. See the warning on
    /// [`PhpSession::put`](super::PhpSession::put).
    pub writes: bool,
    /// `OXIDIZE_AUTH_GUARD`, default `web`: the PHP guard `PhpAuth` reads, unless a
    /// `PhpAuthServiceProvider` names another.
    pub auth_guard: String,
    /// `OXIDIZE_AUTHENTICATE_SESSION`, default true: reject sessions whose password fingerprint
    /// no longer matches, as PHP's `AuthenticateSession` middleware does.
    pub authenticate_session: bool,
    /// `OXIDIZE_LOGIN_URL`: where `PhpAuth` sends guests, such as the PHP app's login page.
    /// Without it, guests get the framework's usual unauthenticated response.
    pub login_url: Option<String>,
}

/// The session cookie attributes from `config/session.php`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieAttributes {
    pub expire_on_close: bool,
    pub path: String,
    pub domain: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    /// `lax`, `strict`, `none`, or `None` for no attribute.
    pub same_site: Option<String>,
    pub partitioned: bool,
}

/// The PHP app's Redis connection settings (`config/database.php`, `redis.default` and
/// `redis.cache`).
#[derive(Clone)]
pub struct PhpRedisConfig {
    /// `REDIS_URL`. Its parts win over the others, as in `ConfigurationUrlParser`.
    pub url: Option<String>,
    /// `REDIS_HOST`, default `127.0.0.1`.
    pub host: String,
    /// `REDIS_PORT`, default 6379.
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    /// `REDIS_DB`, default 0, used by the `default` connection.
    pub database: u32,
    /// `REDIS_CACHE_DB`, default 1, used by the `cache` connection.
    pub cache_database: u32,
}

/// How session payloads are serialized (`session.serialization`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Serialization {
    Php,
    Json,
    /// Detect from the payload: PHP's `serialize()` of an array starts with `a:`, JSON with `{`
    /// or `[`.
    Auto,
}

impl PhpSessionConfig {
    /// Reads the configuration from the Rust app's environment.
    pub fn from_env(env: &laravel::config::Env) -> Self {
        Self::from_lookup(|name| env.get::<String>(name))
    }

    /// Reads the configuration through any variable lookup, such as a map in tests.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let vars = Vars(&lookup);
        let optional = |name| vars.get(name).filter(|value: &String| !value.is_empty());

        Self {
            driver: vars
                .get("SESSION_DRIVER")
                .unwrap_or_else(|| "database".to_owned()),
            lifetime: vars.int("SESSION_LIFETIME", 120),
            encrypt: vars.bool("SESSION_ENCRYPT", false),
            cookie: vars.get("SESSION_COOKIE"),
            table: vars
                .get("SESSION_TABLE")
                .unwrap_or_else(|| "sessions".to_owned()),
            connection: optional("SESSION_CONNECTION"),
            store: optional("SESSION_STORE"),
            app_name: vars.get("APP_NAME").unwrap_or_else(|| "laravel".to_owned()),
            redis_prefix: vars.get("REDIS_PREFIX"),
            cache_prefix: vars.get("CACHE_PREFIX"),
            redis: PhpRedisConfig {
                url: optional("REDIS_URL"),
                host: vars
                    .get("REDIS_HOST")
                    .unwrap_or_else(|| "127.0.0.1".to_owned()),
                port: u16::try_from(vars.int("REDIS_PORT", 6379)).unwrap_or(6379),
                username: optional("REDIS_USERNAME"),
                password: optional("REDIS_PASSWORD"),
                database: u32::try_from(vars.int("REDIS_DB", 0)).unwrap_or(0),
                cache_database: u32::try_from(vars.int("REDIS_CACHE_DB", 1)).unwrap_or(1),
            },
            files: vars.oxidize_only("SESSION_FILES").map(PathBuf::from),
            serialization: match vars.oxidize_only("SESSION_SERIALIZATION").as_deref() {
                Some("php") => Serialization::Php,
                Some("json") => Serialization::Json,
                _ => Serialization::Auto,
            },
            app_key: optional("APP_KEY"),
            app_previous_keys: optional("APP_PREVIOUS_KEYS"),
            app_cipher: vars.oxidize_only("APP_CIPHER"),
            cookie_attributes: CookieAttributes {
                expire_on_close: vars.bool("SESSION_EXPIRE_ON_CLOSE", false),
                path: vars.get("SESSION_PATH").unwrap_or_else(|| "/".to_owned()),
                domain: optional("SESSION_DOMAIN"),
                secure: vars.bool("SESSION_SECURE_COOKIE", false),
                http_only: vars.bool("SESSION_HTTP_ONLY", true),
                same_site: match vars.get("SESSION_SAME_SITE") {
                    None => Some("lax".to_owned()),
                    Some(value) if value.is_empty() => None,
                    Some(value) => Some(value.to_ascii_lowercase()),
                },
                partitioned: vars.bool("SESSION_PARTITIONED_COOKIE", false),
            },
            writes: vars
                .oxidize_only("SESSION_WRITES")
                .is_some_and(|value| php_truthy(&value)),
            auth_guard: vars
                .oxidize_only("AUTH_GUARD")
                .unwrap_or_else(|| "web".to_owned()),
            authenticate_session: vars
                .oxidize_only("AUTHENTICATE_SESSION")
                .is_none_or(|value| php_truthy(&value)),
            login_url: vars.oxidize_only("LOGIN_URL").filter(|url| !url.is_empty()),
        }
    }

    /// The session cookie's name: `SESSION_COOKIE`, or `Str::slug(APP_NAME).'-session'`.
    pub fn cookie_name(&self) -> Result<String, ConfigError> {
        match &self.cookie {
            Some(cookie) => Ok(cookie.clone()),
            None => Ok(format!("{}-session", self.app_slug("SESSION_COOKIE")?)),
        }
    }

    /// The phpredis key prefix: `REDIS_PREFIX`, or `Str::slug(APP_NAME).'-database-'`.
    pub fn redis_prefix(&self) -> Result<String, ConfigError> {
        match &self.redis_prefix {
            Some(prefix) => Ok(prefix.clone()),
            None => Ok(format!("{}-database-", self.app_slug("REDIS_PREFIX")?)),
        }
    }

    /// The cache key prefix: `CACHE_PREFIX`, or `Str::slug(APP_NAME).'-cache-'`.
    pub fn cache_prefix(&self) -> Result<String, ConfigError> {
        match &self.cache_prefix {
            Some(prefix) => Ok(prefix.clone()),
            None => Ok(format!("{}-cache-", self.app_slug("CACHE_PREFIX")?)),
        }
    }

    fn app_slug(&self, variable: &'static str) -> Result<String, ConfigError> {
        php_slug(&self.app_name).ok_or(ConfigError::AppNameNotTransliterable { variable })
    }
}

impl fmt::Debug for PhpSessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhpSessionConfig")
            .field("driver", &self.driver)
            .field("lifetime", &self.lifetime)
            .field("encrypt", &self.encrypt)
            .field("cookie", &self.cookie)
            .field("table", &self.table)
            .field("connection", &self.connection)
            .field("store", &self.store)
            .field("app_name", &self.app_name)
            .field("files", &self.files)
            .field("serialization", &self.serialization)
            .field("cookie_attributes", &self.cookie_attributes)
            .field("writes", &self.writes)
            .field("auth_guard", &self.auth_guard)
            .field("authenticate_session", &self.authenticate_session)
            .field("login_url", &self.login_url)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PhpRedisConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhpRedisConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("cache_database", &self.cache_database)
            .finish_non_exhaustive()
    }
}

impl PhpRedisConfig {
    /// The URL and database of a PHP Redis connection, `default` or `cache`.
    pub fn connection(&self, name: &str) -> Result<(String, u32), ConfigError> {
        let database = match name {
            "default" => self.database,
            "cache" => self.cache_database,
            name => return Err(ConfigError::UnknownRedisConnection(name.to_owned())),
        };

        let Some(url) = &self.url else {
            let credentials = match (&self.username, &self.password) {
                (Some(user), Some(password)) => format!("{}:{}@", encode(user), encode(password)),
                (None, Some(password)) => format!(":{}@", encode(password)),
                (Some(user), None) => format!("{}@", encode(user)),
                (None, None) => String::new(),
            };
            return Ok((
                format!("redis://{credentials}{}:{}", self.host, self.port),
                database,
            ));
        };

        // phpredis spells TLS as tls://, the Rust client as rediss://...
        let url = match url.split_once("://") {
            Some(("tls", rest)) => format!("rediss://{rest}"),
            Some(("tcp", rest)) => format!("redis://{rest}"),
            _ => url.clone(),
        };

        // A database in the URL's path wins over REDIS_DB, as in ConfigurationUrlParser...
        let (scheme, rest) = url.split_once("://").ok_or(ConfigError::InvalidRedisUrl)?;
        match rest.split_once('/') {
            Some((authority, path)) if !path.is_empty() => {
                let database = path.parse().map_err(|_| ConfigError::InvalidRedisUrl)?;
                Ok((format!("{scheme}://{authority}"), database))
            }
            Some((authority, _)) => Ok((format!("{scheme}://{authority}"), database)),
            None => Ok((url.clone(), database)),
        }
    }
}

/// Percent-encodes a URL credential.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// `Str::slug($title)` with the default `-` separator and English transliteration.
///
/// PHP transliterates with voku/portable-ascii. This uses Laravel for Rust's `ascii()` instead,
/// which agrees on the Latin and Cyrillic examples in `fixtures/cookies.json`. It doesn't agree on
/// Greek ("Αθήνα" is "athina" in PHP, "athena" here), so names with Greek or any other script
/// return `None`, and the caller asks for the value explicitly rather than guessing.
pub fn php_slug(title: &str) -> Option<String> {
    let supported = |c: char| {
        c.is_ascii() || matches!(c as u32, 0x00C0..=0x024F | 0x0400..=0x04FF | 0x1E00..=0x1EFF)
    };
    if !title.chars().all(supported) {
        return None;
    }

    let ascii = title.ascii();

    // Turn runs of underscores into the separator, then '@' into "-at-"...
    let with_words = collapse_underscore_runs(&ascii).replace('@', "-at-");

    // Keep only the separator, letters, digits and whitespace, lowercased...
    let kept: String = with_words
        .to_lowercase()
        .chars()
        .filter(|c| *c == '-' || c.is_alphanumeric() || is_pcre_space(*c))
        .collect();

    // Replace runs of separators and whitespace with a single separator, then trim it...
    let mut slug = String::with_capacity(kept.len());
    for c in kept.chars() {
        if c == '-' || is_pcre_space(c) {
            if !slug.ends_with('-') {
                slug.push('-');
            }
        } else {
            slug.push(c);
        }
    }

    Some(slug.trim_matches('-').to_owned())
}

/// `preg_replace('![_]+!u', '-', $title)`.
fn collapse_underscore_runs(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut previous_underscore = false;
    for c in value.chars() {
        if c == '_' {
            if !previous_underscore {
                out.push('-');
            }
            previous_underscore = true;
        } else {
            out.push(c);
            previous_underscore = false;
        }
    }

    out
}

/// PCRE's `\s`: space, tab, newline, vertical tab, form feed and carriage return.
fn is_pcre_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

/// The configuration can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    #[error(
        "APP_NAME has characters Oxidize can't transliterate exactly like PHP's Str::slug(); set {variable} (or OXIDIZE_{variable}) to the PHP app's value"
    )]
    AppNameNotTransliterable { variable: &'static str },
    #[error(
        "unsupported PHP session driver {0:?}; Oxidize reads database, redis, file and cookie sessions. If SESSION_DRIVER is the Rust app's own setting, set OXIDIZE_SESSION_DRIVER to the PHP app's driver"
    )]
    UnsupportedDriver(String),
    #[error("the {driver} session driver needs oxidize-laravel's {features} feature")]
    MissingFeature {
        driver: &'static str,
        features: &'static str,
    },
    #[error(
        "the file session driver needs OXIDIZE_SESSION_FILES, the PHP app's storage/framework/sessions directory"
    )]
    MissingFilesPath,
    #[error(
        "SESSION_STORE={0:?} isn't supported; the redis session driver reads the default `redis` cache store"
    )]
    UnsupportedStore(String),
    #[error(
        "the PHP Redis connection {0:?} isn't one Oxidize knows (default or cache); set OXIDIZE_REDIS_URL with the database in its path"
    )]
    UnknownRedisConnection(String),
    #[error("REDIS_URL isn't a valid Redis URL")]
    InvalidRedisUrl,
    #[error("the PHP app's key is invalid: {0}")]
    Key(#[from] crate::encryption::KeyError),
}
