use laravel::auth::Authenticate;
use laravel::prelude::*;
use oxidize_laravel::PhpAuth;

use crate::http::handlers::{account, php_session, welcome};
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/php-session", php_session::show);

    // Pages for users logged in on the PHP app...
    route.middleware(Authenticate::via::<PhpAuth<User>>()).group(|route| {
        route.get("/account", account::show);
    });

    route.fallback(async || laravel::abort(404));
}
