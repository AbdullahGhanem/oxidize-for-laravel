# Level 2: Integration

Level 1 left you with a Rust app in `./rust` that reads your PHP sessions. This guide covers what Rust can use from the PHP app: its configuration, sessions, logged-in users, CSRF tokens, database tables and queues.

## Configuration: the manifest

`php artisan oxidize:manifest` writes `rust/oxidize.json` with your PHP app's resolved settings: what `config()` returns, so cached config, config files and `env()` defaults all count. It holds the app name and cipher, the session driver, cookie, table, connection, lifetime, encryption, domain and SameSite setting, the Redis connections and prefixes, the cache prefix, the default auth guard and users table, Sanctum's settings when it's installed, the queue connections, the Laravel version, and a hash of all of it.

The manifest never holds a secret. The Rust app reads secrets from the same environment variables your PHP app uses:

| Secret | Variable |
| --- | --- |
| Encryption key | `APP_KEY` |
| Previous keys during a rotation | `APP_PREVIOUS_KEYS` |
| Redis password | `REDIS_PASSWORD` |
| Database password | `DB_PASSWORD`, or inside the Rust app's `DATABASE_URL` |

In development, `oxidize:install` copies `APP_KEY` into `rust/.env`, which Git ignores. In production, give both processes the same values from your secret store.

The Composer hook that `oxidize:install` adds regenerates the manifest after every `composer install`, `update` and `dump-autoload`, and `oxidize:dev` regenerates it on start. When you change a PHP setting, regenerate it and restart the Rust app:

```sh
php artisan oxidize:manifest
php artisan oxidize:manifest --check   # exits with 1 when the file is stale, for CI
```

Oxidize looks for the manifest at `OXIDIZE_MANIFEST`, then at `oxidize.json` in the Rust app's directory. `rust/oxidize.json` is ignored by Git because it holds environment-specific values such as paths. Generate it during each deploy.

### Settings only Oxidize reads

| Variable | Default | Effect |
| --- | --- | --- |
| `OXIDIZE_SESSION_WRITES` | `false` | Lets Rust change PHP sessions with `put`, `forget` and `flash`. |
| `OXIDIZE_SESSION_FAIL_CLOSED` | `false` | Answers 503 when the session store is unreachable, instead of treating the visitor as a guest. |
| `OXIDIZE_LOGIN_URL` | none | Sends guests of protected Rust routes to the PHP login page. |
| `OXIDIZE_AUTHENTICATE_SESSION` | `true` | Logs users out of Rust when their password changes, like PHP's `AuthenticateSession`. |
| `OXIDIZE_FRONT_DOOR` | none | Front-door mode: unmatched requests go to the PHP app at this URL. `oxidize:dev` sets it. |
| `OXIDIZE_REDIS_HOST`, `_PORT`, `_URL`, `_DB`, `OXIDIZE_SESSION_FILES` | manifest | Where the Rust process reaches PHP's Redis or session files, when that differs from the PHP process, for example in containers. |

### Upgrading from 0.1

Oxidize 0.1 read the PHP settings from `OXIDIZE_*` copies such as `OXIDIZE_SESSION_COOKIE`. They still work. Without a manifest, Oxidize reads them as before and logs a deprecation warning at boot. With a manifest, an `OXIDIZE_*` variable that copies a PHP setting still wins, and the warning names it. Run `php artisan oxidize:manifest`, check with `php artisan oxidize:doctor`, then delete the copies.

## Sessions

Take `PhpSession` in a handler to read the PHP session of the request:

```rust
use oxidize_laravel::PhpSession;

pub async fn cart(session: PhpSession) -> laravel::Result<Json<Value>> {
    let items = session.get::<Value>("cart.items")?;

    Ok(Json(json!({ "items": items })))
}
```

`get` takes dot notation and deserializes into any type. `has`, `value`, `csrf_token` and `user_id` cover the rest. Oxidize reads database, Redis, file and cookie sessions, in both PHP and JSON serialization, and with `SESSION_ENCRYPT`. Rust never creates or changes a PHP session unless you set `OXIDIZE_SESSION_WRITES=true`. A tampered or unreadable cookie is a guest, never an error.

## Authentication

`oxidize:install` registers `PhpAuthServiceProvider::<User>` for your default guard. Protect a route with `PhpAuth` and take the user:

```rust
use laravel::auth::{Authenticate, Authenticated};
use oxidize_laravel::PhpAuth;

route
    .get("/account", account::show)
    .middleware(Authenticate::via::<PhpAuth<User>>());

pub async fn show(Authenticated(user): Authenticated<User>) -> Json<Value> {
    Json(json!({ "id": user.id, "name": user.name }))
}
```

`PhpAuth` mirrors PHP's `SessionGuard`: the user ID in the session first, then the remember-me cookie, then the password fingerprint check. For a page guests may see, take `Inject<PhpAuth<User>>` and the request, and call `auth.user(&request)`, as `/oxidize/whoami` does.

The Rust `User` model maps your PHP users table. The installer points it at the table from the manifest when it isn't `users`.

## CSRF

A form rendered by PHP can post to a Rust route. `PhpCsrf` checks `_token`, `X-CSRF-TOKEN` or `X-XSRF-TOKEN` against the PHP session's token, and the route skips the Rust app's own CSRF check, which only knows Rust sessions:

```rust
use laravel::http::middleware::PreventRequestForgery;
use oxidize_laravel::PhpCsrf;

route
    .post("/quote", quotes::store)
    .without_middleware::<PreventRequestForgery>()
    .middleware(PhpCsrf);
```

## Sanctum

Sanctum's SPA authentication uses the PHP session, so `PhpAuth` sees users who logged in through it. Its stateful domains and guard are in the manifest. Oxidize doesn't check Sanctum API tokens (`personal_access_tokens`): keep token-authenticated endpoints in PHP, or verify the token table yourself in Rust.

## Models

Generate Laravel for Rust models from tables PHP's migrations created:

```sh
cd rust
laravel oxidize:import products categories
laravel oxidize:import --all
laravel oxidize:import --all --check   # exits with 1 when the models drifted from the schema
```

Declare the generated modules in `src/models/mod.rs`. PHP owns the schema: never run `laravel migrate` against the shared database. Laravel for Rust records migrations in a table named `migrations`, like PHP, so Rust migrations need their own database or schema.

## Queues

Send a job to PHP from Rust:

```rust
oxidize_laravel::to_php("orders.confirmation", json!({ "order_id": order.id }))
    .tries(3)
    .dispatch()
    .await?;
```

```php
// In AppServiceProvider::boot()
Oxidize::handle('orders.confirmation', SendOrderConfirmation::class);
```

PHP's own `queue:work` or Horizon runs it. In the other direction, PHP calls `Oxidize::toRust('search.reindex', $payload)` and the Rust app routes the name to a job with `providers.add(from_php::<ReindexProducts>("search.reindex"))`. Rust's worker runs `laravel queue:work oxidize`, which `oxidize:dev` starts for you. The two apps never share a `jobs` or `failed_jobs` table: the Rust app's failed jobs go to `oxidize_failed_jobs`.

Next: [Level 3, production](level-3-production.md).
