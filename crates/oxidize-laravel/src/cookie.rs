//! Laravel's encrypted cookies (`Illuminate\Cookie\Middleware\EncryptCookies`).
//!
//! A cookie value is an `encryptString` payload of `CookieValuePrefix . value`, where the
//! prefix is `hex(hmac_sha1($name . 'v2', $key)) . '|'` with the raw key bytes. See
//! `Illuminate/Cookie/CookieValuePrefix.php` and `fixtures/cookies.json`.

use hmac::{Hmac, Mac};
use sha1::Sha1;
use subtle::ConstantTimeEq;

use crate::encryption::{DecryptError, PhpEncrypter};

/// Length of the prefix: 40 hex characters and the `|` separator.
pub const PREFIX_LENGTH: usize = 41;

/// `CookieValuePrefix::create($name, $key)`.
pub fn cookie_value_prefix(name: &str, key: &[u8]) -> String {
    let mut mac = <Hmac<Sha1> as hmac::KeyInit>::new_from_slice(key)
        .expect("HMAC accepts keys of any length");
    mac.update(name.as_bytes());
    mac.update(b"v2");

    format!("{}|", hex::encode(mac.finalize().into_bytes()))
}

/// Decrypts a cookie the way `EncryptCookies::decrypt()` does, returning the value without its
/// prefix.
///
/// The cookie is decrypted as a string, because `EncryptCookies::$serialize` is `false`. The
/// prefix must match the cookie's name under the current key or any previous key
/// (`CookieValuePrefix::validate()`). PHP treats both failures as a missing cookie (`null`);
/// here they are errors.
///
/// Array cookies (`name[key]`) aren't handled.
pub fn decrypt_php_cookie(
    encrypter: &PhpEncrypter,
    name: &str,
    value: &str,
) -> Result<Vec<u8>, CookieError> {
    let decrypted = encrypter.decrypt_string(value)?;

    let Some((prefix, value)) = decrypted.split_at_checked(PREFIX_LENGTH) else {
        return Err(CookieError::InvalidPrefix);
    };

    // PHP compares with str_starts_with(); compare in constant time instead...
    let valid = encrypter
        .key()
        .all()
        .any(|key| bool::from(cookie_value_prefix(name, key).as_bytes().ct_eq(prefix)));

    if valid {
        Ok(value.to_vec())
    } else {
        Err(CookieError::InvalidPrefix)
    }
}

/// A cookie Laravel would treat as missing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CookieError {
    #[error("the cookie couldn't be decrypted: {0}")]
    Decrypt(#[from] DecryptError),
    #[error("the cookie's value prefix doesn't match its name")]
    InvalidPrefix,
}
