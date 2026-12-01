mod common;

use common::{current_key_only, encrypter, fixture, session_fixtures, str};
use oxidize_laravel::cookie::{
    CookieError, PREFIX_LENGTH, cookie_value_prefix, decrypt_php_cookie,
};
use oxidize_laravel::{Cipher, PhpEncrypter};
use serde_json::Value;

fn assert_decrypts(encrypter: &PhpEncrypter, cookie: &Value) {
    let name = str(cookie, "/name");
    let plaintext = decrypt_php_cookie(encrypter, name, str(cookie, "/value")).unwrap();

    assert_eq!(plaintext, str(cookie, "/plaintext").as_bytes(), "{name}");
}

#[test]
fn decrypts_the_cookies_laravel_set() {
    let fixture = fixture("cookies.json");

    for name in ["AES-256-CBC", "AES-256-GCM"] {
        let cookies = &fixture["ciphers"][name];
        let encrypter = encrypter(&fixture, name.parse().unwrap());

        assert_decrypts(&encrypter, &cookies["session_cookie"]);
        assert_decrypts(&encrypter, &cookies["normal_cookie"]);
        assert_eq!(str(&cookies["normal_cookie"], "/plaintext"), "pl");
    }
}

#[test]
fn builds_the_same_prefix_as_cookie_value_prefix() {
    let fixture = fixture("cookies.json");
    let key = encrypter(&fixture, Cipher::Aes256Cbc).key().clone();

    for cookie in ["session_cookie", "normal_cookie"] {
        let cookie = &fixture["ciphers"]["AES-256-CBC"][cookie];
        let prefix = cookie_value_prefix(str(cookie, "/name"), key.current());

        assert_eq!(prefix, str(cookie, "/prefix"));
        assert_eq!(prefix.len(), PREFIX_LENGTH);
    }
}

#[test]
fn accepts_cookies_from_before_a_key_rotation() {
    let fixture = fixture("cookies.json");

    for name in ["AES-256-CBC", "AES-256-GCM"] {
        let cookie = &fixture["ciphers"][name]["previous_key_cookie"];
        assert_eq!(str(cookie, "/value_seen_by_app_after_rotation"), "de");

        assert_decrypts(&encrypter(&fixture, name.parse().unwrap()), cookie);

        let without_previous = PhpEncrypter::new(current_key_only(&fixture, name.parse().unwrap()));
        let error =
            decrypt_php_cookie(&without_previous, "locale", str(cookie, "/value")).unwrap_err();
        assert!(matches!(error, CookieError::Decrypt(_)));
    }
}

#[test]
fn rejects_a_cookie_under_another_name() {
    let fixture = fixture("cookies.json");
    let encrypter = encrypter(&fixture, Cipher::Aes256Cbc);
    let cookie = &fixture["ciphers"]["AES-256-CBC"]["normal_cookie"];

    let error =
        decrypt_php_cookie(&encrypter, "laravel-session", str(cookie, "/value")).unwrap_err();

    assert!(matches!(error, CookieError::InvalidPrefix));
}

#[test]
fn rejects_values_without_a_prefix() {
    let fixture = fixture("cookies.json");
    let encrypter = encrypter(&fixture, Cipher::Aes256Cbc);

    for plaintext in ["", "pl", &"x".repeat(PREFIX_LENGTH)] {
        let value = encrypter.encrypt_string(plaintext).unwrap();
        let error = decrypt_php_cookie(&encrypter, "locale", &value).unwrap_err();

        assert!(matches!(error, CookieError::InvalidPrefix), "{plaintext}");
    }
}

#[test]
fn decrypts_session_remember_and_session_data_cookies() {
    let auth = fixture("auth.json");
    let encrypter = encrypter(&auth, Cipher::Aes256Cbc);
    assert_decrypts(&encrypter, &auth["remember_cookie"]);

    for (name, session) in session_fixtures() {
        let cookie = &session["session_cookie"];
        let session_id =
            decrypt_php_cookie(&encrypter, str(cookie, "/name"), str(cookie, "/value")).unwrap();
        assert_eq!(
            session_id,
            str(&session, "/session_id").as_bytes(),
            "{name}"
        );

        if session["driver"] == "cookie" {
            let data_cookie = &session["storage"]["cookie"];
            assert_eq!(str(data_cookie, "/name"), str(&session, "/session_id"));
            assert_decrypts(&encrypter, data_cookie);
        }
    }
}
