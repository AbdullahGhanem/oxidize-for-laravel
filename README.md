<p align="center">
  <a href="https://oxidize.lipinskijakub.pl/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jakub-lipinski/oxidize-for-laravel/main/art/readme/oxidize-lockup-dark.svg">
      <img src="https://raw.githubusercontent.com/jakub-lipinski/oxidize-for-laravel/main/art/readme/oxidize-lockup.svg" alt="Oxidize for Laravel" width="360">
    </picture>
  </a>
</p>

<p align="center"><strong>Move your Laravel app to Rust, one route at a time.</strong></p>

<p align="center">
  <a href="https://oxidize.lipinskijakub.pl/">Website</a> ·
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/tree/main/examples">Try the shop</a> ·
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/docs/routing.md">Routing guide</a> ·
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/issues">Report an issue</a>
</p>

<p align="center">
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/jakub-lipinski/oxidize-for-laravel/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/releases"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/jakub-lipinski/oxidize-for-laravel"></a>
  <a href="https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-6f6b64"></a>
</p>

## About Oxidize

Oxidize connects an existing PHP Laravel application to a Laravel for Rust app on the same domain. Send a route such as `/search` to Rust while PHP continues to serve the rest of the site. Customers keep their login and cart as they move between the two apps.

- **Read PHP sessions.** Use database, Redis, file, or cookie sessions, in PHP serialization or JSON. Rust reads them by default and changes them only when you opt in.
- **Reuse authentication and CSRF.** Resolve the same customer in Rust and verify form tokens issued by PHP.
- **Send jobs both ways.** Move messages between PHP and Rust over a database or Redis. Existing PHP workers can handle jobs sent from Rust.
- **Work with the existing schema.** Generate Rust models from the database, check them for drift in CI, and use `oxidize:doctor` to check the bridge configuration.

## Quick start

Docker Compose runs the PHP and Rust apps with MySQL, Redis, Mailpit, and Caddy.

```sh
git clone https://github.com/jakub-lipinski/oxidize-for-laravel.git
cd oxidize-for-laravel/examples
docker compose up
```

Open [the shop on localhost:8080](http://localhost:8080). Sign in as `buyer@example.com` with `oxidize-demo`, add a product to your cart, and search for **Bolt**. Rust reads the cart from PHP and applies the customer's trade discount. Pick **Ask for a quote** to send a job back to PHP, then open [Mailpit on localhost:8025](http://localhost:8025) to see the email.

If port 8080 is busy, start with `SHOP_PORT=18082 docker compose up`. See the [demo guide](https://github.com/jakub-lipinski/oxidize-for-laravel/tree/main/examples) for routes and configuration.

## Search benchmark

<img src="https://raw.githubusercontent.com/jakub-lipinski/oxidize-for-laravel/main/art/readme/search-benchmark.svg" width="760" alt="Demo search medians. PHP: 1,046.7 requests/s and 10.78 ms p95. Rust: 6,626.1 requests/s and 1.80 ms p95.">

Both endpoints returned the same 24 results from a 50,000-product MySQL catalog. The measurements include Caddy, middleware, the database query, and JSON encoding in the demo stack. [Full results, hardware, and reproduction steps](https://github.com/jakub-lipinski/oxidize-for-laravel/tree/main/examples#benchmark)

## Tests

```sh
cargo nextest run --workspace
composer install
composer test
```

The workspace passed **76 Rust tests**. The PHP package passed **13 tests per combination** across PHP 8.3 and 8.4 with Laravel 11, 12, and 13. Service-backed tests cover shared sessions and both queue directions, and CI checks the generated demo models against MySQL. Keep Redis running when running the PHP tests locally. [Wire-format coverage](https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/SECURITY.md#wire-format-test-coverage) · [CI workflow](https://github.com/jakub-lipinski/oxidize-for-laravel/actions/workflows/ci.yml)

## Compatibility and docs

| | Supported in 0.1.0 |
| --- | --- |
| PHP application | Laravel 11–13, with each version's PHP requirements |
| Rust application | Rust 1.99+ and Laravel for Rust 0.1.x |
| Database models | SQLite, MySQL/MariaDB, and PostgreSQL |
| License | MIT |

PHP owns the shared schema. Run Rust migrations on a separate database or schema. Session writes are opt-in. A session store outage gives a guest session by default and can be configured to return HTTP 503.

[Routing recipes](https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/docs/routing.md) · [Security and vulnerability reporting](https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/SECURITY.md) · [Releases](https://github.com/jakub-lipinski/oxidize-for-laravel/releases)

Oxidize is an independent open-source project released under the [MIT license](https://github.com/jakub-lipinski/oxidize-for-laravel/blob/main/LICENSE).
