#!/usr/bin/env bash
# End-to-end check that Rust reads the sessions the real PHP app writes.
#
# For each session driver (database on SQLite, redis, file, cookie) this starts
# examples/shop-php, logs a user in over HTTP with curl (GET /e2e/login), and runs
# crates/oxidize-laravel/tests/e2e.rs with the cookie jar. The Rust test asserts it reads the
# same session ID, user ID and cart that PHP reported.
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

for driver in "${drivers[@]}"; do
    log "$driver: logging in on the PHP app"

    # Like `artisan serve`: the built-in server runs from public/ with Laravel's router script...
    (cd "$shop/public" && exec env "${php_env[@]}" "SESSION_DRIVER=$driver" php -S "127.0.0.1:$php_port" \
        ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) >"$work/$driver-server.log" 2>&1 &
    server_pid=$!

    for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$php_port/up" && break; sleep 0.1; done

    if ! curl -sSf -c "$work/$driver.cookies" -o "$work/$driver.json" "http://127.0.0.1:$php_port/e2e/login" \
        || ! grep -q '"session_id"' "$work/$driver.json"; then
        cat "$work/$driver.json" >&2 2>/dev/null || true
        cat "$work/$driver-server.log" >&2
        exit 1
    fi
    kill "$server_pid"; wait "$server_pid" 2>/dev/null || true; server_pid=""
    echo "PHP: $(cat "$work/$driver.json")"

    log "$driver: reading the session from Rust"
    (
        cd "$root"
        OXIDIZE_E2E_COOKIE_JAR="$work/$driver.cookies" \
        OXIDIZE_E2E_EXPECTED="$work/$driver.json" \
        OXIDIZE_APP_KEY="$app_key" \
        OXIDIZE_APP_NAME="$app_name" \
        OXIDIZE_SESSION_DRIVER="$driver" \
        OXIDIZE_SESSION_FILES="$shop/storage/framework/sessions" \
        OXIDIZE_REDIS_HOST="$redis_host" \
        OXIDIZE_REDIS_PORT="$redis_port" \
        DATABASE_URL="sqlite://$database" \
            cargo test -p oxidize-laravel --features database-sqlite --test e2e --quiet -- --ignored --nocapture
    )
done

log "All drivers passed: ${drivers[*]}"
