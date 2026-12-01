//! The Rust half of `scripts/e2e.sh`: the script logs a user in on the real PHP app with curl,
//! then runs this test with the cookie jar, PHP's own account of the session, and the PHP app's
//! settings as `OXIDIZE_*` variables. Run it through the script, not on its own.

mod common;

use common::json_eq;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use oxidize_laravel::{OxidizeServiceProvider, PhpSession};
use serde_json::{Value, json};

async fn whoami(session: PhpSession) -> laravel::Result<Json<Value>> {
    Ok(Json(json!({
        "session_id": session.id(),
        "user_id": session.user_id::<i64>()?,
        "cart": session.get::<Value>("cart")?,
        "first_sku": session.get::<String>("cart.items.0.sku")?,
    })))
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(OxidizeServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/whoami", whoami);
            });
        })
        .create()
}

/// The `Cookie` header a browser would send, from curl's Netscape-format cookie jar. curl
/// writes HttpOnly cookies with a `#HttpOnly_` prefix on the domain.
fn cookie_header(jar: &str) -> String {
    jar.lines()
        .filter_map(|line| {
            let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
            if line.starts_with('#') || line.trim().is_empty() {
                return None;
            }

            let fields: Vec<&str> = line.split('\t').collect();
            (fields.len() == 7).then(|| format!("{}={}", fields[5], fields[6]))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set; run scripts/e2e.sh"))
}

#[laravel::test(app = app)]
#[ignore = "needs the PHP app; run scripts/e2e.sh"]
async fn reads_the_session_the_php_app_started(app: Application) {
    let jar = std::fs::read_to_string(required("OXIDIZE_E2E_COOKIE_JAR")).unwrap();
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(required("OXIDIZE_E2E_EXPECTED")).unwrap())
            .unwrap();
    let driver = expected["driver"].as_str().unwrap();

    let header = cookie_header(&jar);
    assert!(
        header.contains(&format!("{}=", expected["cookie"].as_str().unwrap())),
        "{driver}: no session cookie in the jar"
    );

    let response = app.get("/whoami").header("cookie", header).await;
    response.assert_ok();
    let body = response.json();

    assert_eq!(body["session_id"], expected["session_id"], "{driver}");
    assert_eq!(body["user_id"], expected["user_id"], "{driver}");
    assert!(
        json_eq(&body["cart"], &expected["cart"]),
        "{driver}: {} != {}",
        body["cart"],
        expected["cart"]
    );
    assert_eq!(body["first_sku"], json!("TSHIRT-RED-M"), "{driver}");

    println!(
        "{driver}: the Rust app read user {} and their cart from the PHP session",
        body["user_id"]
    );
}
