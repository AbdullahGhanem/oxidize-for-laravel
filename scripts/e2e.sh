#!/usr/bin/env bash
# End-to-end check that Rust reads the sessions the real PHP app writes.
#
# For each session driver (database on SQLite, redis, file, cookie) this starts
# examples/shop-php and drives it with curl, running crates/oxidize-laravel/tests/e2e.rs with the
# cookie jar after each step:
#   1. PHP logs a user in with "remember me". Rust reads the session, PhpAuth lets the user in
#      (also with only the remember-me cookie), PhpCsrf accepts the PHP token and rejects a wrong
#      one, and Rust writes to the session (OXIDIZE_SESSION_WRITES=true).
#   2. PHP reads back what Rust wrote.
#   3. PHP changes the password: PhpAuth turns the user away.
#   4. PHP logs a user in and out: PhpAuth turns them away.
#
# Needs php (with pdo_sqlite and redis), composer, curl and cargo. Redis: uses the server at
# E2E_REDIS_HOST:E2E_REDIS_PORT (default 127.0.0.1:6379) when one answers, otherwise starts the
# `redis` service from examples/docker-compose.yml and stops it afterwards.
#
#   scripts/e2e.sh                 # every driver
#   scripts/e2e.sh cookie file     # some drivers
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
shop="$root/examples/shop-php"
compose="$root/examples/docker-compose.yml"
drivers=("$@")
[ ${#drivers[@]} -gt 0 ] || drivers=(database redis file cookie)

redis_host=${E2E_REDIS_HOST:-127.0.0.1}
redis_port=${E2E_REDIS_PORT:-6379}
php_port=${E2E_PHP_PORT:-8091}
work=$(mktemp -d)
server_pid=""
started_redis=false

cleanup() {
    [ -z "$server_pid" ] || kill "$server_pid" 2>/dev/null || true
    if $started_redis; then docker compose -f "$compose" stop redis >/dev/null 2>&1 || true; fi
    rm -rf "$work"
}
trap cleanup EXIT

log() { printf '\n==> %s\n' "$*"; }

redis_answers() {
    (exec 3<>"/dev/tcp/$redis_host/$redis_port" && printf 'PING\r\n' >&3 && head -c 5 <&3 | grep -q PONG) 2>/dev/null
}

if ! redis_answers; then
    log "No Redis at $redis_host:$redis_port, starting the docker compose service"
    docker compose -f "$compose" up -d redis
    started_redis=true
    for _ in $(seq 1 30); do redis_answers && break; sleep 1; done
    redis_answers || { echo "Redis didn't come up" >&2; exit 1; }
fi

[ -d "$shop/vendor" ] || (cd "$shop" && composer install --no-interaction --no-progress)

# The PHP app's settings, passed only to PHP so the Rust app keeps its own (and its own key).
# Real environment variables win over shop-php's .env.
app_name="Oxidize Shop"
app_key="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
database="$work/database.sqlite"
touch "$database"
php_env=(
    APP_ENV=local APP_DEBUG=true "APP_NAME=$app_name" "APP_KEY=$app_key"
    DB_CONNECTION=sqlite "DB_DATABASE=$database"
    REDIS_CLIENT=phpredis "REDIS_HOST=$redis_host" "REDIS_PORT=$redis_port"
    CACHE_STORE=array QUEUE_CONNECTION=sync LOG_CHANNEL=stderr
)

log "Migrating a fresh SQLite database for shop-php"
(cd "$shop" && env "${php_env[@]}" php artisan migrate --force --no-interaction >/dev/null)

log "Building the Rust test"
(cd "$root" && cargo test -p oxidize-laravel --features database-sqlite --test e2e --no-run --quiet)

# Runs crates/oxidize-laravel/tests/e2e.rs in a mode, with the PHP app's settings.
rust() {
    local mode=$1 driver=$2 jar=$3 expected=$4
    local variables=(
        "OXIDIZE_E2E_MODE=$mode"
        "OXIDIZE_E2E_COOKIE_JAR=$jar"
        "OXIDIZE_E2E_EXPECTED=$expected"
        "OXIDIZE_APP_KEY=$app_key"
        "OXIDIZE_APP_NAME=$app_name"
        "OXIDIZE_SESSION_DRIVER=$driver"
        "OXIDIZE_SESSION_FILES=$shop/storage/framework/sessions"
        "OXIDIZE_SESSION_WRITES=true"
        "OXIDIZE_LOGIN_URL=http://127.0.0.1:$php_port/login"
        "OXIDIZE_REDIS_HOST=$redis_host"
        "OXIDIZE_REDIS_PORT=$redis_port"
        "DATABASE_URL=sqlite://$database"
    )
    [ -z "${E2E_COOKIE_OUT:-}" ] || variables+=("OXIDIZE_E2E_COOKIE_OUT=$E2E_COOKIE_OUT")

    (cd "$root" && env "${variables[@]}" \
        cargo test -p oxidize-laravel --features database-sqlite --test e2e --quiet -- --ignored --nocapture)
}

# GETs a shop-php e2e route with curl, failing loudly when it doesn't return JSON.
php_get() {
    local path=$1 out=$2
    shift 2
    if ! curl -sSf "$@" -o "$out" "http://127.0.0.1:$php_port$path" || ! grep -q '^{' "$out"; then
        cat "$out" >&2 2>/dev/null || true
        cat "$work/server.log" >&2
        exit 1
    fi
}

# Asserts a PHP expression over the decoded JSON file in $json.
php_assert() {
    local json=$1 expression=$2 message=$3
    php -r '$json = json_decode(file_get_contents($argv[1]), true); exit(('"$expression"') ? 0 : 1);' "$json" \
        || { echo "FAILED: $message: $(cat "$json")" >&2; exit 1; }
    echo "PHP: $message"
}

for driver in "${drivers[@]}"; do
    log "$driver: starting shop-php"

    # Like `artisan serve`: the built-in server runs from public/ with Laravel's router script...
    (cd "$shop/public" && exec env "${php_env[@]}" "SESSION_DRIVER=$driver" php -S "127.0.0.1:$php_port" \
        ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) >"$work/server.log" 2>&1 &
    server_pid=$!
    for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$php_port/up" && break; sleep 0.1; done

    log "$driver: logged in on PHP, checking the Rust side"
    php_get /e2e/login "$work/$driver-login.json" -c "$work/$driver.cookies"
    E2E_COOKIE_OUT="$work/$driver-after-rust.cookie" \
        rust signed-in "$driver" "$work/$driver.cookies" "$work/$driver-login.json"

    log "$driver: PHP reads what Rust wrote"
    php_get /e2e/session "$work/$driver-session.json" -H "Cookie: $(cat "$work/$driver-after-rust.cookie")"
    php_assert "$work/$driver-session.json" '$json["user_id"] === 1' "still logged in after the Rust write"
    php_assert "$work/$driver-session.json" '$json["cart"]["coupon"] === "RUST10" && count($json["cart"]["items"]) === 2' "cart.coupon from Rust, items kept"
    php_assert "$work/$driver-session.json" '$json["status"] === "Coupon applied from Rust" && $json["flash_new"] === ["status"]' "the status Rust flashed"
    php_assert "$work/$driver-session.json" '$json["visits"] === null' "visits, which Rust forgot"

    log "$driver: password changed on PHP"
    php_get /e2e/password "$work/$driver-password.json" -b "$work/$driver.cookies"
    E2E_COOKIE_OUT="$work/$driver-after-guest.cookie" \
        rust signed-out "$driver" "$work/$driver.cookies" "$work/$driver-login.json"
    php_get /e2e/session "$work/$driver-intended.json" -H "Cookie: $(cat "$work/$driver-after-guest.cookie")"
    php_assert "$work/$driver-intended.json" '$json["intended"] === "http://localhost/account"' "url.intended from the Rust redirect"

    log "$driver: logged out on PHP"
    php_get /e2e/login "$work/$driver-login-2.json" -c "$work/$driver-2.cookies"
    php_get /e2e/logout "$work/$driver-logout.json" -b "$work/$driver-2.cookies" -c "$work/$driver-2.cookies"
    E2E_COOKIE_OUT="$work/$driver-after-logout.cookie" \
        rust signed-out "$driver" "$work/$driver-2.cookies" "$work/$driver-login-2.json"
    php_get /e2e/session "$work/$driver-after-logout.json" -H "Cookie: $(cat "$work/$driver-after-logout.cookie")"
    php_assert "$work/$driver-after-logout.json" '$json["user_id"] === null && $json["intended"] === "http://localhost/account"' "logged out, with url.intended from the Rust redirect"

    kill "$server_pid"; wait "$server_pid" 2>/dev/null || true; server_pid=""
done

log "All drivers passed: ${drivers[*]}"
