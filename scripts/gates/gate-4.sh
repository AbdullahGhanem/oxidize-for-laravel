#!/usr/bin/env bash
# GATE 4: proxy configs generated from the Rust app's routes route a fresh app correctly.
#
# After `oxidize:install`, the gate adds a Rust route with a required and an optional parameter,
# runs both apps on the host, generates Nginx, Caddy and Traefik configs with
# `php artisan oxidize:proxy`, starts each proxy in Docker, and checks through each one that Rust
# paths reach Rust (with and without a trailing slash), everything else reaches PHP, and a login
# made through the proxy is visible to Rust.
#
# Needs Docker. GATE_PROXIES="nginx caddy" limits the proxies.
#
#   scripts/gates/gate-4.sh
set -euo pipefail
source "$(dirname "$0")/lib.sh"

proxies=(${GATE_PROXIES:-nginx caddy traefik})
docker info >/dev/null 2>&1 || fail "gate 4 needs a running Docker daemon"

app="$gate_work/app"
fresh_app "$app"
(cd "$app" && php artisan migrate --force --no-interaction --quiet)
(cd "$app" && php artisan oxidize:install --no-interaction --skip-build --crate-path="$root/crates/oxidize-laravel") \
    > "$gate_work/install.log" 2>&1 || { cat "$gate_work/install.log" >&2; fail "oxidize:install"; }

# A Rust route with parameters, next to the scaffolded ones...
php -r '$f = $argv[1]; $s = file_get_contents($f);
    $s = str_replace("route.get(\"/oxidize/whoami\", oxidize::whoami);", "route.get(\"/oxidize/whoami\", oxidize::whoami);\n    route.get(\"/catalog/{category}/{product?}\", async || \"rust catalog\");", $s);
    file_put_contents($f, $s);' "$app/rust/src/routes/web.rs"

log "Building the Rust app"
(cd "$app/rust" && cargo build --quiet) || fail "cargo build"

php_port=$(free_port)
rust_port=$(free_port)
(cd "$app" && exec php artisan serve --host=0.0.0.0 --port="$php_port" --no-reload) >"$gate_work/php.log" 2>&1 &
gate_pids+=($!)
(cd "$app/rust" && exec env SERVER_HOST=0.0.0.0 SERVER_PORT="$rust_port" ./target/debug/rust) >"$gate_work/rust.log" 2>&1 &
gate_pids+=($!)
wait_for_http "http://127.0.0.1:$php_port/up" 60 || fail "PHP didn't start"
wait_for_http "http://127.0.0.1:$rust_port/oxidize/health" 60 || { cat "$gate_work/rust.log" >&2; fail "Rust didn't start"; }

containers=()
stop_containers() {
    local container
    for container in "${containers[@]+"${containers[@]}"}"; do docker rm -f "$container" >/dev/null 2>&1 || true; done
}
trap 'stop_containers; gate_cleanup' EXIT

php_upstream="http://host.docker.internal:$php_port"
rust_upstream="http://host.docker.internal:$rust_port"

for proxy in "${proxies[@]}"; do
    log "$proxy: generating the config"
    case $proxy in
        nginx) config="$gate_work/nginx.conf"; name=_ ;;
        caddy) config="$gate_work/Caddyfile"; name=:80 ;;
        traefik) config="$gate_work/traefik.yml"; name=_ ;;
    esac
    (cd "$app" && php artisan oxidize:proxy "$proxy" --php-upstream="$php_upstream" --rust-upstream="$rust_upstream" \
        --server-name="$name" --output="$config") >/dev/null || fail "$proxy: oxidize:proxy"
    grep -q '/oxidize/health' "$config" || fail "$proxy: the config doesn't list /oxidize/health"

    port=$(free_port)
    container="oxidize-gate-$proxy-$$"
    containers+=("$container")
    case $proxy in
        nginx)
            docker run -d --name "$container" --add-host host.docker.internal:host-gateway -p "127.0.0.1:$port:80" \
                -v "$config:/etc/nginx/conf.d/default.conf:ro" nginx:1.29-alpine >/dev/null ;;
        caddy)
            docker run -d --name "$container" --add-host host.docker.internal:host-gateway -p "127.0.0.1:$port:80" \
                -v "$config:/etc/caddy/Caddyfile:ro" caddy:2.10-alpine >/dev/null ;;
        traefik)
            docker run -d --name "$container" --add-host host.docker.internal:host-gateway -p "127.0.0.1:$port:80" \
                -v "$config:/etc/traefik/dynamic.yml:ro" traefik:v3.5 \
                --entrypoints.web.address=:80 --providers.file.filename=/etc/traefik/dynamic.yml >/dev/null ;;
    esac
    url="http://127.0.0.1:$port"
    wait_for_http "$url/up" 60 || { docker logs "$container" >&2; fail "$proxy didn't start"; }

    # Which app answered: Rust's JSON says "runtime":"rust"; PHP's /gate/php-page says "php"...
    runtime() {
        local body
        body=$(curl -s -b "$gate_work/$proxy.jar" -c "$gate_work/$proxy.jar" "$url$1")
        case $body in
            *'"runtime":"rust"'* | 'rust catalog') echo rust ;;
            *) echo php ;;
        esac
    }
    expect() {
        local path=$1 expected=$2 actual
        actual=$(runtime "$path")
        [ "$actual" = "$expected" ] || { docker logs "$container" 2>&1 | tail -20 >&2; fail "$proxy: $path went to $actual, expected $expected"; }
        pass "$proxy: $path -> $expected"
    }

    # Traefik can answer before it has applied every router from the file; wait for a Rust path...
    for _ in $(seq 1 40); do
        [ "$(runtime /oxidize/health)" = rust ] && break
        sleep 0.5
    done
    if [ "$(runtime /oxidize/health)" != rust ]; then
        curl -s -i "$url/oxidize/health" >&2 || true
        docker logs "$container" >&2 || true
    fi

    expect /oxidize/health rust
    expect /oxidize/health/ rust
    expect /oxidize/healthz php
    expect /oxidize php
    expect /catalog/shoes rust
    expect /catalog/shoes/boot-7 rust
    expect /catalog/shoes/boot-7/ rust
    expect /catalog php
    expect /catalog/shoes/boot-7/reviews php
    expect / php
    expect /gate/php-page php

    curl -sSf -b "$gate_work/$proxy.jar" -c "$gate_work/$proxy.jar" -o /dev/null "$url/gate/login"
    curl -sSf -b "$gate_work/$proxy.jar" -o "$gate_work/$proxy-whoami.json" "$url/oxidize/whoami"
    assert_json "$gate_work/$proxy-whoami.json" '$json["user"]["name"] === "Gate Customer"' "$proxy: a login through the proxy is visible to Rust"

    docker rm -f "$container" >/dev/null
done

log "GATE 4 passed for: ${proxies[*]}"
