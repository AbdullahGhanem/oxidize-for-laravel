mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use common::{app_key, current_key_only, encrypter, fixture, str};
use oxidize_laravel::encryption::{DecryptError, KeyError};
use oxidize_laravel::php_serde::serialize;
use oxidize_laravel::{AppKey, Cipher, PhpEncrypter, PhpValue};
use serde_json::{Value, json};

const KEY: &str = "base64:7xnv+qtYMN9HBaGiNNQN/UjBwlytt0INouezsv606LU=";

fn cipher(case: &Value) -> Cipher {
    str(case, "/cipher").parse().expect("a supported cipher")
}

#[test]
fn decrypts_every_payload_laravel_encrypted() {
    let fixture = fixture("encrypter.json");
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 20);

    for case in cases {
        let encrypter = encrypter(&fixture, cipher(case));
        let payload = str(case, "/payload");
        let plaintext = str(case, "/plaintext").as_bytes();

        assert_eq!(
            encrypter.decrypt_string(payload).unwrap(),
            plaintext,
            "{case}"
        );

        if str(case, "/method") == "encrypt" {
            let value = encrypter.decrypt(payload).unwrap();
            assert_eq!(serialize(&value), plaintext, "{case}");
        }
    }
}

#[test]
fn payloads_from_a_previous_key_need_that_key() {
    let fixture = fixture("encrypter.json");
    let rotated: Vec<&Value> = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["encrypted_with"] == "previous")
        .collect();
    assert_eq!(rotated.len(), 2);

    for case in rotated {
        let payload = str(case, "/payload");

        let with_previous = encrypter(&fixture, cipher(case));
        assert_eq!(
            with_previous.decrypt_string(payload).unwrap(),
            str(case, "/plaintext").as_bytes()
        );

        let without_previous = PhpEncrypter::new(current_key_only(&fixture, cipher(case)));
        let error = without_previous.decrypt_string(payload).unwrap_err();
        match cipher(case) {
            Cipher::Aes256Cbc => assert!(matches!(error, DecryptError::InvalidMac)),
            _ => assert!(matches!(error, DecryptError::Failed)),
        }
    }
}

#[test]
fn encrypts_payloads_in_laravels_format() {
    for cipher in [
        Cipher::Aes128Cbc,
        Cipher::Aes256Cbc,
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
    ] {
        let encrypter = PhpEncrypter::new(AppKey::new(cipher, &key_for(cipher), &[]).unwrap());
        let payload = encrypter.encrypt_string("Hello from Rust").unwrap();

        let json = BASE64.decode(&payload).unwrap();
        let envelope: Value = serde_json::from_slice(&json).unwrap();
        let keys: Vec<&String> = envelope.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["iv", "value", "mac", "tag"]);
        assert!(!json.contains(&b' '));

        assert_eq!(
            BASE64.decode(str(&envelope, "/iv")).unwrap().len(),
            cipher.iv_size()
        );
        if cipher.is_aead() {
            assert_eq!(str(&envelope, "/mac"), "");
            assert_eq!(BASE64.decode(str(&envelope, "/tag")).unwrap().len(), 16);
        } else {
            assert_eq!(str(&envelope, "/mac").len(), 64);
            assert_eq!(str(&envelope, "/tag"), "");
        }

        assert_eq!(
            encrypter.decrypt_string(&payload).unwrap(),
            b"Hello from Rust"
        );
    }
}

#[test]
fn encrypt_serializes_like_php() {
    let fixture = fixture("encrypter.json");
    let encrypter = encrypter(&fixture, Cipher::Aes256Cbc);
    let value = PhpValue::Array(vec![(
        oxidize_laravel::php_serde::PhpKey::String(b"id".to_vec()),
        PhpValue::Int(7),
    )]);

    let payload = encrypter.encrypt(&value).unwrap();

    assert_eq!(
        encrypter.decrypt_string(&payload).unwrap(),
        br#"a:1:{s:2:"id";i:7;}"#
    );
    assert_eq!(encrypter.decrypt(&payload).unwrap(), value);
}

#[test]
fn encrypts_and_decrypts_bytes_that_arent_utf8() {
    let encrypter = PhpEncrypter::new(AppKey::new(Cipher::Aes256Gcm, KEY, &[]).unwrap());
    let bytes = [0x00, 0xff, 0xfe, 0x80];

    let payload = encrypter.encrypt_string(bytes).unwrap();

    assert_eq!(encrypter.decrypt_string(&payload).unwrap(), bytes);
}

#[test]
fn interoperates_with_the_laravel_for_rust_encrypter() {
    for name in ["aes-128-cbc", "aes-256-cbc", "aes-128-gcm", "aes-256-gcm"] {
        let ours = PhpEncrypter::new(
            AppKey::new(name.parse().unwrap(), &key_for(name.parse().unwrap()), &[]).unwrap(),
        );
        let framework =
            laravel::crypt::Encrypter::new(key_for(name.parse().unwrap()), name.parse().unwrap())
                .unwrap();

        let from_us = ours.encrypt_string("Zażółć gęślą jaźń").unwrap();
        assert_eq!(
            framework.decrypt_string(&from_us).unwrap(),
            "Zażółć gęślą jaźń"
        );

        let from_framework = framework.encrypt_string("Zażółć gęślą jaźń").unwrap();
        assert_eq!(
            ours.decrypt_string(&from_framework).unwrap(),
            "Zażółć gęślą jaźń".as_bytes()
        );
    }
}

#[test]
fn rejects_tampered_payloads() {
    let fixture = fixture("encrypter.json");
    let cbc = encrypter(&fixture, Cipher::Aes256Cbc);
    let gcm = encrypter(&fixture, Cipher::Aes256Gcm);
    let cbc_payload = cbc.encrypt_string("secret").unwrap();
    let gcm_payload = gcm.encrypt_string("secret").unwrap();

    let tampered = edit(&cbc_payload, |envelope| {
        let mac = str(envelope, "/mac").replace(|c: char| c != '0', "0");
        envelope["mac"] = json!(mac);
    });
    assert!(matches!(
        cbc.decrypt_string(&tampered),
        Err(DecryptError::InvalidMac)
    ));

    let uppercase_mac = edit(&cbc_payload, |envelope| {
        envelope["mac"] = json!(str(envelope, "/mac").to_uppercase())
    });
    assert!(matches!(
        cbc.decrypt_string(&uppercase_mac),
        Err(DecryptError::InvalidMac)
    ));

    let with_tag = edit(&cbc_payload, |envelope| {
        envelope["tag"] = json!(BASE64.encode([0; 16]))
    });
    assert!(matches!(
        cbc.decrypt_string(&with_tag),
        Err(DecryptError::Failed)
    ));

    let null_tag = edit(&cbc_payload, |envelope| envelope["tag"] = Value::Null);
    assert_eq!(cbc.decrypt_string(&null_tag).unwrap(), b"secret");

    let wrong_tag = edit(&gcm_payload, |envelope| {
        envelope["tag"] = json!(BASE64.encode([0; 16]))
    });
    assert!(matches!(
        gcm.decrypt_string(&wrong_tag),
        Err(DecryptError::Failed)
    ));

    let short_tag = edit(&gcm_payload, |envelope| {
        envelope["tag"] = json!(BASE64.encode([0; 15]))
    });
    assert!(matches!(
        gcm.decrypt_string(&short_tag),
        Err(DecryptError::Failed)
    ));

    let missing_tag = edit(&gcm_payload, |envelope| {
        envelope.as_object_mut().unwrap().shift_remove("tag");
    });
    assert!(matches!(
        gcm.decrypt_string(&missing_tag),
        Err(DecryptError::Failed)
    ));

    let short_iv = edit(&cbc_payload, |envelope| {
        envelope["iv"] = json!(BASE64.encode([0; 12]))
    });
    assert!(matches!(
        cbc.decrypt_string(&short_iv),
        Err(DecryptError::InvalidPayload)
    ));

    let missing_mac = edit(&cbc_payload, |envelope| {
        envelope.as_object_mut().unwrap().shift_remove("mac");
    });
    assert!(matches!(
        cbc.decrypt_string(&missing_mac),
        Err(DecryptError::InvalidPayload)
    ));

    let numeric_value = edit(&cbc_payload, |envelope| envelope["value"] = json!(5));
    assert!(matches!(
        cbc.decrypt_string(&numeric_value),
        Err(DecryptError::InvalidPayload)
    ));

    for garbage in [
        "",
        "not base64!",
        &BASE64.encode("[]"),
        &BASE64.encode("{}"),
        &BASE64.encode("null"),
    ] {
        assert!(
            matches!(
                cbc.decrypt_string(garbage),
                Err(DecryptError::InvalidPayload)
            ),
            "{garbage}"
        );
    }

    // A CBC payload under a GCM encrypter has a 16-byte IV, which is invalid for GCM...
    assert!(matches!(
        gcm.decrypt_string(&cbc_payload),
        Err(DecryptError::InvalidPayload)
    ));
}

#[test]
fn parses_app_keys_like_laravel() {
    let key = AppKey::new(Cipher::Aes256Cbc, KEY, &[]).unwrap();
    assert_eq!(key.current().len(), 32);
    assert_eq!(key.current(), BASE64.decode(&KEY[7..]).unwrap());

    let raw = AppKey::new(Cipher::Aes256Cbc, "abcdefghijklmnopqrstuvwxyz012345", &[]).unwrap();
    assert_eq!(raw.current(), b"abcdefghijklmnopqrstuvwxyz012345");

    let short = AppKey::new(Cipher::Aes128Gcm, "base64:AAAAAAAAAAAAAAAAAAAAAA==", &[]).unwrap();
    assert_eq!(short.current().len(), 16);

    assert_eq!(
        AppKey::new(Cipher::Aes256Cbc, "", &[]).unwrap_err(),
        KeyError::Missing
    );
    assert_eq!(
        AppKey::new(Cipher::Aes256Cbc, "base64:%%%", &[]).unwrap_err(),
        KeyError::InvalidBase64
    );
    assert_eq!(
        AppKey::new(Cipher::Aes128Cbc, KEY, &[]).unwrap_err(),
        KeyError::InvalidLength {
            cipher: Cipher::Aes128Cbc,
            length: 32
        }
    );
    assert_eq!(
        AppKey::new(Cipher::Aes256Cbc, KEY, &[KEY, "too short"]).unwrap_err(),
        KeyError::InvalidPreviousKey { position: 2 }
    );
}

#[test]
fn reads_the_environment_like_laravels_config() {
    let previous = "base64:GJ2ItykqNqIXOE3RDUGjg3Wb5qs2gBn7Ilh8oaNCuHE=";

    let key = AppKey::from_env(KEY, None, None).unwrap();
    assert_eq!(key.cipher(), Cipher::Aes256Cbc);
    assert_eq!(key.all().count(), 1);

    let key =
        AppKey::from_env(KEY, Some("AES-256-GCM"), Some(&format!(",{previous},,0,"))).unwrap();
    assert_eq!(key.cipher(), Cipher::Aes256Gcm);
    assert_eq!(key.all().count(), 2);

    assert_eq!(
        AppKey::from_env(KEY, Some("aes-256-ctr"), None).unwrap_err(),
        KeyError::UnsupportedCipher("aes-256-ctr".to_owned())
    );
}

#[test]
fn never_prints_key_material() {
    let key = app_key(&fixture("encrypter.json"), Cipher::Aes256Cbc);
    let printed = format!("{key:?} {:?}", PhpEncrypter::new(key.clone()));

    assert!(!printed.contains("7xnv"));
    assert!(!printed.contains(&format!("{:?}", key.current())));
}

fn key_for(cipher: Cipher) -> String {
    format!("base64:{}", BASE64.encode(vec![7; cipher.key_size()]))
}

fn edit(payload: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut envelope: Value = serde_json::from_slice(&BASE64.decode(payload).unwrap()).unwrap();
    change(&mut envelope);

    BASE64.encode(serde_json::to_vec(&envelope).unwrap())
}
