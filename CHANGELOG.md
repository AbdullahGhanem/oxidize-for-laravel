# Changelog

The Composer package `jakub-lipinski/oxidize-for-laravel` and the crate `oxidize-laravel` are released together with the same version number.

## 0.2.1 (2026-12-03)

Coding assistants now get instructions for Oxidize, in the PHP app and in the Rust app.

### Added

- A guideline and seven Agent Skills in `resources/boost/`: moving a route to Rust, PHP login and CSRF, PHP sessions, the queue bridge, the shared database, running and deploying both apps, and troubleshooting. Laravel Boost finds them like any other package's, so `php artisan boost:install` adds them to the PHP app for Claude Code, Codex, Cursor and other assistants.
- `php artisan oxidize:install` copies the skills into `rust/.agents/skills/`, next to the Laravel for Rust skills, and adds the guideline to `rust/AGENTS.md` between `<!-- oxidize:start -->` and `<!-- oxidize:end -->`. Running it again after an update refreshes both.
- [Coding assistants](docs/coding-assistants.md) in the docs, with the skill list and setup without Boost.

### Fixed

- `oxidize:install` now removes the 404 fallback of apps created with Laravel for Rust 0.1.5, which chains it with `.without_middleware()`. The fallback stayed in place and hid the front door, so `oxidize:dev` answered every PHP page with a Rust 404.
- With laravel-rust 0.1.5, serde_json no longer kept numbers as written, and its default parser read some floats one step off (`1.0e+25` as `9.999999999999999e+24`). The crate now enables serde_json's `float_roundtrip`, so floats from JSON sessions and queue messages match PHP's `json_decode()`.

### Changed

- Oxidize now builds and is tested against laravel-rust 0.1.5. 0.1.4 still works.

## 0.2.0 (2026-12-02)

If you know Laravel, you can now set up Oxidize without wiring the Rust side by hand.

### Added

- `php artisan oxidize:install` checks for Rust 1.99+ and the Laravel CLI for Rust, creates the Rust app in `./rust` with the official `laravel new --rust`, adds the crate with the right database feature, registers the providers, adds `/oxidize/health` and `/oxidize/whoami`, and connects `rust/.env` to the PHP app. It asks only what it can't detect and is safe to run again; `--force` regenerates the scaffolding.
- `php artisan oxidize:manifest` writes the PHP app's resolved configuration to `rust/oxidize.json` without secrets. The Rust app reads it at boot, and reads `APP_KEY`, `APP_PREVIOUS_KEYS` and `REDIS_PASSWORD` under the PHP app's own variable names. A Composer `post-autoload-dump` hook keeps it current, and `--check` reports a stale file.
- `php artisan oxidize:dev` runs `php artisan serve` (or the app's Herd site) and `laravel dev` behind one URL, with `[php]` and `[rust]` log prefixes and a clean stop on Ctrl+C.
- Front-door mode in the crate (`OXIDIZE_FRONT_DOOR`): Rust serves its own routes and streams every other request to PHP with the method, headers, cookies and body intact, including redirects and WebSocket upgrades. It's meant for development.
- `php artisan oxidize:proxy nginx|caddy|traefik` generates proxy rules from `laravel route:list --json`, covering parameters, optional and wildcard segments, trailing slashes and domains. It prints the config, or writes `--output` after showing a diff.
- `php artisan oxidize:doctor` checks the PHP app, the toolchain and provider, the manifest, the database, a real session round trip, the auth and queue bridges, the proxy and version lockstep, with a fix for each failure. `--fix` regenerates the manifest, registers a missing provider and writes proxy configs to files.
- `GET /_oxidize/probe` in the crate, signed with the PHP `APP_KEY`, which the doctor uses to check the running Rust app.
- Documentation in three levels: a first endpoint, integration, and production.
- Gate scripts in `scripts/gates/` that test each feature on a fresh Laravel 13 app, run in CI on Linux (SQLite, MySQL and PostgreSQL, database and Redis sessions, all five gates), macOS (SQLite, gates 1, 2, 3 and 5) and Windows (SQLite, the manifest gate). On the Windows runner, the official `laravel new --rust` fails with "the application has no binary" before Oxidize runs, so the installer isn't verified on Windows yet.

### Changed

- Oxidize now builds against laravel-rust 0.1.4.
- The Rust `oxidize:doctor` also reports a stale manifest and deprecated variables.

### Deprecated

- Configuring the PHP settings through `OXIDIZE_*` copies such as `OXIDIZE_SESSION_COOKIE`. They still work and override the manifest, with a warning at boot. Variables that only Oxidize reads, such as `OXIDIZE_SESSION_WRITES` and `OXIDIZE_LOGIN_URL`, are not deprecated.

## 0.1.0 (2026-12-01)

The first release: shared sessions, authentication and CSRF, a two-way queue bridge, model import, diagnostics, and a runnable demo shop.
