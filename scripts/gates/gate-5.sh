#!/usr/bin/env bash
# GATE 5: `php artisan oxidize:doctor` finds five deliberate breakages in a fresh Laravel 13 app
# and prints the right fix for each; `--fix` repairs the local ones.
#
#   1. a stale manifest (the PHP config changed)           --fix regenerates it
#   2. a wrong APP_KEY in the Rust app                     fix printed
#   3. OxidizeServiceProvider missing from src/app.rs      --fix registers it
#   4. a wrong session cookie name in the Rust app         fix printed
#   5. a public URL that doesn't forward to Rust           --fix writes proxy configs to files
#
#   scripts/gates/gate-5.sh
set -euo pipefail
source "$(dirname "$0")/lib.sh"

app="$gate_work/app"
fresh_app "$app"
php_port=$(free_port)
rust_port=$(free_port)
# The public URL is the Rust front door, as with oxidize:dev...
set_env "$app/.env" APP_URL "http://127.0.0.1:$rust_port"
(cd "$app" && php artisan migrate --force --no-interaction --quiet)
(cd "$app" && php artisan oxidize:install --no-interaction --skip-build --crate-path="$root/crates/oxidize-laravel") \
    > "$gate_work/install.log" 2>&1 || { cat "$gate_work/install.log" >&2; fail "oxidize:install"; }

build_rust() { (cd "$app/rust" && cargo build --quiet) || fail "cargo build"; }
rust_pid=""
start_rust() {
    (cd "$app/rust" && exec env SERVER_PORT="$rust_port" OXIDIZE_FRONT_DOOR="http://127.0.0.1:$php_port" ./target/debug/rust) \
        >>"$gate_work/rust.log" 2>&1 &
    rust_pid=$!
    gate_pids+=($rust_pid)
    wait_for_http "http://127.0.0.1:$rust_port/oxidize/health" 60 || { tail -20 "$gate_work/rust.log" >&2; fail "Rust didn't start"; }
}
restart_rust() { kill_tree "$rust_pid"; sleep 0.5; start_rust; }

log "Building and starting both apps"
build_rust
start_php "$app" "$php_port" "$gate_work/php.log"
start_rust
# A user for the auth check...
curl -sSf -o /dev/null "http://127.0.0.1:$php_port/gate/login"

doctor() {
    (cd "$app" && php artisan oxidize:doctor --rust-url="http://127.0.0.1:$rust_port" "$@") > "$gate_work/doctor.txt" 2>&1
}
doctor_passes() {
    doctor || { cat "$gate_work/doctor.txt" >&2; fail "$1: the doctor should pass"; }
    pass "doctor: $(grep -Eo '[0-9]+/[0-9]+ passed' "$gate_work/doctor.txt") ($2)"
}
# Expects the doctor to fail and print each pattern (grep -E).
doctor_finds() {
    local label=$1
    shift
    if doctor; then cat "$gate_work/doctor.txt" >&2; fail "$label: the doctor passed"; fi
    local pattern
    for pattern in "$@"; do
        grep -Eq -- "$pattern" "$gate_work/doctor.txt" || { cat "$gate_work/doctor.txt" >&2; fail "$label: no \"$pattern\" in the report"; }
    done
    pass "$label: detected ($(grep -Eo '[0-9]+/[0-9]+ passed' "$gate_work/doctor.txt")) with the fix"
}

doctor_passes baseline "baseline"

log "1. Stale manifest"
set_env "$app/.env" SESSION_LIFETIME 45
doctor_finds "stale manifest" 'Manifest .*FAIL' 'is stale' 'Fix: Run: php artisan oxidize:manifest'
doctor --fix || true
grep -q 'Regenerated rust/oxidize.json' "$gate_work/doctor.txt" || { cat "$gate_work/doctor.txt" >&2; fail "--fix didn't regenerate the manifest"; }
restart_rust
doctor_passes "after --fix" "--fix regenerated the manifest"

log "2. Wrong APP_KEY in the Rust app"
cp "$app/rust/.env" "$gate_work/rust.env"
set_env "$app/rust/.env" APP_KEY "base64:$(php -r 'echo base64_encode(random_bytes(32));')"
restart_rust
doctor_finds "wrong key" 'Session .*FAIL' "APP_KEY is not the PHP app's APP_KEY" 'Fix: Set APP_KEY in rust/.env'
cp "$gate_work/rust.env" "$app/rust/.env"
restart_rust
doctor_passes "after restoring the key" "key restored"

log "3. Missing provider"
cp "$app/rust/src/app.rs" "$gate_work/app.rs"
php -r '$f = $argv[1]; file_put_contents($f, preg_replace("/\s*\.with_providers\(\|providers\| \{.*?\}\)/s", "", file_get_contents($f), 1));' "$app/rust/src/app.rs"
grep -q OxidizeServiceProvider "$app/rust/src/app.rs" && fail "the provider is still registered"
build_rust
restart_rust
doctor_finds "missing provider" 'does not register OxidizeServiceProvider' 'php artisan oxidize:doctor --fix' "doesn't have OxidizeServiceProvider"
doctor --fix || true
grep -q 'Registered OxidizeServiceProvider' "$gate_work/doctor.txt" || { cat "$gate_work/doctor.txt" >&2; fail "--fix didn't register the provider"; }
grep -q 'OxidizeServiceProvider' "$app/rust/src/app.rs" || fail "the provider isn't back in app.rs"
build_rust
restart_rust
doctor_passes "after --fix" "--fix registered the provider"

log "4. Wrong session cookie name in the Rust app"
printf '\nOXIDIZE_SESSION_COOKIE=not-the-php-cookie\n' >> "$app/rust/.env"
restart_rust
doctor_finds "wrong cookie" 'Rust reads the session cookie "not-the-php-cookie"' 'OXIDIZE_SESSION_COOKIE overrides the manifest' 'Fix: Remove OXIDIZE_SESSION_COOKIE'
cp "$gate_work/rust.env" "$app/rust/.env"
restart_rust
doctor_passes "after removing the override" "cookie override removed"

log "5. A public URL that doesn't forward to Rust"
set_env "$app/.env" APP_URL "http://127.0.0.1:$php_port"
(cd "$app" && php artisan oxidize:manifest >/dev/null)
restart_rust
doctor_finds "proxy not forwarding" 'Proxy .*FAIL' 'did not reach Rust' 'Fix: Send the Rust routes to Rust: php artisan oxidize:proxy'
doctor --fix || true
for file in nginx.conf Caddyfile; do
    grep -q '/_oxidize/probe' "$app/rust/proxy/$file" 2>/dev/null || { cat "$gate_work/doctor.txt" >&2; fail "--fix didn't write rust/proxy/$file with the Rust routes"; }
done
grep -q 'never changes server files' "$gate_work/doctor.txt" || fail "--fix should say it never changes server files"
pass "--fix wrote rust/proxy/nginx.conf and rust/proxy/Caddyfile and left the server alone"
set_env "$app/.env" APP_URL "http://127.0.0.1:$rust_port"
(cd "$app" && php artisan oxidize:manifest >/dev/null)
doctor_passes "after pointing APP_URL at Rust" "proxy fixed"

log "GATE 5 passed"
