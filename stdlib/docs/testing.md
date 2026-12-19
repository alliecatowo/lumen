# std.testing

Assertions that return a `TestResult` instead of aborting, plus summaries. `run_tests` prints the results. For `lumen test`, the builtin `assert` / `assert_eq` abort the test on failure.

```lumen
import std.testing: assert_eq
```

## API

| Signature | Notes |
|---|---|
| `record TestResult { name: String, passed: Bool, message: String }` | Test result record |
| `record TestSummary { total: Int, passed: Int, failed: Int, all_passed: Bool }` | Summary for a suite run |
| `cell create_test_suite() -> list[TestResult]` | Create a suite (just a list of test results) |
| `cell add_test(suite: list[TestResult], test: TestResult) -> list[TestResult]` | Add a test result to a test suite |
| `cell assert_eq[T](actual: T, expected: T, message: String) -> TestResult` | Assert that two values are equal |
| `cell assert_equal[T](actual: T, expected: T, message: String) -> TestResult` | Alias: same as assert_eq |
| `cell assert_ne[T](actual: T, expected: T, message: String) -> TestResult` | Assert that two values are not equal |
| `cell assert_not_equal[T](actual: T, expected: T, message: String) -> TestResult` | Alias: same as assert_ne |
| `cell assert_true(condition: Bool, message: String) -> TestResult` | Assert that a condition is true |
| `cell assert_false(condition: Bool, message: String) -> TestResult` | Assert that a condition is false |
| `cell assert_null[T](value: T \| Null, message: String) -> TestResult` | Assert that a value is null |
| `cell assert_not_null[T](value: T \| Null, message: String) -> TestResult` | Assert that a value is not null |
| `cell assert_contains[T](collection: list[T], value: T, message: String) -> TestResult` | Assert that a list contains a value |
| `cell assert_not_contains[T](collection: list[T], value: T, message: String) -> TestResult` | Assert that a list does not contain a value |
| `cell assert_length[T](lst: list[T], expected_len: Int, message: String) -> TestResult` | Assert that a list has expected length |
| `cell assert_empty[T](value: list[T], message: String) -> TestResult` | Assert that a list is empty |
| `cell assert_not_empty[T](value: list[T], message: String) -> TestResult` | Assert that a list is not empty |
| `cell assert_starts_with(str_val: String, prefix: String, message: String) -> TestResult` | Assert that a string starts with a prefix |
| `cell assert_ends_with(str_val: String, suffix: String, message: String) -> TestResult` | Assert that a string ends with a suffix |
| `cell all_passed(tests: list[TestResult]) -> Bool` | Return true when every test passed |
| `cell summarize_tests(tests: list[TestResult]) -> TestSummary` | Build a deterministic summary without printing |
| `cell run_tests(tests: list[TestResult]) -> TestSummary` | Run a test suite, print results, and return summary |

Behaviour tests: [`../tests/testing_test.lm.md`](../tests/testing_test.lm.md).
