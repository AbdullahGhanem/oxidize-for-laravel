#!/usr/bin/env bash
# Compare the same guest JSON search against each backend.
set -euo pipefail

base_url="http://127.0.0.1:${SHOP_PORT:-8080}"
php_url="${PHP_URL:-$base_url/catalog/api?q=Bolt}"
rust_url="${RUST_URL:-$base_url/search/api?q=Bolt}"
connections="${CONNECTIONS:-8}"
duration="${DURATION:-10s}"

for command in curl oha python3; do
    command -v "$command" >/dev/null || { printf 'Missing %s\n' "$command" >&2; exit 1; }
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsS "$php_url" > "$work/php.json"
curl -fsS "$rust_url" > "$work/rust.json"

python3 - "$work" <<'PY'
import json
import pathlib
import sys

work = pathlib.Path(sys.argv[1])
php = json.loads((work / "php.json").read_text())
rust = json.loads((work / "rust.json").read_text())
if php != rust or not php["products"]:
    sys.exit("Search endpoints must return the same non-empty JSON before benchmarking.")
print(f"Verified identical JSON with {len(php['products'])} products.")
PY

for target in php rust; do
    if [[ "$target" == php ]]; then url="$php_url"; else url="$rust_url"; fi
    oha --no-tui -c "$connections" -z 2s -w --output-format quiet "$url"
    oha --no-tui -c "$connections" -z "$duration" -w --output-format json "$url" > "$work/$target-result.json"
done

python3 - "$work" <<'PY'
import json
import pathlib
import sys

work = pathlib.Path(sys.argv[1])
print("Backend  Successful  Requests/s   p50 (ms)   p95 (ms)")
for target in ("php", "rust"):
    result = json.loads((work / f"{target}-result.json").read_text())
    summary = result["summary"]
    if summary["successRate"] != 1 or set(result["statusCodeDistribution"]) != {"200"}:
        sys.exit(f"{target} returned failed requests: {result['statusCodeDistribution']} {result['errorDistribution']}")
    percentiles = result["latencyPercentiles"]
    print(f"{target.upper():7} {result['statusCodeDistribution']['200']:11d} {summary['requestsPerSec']:11.1f}"
          f" {percentiles['p50'] * 1000:10.2f} {percentiles['p95'] * 1000:10.2f}")
PY
