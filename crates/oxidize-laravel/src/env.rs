//! Reading the PHP app's environment variables the way Laravel's `env()` does, with `OXIDIZE_`
//! overrides that win over the plain names.

/// Reads a variable: `OXIDIZE_{name}` first, then `{name}`.
pub(crate) struct Vars<'a>(pub(crate) &'a dyn Fn(&str) -> Option<String>);

impl Vars<'_> {
    /// PHP's `env()`: "null" and "(null)" mean unset, "empty" and "(empty)" mean "".
    pub(crate) fn get(&self, name: &str) -> Option<String> {
        let value = (self.0)(&format!("OXIDIZE_{name}")).or_else(|| (self.0)(name))?;

        match value.to_ascii_lowercase().as_str() {
            "null" | "(null)" => None,
            "empty" | "(empty)" => Some(String::new()),
            _ => Some(value),
        }
    }

    /// Variables only Oxidize reads, with no PHP equivalent.
    pub(crate) fn oxidize_only(&self, name: &str) -> Option<String> {
        (self.0)(&format!("OXIDIZE_{name}"))
    }

    /// PHP truthiness of an `env()` value: "true"/"false" are booleans, "", "0" are false.
    pub(crate) fn bool(&self, name: &str, default: bool) -> bool {
        self.get(name).map_or(default, |value| php_truthy(&value))
    }

    /// PHP's `(int)` cast: leading digits with an optional sign, 0 when there are none.
    pub(crate) fn int(&self, name: &str, default: i64) -> i64 {
        self.get(name).map_or(default, |value| php_int(&value))
    }
}

/// PHP truthiness of an `env()` value: "true"/"false" are booleans, "" and "0" are false.
pub(crate) fn php_truthy(value: &str) -> bool {
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "" | "0" | "false" | "(false)" | "empty" | "(empty)" | "null" | "(null)"
    )
}

pub(crate) fn php_int(value: &str) -> i64 {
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
