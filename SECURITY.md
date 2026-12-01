# Security

Report suspected vulnerabilities privately through [GitHub Security Advisories](https://github.com/jakub-lipinski/oxidize-for-laravel/security/advisories/new). Include affected versions and the relevant configuration with keys, credentials, cookies and session data removed.

## Release review

- **PHP serialization.** The Rust parser returns inert values. PHP class names, properties, enum cases and references are data. It does not instantiate PHP objects, call hooks or resolve references. It rejects custom-serialized objects (`C:`), invalid lengths and trailing input. Defaults are 8 MiB of serialized input and 128 levels of nested arrays and objects. Those are parser limits. Configure HTTP header and backend limits separately.
- **Authentication and integrity.** CBC payload MACs, cookie name prefixes, CSRF tokens, remember tokens and password fingerprints use constant-time comparisons. GCM verifies its authentication tag through RustCrypto. The PHP diagnostic handshake uses `hash_equals` with a signed, short-lived challenge and requires a direct loopback request.
- **Error handling.** Request-level session errors and outage warnings omit backend errors and session values. Cookie and session debug output is redacted. Keep application debug mode off on public deployments and avoid logging request cookies, query bindings or job arguments in your application's telemetry.
- **Writes.** Rust leaves PHP sessions read-only unless `OXIDIZE_SESSION_WRITES=true`. Writes update an existing session and can race with PHP's end-of-request save. PHP owns the shared schema. Keep Rust migrations on a separate database or schema.
- **Cookie flags.** PHP controls the session ID cookie. When Rust writes a cookie-driver data cookie, it mirrors the configured PHP path, domain, Secure, HttpOnly, SameSite, Partitioned and expiry settings. Enable Secure under HTTPS and align the session cookie configuration in both apps.
- **Key rotation.** Set the same current key and previous keys in PHP and Oxidize. Reading cookies can use previous keys, and new encryption uses the current key. Keep previous keys only for the rotation window. PHP password fingerprints and remember cookies can require users to sign in again after rotating the current key.
- **Tampering and outages.** Invalid session cookies produce a guest session and do not fall back to remember-me authentication. An invalid remember cookie cannot authenticate a user. A session store read failure emits a warning and defaults to a guest session, with session writes disabled for that request. Set `OXIDIZE_SESSION_FAIL_CLOSED=true` to return HTTP 503 instead. A missing or expired session still supports normal remember-me authentication. Protected write routes should use the PHP CSRF middleware.

## Wire-format test coverage

LLVM line coverage from the Rust package's automated suite with the SQLite, MySQL and default Redis features enabled. The separate service-backed end-to-end runs are outside this coverage measurement.

| Code | Covered lines |
| --- | ---: |
| PHP serialization and JSON conversion | 351/361 (97.2%) |
| Encryption | 238/247 (96.4%) |
| Cookie validation and prefixes | 23/23 (100%) |
| Authentication and CSRF | 213/233 (91.4%) |
| Session formats and stores | 705/923 (76.4%) |
| PHP job serialization and delivery | 166/213 (77.9%) |
| Rust queue envelopes and driver | 156/322 (48.4%) |

Reproduce with `cargo llvm-cov -p oxidize-laravel --features database-sqlite,database-mysql`.
