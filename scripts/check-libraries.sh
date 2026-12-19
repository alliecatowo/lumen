#!/bin/sh
# Type-check and test stdlib/std and packages/* with the release build.
lumen=./target/release/lumen
[ -n "$CARGO_TARGET_DIR" ] && lumen="$CARGO_TARGET_DIR/release/lumen"
failed=0
for f in stdlib/std/*.lm.md stdlib/std/compiler/*.lm.md packages/*/src/*.lm.md stdlib/tests/*.lm.md; do
  "$lumen" check "$f" || failed=1
done
for f in stdlib/std/*.lm.md; do
  name=$(basename "$f" .lm.md)
  if [ ! -f "stdlib/tests/${name}_test.lm.md" ]; then
    echo "error: $f has no stdlib/tests/${name}_test.lm.md"
    failed=1
  fi
  if [ ! -f "stdlib/docs/$name.md" ]; then
    echo "error: $f has no stdlib/docs/$name.md"
    failed=1
  fi
done
# Each package is a copy of the stdlib module of the same name, so the stdlib
# tests cover it as long as the two are identical.
for dir in packages/*/; do
  name=$(basename "$dir")
  if ! cmp -s "stdlib/std/$name.lm.md" "${dir}src/main.lm.md"; then
    echo "error: ${dir}src/main.lm.md differs from stdlib/std/$name.lm.md"
    failed=1
  fi
  if [ ! -f "${dir}README.md" ]; then
    echo "error: ${dir} has no README.md"
    failed=1
  fi
done
"$lumen" test stdlib || failed=1
exit $failed
