use laravel::auth::Authenticate;
use laravel::http::middleware::PreventRequestForgery;
use laravel::prelude::*;
use oxidize_laravel::{PhpAuth, PhpCsrf};

use crate::http::handlers::{account, php_session, search, welcome};
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.get("/search", search::index);
    route.get("/search/api", search::api);
    route
        .post("/search/{id}/quote", search::quote)
        .without_middleware::<PreventRequestForgery>()
        .middleware(PhpCsrf)
        .middleware(Authenticate::via::<PhpAuth<User>>());

    route.fallback(async || laravel::abort(404));
}

pub fn test_routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/php-session", php_session::show);
    route
        .get("/account", account::show)
        .middleware(Authenticate::via::<PhpAuth<User>>());
}
