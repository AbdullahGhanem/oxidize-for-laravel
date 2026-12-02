# Level 3: Production

In production you still run two applications: your PHP app (PHP-FPM, FrankenPHP or Octane) and the Laravel for Rust binary, each with its own queue worker, behind one reverse proxy. Oxidize generates the proxy rules and checks that the pieces agree, but it doesn't merge the two runtimes into one process.

## Generate the proxy rules

The Rust app's routes decide what goes to Rust. Oxidize reads them with `laravel route:list --json` and writes the matching rules:

```sh
php artisan oxidize:proxy nginx   --php-upstream=unix:/run/php/php8.4-fpm.sock --rust-upstream=http://127.0.0.1:8000
php artisan oxidize:proxy caddy   --php-upstream=fastcgi://127.0.0.1:9000
php artisan oxidize:proxy traefik --php-upstream=http://php:8080 --rust-upstream=http://rust:8000
```

The command prints the configuration. With `--output=<file>` it writes the file, and when the file already exists it shows a diff first (`--dry-run` shows only the diff). It never touches a server file you didn't name.

How Rust routes become proxy rules:

| Rust route | Matches |
| --- | --- |
| `/search` | `/search` and `/search/` |
| `/search/{query}`, `/blog/{post:slug}` | one path segment in place of the parameter |
| `/users/user-{id}` | `user-` followed by one segment |
| `/archive/{year?}/{month?}` | `/archive`, `/archive/2026` and `/archive/2026/10` |
| `/files/{*path}` | `/files/` followed by anything, slashes included |
| a route with a domain | the same paths on matching hosts |

Proxies route by path, so a path belongs to one app whatever the HTTP method. The fallback route and framework routes such as `/broadcasting/auth` stay with PHP unless you pass `--include-framework`. A new Laravel for Rust app answers `/` and `/api/version`; `oxidize:install` leaves those starter routes out so your PHP app keeps them.

The workflow for moving a route is: add the route in Rust, regenerate the config, review the diff, reload the proxy. To catch a forgotten regeneration, run `oxidize:proxy ... --output=deploy/nginx.conf --dry-run` in CI and fail on a diff, or commit the generated file and compare it.

PHP upstreams: `http://host:port` proxies to an HTTP server such as FrankenPHP, Octane or another Nginx. `fastcgi://host:port` and `unix:/path/to/php-fpm.sock` talk to PHP-FPM directly and need `--root`, the PHP app's `public` directory. Traefik only proxies HTTP.

### Laravel Cloud

**Verify before you rely on this.** Laravel Cloud documents a domain per application. It doesn't describe one custom domain split between two Cloud applications by path. Run each app with its own Cloud origin and put an edge proxy you control in front of both, using the generated rules with the two Cloud origins as upstreams. Check the forwarded `Host`, TLS, redirects and cookie domain before going live.

## Front-door mode is for development

`oxidize:dev` puts the Rust app in front: it serves its own routes and passes every other request to PHP. That keeps development to one command, but in production it would make the Rust process a single point of failure for the whole site, and add a hop to every PHP request. In production, put Nginx, Caddy or Traefik in front of both apps. The front door only runs when `OXIDIZE_FRONT_DOOR` is set.

## Run the processes

Build the Rust app once per release:

```sh
cd rust && cargo build --release
```

A systemd unit for the Rust server, with a second one for its worker (`queue:work oxidize`):

```ini
[Unit]
Description=Shop (Laravel for Rust)
After=network.target

[Service]
WorkingDirectory=/srv/shop/rust
ExecStart=/srv/shop/rust/target/release/rust
EnvironmentFile=/srv/shop/rust/.env
Environment=SERVER_HOST=127.0.0.1 SERVER_PORT=8000
Restart=always
User=www-data

[Install]
WantedBy=multi-user.target
```

Keep your PHP workers as they are. They run the jobs Rust sends with `to_php()`. With Docker, run the Rust binary in its own container next to PHP. `examples/docker-compose.yml` runs PHP-FPM, Nginx, the Rust app, MySQL, Redis, Mailpit and Caddy together.

## Deploy

1. Deploy the PHP app as usual. `composer install` runs the manifest hook, so `rust/oxidize.json` matches the release's PHP config. If you build the Rust app in a separate step, run `php artisan oxidize:manifest --path=<release>/rust/oxidize.json` there.
2. Build and start the new Rust binary, with the same `APP_KEY` (and `APP_PREVIOUS_KEYS`) as PHP.
3. Regenerate the proxy config if Rust routes changed, and reload the proxy.
4. Restart the Rust server and worker whenever the manifest changes. The Rust app reads it at boot, and a broken manifest stops it from starting rather than serving with wrong settings.

Release the Composer package and the crate in lockstep: `jakub-lipinski/oxidize-for-laravel` and `oxidize-laravel` share version numbers, and the doctor flags a mismatch.

## Check everything with the doctor

```sh
php artisan oxidize:doctor --rust-url=http://127.0.0.1:8000 --url=https://shop.example.com
```

It reports each area with a fix for every failure:

```text
  PHP app ................................................ PASS
  Laravel 13.45.0, database sessions.
  Rust toolchain ......................................... PASS
  rustc 1.100.1, the Laravel CLI, and the provider in src/app.rs.
  Manifest ............................................... FAIL
  rust/oxidize.json is stale: the PHP config changed since it was written (sha256:…, now sha256:…).
  Fix: Run: php artisan oxidize:manifest (or php artisan oxidize:doctor --fix), then restart the Rust app.
  Database ............................................... PASS
  Both apps use the same sqlite database.
  ...

   ERROR  8/9 passed.
```

The areas are the PHP app, the Rust toolchain and provider, manifest freshness, the shared database, a real session round trip (PHP writes a session, Rust reads it back), the auth bridge, the queue bridge, the proxy (a request to `/_oxidize/probe` through the public URL must reach Rust), and the PHP and Rust versions. `--fix` applies only local fixes: it regenerates the manifest, registers a missing provider in `rust/src/app.rs`, and writes proxy configs to `rust/proxy/`. It lists what it changed and never touches a server.

The Rust app has a doctor too, `laravel oxidize:doctor`, which compares its configuration with the PHP app's through a signed local handshake. See the [routing guide](routing.md) for the demo shop's proxy setup.

## Monitoring

- `/oxidize/health`, added by the installer, answers from the Rust app. `/_oxidize/probe` without a signature answers `{"runtime":"rust"}`. Use either as the proxy's or orchestrator's health check.
- Watch the Rust log for the boot warnings Oxidize writes: a missing manifest, deprecated `OXIDIZE_*` variables, and session store read failures.
- Run the doctor against staging after each deploy.

## Security

- `/_oxidize/probe` returns session details only for requests signed with the PHP `APP_KEY`, valid for 60 seconds, and only about the caller's own session. A wrong signature gets a 403.
- The handshake behind `laravel oxidize:doctor` answers only loopback requests in the `local` and `testing` environments, signed with `OXIDIZE_HANDSHAKE_SECRET`.
- Session reads are read-only by default, MACs are compared in constant time, and neither secrets nor session payloads are logged. A tampered cookie is a guest. A session store outage is a guest too, or a 503 with `OXIDIZE_SESSION_FAIL_CLOSED=true`.

[SECURITY.md](../SECURITY.md) has the full review and how to report a vulnerability.
