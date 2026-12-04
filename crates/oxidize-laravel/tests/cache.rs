//! `PhpCache` and `PhpThrottle` against `fixtures/cache/`, which PHP's own cache stores and
//! `ThrottleRequests` wrote.

mod common;

use common::{base64, fixture, str};
use oxidize_laravel::PhpValue;
use oxidize_laravel::cache::{decode_database, decode_redis, encode_database, redis_value};
use serde_json::Value;

/// What `Cache::get()` returned in PHP, as Oxidize reads it: numbers the Redis store keeps as
/// text come back as numbers, and binary strings are base64 in the fixture.
fn php_get(value: &Value) -> Value {
    match value {
        Value::String(text) => text
            .parse::<i64>()
            .map(Value::from)
            .or_else(|_| text.parse::<f64>().map(Value::from))
            .unwrap_or_else(|_| value.clone()),
        other => other.clone(),
    }
}

#[test]
fn writes_and_reads_redis_values_like_php() {
    let cache = fixture("cache/redis.json");

    for (name, entry) in cache["entries"].as_object().unwrap() {
        let raw = base64(str(entry, "/raw_base64"));
        let value = decode_redis(&raw).unwrap_or_else(|| panic!("{name} decodes"));

        // RedisStore::serialize() of the value PHP read back gives the same bytes...
        assert_eq!(redis_value(&value), raw, "{name}");

        if name == "binary" {
            assert_eq!(value, PhpValue::String(base64(str(entry, "/get/base64"))));
        } else if name != "numeric_string" {
            let json = value.to_json().unwrap();
            assert!(
                common::json_eq(&json, &php_get(&entry["get"])),
                "{name}: {json}"
            );
        }
    }

    // A numeric string is stored as a number, so it reads back as one...
    assert_eq!(
        decode_redis(&base64(str(&cache, "/entries/numeric_string/raw_base64"))),
        Some(PhpValue::Int(42))
    );
}

#[test]
fn writes_and_reads_database_values_like_php() {
    let cache = fixture("cache/database.json");
    assert_eq!(str(&cache, "/database_driver"), "sqlite");

    for (name, entry) in cache["entries"].as_object().unwrap() {
        let stored = str(entry, "/value");
        let value = decode_database(stored, true).unwrap_or_else(|| panic!("{name} decodes"));

        assert_eq!(encode_database(&value, true), stored, "{name}");

        if name == "binary" {
            assert_eq!(value, PhpValue::String(base64(str(entry, "/get/base64"))));
        } else {
            let json = value.to_json().unwrap();
            assert!(common::json_eq(&json, &entry["get"]), "{name}: {json}");
        }
    }

    // MySQL and SQL Server never base64-encode...
    let binary = decode_database(str(&cache, "/entries/binary/value"), true).unwrap();
    assert!(encode_database(&binary, false).starts_with("s:6:\""));
}

#[cfg(feature = "database-sqlite")]
mod database {
    use std::time::Duration;

    use laravel::db::{self, col, values};
    use laravel::prelude::*;
    use laravel::testing::prelude::*;
    use oxidize_laravel::{OxidizeServiceProvider, PhpCache, PhpLimit, PhpThrottle};
    use serde_json::{Value, json};

    use super::common::{fixture, str};

    pub(super) const SHADOW_KEY: &str = "base64:7xnv+qtYMN9HBaGiNNQN/UjBwlytt0INouezsv606LU=";

    async fn ok() -> &'static str {
        "ok"
    }

    fn configure(name: &str) -> laravel::foundation::ApplicationBuilder {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let database = std::env::temp_dir().join(format!(
            "oxidize-cache-{}-{name}-{number}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&database);

        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                (
                    "DATABASE_URL".to_owned(),
                    format!("sqlite://{}?mode=rwc", database.display()),
                ),
                ("OXIDIZE_APP_NAME".to_owned(), "Laravel".to_owned()),
                ("OXIDIZE_APP_KEY".to_owned(), SHADOW_KEY.to_owned()),
                ("OXIDIZE_SESSION_DRIVER".to_owned(), "database".to_owned()),
                ("OXIDIZE_CACHE_STORE".to_owned(), "database".to_owned()),
                ("OXIDIZE_DB_CONNECTION".to_owned(), "sqlite".to_owned()),
            ])
            .with_providers(|providers| {
                providers.add(OxidizeServiceProvider);
            })
            .with_routing(|routing, _| {
                routing.web(|route| {
                    route.get("/search", ok).middleware(PhpThrottle::new(3, 1));
                    route
                        .get("/prefixed", ok)
                        .middleware(PhpThrottle::new(3, 1).prefix("search"));
                    route.get("/api", ok).middleware(PhpThrottle::named(
                        "api",
                        PhpLimit::per_minute(3).by_user_or_ip(),
                    ));
                });
            })
    }

    fn cache_app() -> Application {
        configure("cache").create()
    }

    fn throttle_app() -> Application {
        configure("throttle").create()
    }

    pub(super) fn shadow_app() -> Application {
        configure("shadow").create()
    }

    pub(super) async fn tables_for_shadow() {
        tables().await;
    }

    /// Laravel's cache table (`0001_01_01_000001_create_cache_table.php`) and the session table
    /// the session middleware reads.
    async fn tables() {
        db::query!("CREATE TABLE cache (key varchar not null primary key, value text not null, expiration integer not null)")
            .statement()
            .await
            .unwrap();
        db::query!("CREATE TABLE sessions (id varchar not null primary key, user_id integer, ip_address varchar, user_agent text, payload text not null, last_activity integer not null)")
            .statement()
            .await
            .unwrap();
    }

    async fn stored(key: &str) -> Option<(String, i64)> {
        db::table("cache")
            .select(["value", "expiration"])
            .filter(col("key").eq(format!("laravel-cache-{key}")))
            .first()
            .await
            .unwrap()
    }

    #[laravel::test(app = cache_app)]
    async fn reads_and_writes_the_php_database_store(app: Application) {
        let _ = app;
        tables().await;
        let fixture = fixture("cache/database.json");
        let cache = laravel::resolve::<PhpCache>().await.unwrap();

        // Rows as PHP wrote them read back as PHP read them...
        for (name, entry) in fixture["entries"].as_object().unwrap() {
            db::table("cache")
                .insert(values! {
                    key: str(entry, "/stored_key").to_owned(),
                    value: str(entry, "/value").to_owned(),
                    expiration: i64::MAX / 2,
                })
                .await
                .unwrap();

            if name != "binary" {
                let value: Option<Value> = cache.get(str(entry, "/key")).await.unwrap();
                assert!(
                    super::common::json_eq(&value.unwrap(), &entry["get"]),
                    "{name}"
                );
            }
        }

        // ...and Rust writes the same rows...
        let map = &fixture["entries"]["map"];
        cache
            .put("rust:map", &map["get"], Duration::from_secs(600))
            .await
            .unwrap();
        let (value, expiration) = stored("rust:map").await.unwrap();
        assert_eq!(value, str(map, "/value"));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now + 599..=now + 601).contains(&expiration));

        assert!(
            cache
                .add("rust:added", "first", Duration::from_secs(60))
                .await
                .unwrap()
        );
        assert!(
            !cache
                .add("rust:added", "second", Duration::from_secs(60))
                .await
                .unwrap()
        );
        assert_eq!(
            cache.get::<String>("rust:added").await.unwrap().as_deref(),
            Some("first")
        );

        // DatabaseStore::incrementOrDecrement()...
        cache
            .put("rust:counter", &5, Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(cache.increment("rust:counter", 3).await.unwrap(), Some(8));
        assert_eq!(
            stored("rust:counter").await.unwrap().0,
            str(&fixture, "/increment/value")
        );
        assert_eq!(cache.increment("rust:missing", 1).await.unwrap(), None);

        // An expired row counts as missing, and add() replaces it...
        db::table("cache")
            .filter(col("key").eq("laravel-cache-rust:added"))
            .update(values! { expiration: 1_i64 })
            .await
            .unwrap();
        assert_eq!(cache.get::<String>("rust:added").await.unwrap(), None);
        assert!(
            cache
                .add("rust:added", "again", Duration::from_secs(60))
                .await
                .unwrap()
        );

        let remembered: Vec<i64> = cache
            .remember("rust:remembered", Duration::from_secs(60), async || {
                Ok(vec![1, 2])
            })
            .await
            .unwrap();
        assert_eq!(remembered, vec![1, 2]);
        let cached: Vec<i64> = cache
            .remember("rust:remembered", Duration::from_secs(60), async || {
                Ok(vec![3])
            })
            .await
            .unwrap();
        assert_eq!(cached, vec![1, 2]);

        assert!(cache.forget("rust:remembered").await.unwrap());
        assert!(!cache.has("rust:remembered").await.unwrap());
        assert!(cache.store("memcached").is_err());
    }

    /// The requests of one fixture case: three allowed, then a 429.
    async fn assert_matches_php(app: &Application, path: &str, case: &Value) {
        let mut statuses = Vec::new();
        for expected in case["responses"].as_array().unwrap() {
            let response = app.get(path).with_ip([203, 0, 113, 7]).await;
            response.assert_status(expected["status"].as_u64().unwrap() as u16);

            for (name, value) in expected["headers"].as_object().unwrap() {
                let actual = response.header(name).unwrap_or_default().to_owned();
                match name.as_str() {
                    // Both are clock times...
                    "Retry-After" | "X-RateLimit-Reset" => assert!(!actual.is_empty(), "{name}"),
                    _ => assert_eq!(actual, value.as_str().unwrap(), "{path} {name}"),
                }
            }
            statuses.push(response.status().as_u16());
        }

        // The same keys and values PHP wrote...
        for (key, value) in case["values"].as_object().unwrap() {
            let (raw, expiration) = stored(key)
                .await
                .unwrap_or_else(|| panic!("{path} wrote {key}"));
            let expected = value["raw"].as_str().unwrap();
            if key.ends_with(":timer") {
                assert!(raw.starts_with("i:") && raw.ends_with(';'), "{raw}");
                let ends: i64 = raw[2..raw.len() - 1].parse().unwrap();
                assert_eq!(ends, expiration, "{key}");
            } else {
                assert_eq!(raw, expected, "{key}");
            }
        }
        assert_eq!(statuses, vec![200, 200, 200, 429], "{path}");
    }

    #[laravel::test(app = throttle_app)]
    async fn counts_like_php_throttle_requests(app: Application) {
        tables().await;
        let cases = &fixture("cache/rate-limiter.json")["stores"]["database"]["cases"];

        assert_matches_php(&app, "/search", &cases["guest"]).await;
        assert_matches_php(&app, "/prefixed", &cases["prefixed_guest"]).await;
        assert_matches_php(&app, "/api", &cases["named_guest"]).await;

        let body = app
            .get("/api")
            .with_ip([203, 0, 113, 7])
            .header("accept", "application/json")
            .await;
        body.assert_status(429);
        assert_eq!(body.json(), json!({ "message": "Too Many Attempts." }));

        // A window whose timer expired starts over, as RateLimiter::tooManyAttempts() resets it...
        db::table("cache")
            .filter(col("key").like("%:timer"))
            .delete()
            .await
            .unwrap();
        app.get("/search")
            .with_ip([203, 0, 113, 7])
            .await
            .assert_ok();
    }
}

#[cfg(feature = "database-sqlite")]
mod shadow {
    use laravel::db::{self, col};
    use laravel::prelude::*;
    use laravel::testing::prelude::*;

    use super::database::{SHADOW_KEY, shadow_app, tables_for_shadow};

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    #[laravel::test(app = shadow_app)]
    async fn signed_copies_from_php_do_not_count(app: Application) {
        tables_for_shadow().await;
        let signed = oxidize_laravel::shadow::sign(SHADOW_KEY, "/search?q=mug", now());

        for _ in 0..3 {
            app.get("/search?q=mug")
                .with_ip([203, 0, 113, 7])
                .await
                .assert_ok();
        }
        // PHP counted the requests it copies, so Rust lets them through and leaves the counter...
        for _ in 0..2 {
            app.get("/search?q=mug")
                .with_ip([203, 0, 113, 7])
                .header("x-oxidize-shadow", &signed)
                .await
                .assert_ok();
        }
        let counter: Option<String> = db::table("cache")
            .filter(col("key").eq("laravel-cache-da15ed1a6fe5c8c880a768e31a9a97cebebd71ef"))
            .value("value")
            .await
            .unwrap();
        assert_eq!(counter.as_deref(), Some("i:3;"));

        // A signature for another path, or none, is an ordinary request...
        let other = oxidize_laravel::shadow::sign(SHADOW_KEY, "/other", now());
        app.get("/search?q=mug")
            .with_ip([203, 0, 113, 7])
            .header("x-oxidize-shadow", other)
            .await
            .assert_status(429);
    }
}
