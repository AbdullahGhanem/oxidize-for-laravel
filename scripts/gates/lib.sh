# Shared helpers for the Oxidize gate scripts (scripts/gates/gate-*.sh). Each gate creates a
# FRESH Laravel 13 app in a temporary directory, installs this repository's PHP package into it
# through a Composer path repository, and checks one part of the 0.2 workflow end to end.
#
# Needs php (pdo_sqlite, and redis for the redis driver), composer, curl and cargo.
# GATE_KEEP=1 keeps the temporary directory for inspection.
#
# GATE_DB picks the fresh app's database: sqlite (default), mysql or pgsql. For mysql and pgsql,
# GATE_DB_HOST, GATE_DB_PORT, GATE_DB_USERNAME and GATE_DB_PASSWORD reach a server where that user
# may create databases; each fresh app gets a new, empty one. GATE_SESSION picks the session
# driver: database (default) or redis, with Redis at GATE_REDIS_HOST:GATE_REDIS_PORT.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
gate_work=$(mktemp -d "${TMPDIR:-/tmp}/oxidize-gate.XXXXXX")
gate_pids=()
GATE_REDIS_HOST=${GATE_REDIS_HOST:-127.0.0.1}
GATE_REDIS_PORT=${GATE_REDIS_PORT:-6379}
GATE_DB=${GATE_DB:-sqlite}
GATE_SESSION=${GATE_SESSION:-database}
GATE_DB_HOST=${GATE_DB_HOST:-127.0.0.1}
GATE_DB_USERNAME=${GATE_DB_USERNAME:-root}
GATE_DB_PASSWORD=${GATE_DB_PASSWORD:-}
case $GATE_DB in
    mysql) GATE_DB_PORT=${GATE_DB_PORT:-3306} ;;
    pgsql) GATE_DB_PORT=${GATE_DB_PORT:-5432} ;;
    sqlite) ;;
    *) echo "GATE_DB must be sqlite, mysql or pgsql" >&2; exit 1 ;;
esac

# Stops a process and its children, such as the PHP server `artisan serve` starts.
kill_tree() {
    local child
    for child in $(pgrep -P "$1" 2>/dev/null); do kill_tree "$child"; done
    kill "$1" 2>/dev/null || true
}

gate_cleanup() {
    local pid
    for pid in "${gate_pids[@]+"${gate_pids[@]}"}"; do kill_tree "$pid"; done
    if [ "${GATE_KEEP:-0}" = 1 ]; then
        echo "Kept $gate_work"
    else
        rm -rf "$gate_work" 2>/dev/null || true
    fi
}
trap gate_cleanup EXIT

log() { printf '\n==> %s\n' "$*"; }
pass() { printf 'PASS: %s\n' "$*"; }
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

# A free TCP port on 127.0.0.1.
free_port() {
    php -r '$s = stream_socket_server("tcp://127.0.0.1:0"); echo explode(":", stream_socket_get_name($s, false))[1];'
}

redis_answers() {
    php -r '$s = @fsockopen($argv[1], (int) $argv[2], $e, $m, 1); if (! $s) exit(1); fwrite($s, "PING\r\n"); exit(str_starts_with((string) fgets($s), "+PONG") ? 0 : 1);' \
        "$GATE_REDIS_HOST" "$GATE_REDIS_PORT"
}

# Creates a fresh Laravel 13 app at $1 with the Oxidize package from this checkout.
fresh_app() {
    local app=$1
    log "Creating a fresh Laravel 13 app in $app"
    composer create-project laravel/laravel "$app" '^13.0' --prefer-dist --no-interaction --no-progress \
        > "$gate_work/create-project.log" 2>&1 || { cat "$gate_work/create-project.log" >&2; fail "composer create-project"; }
    (
        cd "$app"
        # Composer on Windows needs a Windows path, not Git Bash's /d/a/...
        local repository=$root
        if command -v cygpath >/dev/null; then repository=$(cygpath -m "$root"); fi
        composer config repositories.oxidize path "$repository"
        composer config minimum-stability dev
        composer config prefer-stable true
        COMPOSER_MIRROR_PATH_REPOS=1 composer require 'jakub-lipinski/oxidize-for-laravel:*@dev' --no-interaction --no-progress \
            > "$gate_work/composer-require.log" 2>&1 || { cat "$gate_work/composer-require.log" >&2; fail "composer require"; }
        cp "$root/scripts/gates/stubs/oxidize-gate-routes.php" routes/oxidize-gate.php
        printf "\nrequire __DIR__.'/oxidize-gate.php';\n" >> routes/web.php
    )
    configure_database "$app"
    configure_sessions "$app" "$GATE_SESSION"
}

# Points a fresh app at GATE_DB, creating an empty database on a MySQL or PostgreSQL server.
configure_database() {
    local app=$1
    [ "$GATE_DB" = sqlite ] && return 0

    local name="oxidize_gate_$(php -r 'echo bin2hex(random_bytes(5));')"
    php -r '
        [$driver, $host, $port, $user, $password, $name] = array_slice($argv, 1);
        $dsn = $driver === "mysql" ? "mysql:host=$host;port=$port" : "pgsql:host=$host;port=$port;dbname=postgres";
        (new PDO($dsn, $user, $password))->exec("CREATE DATABASE $name");' \
        "$GATE_DB" "$GATE_DB_HOST" "$GATE_DB_PORT" "$GATE_DB_USERNAME" "$GATE_DB_PASSWORD" "$name" \
        || fail "could not create the $GATE_DB database $name"

    set_env "$app/.env" DB_CONNECTION "$GATE_DB"
    set_env "$app/.env" DB_HOST "$GATE_DB_HOST"
    set_env "$app/.env" DB_PORT "$GATE_DB_PORT"
    set_env "$app/.env" DB_DATABASE "$name"
    set_env "$app/.env" DB_USERNAME "$GATE_DB_USERNAME"
    set_env "$app/.env" DB_PASSWORD "$GATE_DB_PASSWORD"
}

# Sets a fresh app's session driver; redis gets GATE_REDIS_* and a prefix of its own.
configure_sessions() {
    local app=$1 driver=$2
    set_env "$app/.env" SESSION_DRIVER "$driver"
    if [ "$driver" = redis ]; then
        redis_answers || fail "redis sessions need Redis at $GATE_REDIS_HOST:$GATE_REDIS_PORT"
        set_env "$app/.env" REDIS_CLIENT phpredis
        set_env "$app/.env" REDIS_HOST "$GATE_REDIS_HOST"
        set_env "$app/.env" REDIS_PORT "$GATE_REDIS_PORT"
        # A prefix of its own, so runs never read each other's sessions...
        set_env "$app/.env" REDIS_PREFIX "gate-$(basename "$app")-$(php -r 'echo bin2hex(random_bytes(3));')-"
    fi
}

# A path native programs understand: D:/... on Windows, unchanged elsewhere.
native_path() {
    if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi
}

# The Rust test's DATABASE_URL and crate features for a fresh app's database.
rust_database_url() {
    local app=$1
    case $GATE_DB in
        sqlite)
            local path="$app/database/database.sqlite"
            # Rust on Windows needs D:/..., not Git Bash's /d/... or /tmp/...
            if command -v cygpath >/dev/null; then path=$(cygpath -m "$path"); fi
            echo "sqlite://$path" ;;
        *)
            local scheme=mysql
            [ "$GATE_DB" = pgsql ] && scheme=postgres
            local credentials=$GATE_DB_USERNAME
            [ -z "$GATE_DB_PASSWORD" ] || credentials="$credentials:$GATE_DB_PASSWORD"
            echo "$scheme://$credentials@$GATE_DB_HOST:$GATE_DB_PORT/$(env_value "$app/.env" DB_DATABASE)" ;;
    esac
}

# Sets KEY=value in a .env file, replacing an existing line.
set_env() {
    local file=$1 key=$2 value=$3
    if grep -q "^$key=" "$file"; then
        php -r '$f = $argv[1]; file_put_contents($f, preg_replace("/^".preg_quote($argv[2], "/")."=.*$/m", $argv[2]."=".addcslashes($argv[3], "\\\\$"), file_get_contents($f)));' "$file" "$key" "$value"
    else
        printf '%s=%s\n' "$key" "$value" >> "$file"
    fi
}

# Reads a value from a .env file.
env_value() {
    grep "^$2=" "$1" | tail -1 | cut -d= -f2- | sed -e 's/^"//' -e 's/"$//'
}

# Starts `php artisan serve` for $1 on port $2, logging to $3.
start_php() {
    local app=$1 port=$2 out=$3
    (cd "$app" && exec php artisan serve --host=127.0.0.1 --port="$port" --no-reload) >"$out" 2>&1 &
    gate_pids+=($!)
    wait_for_http "http://127.0.0.1:$port/up" 60 || { cat "$out" >&2; fail "PHP didn't start on $port"; }
}

# Stops the process started last.
stop_last() {
    kill_tree "${gate_pids[${#gate_pids[@]}-1]}"
}

# Waits up to $2 seconds for $1 to answer.
wait_for_http() {
    local url=$1 seconds=${2:-60} i
    for ((i = 0; i < seconds * 4; i++)); do
        curl -s -o /dev/null "$url" && return 0
        sleep 0.25
    done
    return 1
}

# Asserts a PHP expression over the decoded JSON file $1 ($json in the expression).
assert_json() {
    local file=$1 expression=$2 message=$3
    php -r '$json = json_decode(file_get_contents($argv[1]), true); exit(('"$expression"') ? 0 : 1);' "$file" \
        || fail "$message: $(cat "$file")"
    pass "$message"
}
