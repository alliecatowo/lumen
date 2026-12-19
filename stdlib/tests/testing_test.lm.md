# Tests: testing

```lumen
import std.testing: TestResult, TestSummary, create_test_suite, add_test, assert_eq, assert_ne, assert_true, assert_false, assert_contains, assert_length, assert_starts_with, assert_ends_with, all_passed, summarize_tests

cell test_assertions_report_outcome()
  assert(assert_eq(1, 1, "same").passed, "eq passes")
  let failed = assert_eq(1, 2, "differs")
  assert(not failed.passed, "eq fails")
  assert(contains(failed.message, "expected: 2"), "message names expected")
  assert(assert_ne(1, 2, "ne").passed, "ne")
  assert(assert_true(true, "t").passed, "true")
  assert(not assert_false(true, "f").passed, "false")
  assert(assert_contains([1, 2], 2, "c").passed, "contains")
  assert(assert_length([1, 2], 2, "l").passed, "length")
  assert(assert_starts_with("lumen", "lu", "s").passed, "starts")
  assert(not assert_ends_with("lumen", "lu", "e").passed, "ends")
end

cell test_suite_summary()
  let mut suite = create_test_suite()
  suite = add_test(suite, assert_true(true, "a"))
  suite = add_test(suite, assert_true(false, "b"))
  let summary = summarize_tests(suite)
  assert(summary.total == 2 and summary.passed == 1 and summary.failed == 1, "counts")
  assert(not all_passed(suite), "not all passed")
end
```
