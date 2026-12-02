#!/usr/bin/env bash
# GATE 1: the config manifest replaces OXIDIZE_* copying.
#
# For a fresh Laravel 13 app with database sessions and one with Redis sessions: write the
# manifest with `php artisan oxidize:manifest`, check what it holds, then run the auth
# end-to-end test (crates/oxidize-laravel/tests/e2e.rs) against the running PHP app with no
# OXIDIZE_* variable at all. Rust finds rust/oxidize.json in its base path and reads only
# APP_KEY from the environment, under the PHP app's own name.
#
#   scripts/gates/gate-1.sh [database] [redis]
set -euo pipefail
source "$(dirname "$0")/lib.sh"

drivers=("$@")
[ ${#drivers[@]} -gt 0 ] || drivers=(database redis)

if env | grep -q '^OXIDIZE_'; then
    fail "unset every OXIDIZE_* variable before running this gate: $(env | grep '^OXIDIZE_' | cut -d= -f1 | tr '\n' ' ')"
fi

template="$gate_work/template"
fresh_app "$template"
(cd "$template" && php artisan migrate --force --no-interaction --quiet)

log "Building the Rust end-to-end test"
(cd "$root" && cargo test -p oxidize-laravel --features database-sqlite --test e2e --no-run --quiet)

for driver in "${drivers[@]}"; do
    app="$gate_work/$driver"
    cp -R "$template" "$app"
    # A copied SQLite path would still point into the template...
    set_env "$app/.env" SESSION_DRIVER "$driver"
    if [ "$driver" = redis ]; then
        redis_answers || fail "the redis gate needs Redis at $GATE_REDIS_HOST:$GATE_REDIS_PORT"
        set_env "$app/.env" REDIS_CLIENT phpredis
        set_env "$app/.env" REDIS_HOST "$GATE_REDIS_HOST"
        set_env "$app/.env" REDIS_PORT "$GATE_REDIS_PORT"
        # A prefix of its own, so runs never read each other's sessions...
        set_env "$app/.env" REDIS_PREFIX "gate-$(basename "$gate_work")-"
    fi

    log "$driver: writing the manifest"
    mkdir -p "$app/rust"
    (cd "$app" && php artisan oxidize:manifest)
    manifest="$app/rust/oxidize.json"
    app_key=$(env_value "$app/.env" APP_KEY)
    cookie=$(cd "$app" && php artisan tinker --execute 'echo config("session.cookie");')

    assert_json "$manifest" '$json["session"]["driver"] === "'"$driver"'"' "$driver: manifest has the session driver"
    assert_json "$manifest" '$json["session"]["cookie"] === "'"$cookie"'"' "$driver: manifest has the resolved cookie name"
    assert_json "$manifest" 'str_starts_with($json["laravel"], "13.") && $json["format"] === 1' "$driver: manifest has the Laravel version and format"
    assert_json "$manifest" '$json["auth"]["guard"] === "web" && $json["auth"]["table"] === "users"' "$driver: manifest has the guard and the users table"
    assert_json "$manifest" 'preg_match("/^sha256:[0-9a-f]{64}$/", $json["hash"]) === 1' "$driver: manifest has a hash"
    grep -q -- "${app_key#base64:}" "$manifest" && fail "$driver: the manifest contains APP_KEY"
    pass "$driver: manifest holds no APP_KEY"
    (cd "$app" && php artisan oxidize:manifest --check >/dev/null) || fail "$driver: manifest --check"
    pass "$driver: oxidize:manifest --check agrees with the written file"

    port=$(free_port)
    start_php "$app" "$port" "$gate_work/$driver-php.log"

    rust() {
        local mode=$1 jar=$2 expected=$3
        (cd "$root" && env "E2E_MODE=$mode" "E2E_DRIVER=$driver" "E2E_COOKIE_JAR=$jar" "E2E_EXPECTED=$expected" \
            "E2E_RUST_APP=$app/rust" "APP_KEY=$app_key" \
            "DATABASE_URL=sqlite://$app/database/database.sqlite" \
            cargo test -p oxidize-laravel --features database-sqlite --test e2e --quiet -- --ignored --nocapture) \
            || fail "$driver: Rust e2e ($mode)"
    }

    log "$driver: logged in on PHP, checking the Rust side with zero OXIDIZE_* variables"
    curl -sSf -c "$gate_work/$driver.jar" -o "$gate_work/$driver-login.json" "http://127.0.0.1:$port/gate/login"
    rust signed-in "$gate_work/$driver.jar" "$gate_work/$driver-login.json"
    pass "$driver: Rust read the session, PhpAuth (session and remember-me) and PhpCsrf"

    log "$driver: password changed on PHP"
    curl -sSf -b "$gate_work/$driver.jar" -o /dev/null "http://127.0.0.1:$port/gate/password"
    rust signed-out "$gate_work/$driver.jar" "$gate_work/$driver-login.json"
    pass "$driver: PhpAuth rejected the session after the password change"

    log "$driver: logged out on PHP"
    curl -sSf -c "$gate_work/$driver-2.jar" -o "$gate_work/$driver-login-2.json" "http://127.0.0.1:$port/gate/login"
    curl -sSf -b "$gate_work/$driver-2.jar" -c "$gate_work/$driver-2.jar" -o /dev/null "http://127.0.0.1:$port/gate/logout"
    rust signed-out "$gate_work/$driver-2.jar" "$gate_work/$driver-login-2.json"
    pass "$driver: PhpAuth rejected the session after logout"

    stop_last
done

log "GATE 1 passed for: ${drivers[*]}"
