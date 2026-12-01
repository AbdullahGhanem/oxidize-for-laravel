#!/usr/bin/env sh
# Prints the path of the Laravel for Rust docs matching the laravel-rust version in Cargo.lock.
# The published crate excludes /docs, so they are fetched from laravel/rust-framework at the
# matching tag into .cache/ (gitignored) on first use.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
lock="${1:-$root/Cargo.lock}"

version=$(awk '/^name = "laravel-rust"$/ { getline; gsub(/version = |"/, ""); print; exit }' "$lock")
[ -n "$version" ] || { echo "laravel-rust not found in $lock" >&2; exit 1; }

dir="$root/.cache/laravel-rust-docs/$version"

if [ ! -f "$dir/docs/documentation.md" ]; then
    rm -rf "$dir"
    git -c advice.detachedHead=false clone --quiet --depth 1 --branch "v$version" --filter=blob:none --sparse \
        https://github.com/laravel/rust-framework.git "$dir" >&2
    git -C "$dir" sparse-checkout set docs >&2
fi

echo "$dir/docs"
