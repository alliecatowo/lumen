# Lumen Standard Library

This directory contains Lumen's standard library packages.

## Modules

| Module | Docs |
|---|---|
| `std.math` | [docs/math.md](docs/math.md) |
| `std.text` | [docs/text.md](docs/text.md) |
| `std.collections` | [docs/collections.md](docs/collections.md) |
| `std.testing` | [docs/testing.md](docs/testing.md) |
| `std.json` | [docs/json.md](docs/json.md) |
| `std.crypto` | [docs/crypto.md](docs/crypto.md) |
| `std.http` | [docs/http.md](docs/http.md) |
| `std.compiler` | [docs/compiler.md](docs/compiler.md) |

All modules type-check and use only runtime builtins; no tool providers or
`lumen.toml` configuration are needed.

## Usage

`stdlib/lumen.toml` makes `stdlib/` the module root, so files under it import
modules by name:

```lumen
import std.math: clamp_int
import std.text: pad_left

cell main() -> String
  return pad_left(string(clamp_int(12, 0, 10)), 4, "0")
end
```

Using them from another project goes through packages: see
[`../packages`](../packages/README.md).

## Checking

`mise run libraries` type-checks every module and package, runs the behaviour
tests in `tests/` (`lumen test stdlib`), and verifies that each package still
matches its stdlib module. CI runs the same task.
