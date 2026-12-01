//! Rust → PHP: genuine Laravel PHP queue jobs that run `Oxidize\Jobs\HandleRustMessage`.
//!
//! The payload is what `Illuminate\Queue\Queue::createPayload()` writes for that job, and the
//! command is `serialize()` of the job object as `SerializesModels::__serialize()` builds it.
//! `fixtures/queue/rust-message-{database,redis}.json` hold PHP's own output, which the tests
//! compare byte for byte.

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{Envelope, PhpQueueConfig};
use crate::php_serde::{self, PhpKey, PhpObject, PhpValue};

/// The PHP job class that runs messages from Rust.
pub const JOB_CLASS: &str = "Oxidize\\Jobs\\HandleRustMessage";

/// How a message is queued on the PHP side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhpJobOptions {
    /// The PHP queue connection's name, which the job records as its `connection`.
    pub connection: String,
    pub queue: String,
    /// The job's `$tries`, and the payload's `maxTries`.
    pub tries: Option<u32>,
    /// The job's `$backoff` in seconds, and the payload's `backoff`.
    pub backoff: Option<Vec<u64>>,
    pub delay: Option<Duration>,
}

/// `serialize($job)` for `HandleRustMessage`. `SerializesModels::__serialize()` keeps the
/// declared properties in order (`tries`, `backoff`, `message`, then the `Queueable` trait's
/// `connection`, `queue`, `delay`) and skips those still at their default.
pub fn command(message: &Envelope, options: &PhpJobOptions) -> Vec<u8> {
    let property = |name: &str, value: PhpValue| (PhpKey::String(name.as_bytes().to_vec()), value);
    let string = |value: &str| PhpValue::String(value.as_bytes().to_vec());
    let mut properties = Vec::new();

    if let Some(tries) = options.tries {
        properties.push(property("tries", PhpValue::Int(i64::from(tries))));
    }
    if let Some(backoff) = &options.backoff {
        let seconds = backoff
            .iter()
            .enumerate()
            .map(|(index, seconds)| (PhpKey::Int(index as i64), PhpValue::Int(*seconds as i64)))
            .collect();
        properties.push(property("backoff", PhpValue::Array(seconds)));
    }
    properties.push(property("message", message.to_php()));
    properties.push(property("connection", string(&options.connection)));
    properties.push(property("queue", string(&options.queue)));
    if let Some(delay) = options.delay {
        properties.push(property("delay", PhpValue::Int(delay.as_secs() as i64)));
    }

    php_serde::serialize(&PhpValue::Object(PhpObject {
        class: JOB_CLASS.as_bytes().to_vec(),
        properties,
    }))
}

/// Which PHP queue the payload is for: Redis payloads carry an `id` and `attempts` too
/// (`RedisQueue::createPayloadArray()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadFor {
    Database,
    Redis,
}

/// `Queue::createPayload()` for `HandleRustMessage`, as PHP's `json_encode()` writes it.
pub fn payload(
    message: &Envelope,
    options: &PhpJobOptions,
    uuid: &str,
    now: i64,
    target: PayloadFor,
    redis_id: &str,
) -> String {
    let command =
        String::from_utf8(command(message, options)).expect("JSON values serialize to UTF-8");
    let backoff = options.backoff.as_ref().map(|backoff| {
        backoff
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    });

    let mut value = json!({
        "uuid": uuid,
        "displayName": JOB_CLASS,
        "job": "Illuminate\\Queue\\CallQueuedHandler@call",
        "maxTries": options.tries,
        "maxExceptions": null,
        "failOnTimeout": false,
        "countCrashesAsExceptions": false,
        "backoff": backoff,
        "timeout": null,
        "retryUntil": null,
        "deleteWhenMissingModels": false,
        "data": {
            "commandName": JOB_CLASS,
            "command": command,
            "batchId": null,
        },
        "createdAt": now,
    });

    let object = value.as_object_mut().expect("the payload is an object");
    if target == PayloadFor::Redis {
        object.insert("id".to_owned(), Value::from(redis_id));
        object.insert("attempts".to_owned(), Value::from(0));
    }
    object.insert(
        "delay".to_owned(),
        options
            .delay
            .map_or(Value::Null, |delay| Value::from(delay.as_secs())),
    );

    json_encode(&value)
}

/// PHP's `json_encode($value, JSON_UNESCAPED_UNICODE)`: `/` is escaped as `\/`, non-ASCII stays
/// as it is, and control characters and the line terminators U+2028 and U+2029 are escaped.
pub fn json_encode(value: &Value) -> String {
    let mut out = String::new();
    write_json(&mut out, value);

    out
}

fn write_json(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(int), _) => out.push_str(&int.to_string()),
            (None, Some(int)) => out.push_str(&int.to_string()),
            _ => out.push_str(&php_json_float(number.as_f64().unwrap_or_default())),
        },
        Value::String(text) => write_json_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(out, item);
            }
            out.push(']');
        }
        Value::Object(fields) => write_json_object(out, fields),
    }
}

fn write_json_object(out: &mut String, fields: &Map<String, Value>) {
    out.push('{');
    for (index, (key, item)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_json_string(out, key);
        out.push(':');
        write_json(out, item);
    }
    out.push('}');
}

fn write_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Floats in `json_encode()` with `serialize_precision = -1`: like `serialize()`, with a
/// lowercase exponent.
fn php_json_float(value: f64) -> String {
    let text = String::from_utf8(php_serde::serialize(&PhpValue::Float(value))).expect("ASCII");
    let text = text
        .trim_start_matches("d:")
        .trim_end_matches(';')
        .replace('E', "e");

    if text.contains(['.', 'e']) || text.contains("INF") || text.contains("NAN") {
        text
    } else {
        format!("{text}.0")
    }
}

/// Pushes a payload onto the PHP queue: a `jobs` row (`DatabaseQueue::pushToDatabase()`), or
/// the Redis list with the `notify` list (`LuaScripts::push()`), or the `:delayed` sorted set
/// (`LuaScripts::later()`).
pub(super) async fn push(
    config: &PhpQueueConfig,
    message: &Envelope,
    options: &PhpJobOptions,
) -> laravel::Result<()> {
    let now = crate::session::unix_now();
    let uuid = super::uuid_v4();
    let available_at = now + options.delay.map_or(0, |delay| delay.as_secs() as i64);

    match config.php_connection.as_str() {
        "database" => push_to_database(config, message, options, &uuid, now, available_at).await,
        "redis" => push_to_redis(config, message, options, &uuid, now, available_at).await,
        other => Err(laravel::Error::msg(format!(
            "OXIDIZE_PHP_QUEUE_CONNECTION={other:?} isn't supported; use database or redis"
        ))),
    }
}

#[cfg(feature = "database")]
async fn push_to_database(
    config: &PhpQueueConfig,
    message: &Envelope,
    options: &PhpJobOptions,
    uuid: &str,
    now: i64,
    available_at: i64,
) -> laravel::Result<()> {
    use laravel::db::{self, values};

    let payload = payload(message, options, uuid, now, PayloadFor::Database, "");
    let mut query = db::table(config.php_database_table.clone());
    if let Some(connection) = &config.php_database_connection {
        query = query.connection(connection.clone());
    }

    query
        .insert(values! {
            queue: options.queue.clone(),
            payload: payload,
            attempts: 0_i64,
            reserved_at: None::<i64>,
            available_at: available_at,
            created_at: now,
        })
        .await?;

    Ok(())
}

#[cfg(not(feature = "database"))]
async fn push_to_database(
    _: &PhpQueueConfig,
    _: &Envelope,
    _: &PhpJobOptions,
    _: &str,
    _: i64,
    _: i64,
) -> laravel::Result<()> {
    Err(laravel::Error::msg(
        "the database PHP queue needs oxidize-laravel's database-sqlite, database-mysql or database-postgres feature",
    ))
}

#[cfg(feature = "redis")]
async fn push_to_redis(
    config: &PhpQueueConfig,
    message: &Envelope,
    options: &PhpJobOptions,
    uuid: &str,
    now: i64,
    available_at: i64,
) -> laravel::Result<()> {
    let payload = payload(
        message,
        options,
        uuid,
        now,
        PayloadFor::Redis,
        &super::random_string(32),
    );
    let connection = laravel::redis::connection(super::PHP_QUEUE_REDIS)?;
    let key = format!("{}queues:{}", config.redis_prefix()?, options.queue);

    if options.delay.is_some() {
        // LuaScripts::later()...
        let (): () = connection
            .command("ZADD")
            .arg(format!("{key}:delayed"))
            .arg(available_at)
            .arg(payload)
            .await?;
    } else {
        // LuaScripts::push(): the job, then a notification for blocking pops...
        let (): () = connection
            .command("EVAL")
            .arg("redis.call('rpush', KEYS[1], ARGV[1])\nredis.call('rpush', KEYS[2], 1)")
            .arg(2)
            .arg(&key)
            .arg(format!("{key}:notify"))
            .arg(payload)
            .await?;
    }

    Ok(())
}

#[cfg(not(feature = "redis"))]
async fn push_to_redis(
    _: &PhpQueueConfig,
    _: &Envelope,
    _: &PhpJobOptions,
    _: &str,
    _: i64,
    _: i64,
) -> laravel::Result<()> {
    Err(laravel::Error::msg(
        "the redis PHP queue needs oxidize-laravel's redis feature",
    ))
}
