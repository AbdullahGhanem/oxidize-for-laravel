use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use crate::http::middleware::{HandleInertiaRequests, example_middleware};
use crate::jobs::reindex_products::ReindexProducts;
use crate::models::User;
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(oxidize_laravel::OxidizeServiceProvider);
            providers.add(oxidize_laravel::PhpAuthServiceProvider::<User>::new());
            providers.add(oxidize_laravel::from_php::<ReindexProducts>("search.reindex"));
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, config| {
            routing.web(routes::web::routes).health("/up");
            if config.app.env == laravel::config::app::Environment::Testing {
                routing
                    .web(routes::web::test_routes)
                    .api(routes::api::routes)
                    .channels(routes::channels::routes);
            }
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
