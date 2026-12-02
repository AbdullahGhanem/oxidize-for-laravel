use std::net::IpAddr;
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use laravel::config::{Config, Env};
use laravel::console::{Console, command};
use laravel::http::client::{self, reqwest};
use serde::Deserialize;
use sha2::Sha256;

#[cfg(feature = "redis")]
use crate::queue::PhpQueue;
use crate::queue::PhpQueueConfig;
use crate::session::{PhpSessionConfig, PhpSessions};
use crate::{AppKey, PhpEncrypter};

struct HandshakeConfig {
    url: Option<String>,
    secret: Option<String>,
}

pub(crate) fn configure(config: &mut Config, env: &Env) {
    config.set(HandshakeConfig {
        url: env.get("OXIDIZE_HANDSHAKE_URL"),
        secret: env.get("OXIDIZE_HANDSHAKE_SECRET"),
    });
}

#[derive(Deserialize)]
struct Handshake {
    challenge: String,
    session_driver: String,
    session_cookie: String,
    session_table: Option<String>,
    session_files: Option<String>,
    redis_prefix: String,
    cache_prefix: String,
    rust_queue: Queue,
    php_queues: Vec<Queue>,
    migrations: Option<Vec<String>>,
    /// The hash of the manifest PHP would write now (Oxidize 0.2 and later).
    #[serde(default)]
    manifest_hash: Option<String>,
}

#[derive(Deserialize)]
struct Queue {
    driver: String,
    queue: String,
    table: Option<String>,
}

/// Check access to Laravel PHP and the Oxidize session and queue stores.
#[command("oxidize:doctor")]
pub async fn doctor(console: &mut Console) -> u8 {
    let config = laravel::config();
    let sessions = config.section::<PhpSessionConfig>();
    let queues = config.section::<PhpQueueConfig>();
    let handshake = handshake(config.section::<HandshakeConfig>()).await;
    let mut passed = true;

    let verified = match handshake {
        Ok((challenge, php)) => {
            report(
                console,
                &mut passed,
                current_key(sessions, &php.challenge, &challenge),
                "PHP APP_KEY and cipher",
                "Match the current PHP key and cipher in APP_KEY and OXIDIZE_APP_CIPHER (or set OXIDIZE_APP_KEY).",
            );
            Some(php)
        }
        Err(fix) => {
            report(console, &mut passed, false, "PHP handshake", fix);
            None
        }
    };

    match &sessions.source {
        crate::session::ConfigSource::Manifest(path) => {
            let loaded = crate::manifest::Manifest::read(path).ok().map(|manifest| manifest.hash);
            let fresh = verified.as_ref().and_then(|php| php.manifest_hash.clone());
            report(
                console,
                &mut passed,
                fresh.is_none() || loaded == fresh,
                "Manifest (rust/oxidize.json)",
                "The PHP config changed since the manifest was written. Run php artisan oxidize:manifest in the PHP app, then restart this app.",
            );
        }
        crate::session::ConfigSource::Environment => console.line(
            "! No rust/oxidize.json: the PHP settings come from environment variables, which is deprecated. Run php artisan oxidize:manifest in the PHP app.",
        ),
    }
    if !sessions.deprecated.is_empty() {
        console.line(format!(
            "! {} override rust/oxidize.json and are deprecated.",
            sessions.deprecated.join(", ")
        ));
    }

    let session_store = within_timeout(session_reachable(sessions)).await;
    report(
        console,
        &mut passed,
        session_store
            && verified
                .as_ref()
                .is_some_and(|php| session_settings_match(sessions, php)),
        "PHP session store",
        "Match OXIDIZE_SESSION_DRIVER, OXIDIZE_SESSION_CONNECTION and the PHP table or file path. Check store access, driver features and OXIDIZE_REDIS_URL if using Redis.",
    );
    report(
        console,
        &mut passed,
        verified.as_ref().is_some_and(|php| {
            sessions
                .cookie_name()
                .as_ref()
                .is_ok_and(|name| *name == php.session_cookie)
        }),
        "PHP session cookie name",
        "Set OXIDIZE_SESSION_COOKIE to PHP's configured session.cookie.",
    );

    let redis_sessions = sessions.driver == "redis";
    let redis_queues = queues.php_connection == "redis" || queues.rust_driver == "redis";
    if redis_sessions || redis_queues {
        report(
            console,
            &mut passed,
            verified.as_ref().is_some_and(|php| {
                sessions
                    .redis_prefix()
                    .is_ok_and(|prefix| prefix == php.redis_prefix)
                    && (!redis_sessions
                        || sessions
                            .cache_prefix()
                            .is_ok_and(|prefix| prefix == php.cache_prefix))
            }),
            "Redis prefixes",
            "Match PHP's REDIS_PREFIX and, for sessions, its Redis session cache prefix in OXIDIZE_REDIS_PREFIX and OXIDIZE_CACHE_PREFIX.",
        );
    } else {
        console.line("✓ Redis prefixes (Redis is unused by the bridge)");
    }

    report(
        console,
        &mut passed,
        within_timeout(to_php_reachable(queues)).await
            && verified.as_ref().is_some_and(|php| {
                php.php_queues.iter().any(|entry| {
                    entry.driver == queues.php_connection
                        && (entry.driver != "database"
                            || entry.table.as_ref() == Some(&queues.php_database_table))
                        && entry.queue == queues.php_queue()
                })
            }),
        "Queue bridge from Rust to PHP",
        "Match OXIDIZE_PHP_QUEUE_CONNECTION and PHP's queue/table settings. Check the database connection or OXIDIZE_REDIS_URL, and use that queue in the PHP worker.",
    );
    report(
        console,
        &mut passed,
        within_timeout(from_php_reachable(queues)).await
            && verified.as_ref().is_some_and(|php| {
                let entry = &php.rust_queue;
                entry.driver == queues.rust_driver
                    && entry.queue == queues.rust_queue
                    && (entry.driver != "database"
                        || entry.table.as_ref() == Some(&queues.rust_table))
            }),
        "Queue bridge from PHP to Rust",
        "Match OXIDIZE_RUST_QUEUE_DRIVER, OXIDIZE_RUST_QUEUE_CONNECTION, OXIDIZE_RUST_QUEUE_TABLE and OXIDIZE_RUST_QUEUE in both apps. Check database access or OXIDIZE_REDIS_URL.",
    );

    check_migrations(console, verified.and_then(|php| php.migrations)).await;
    u8::from(!passed)
}

fn report(console: &mut Console, passed: &mut bool, ok: bool, label: &str, fix: &str) {
    if ok {
        console.line(format!("✓ {label}"));
    } else {
        *passed = false;
        console.line(format!("✗ {label}. {fix}"));
    }
}

async fn handshake(config: &HandshakeConfig) -> Result<(String, Handshake), &'static str> {
    let Some(url) = config
        .url
        .as_ref()
        .and_then(|url| reqwest::Url::parse(url).ok())
    else {
        return Err(
            "Set OXIDIZE_HANDSHAKE_URL to the direct PHP loopback URL ending in /oxidize/handshake.",
        );
    };
    let loopback = match url.host_str() {
        Some("localhost") => true,
        Some(host) => host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback()),
        None => false,
    };
    if !loopback
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/oxidize/handshake"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Use a direct localhost or loopback /oxidize/handshake URL without credentials or query parameters.",
        );
    }
    let Some(secret) = config.secret.as_ref().filter(|secret| secret.len() >= 32) else {
        return Err(
            "Set OXIDIZE_HANDSHAKE_SECRET to the same random secret (at least 32 characters) in both apps.",
        );
    };

    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce)
        .map_err(|_| "The operating system could not supply a random challenge.")?;
    let challenge = format!("{}.{}", crate::session::unix_now(), hex::encode(nonce));
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(b"oxidize-handshake-v1\n");
    mac.update(challenge.as_bytes());
    let signature = hex::encode(mac.finalize().into_bytes());

    let response = client::get(url.as_str())
        .configure_transport(|transport| {
            transport
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
        })
        .timeout(Duration::from_secs(5))
        .accept_json()
        .header("X-Oxidize-Challenge", &challenge)
        .header("X-Oxidize-Signature", &signature)
        .await
        .map_err(
            |_| "Start PHP on the configured loopback address and run php artisan oxidize:install.",
        )?;
    if !response.successful() {
        return Err(
            "Enable the route in PHP's local environment, match OXIDIZE_HANDSHAKE_SECRET, and check the system clocks.",
        );
    }
    let php = response
        .json()
        .map_err(|_| "Check that the URL serves the Oxidize PHP handshake.")?;
    Ok((challenge, php))
}

fn current_key(config: &PhpSessionConfig, encrypted: &str, challenge: &str) -> bool {
    // Previous keys must not make a stale current key pass.
    AppKey::from_env(
        config.app_key.as_deref().unwrap_or_default(),
        config.app_cipher.as_deref(),
        None,
    )
    .ok()
    .and_then(|key| PhpEncrypter::new(key).decrypt_string(encrypted).ok())
    .is_some_and(|value| value == challenge.as_bytes())
}

async fn within_timeout(probe: impl Future<Output = bool>) -> bool {
    tokio::time::timeout(Duration::from_secs(5), probe)
        .await
        .unwrap_or(false)
}

fn session_settings_match(config: &PhpSessionConfig, php: &Handshake) -> bool {
    if config.driver != php.session_driver {
        return false;
    }
    match config.driver.as_str() {
        "database" => php.session_table.as_ref() == Some(&config.table),
        "file" => config
            .files
            .as_ref()
            .and_then(|path| path.canonicalize().ok())
            .is_some_and(|path| path.to_str() == php.session_files.as_deref()),
        _ => true,
    }
}

async fn session_reachable(config: &PhpSessionConfig) -> bool {
    match config.driver.as_str() {
        "file" => match &config.files {
            Some(path) => tokio::fs::read_dir(path).await.is_ok(),
            None => false,
        },
        "cookie" => PhpSessions::new(config).is_ok(),
        "database" => {
            table_reachable(
                config.connection.as_deref(),
                &config.table,
                &["id", "payload", "last_activity"],
            )
            .await
        }
        #[cfg(feature = "redis")]
        "redis" => {
            let Ok(connection) = laravel::redis::connection(crate::session::REDIS_CONNECTION)
            else {
                return false;
            };
            let (Ok(redis), Ok(cache)) = (config.redis_prefix(), config.cache_prefix()) else {
                return false;
            };
            let key = format!("{redis}{cache}{}", crate::queue::uuid_v4());
            let result: laravel::Result<Option<Vec<u8>>> = connection.command("GET").arg(key).await;
            result.is_ok()
        }
        _ => false,
    }
}

async fn to_php_reachable(config: &PhpQueueConfig) -> bool {
    match config.php_connection.as_str() {
        "database" => {
            table_reachable(
                config.php_database_connection.as_deref(),
                &config.php_database_table,
                QUEUE_COLUMNS,
            )
            .await
        }
        #[cfg(feature = "redis")]
        "redis" if laravel::resolve::<PhpQueue>().await.is_ok() => {
            let Ok(prefix) = config.redis_prefix() else {
                return false;
            };
            let key = format!("{prefix}queues:{}", config.php_queue());
            redis_list_reachable(crate::queue::PHP_QUEUE_REDIS, &key).await
        }
        _ => false,
    }
}

async fn from_php_reachable(config: &PhpQueueConfig) -> bool {
    match config.rust_driver.as_str() {
        "database" => {
            table_reachable(
                config.rust_connection.as_deref(),
                &config.rust_table,
                QUEUE_COLUMNS,
            )
            .await
        }
        #[cfg(feature = "redis")]
        "redis" => {
            let Ok(manager) = laravel::resolve::<laravel::redis::RedisManager>().await else {
                return false;
            };
            let Ok((url, database)) = config
                .redis
                .connection(config.rust_connection.as_deref().unwrap_or("default"))
            else {
                return false;
            };
            let Ok(prefix) = config.redis_prefix() else {
                return false;
            };
            let name = crate::queue::RUST_QUEUE_REDIS;
            manager.add_connection(
                name,
                laravel::config::redis::ConnectionConfig::new(url).database(database),
            );
            let key = format!("{prefix}oxidize:messages:{}", config.rust_queue);
            redis_list_reachable(name, &key).await
        }
        _ => false,
    }
}

const QUEUE_COLUMNS: &[&str] = &[
    "id",
    "queue",
    "payload",
    "attempts",
    "reserved_at",
    "available_at",
    "created_at",
];

async fn table_reachable(connection: Option<&str>, table: &str, columns: &[&str]) -> bool {
    #[cfg(feature = "database")]
    {
        let Ok(db) = super::database(connection) else {
            return false;
        };
        let columns: Vec<_> = columns
            .iter()
            .map(|column| format!("{table}.{column}"))
            .collect();
        db.table(table)
            .select(columns)
            .limit(0)
            .get::<String>()
            .await
            .is_ok()
    }
    #[cfg(not(feature = "database"))]
    {
        let _ = (connection, table, columns);
        false
    }
}

#[cfg(feature = "redis")]
async fn redis_list_reachable(connection: &str, key: &str) -> bool {
    let Ok(connection) = laravel::redis::connection(connection) else {
        return false;
    };
    let length: laravel::Result<u64> = connection.command("LLEN").arg(key).await;
    length.is_ok()
}

async fn check_migrations(console: &mut Console, php: Option<Vec<String>>) {
    #[cfg(feature = "database")]
    if let Some(php) = php {
        if php.is_empty() {
            console.line("✓ PHP uses a migration history table other than Rust's migrations table");
            return;
        }
        if let Ok(Ok(Some(rust))) = tokio::time::timeout(Duration::from_secs(5), migrations()).await
        {
            if php == rust {
                console.line("WARN Both apps point at the same migrations table. PHP owns the shared schema. Keep Rust migrate off the PHP database or give Rust its own database or schema for Rust-owned tables.");
            } else {
                console.line("✓ Separate migration history tables");
            }
            return;
        }
    }
    #[cfg(not(feature = "database"))]
    let _ = php;
    console.line("WARN Could not compare migration history tables. Verify that Rust migrate targets a separate database or schema.");
}

#[cfg(feature = "database")]
async fn migrations() -> laravel::Result<Option<Vec<String>>> {
    use laravel::db::{Driver, query};

    let db = super::database(None)?;
    let identity = match db.driver() {
        Driver::Sqlite => {
            let Some(path) = query!(
                &db,
                "select file from pragma_database_list where name = 'main'"
            )
            .scalar::<String>()
            .await?
            .filter(|path| !path.is_empty()) else {
                return Ok(None);
            };
            let path = std::fs::canonicalize(&path)
                .map_or(path, |path| path.to_string_lossy().into_owned());
            vec!["sqlite".to_owned(), path]
        }
        Driver::MySql | Driver::MariaDb => {
            let Some(row) = query!(
                &db,
                "select @@hostname as host, cast(@@port as char) as port,
                database() as db, cast(@@server_id as char) as server_id"
            )
            .select_one()
            .await?
            else {
                return Ok(None);
            };
            vec![
                "mysql".to_owned(),
                row.try_get("host")?,
                row.try_get("port")?,
                row.try_get("db")?,
                row.try_get("server_id")?,
            ]
        }
        Driver::Postgres => {
            let Some(row) = query!(&db, "select current_database() as db, current_setting('port') as port,
                extract(epoch from pg_postmaster_start_time())::text as started,
                coalesce((select n.nspname from pg_class c join pg_namespace n on n.oid = c.relnamespace
                    where c.oid = to_regclass('migrations')), current_schema()) as schema").select_one().await? else { return Ok(None) };
            vec![
                "pgsql".to_owned(),
                row.try_get("db")?,
                row.try_get("port")?,
                row.try_get("started")?,
                row.try_get("schema")?,
            ]
        }
    };
    Ok(Some(identity))
}
