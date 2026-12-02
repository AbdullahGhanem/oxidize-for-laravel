# Shared helpers for the Oxidize gate scripts (scripts/gates/gate-*.sh). Each gate creates a
# FRESH Laravel 13 app in a temporary directory, installs this repository's PHP package into it
# through a Composer path repository, and checks one part of the 0.2 workflow end to end.
#
# Needs php (pdo_sqlite, and redis for the redis driver), composer, curl and cargo.
# GATE_KEEP=1 keeps the temporary directory for inspection.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
gate_work=$(mktemp -d "${TMPDIR:-/tmp}/oxidize-gate.XXXXXX")
gate_pids=()
GATE_REDIS_HOST=${GATE_REDIS_HOST:-127.0.0.1}
GATE_REDIS_PORT=${GATE_REDIS_PORT:-6379}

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
        rm -rf "$gate_work"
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
    composer create-project laravel/laravel "$app" '^13.0' --prefer-dist --no-interaction --no-progress --quiet
    (
        cd "$app"
        composer config repositories.oxidize path "$root"
        composer config minimum-stability dev
        composer config prefer-stable true
        COMPOSER_MIRROR_PATH_REPOS=1 composer require 'jakub-lipinski/oxidize-for-laravel:*@dev' --no-interaction --no-progress --quiet
        cp "$root/scripts/gates/stubs/oxidize-gate-routes.php" routes/oxidize-gate.php
        printf "\nrequire __DIR__.'/oxidize-gate.php';\n" >> routes/web.php
    )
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
