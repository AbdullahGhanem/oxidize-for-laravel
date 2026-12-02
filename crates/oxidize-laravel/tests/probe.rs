//! `GET /_oxidize/probe`, which `php artisan oxidize:doctor` calls.

use laravel::prelude::*;
use laravel::testing::prelude::*;
use oxidize_laravel::OxidizeServiceProvider;
use oxidize_laravel::probe::{sign, signature_is_valid};
use serde_json::Value;

const KEY: &str = "base64:a2tra2tra2tra2tra2tra2tra2tra2tra2tra2tra2s=";

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("OXIDIZE_SESSION_DRIVER", "cookie"),
            ("OXIDIZE_SESSION_COOKIE", "shop_session"),
            ("OXIDIZE_APP_KEY", KEY),
        ])
        .with_providers(|providers| {
            providers.add(OxidizeServiceProvider);
        })
        .create()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[laravel::test(app = app)]
async fn without_a_signature_it_only_says_rust_answered(app: Application) {
    let response = app.get("/_oxidize/probe").await;

    response.assert_ok();
    let body: Value = response.json();
    assert_eq!(body["runtime"], "rust");
    assert_eq!(body["oxidize"], oxidize_laravel::VERSION);
    assert!(body.get("session").is_none());
}

#[laravel::test(app = app)]
async fn a_signature_made_with_another_key_is_refused(app: Application) {
    let response = app
        .get("/_oxidize/probe")
        .header("x-oxidize-probe", sign("base64:another-key", now()))
        .await;

    response.assert_status(403);
    let body: Value = response.json();
    assert_eq!(body["error"], "signature");
}

#[laravel::test(app = app)]
async fn a_signed_probe_reports_how_rust_reads_the_session(app: Application) {
    let response = app
        .get("/_oxidize/probe")
        .header("x-oxidize-probe", sign(KEY, now()))
        .header("cookie", "shop_session=not-a-real-cookie")
        .await;

    response.assert_ok();
    let body: Value = response.json();
    assert_eq!(body["session"]["cookie"], "shop_session");
    assert_eq!(body["session"]["driver"], "cookie");
    assert_eq!(body["session"]["found"], true);
    assert_eq!(body["session"]["readable"], false);
    assert_eq!(body["auth"]["guard"], "web");
    assert!(body["manifest"].is_null());
}

#[test]
fn signatures_match_the_php_doctor() {
    // Oxidize\\Console\\DoctorCommand::signature(KEY, 1000) in php/src/Console/DoctorCommand.php...
    assert_eq!(
        sign(KEY, 1_000),
        "1000.e844fac6bc5ba3bdeacc273905a2da70639f860894082600b09a727d18b3f888"
    );
}

#[test]
fn signatures_expire_and_compare_the_whole_mac() {
    let signature = sign(KEY, 1_000);

    assert!(signature_is_valid(&signature, KEY, 1_030));
    assert!(!signature_is_valid(&signature, KEY, 1_061));
    assert!(!signature_is_valid(&signature, "base64:other", 1_000));
    assert!(!signature_is_valid(
        &signature[..signature.len() - 2],
        KEY,
        1_000
    ));
    assert!(!signature_is_valid("1000.zz", KEY, 1_000));
    assert!(!signature_is_valid(&signature, "", 1_000));
}
