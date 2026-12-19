# std.math

Math constants and numeric helpers. Pure.

```lumen
import std.math: clamp_int
```

## API

| Signature | Notes |
|---|---|
| `cell PI() -> float` | Mathematical constants |
| `cell E() -> float` |  |
| `cell TAU() -> float` |  |
| `cell abs_int(x: int) -> int` | Absolute value (wraps builtin) |
| `cell abs_float(x: float) -> float` |  |
| `cell min_int(a: int, b: int) -> int` | Min/max (wraps builtins) |
| `cell max_int(a: int, b: int) -> int` |  |
| `cell min_float(a: float, b: float) -> float` |  |
| `cell max_float(a: float, b: float) -> float` |  |
| `cell clamp_int(value: int, min_val: int, max_val: int) -> int` | Clamp a value between min and max |
| `cell clamp_float(value: float, min_val: float, max_val: float) -> float` |  |
| `cell pow(base: float, exp: int) -> float` | Power function (integer exponent) |
| `cell sqrt(x: float) -> float` | Square root using Newton's method |
| `cell log(x: float) -> float` | Natural logarithm (base e) using Taylor series approximation |
| `cell floor(x: float) -> int` | Floor function (round down) |
| `cell ceil(x: float) -> int` | Ceiling function (round up) |
| `cell round(x: float) -> int` | Round to nearest integer |
| `cell sign_int(x: int) -> int` | Sign function |
| `cell sign_float(x: float) -> float` |  |

Behaviour tests: [`../tests/math_test.lm.md`](../tests/math_test.lm.md).
