use std::io::Write as _;

use super::{PhpKey, PhpValue};

/// PHP's `serialize()`.
pub fn serialize(value: &PhpValue) -> Vec<u8> {
    let mut out = Vec::new();
    write_value(&mut out, value);

    out
}

fn write_value(out: &mut Vec<u8>, value: &PhpValue) {
    match value {
        PhpValue::Null => out.extend_from_slice(b"N;"),
        PhpValue::Bool(value) => out.extend_from_slice(if *value { b"b:1;" } else { b"b:0;" }),
        PhpValue::Int(value) => write!(out, "i:{value};").expect("writing to a Vec can't fail"),
        PhpValue::Float(value) => {
            write!(out, "d:{};", php_float(*value)).expect("writing to a Vec can't fail")
        }
        PhpValue::String(bytes) => write_string(out, b's', bytes, b";"),
        PhpValue::Array(entries) => {
            write!(out, "a:{}:", entries.len()).expect("writing to a Vec can't fail");
            write_entries(out, entries);
        }
        PhpValue::Object(object) => {
            write_string(out, b'O', &object.class, b":");
            write!(out, "{}:", object.properties.len()).expect("writing to a Vec can't fail");
            write_entries(out, &object.properties);
        }
        PhpValue::Enum { class, case } => {
            let content = [class.as_slice(), b":", case.as_slice()].concat();
            write_string(out, b'E', &content, b";");
        }
        PhpValue::Reference(index) => {
            write!(out, "R:{index};").expect("writing to a Vec can't fail")
        }
        PhpValue::ObjectReference(index) => {
            write!(out, "r:{index};").expect("writing to a Vec can't fail")
        }
    }
}

fn write_entries(out: &mut Vec<u8>, entries: &[(PhpKey, PhpValue)]) {
    out.push(b'{');

    for (key, value) in entries {
        match key {
            PhpKey::Int(key) => write!(out, "i:{key};").expect("writing to a Vec can't fail"),
            PhpKey::String(key) => write_string(out, b's', key, b";"),
        }
        write_value(out, value);
    }

    out.push(b'}');
}

/// `kind:len:"bytes"` followed by `end`.
fn write_string(out: &mut Vec<u8>, kind: u8, bytes: &[u8], end: &[u8]) {
    write!(out, "{}:{}:\"", kind as char, bytes.len()).expect("writing to a Vec can't fail");
    out.extend_from_slice(bytes);
    out.push(b'"');
    out.extend_from_slice(end);
}

/// Formats a float the way `serialize()` does with `serialize_precision = -1`
/// (`smart_str_append_double` and `zend_gcvt` with precision 17): the shortest digits that
/// round-trip, in fixed notation unless the decimal point would sit more than 3 places before
/// the first digit or more than 17 places after it. Scientific notation always has a fraction
/// and a signed exponent: `1.0E+25`, `1.5E-7`.
pub(super) fn php_float(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INF" } else { "-INF" }.to_owned();
    }

    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0");
    }

    // Rust's `{:e}` gives the shortest round-trip digits, as in "1.2345e-7"...
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("`{:e}` always has an exponent");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i32 = exponent.parse().expect("`{:e}` writes an integer exponent");
    let decimal_point = exponent + 1;

    if !(-3..=17).contains(&decimal_point) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };

        return format!("{sign}{first}.{rest}E{exponent_sign}{}", exponent.abs());
    }

    let digit_count = digits.len() as i32;
    if decimal_point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-decimal_point) as usize))
    } else if decimal_point >= digit_count {
        format!(
            "{sign}{digits}{}",
            "0".repeat((decimal_point - digit_count) as usize)
        )
    } else {
        let (whole, fraction) = digits.split_at(decimal_point as usize);
        format!("{sign}{whole}.{fraction}")
    }
}
