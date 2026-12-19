# Tests: math

```lumen
import std.math: abs_int, abs_float, min_float, max_float, clamp_int, pow, sqrt, log, floor, ceil, round, sign_int, sign_float

cell test_abs_min_max()
  assert_eq(abs_int(-4), 4)
  assert_eq(abs_float(-1.5), 1.5)
  assert_eq(min_float(1.0, 2.0), 1.0)
  assert_eq(max_float(1.0, 2.0), 2.0)
  assert_eq(clamp_int(11, 0, 10), 10)
  assert_eq(clamp_int(-1, 0, 10), 0)
end

cell test_pow_sqrt_log()
  assert_eq(pow(2.0, 10), 1024.0)
  assert_eq(pow(2.0, -1), 0.5)
  assert(abs_float(sqrt(16.0) - 4.0) < 0.0001, "sqrt 16")
  assert(abs_float(log(2.718281828459045) - 1.0) < 0.001, "ln e")
end

cell test_rounding()
  assert_eq(floor(-1.5), -2)
  assert_eq(ceil(-1.5), -1)
  assert_eq(floor(1.5), 1)
  assert_eq(ceil(1.5), 2)
  assert_eq(round(2.5), 3)
  assert_eq(round(-2.5), -3)
  assert_eq(sign_int(-9), -1)
  assert_eq(sign_float(0.0), 0.0)
end
```
