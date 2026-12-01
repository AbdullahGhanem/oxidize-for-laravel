use laravel::auth::Authenticated;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::User;

/// `GET /account`: the user the PHP app logged in.
pub async fn show(Authenticated(user): Authenticated<User>) -> Json<Value> {
    Json(json!({ "id": user.id, "name": user.name, "email": user.email }))
}
