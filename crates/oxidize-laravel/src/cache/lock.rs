//! `Cache::lock()` on the PHP app's `redis` and `database` stores, so a lock taken by one app
//! blocks the other (`Illuminate/Cache/RedisLock.php`, `Illuminate/Cache/DatabaseLock.php`).
//!
//! ```ignore
//! let lock = cache.lock("wallet:42", Duration::from_secs(10))?;
//! if lock.acquire().await? {
//!     // Credit the wallet. PHP's Cache::lock('wallet:42') can't be taken meanwhile...
//!     lock.release().await?;
//! }
//! ```
//!
//! The owner is a random 16-character string, as `Str::random()` makes in `Lock::__construct`.
//! Hand it to the other app (a queued job, for example) and release it there with
//! `restore_lock(name, owner)` / `Cache::restoreLock($name, $owner)`.

use std::time::Duration;

use super::{Backend, PhpCacheStore};

/// A lock on a PHP cache store. Dropping it doesn't release it: call [`PhpLock::release`], or
/// it stays held until its duration passes, as in PHP.
#[derive(Debug, Clone)]
pub struct PhpLock {
    store: PhpCacheStore,
    /// The prefixed key: the store's prefix and the name (`RedisStore::lock`, `DatabaseStore::lock`).
    key: String,
    seconds: u64,
    owner: String,
}

impl PhpCacheStore {
    /// `Cache::store($name)->lock($name, $seconds)`, with a new random owner. A zero duration
    /// never expires on Redis and lasts the store's `lock_timeout` on the database, as in PHP.
    pub fn lock(&self, name: &str, duration: Duration) -> PhpLock {
        self.lock_owned_by(name, duration, crate::queue::random_string(16))
    }

    /// `Cache::store($name)->restoreLock($name, $owner)`: the lock another process holds, to
    /// release it here.
    pub fn restore_lock(&self, name: &str, owner: &str) -> PhpLock {
        self.lock_owned_by(name, Duration::ZERO, owner.to_owned())
    }

    fn lock_owned_by(&self, name: &str, duration: Duration, owner: String) -> PhpLock {
        let prefix = match &self.backend {
            Backend::Redis { prefix, .. } | Backend::Database { prefix, .. } => prefix,
        };

        PhpLock {
            store: self.clone(),
            key: format!("{prefix}{name}"),
            // PHP counts whole seconds; round a part of one up, so only a zero duration means
            // "no duration"...
            seconds: duration.as_secs() + u64::from(duration.subsec_nanos() > 0),
            owner,
        }
    }
}

impl PhpLock {
    /// The owner token, for [`PhpCacheStore::restore_lock`] or PHP's `restoreLock()`.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Takes the lock if nobody else holds it, and says whether it did. The owner taking it again
    /// refreshes its duration on the database store, as `DatabaseLock::acquire()` does.
    pub async fn acquire(&self) -> laravel::Result<bool> {
        match &self.store.backend {
            #[cfg(feature = "redis")]
            Backend::Redis {
                lock_connection, ..
            } => {
                let lock_connection = redis_lock_connection(lock_connection)?;
                // RedisLock::acquire(): SET NX with EX, or SETNX for a lock without a duration...
                let connection = laravel::redis::connection(lock_connection)?;
                if self.seconds > 0 {
                    let set: Option<String> = connection
                        .command("SET")
                        .arg(&self.key)
                        .arg(&self.owner)
                        .arg("EX")
                        .arg(self.seconds)
                        .arg("NX")
                        .await?;
                    Ok(set.is_some())
                } else {
                    let set: i64 = connection
                        .command("SETNX")
                        .arg(&self.key)
                        .arg(&self.owner)
                        .await?;
                    Ok(set == 1)
                }
            }
            #[cfg(feature = "database")]
            Backend::Database { lock_timeout, .. } => {
                use laravel::db::{col, values};

                // DatabaseLock::expiresAt(): a zero duration uses the store's lock_timeout...
                let seconds = if self.seconds > 0 {
                    self.seconds
                } else {
                    *lock_timeout
                };
                let now = super::unix_now();
                let expiration = now.saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX));

                // DatabaseLock::acquire(): insert, or else take the row over if this owner holds
                // it or it has expired. PHP's lottery prunes expired rows, so Rust doesn't.
                let inserted = self
                    .table()
                    .insert_or_ignore(values! {
                        key: self.key.clone(),
                        owner: self.owner.clone(),
                        expiration: expiration,
                    })
                    .await?;
                if inserted > 0 {
                    return Ok(true);
                }

                let updated = self
                    .table()
                    .filter(col("key").eq(self.key.clone()))
                    .filter(col("owner").eq(self.owner.clone()) | col("expiration").le(now))
                    .update(values! { owner: self.owner.clone(), expiration: expiration })
                    .await?;
                Ok(updated > 0)
            }
            #[allow(unreachable_patterns)]
            _ => unreachable!("stores are built only for enabled features"),
        }
    }

    /// Releases the lock if this owner holds it, and says whether it did. Another owner's lock
    /// stays held.
    pub async fn release(&self) -> laravel::Result<bool> {
        match &self.store.backend {
            #[cfg(feature = "redis")]
            Backend::Redis {
                lock_connection, ..
            } => {
                let lock_connection = redis_lock_connection(lock_connection)?;
                // LuaScripts::releaseLock(). PhpRedisLock packs the owner with the connection's
                // serializer and compression, which Oxidize supports only when they are off, the
                // phpredis default...
                let released: i64 = laravel::redis::connection(lock_connection)?
                    .command("EVAL")
                    .arg(RELEASE_LOCK)
                    .arg(1)
                    .arg(&self.key)
                    .arg(&self.owner)
                    .await?;
                Ok(released > 0)
            }
            #[cfg(feature = "database")]
            Backend::Database { .. } => {
                use laravel::db::col;

                // DatabaseLock::release()...
                let deleted = self
                    .table()
                    .filter(col("key").eq(self.key.clone()) & col("owner").eq(self.owner.clone()))
                    .delete()
                    .await?;
                Ok(deleted > 0)
            }
            #[allow(unreachable_patterns)]
            _ => unreachable!("stores are built only for enabled features"),
        }
    }

    /// Releases the lock whoever holds it (`forceRelease()`).
    pub async fn force_release(&self) -> laravel::Result<()> {
        match &self.store.backend {
            #[cfg(feature = "redis")]
            Backend::Redis {
                lock_connection, ..
            } => {
                let lock_connection = redis_lock_connection(lock_connection)?;
                let _: i64 = laravel::redis::connection(lock_connection)?
                    .command("DEL")
                    .arg(&self.key)
                    .await?;
                Ok(())
            }
            #[cfg(feature = "database")]
            Backend::Database { .. } => {
                use laravel::db::col;

                self.table()
                    .filter(col("key").eq(self.key.clone()))
                    .delete()
                    .await?;
                Ok(())
            }
            #[allow(unreachable_patterns)]
            _ => unreachable!("stores are built only for enabled features"),
        }
    }

    #[cfg(feature = "database")]
    fn table(&self) -> laravel::db::Builder {
        let Backend::Database {
            lock_connection,
            lock_table,
            ..
        } = &self.store.backend
        else {
            unreachable!("only the database store has a lock table");
        };

        let query = laravel::db::table(lock_table.clone());
        match lock_connection {
            Some(connection) => query.connection(connection.clone()),
            None => query,
        }
    }
}

/// The Rust connection for the store's lock connection.
#[cfg(feature = "redis")]
fn redis_lock_connection(connection: &Option<String>) -> laravel::Result<&str> {
    connection.as_deref().ok_or_else(|| {
        laravel::Error::msg(
            "the manifest doesn't say which Redis connection the PHP cache locks use: run `php artisan oxidize:manifest` in the PHP app",
        )
    })
}

/// `LuaScripts::releaseLock()`.
#[cfg(feature = "redis")]
const RELEASE_LOCK: &str = r#"if redis.call("get",KEYS[1]) == ARGV[1] then
    return redis.call("del",KEYS[1])
else
    return 0
end"#;
