use laravel::prelude::*;
use oxidize_laravel::PhpSession;
use serde_json::{Value, json};

/// `GET /php-session`: who the PHP app says is logged in, and their cart.
pub async fn show(session: PhpSession) -> laravel::Result<Json<Value>> {
    Ok(Json(json!({
        "user_id": session.user_id::<i64>()?,
        "cart": session.get::<Value>("cart")?,
    })))
}
