//! Ports of `Illuminate\Support\Arr::get()`, `set()` and `forget()` and the parts of
//! `Illuminate\Session\Store` built on them (`push`, `flash`), over PHP arrays.

use crate::php_serde::{self, PhpKey, PhpValue};

type Entries = Vec<(PhpKey, PhpValue)>;

/// `Arr::get()`: the exact key first, then the dot-separated path through nested arrays.
pub(super) fn get<'a>(entries: &'a [(PhpKey, PhpValue)], key: &str) -> Option<&'a PhpValue> {
    if let Some(value) = find(entries, key) {
        return Some(value);
    }
    if !key.contains('.') {
        return None;
    }

    let mut current = entries;
    let mut found = None;
    for segment in key.split('.') {
        let value = find(current, segment)?;
        found = Some(value);
        current = match value {
            PhpValue::Array(nested) => nested,
            _ => &[],
        };
    }

    found
}

/// `Arr::set()`: every segment but the last becomes an array when it's missing, null, or not
/// an array (`! isset() || ! is_array()`), then the last segment is assigned.
pub(super) fn set(entries: &mut Entries, key: &str, value: PhpValue) {
    let segments: Vec<&str> = key.split('.').collect();
    let (last, parents) = segments
        .split_last()
        .expect("split always yields a segment");

    let mut current = entries;
    for segment in parents {
        let slot = slot(current, segment);
        if !matches!(slot, PhpValue::Array(_)) {
            *slot = PhpValue::Array(Vec::new());
        }
        let PhpValue::Array(nested) = slot else {
            unreachable!()
        };
        current = nested;
    }

    *slot(current, last) = value;
}

/// `Arr::forget()` for one key: the exact top-level key if it exists, otherwise the
/// dot-separated path, giving up when a segment is missing, null, or not an array.
pub(super) fn forget(entries: &mut Entries, key: &str) {
    if let Some(index) = position(entries, key) {
        entries.remove(index);
        return;
    }

    let segments: Vec<&str> = key.split('.').collect();
    let (last, parents) = segments
        .split_last()
        .expect("split always yields a segment");

    let mut current = entries;
    for segment in parents {
        let Some(index) = position(current, segment) else {
            return;
        };
        let PhpValue::Array(nested) = &mut current[index].1 else {
            return;
        };
        current = nested;
    }

    if let Some(index) = position(current, last) {
        current.remove(index);
    }
}

/// `Store::push()`: appends to the array at `key` with the next integer key.
pub(super) fn push(entries: &mut Entries, key: &str, value: PhpValue) {
    let mut array = match get(entries, key) {
        Some(PhpValue::Array(array)) => array.clone(),
        _ => Vec::new(),
    };

    // PHP 8.3+ continues after the largest integer key, even a negative one...
    let next = array
        .iter()
        .filter_map(|(key, _)| match key {
            PhpKey::Int(key) => Some(*key),
            PhpKey::String(_) => None,
        })
        .max()
        .map_or(0, |max| max + 1);
    array.push((PhpKey::Int(next), value));

    set(entries, key, PhpValue::Array(array));
}

/// `Store::flash()`: puts the value, adds the key to `_flash.new`, and removes it from
/// `_flash.old` with `array_diff()`, which keeps the remaining keys as they are.
pub(super) fn flash(entries: &mut Entries, key: &str, value: PhpValue) {
    set(entries, key, value);
    push(
        entries,
        "_flash.new",
        PhpValue::String(key.as_bytes().to_vec()),
    );

    let old = match get(entries, "_flash.old") {
        Some(PhpValue::Array(old)) => old
            .iter()
            .filter(|(_, flashed)| *flashed != PhpValue::String(key.as_bytes().to_vec()))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    set(entries, "_flash.old", PhpValue::Array(old));
}

/// The value at `key`, appended as null when missing, as `$array[$key]` assignment does.
fn slot<'a>(entries: &'a mut Entries, key: &str) -> &'a mut PhpValue {
    let index = match position(entries, key) {
        Some(index) => index,
        None => {
            entries.push((php_serde::array_key(key), PhpValue::Null));
            entries.len() - 1
        }
    };

    &mut entries[index].1
}

/// `array_key_exists()`: PHP stores integer-like string keys as integers.
fn find<'a>(entries: &'a [(PhpKey, PhpValue)], key: &str) -> Option<&'a PhpValue> {
    position(entries, key).map(|index| &entries[index].1)
}

fn position(entries: &[(PhpKey, PhpValue)], key: &str) -> Option<usize> {
    let wanted = php_serde::array_key(key);

    entries
        .iter()
        .position(|(entry, _)| *entry == wanted || normalized(entry).as_ref() == Some(&wanted))
}

fn normalized(key: &PhpKey) -> Option<PhpKey> {
    match key {
        PhpKey::String(bytes) => std::str::from_utf8(bytes).ok().map(php_serde::array_key),
        PhpKey::Int(_) => None,
    }
}
