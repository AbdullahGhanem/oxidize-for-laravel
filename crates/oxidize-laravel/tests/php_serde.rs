mod common;

use std::sync::LazyLock;

use common::{base64, fixture, json_eq, session_fixtures, str};
use oxidize_laravel::php_serde::{
    ErrorKind, JsonError, Limits, PhpKey, PhpObject, PhpValue, serialize, unserialize,
    unserialize_with_limits,
};
use proptest::prelude::*;
use serde_json::Value;

/// Every PHP-serialized string in the fixtures, labelled.
static SERIALIZED_FIXTURES: LazyLock<Vec<(String, Vec<u8>)>> = LazyLock::new(serialized_fixtures);

fn serialized_fixtures() -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();

    for case in fixture("php-serialize.json")["cases"].as_array().unwrap() {
        found.push((
            format!("php-serialize: {}", str(case, "/name")),
            base64(str(case, "/serialized_base64")),
        ));
    }

    for case in fixture("encrypter.json")["cases"].as_array().unwrap() {
        if case["method"] == "encrypt" {
            found.push((
                format!("encrypter: {}", str(case, "/payload")),
                str(case, "/plaintext").into(),
            ));
        }
    }

    for (name, session) in session_fixtures() {
        if session["serialization"] == "php" {
            found.push((format!("{name} payload"), plain_payload(&session).into()));
        }
        if session["driver"] == "redis" {
            found.push((
                format!("{name} redis value"),
                str(&session, "/storage/value").into(),
            ));
        }
    }

    for name in ["queue/database.json", "queue/redis.json"] {
        found.push((
            name.to_owned(),
            str(&fixture(name), "/payload/data/command").into(),
        ));
    }

    found
}

/// The session string PHP unserializes: the payload, or its decryption for encrypted sessions.
fn plain_payload(session: &Value) -> &str {
    if session["encrypted"] == true {
        str(session, "/decrypted_payload")
    } else {
        str(session, "/payload")
    }
}

#[test]
fn reserializes_every_fixture_byte_for_byte() {
    let fixtures = &*SERIALIZED_FIXTURES;
    assert!(
        fixtures.len() > 60,
        "found only {} serialized fixtures",
        fixtures.len()
    );

    for (name, bytes) in fixtures {
        let value = unserialize(bytes).unwrap_or_else(|error| panic!("{name}: {error}"));

        assert_eq!(&serialize(&value), bytes, "{name}");
    }
}

#[test]
fn converts_to_and_from_json_like_php() {
    for case in fixture("php-serialize.json")["cases"].as_array().unwrap() {
        let name = str(case, "/name");
        let value = unserialize(&base64(str(case, "/serialized_base64"))).unwrap();

        if case["json_lossless"] != true {
            assert!(
                value.to_json().is_err(),
                "{name} should have no lossless JSON form"
            );
            continue;
        }

        let php_json: Value = serde_json::from_str(str(case, "/json")).unwrap();
        let ours = value
            .to_json()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(json_eq(&ours, &php_json), "{name}: {ours} != {php_json}");

        let decoded = PhpValue::from_json(&php_json).unwrap();
        assert_eq!(
            serialize(&decoded),
            str(case, "/json_decoded_serialized").as_bytes(),
            "{name}"
        );

        let round_trip = PhpValue::from_json(&ours).unwrap();
        assert_eq!(serialize(&round_trip), serialize(&value), "{name}");
    }
}

#[test]
fn reads_json_sessions_into_the_same_values_as_php() {
    for (name, session) in session_fixtures() {
        if session["serialization"] != "json" {
            continue;
        }

        let json: Value = serde_json::from_str(plain_payload(&session)).unwrap();
        let value = PhpValue::from_json(&json).unwrap();

        assert!(
            json_eq(&value.to_json().unwrap(), &session["attributes"]),
            "{name}"
        );
    }
}

#[test]
fn keeps_objects_enums_and_references_opaque() {
    let cases = fixture("php-serialize.json");
    let case = |name: &str| {
        let case = cases["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == name)
            .unwrap();
        unserialize(&base64(str(case, "/serialized_base64"))).unwrap()
    };

    let PhpValue::Object(PhpObject { class, properties }) = case("protected properties") else {
        panic!("expected an object");
    };
    assert_eq!(class, b"Illuminate\\Support\\MessageBag");
    assert_eq!(properties[0].0, PhpKey::String(b"\0*\0messages".to_vec()));

    let PhpValue::Array(cases_list) = case("enum") else {
        panic!("expected an array")
    };
    assert_eq!(
        cases_list[0].1,
        PhpValue::Enum {
            class: b"Oxidize\\Fixtures\\OrderStatus".to_vec(),
            case: b"Paid".to_vec()
        }
    );

    let PhpValue::Array(entries) = case("array reference") else {
        panic!("expected an array")
    };
    assert_eq!(entries[1].1, PhpValue::Reference(2));

    let PhpValue::Array(entries) = case("object reference") else {
        panic!("expected an array")
    };
    assert_eq!(entries[1].1, PhpValue::ObjectReference(2));

    assert_eq!(case("stdClass").to_json(), Err(JsonError::Opaque));
}

#[test]
fn json_conversion_refuses_what_cant_round_trip() {
    let string_key = PhpValue::Array(vec![(PhpKey::String(b"5".to_vec()), PhpValue::Null)]);
    assert_eq!(string_key.to_json(), Err(JsonError::NumericStringKey));

    let binary = PhpValue::String(vec![0xff]);
    assert_eq!(binary.to_json(), Err(JsonError::InvalidUtf8));

    assert_eq!(
        PhpValue::Float(f64::INFINITY).to_json(),
        Err(JsonError::NonFiniteFloat)
    );

    let kept = PhpValue::Array(vec![
        (PhpKey::String(b"05".to_vec()), PhpValue::Null),
        (PhpKey::String(b"-0".to_vec()), PhpValue::Null),
        (PhpKey::Int(-1), PhpValue::Null),
    ]);
    let json = kept.to_json().unwrap();
    assert_eq!(
        serialize(&PhpValue::from_json(&json).unwrap()),
        serialize(&kept)
    );
}

#[test]
fn enforces_the_depth_limit_without_overflowing_the_stack() {
    let nested = |depth: usize| format!("{}N;{}", "a:1:{i:0;".repeat(depth), "}".repeat(depth));

    assert!(unserialize(nested(128).as_bytes()).is_ok());
    assert_eq!(
        unserialize(nested(129).as_bytes()).unwrap_err().kind,
        ErrorKind::TooDeep
    );
    assert_eq!(
        unserialize(nested(100_000).as_bytes()).unwrap_err().kind,
        ErrorKind::TooDeep
    );

    let limits = Limits {
        max_depth: 300,
        ..Limits::default()
    };
    assert!(unserialize_with_limits(nested(300).as_bytes(), limits).is_ok());

    let objects = format!(
        "{}N;{}",
        r#"O:8:"stdClass":1:{s:1:"a";"#.repeat(200),
        "}".repeat(200)
    );
    assert_eq!(
        unserialize(objects.as_bytes()).unwrap_err().kind,
        ErrorKind::TooDeep
    );
}

#[test]
fn enforces_the_size_limit() {
    let limits = Limits {
        max_size: 8,
        ..Limits::default()
    };

    assert!(unserialize_with_limits(b"i:1234;", limits).is_ok());
    assert_eq!(
        unserialize_with_limits(b"s:5:\"hello\";", limits)
            .unwrap_err()
            .kind,
        ErrorKind::TooLarge
    );
}

#[test]
fn rejects_malformed_input() {
    let cases: &[(&[u8], ErrorKind)] = &[
        (b"", ErrorKind::UnexpectedEnd),
        (b"N", ErrorKind::UnexpectedEnd),
        (b"N;N;", ErrorKind::TrailingData),
        (b"b:2;", ErrorKind::UnexpectedByte),
        (b"i:;", ErrorKind::InvalidNumber),
        (b"i:1x;", ErrorKind::InvalidNumber),
        (b"i:99999999999999999999;", ErrorKind::InvalidNumber),
        (b"d:inf;", ErrorKind::InvalidNumber),
        (b"d:1_0;", ErrorKind::InvalidNumber),
        (b"s:5:\"abc\";", ErrorKind::UnexpectedEnd),
        (b"s:2:\"abc\";", ErrorKind::UnexpectedByte),
        (b"s:99999999999999:\"a\";", ErrorKind::UnexpectedEnd),
        (b"a:999999999:{}", ErrorKind::UnexpectedEnd),
        (b"a:1:{N;s:5:\"value\";}", ErrorKind::InvalidKey),
        (b"a:1:{a:0:{}N;}", ErrorKind::InvalidKey),
        (b"a:1:{i:0;N;", ErrorKind::UnexpectedEnd),
        (b"R:0;", ErrorKind::InvalidReference),
        (br#"C:3:"Foo":1:{x}"#, ErrorKind::CustomObject),
        (br#"E:4:"Paid";"#, ErrorKind::UnexpectedByte),
        (b"x:1;", ErrorKind::UnexpectedByte),
    ];

    for (input, kind) in cases {
        let error = unserialize(input).unwrap_err();
        assert_eq!(error.kind, *kind, "{}", String::from_utf8_lossy(input));
    }
}

#[test]
fn accepts_number_spellings_php_accepts() {
    assert_eq!(unserialize(b"i:+5;").unwrap(), PhpValue::Int(5));
    assert_eq!(
        unserialize(b"i:-9223372036854775808;").unwrap(),
        PhpValue::Int(i64::MIN)
    );
    assert_eq!(unserialize(b"d:.5;").unwrap(), PhpValue::Float(0.5));
    assert_eq!(unserialize(b"d:1.0E+25;").unwrap(), PhpValue::Float(1e25));
    assert_eq!(unserialize(b"d:1e-7;").unwrap(), PhpValue::Float(1e-7));
}

#[test]
fn error_messages_never_include_the_input() {
    let error = unserialize(b"s:6:\"secret\";trailing").unwrap_err();

    assert!(!error.to_string().contains("secret"));
    assert!(!error.to_string().contains("trailing"));
}

fn php_value() -> impl Strategy<Value = PhpValue> {
    let bytes = || prop::collection::vec(any::<u8>(), 0..12);
    let leaf = prop_oneof![
        Just(PhpValue::Null),
        any::<bool>().prop_map(PhpValue::Bool),
        any::<i64>().prop_map(PhpValue::Int),
        any::<f64>().prop_map(PhpValue::Float),
        bytes().prop_map(PhpValue::String),
        (bytes(), bytes()).prop_map(|(class, case)| PhpValue::Enum {
            class: class.into_iter().filter(|&byte| byte != b':').collect(),
            case,
        }),
        (1..u64::MAX).prop_map(PhpValue::Reference),
        (1..u64::MAX).prop_map(PhpValue::ObjectReference),
    ];
    let key = prop_oneof![
        any::<i64>().prop_map(PhpKey::Int),
        bytes().prop_map(PhpKey::String)
    ];

    leaf.prop_recursive(6, 64, 8, move |inner| {
        let entries = prop::collection::vec((key.clone(), inner), 0..8);
        prop_oneof![
            entries.clone().prop_map(PhpValue::Array),
            (bytes(), entries)
                .prop_map(|(class, properties)| PhpValue::Object(PhpObject { class, properties })),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn serialized_values_round_trip(value in php_value()) {
        let bytes = serialize(&value);
        let parsed = unserialize(&bytes).unwrap();

        prop_assert_eq!(serialize(&parsed), bytes);
    }

    #[test]
    fn floats_keep_every_bit(float in any::<f64>()) {
        let PhpValue::Float(parsed) = unserialize(&serialize(&PhpValue::Float(float))).unwrap() else {
            panic!("expected a float");
        };

        prop_assert!(parsed.to_bits() == float.to_bits() || (parsed.is_nan() && float.is_nan()));
    }

    #[test]
    fn json_conversion_is_lossless_whenever_it_succeeds(value in php_value()) {
        if let Ok(json) = value.to_json() {
            prop_assert_eq!(serialize(&PhpValue::from_json(&json).unwrap()), serialize(&value));
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = unserialize(&bytes);
    }

    #[test]
    fn mutated_fixtures_never_panic(
        index in any::<prop::sample::Index>(),
        position in any::<prop::sample::Index>(),
        byte in any::<u8>(),
        mutation in 0..3u8,
    ) {
        let fixtures = &*SERIALIZED_FIXTURES;
        let (_, mut bytes) = fixtures[index.index(fixtures.len())].clone();
        let position = position.index(bytes.len().max(1));

        match mutation {
            0 => bytes.truncate(position),
            1 if !bytes.is_empty() => bytes[position] = byte,
            _ => bytes.insert(position.min(bytes.len()), byte),
        }

        if let Ok(value) = unserialize(&bytes) {
            let reserialized = serialize(&value);
            prop_assert_eq!(serialize(&unserialize(&reserialized).unwrap()), reserialized);
        }
    }
}
