//! Lossless conversion between [`PhpValue`] and JSON, following PHP's
//! `json_encode($value, JSON_PRESERVE_ZERO_FRACTION)` and `json_decode($json, true)`.
//!
//! A value converts to JSON only when converting back gives the identical value. Objects,
//! enums and references stay opaque, and so do non-UTF-8 strings and non-finite floats.

use serde_json::{Map, Number, Value};

use super::{PhpKey, PhpValue};

impl PhpValue {
    /// Converts to JSON the way `json_encode()` would, failing instead of losing information.
    ///
    /// Arrays whose keys are `0..n` in order become JSON arrays (`array_is_list()`). Other
    /// arrays become objects with their keys as strings.
    pub fn to_json(&self) -> Result<Value, JsonError> {
        match self {
            Self::Null => Ok(Value::Null),
            Self::Bool(value) => Ok(Value::Bool(*value)),
            Self::Int(value) => Ok(Value::from(*value)),
            Self::Float(value) => Number::from_f64(*value)
                .map(Value::Number)
                .ok_or(JsonError::NonFiniteFloat),
            Self::String(bytes) => utf8(bytes).map(Value::from),
            Self::Array(entries) => array_to_json(entries),
            Self::Object(_) | Self::Enum { .. } | Self::Reference(_) | Self::ObjectReference(_) => {
                Err(JsonError::Opaque)
            }
        }
    }

    /// Converts from JSON the way `json_decode($json, true)` would: objects become arrays, and
    /// keys that PHP treats as integers become integer keys.
    pub fn from_json(value: &Value) -> Result<Self, JsonError> {
        Ok(match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(*value),
            Value::Number(number) => number_from_json(number)?,
            Value::String(value) => Self::String(value.as_bytes().to_vec()),
            Value::Array(items) => Self::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| Ok((PhpKey::Int(index as i64), Self::from_json(item)?)))
                    .collect::<Result<_, JsonError>>()?,
            ),
            Value::Object(fields) => Self::Array(
                fields
                    .iter()
                    .map(|(key, item)| Ok((php_array_key(key), Self::from_json(item)?)))
                    .collect::<Result<_, JsonError>>()?,
            ),
        })
    }
}

fn array_to_json(entries: &[(PhpKey, PhpValue)]) -> Result<Value, JsonError> {
    let is_list = entries
        .iter()
        .enumerate()
        .all(|(index, (key, _))| *key == PhpKey::Int(index as i64));

    if is_list {
        return entries
            .iter()
            .map(|(_, value)| value.to_json())
            .collect::<Result<_, _>>()
            .map(Value::Array);
    }

    let mut object = Map::with_capacity(entries.len());
    for (key, value) in entries {
        let key = match key {
            PhpKey::Int(key) => key.to_string(),
            // PHP stores such keys as integers, so a string key like "5" can't come back as a string...
            PhpKey::String(bytes) => match php_array_key(utf8(bytes)?) {
                PhpKey::String(_) => utf8(bytes)?.to_owned(),
                PhpKey::Int(_) => return Err(JsonError::NumericStringKey),
            },
        };

        if object.insert(key, value.to_json()?).is_some() {
            return Err(JsonError::DuplicateKey);
        }
    }

    Ok(Value::Object(object))
}

/// `json_decode()` gives integers within `i64` and floats for everything else, including
/// integers that overflow.
fn number_from_json(number: &Number) -> Result<PhpValue, JsonError> {
    if let Some(value) = number.as_i64() {
        return Ok(PhpValue::Int(value));
    }

    number
        .as_f64()
        .filter(|value| value.is_finite())
        .map(PhpValue::Float)
        .ok_or(JsonError::NonFiniteFloat)
}

/// PHP turns a string array key into an integer when it is a canonical decimal integer within
/// range (`ZEND_HANDLE_NUMERIC_STR`): "5" and "-1" become integers, while "05", "-0" and "+1"
/// stay strings.
fn php_array_key(key: &str) -> PhpKey {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let canonical = key == "0"
        || (!digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|byte| byte.is_ascii_digit()));

    match key.parse() {
        Ok(value) if canonical => PhpKey::Int(value),
        _ => PhpKey::String(key.as_bytes().to_vec()),
    }
}

fn utf8(bytes: &[u8]) -> Result<&str, JsonError> {
    std::str::from_utf8(bytes).map_err(|_| JsonError::InvalidUtf8)
}

/// The value has no lossless JSON form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum JsonError {
    #[error("objects, enums and references have no lossless JSON form")]
    Opaque,
    #[error("the string isn't valid UTF-8")]
    InvalidUtf8,
    #[error("INF and NAN can't be represented in JSON")]
    NonFiniteFloat,
    #[error("a string key that PHP would store as an integer can't round-trip through JSON")]
    NumericStringKey,
    #[error("two keys map to the same JSON object key")]
    DuplicateKey,
}
