use laravel::prelude::*;

use crate::http::handlers::{php_session, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/php-session", php_session::show);

    route.fallback(async || laravel::abort(404));
}
