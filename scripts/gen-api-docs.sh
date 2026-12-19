#!/bin/sh
# Generate the docs site's API reference (docs/api/stdlib, docs/api/packages)
# from stdlib/std and packages with `lumen doc`. Output is not committed.
# Set LUMEN to use an existing binary instead of building one.
set -eu
cd "$(dirname "$0")/.."

if [ -z "${LUMEN:-}" ]; then
  cargo build --release --locked --bin lumen
  LUMEN="${CARGO_TARGET_DIR:-target}/release/lumen"
fi

# page <source> <name> <output>
page() {
  body="$("$LUMEN" doc "$1" | sed '1{/^# Module: /d;}')"
  {
    printf '# %s\n\nGenerated from [`%s`](https://github.com/alliecatowo/lumen/blob/main/%s).\n' "$2" "$1" "$1"
    if [ -n "$body" ]; then
      printf '%s\n' "$body"
    else
      printf '\nNo declarations could be extracted: this module does not parse with the current compiler.\n'
    fi
    if ! "$LUMEN" check "$1" >/dev/null 2>&1; then
      printf '\n::: warning\nThis module does not currently pass `lumen check`.\n:::\n'
    fi
  } >"$3"
}

rm -rf docs/api/stdlib docs/api/packages
mkdir -p docs/api/stdlib docs/api/packages

for src in stdlib/std/*.lm.md; do
  name="$(basename "$src" .lm.md)"
  page "$src" "std.$name" "docs/api/stdlib/$name.md"
done

for src in packages/*/src/main.lm.md; do
  name="${src#packages/}"
  name="${name%%/*}"
  page "$src" "@alliecatowo/$name" "docs/api/packages/$name.md"
done
