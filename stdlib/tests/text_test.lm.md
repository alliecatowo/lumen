# Tests: text

```lumen
import std.text: pad_left, pad_right, truncate, repeat, contains_str, starts_with, ends_with, capitalize, title_case, word_count, reverse, is_palindrome, remove_prefix, remove_suffix, count_occurrences

cell test_padding_and_truncation()
  assert_eq(pad_left("7", 3, "0"), "007")
  assert_eq(pad_right("ab", 4, "."), "ab..")
  assert_eq(truncate("abcdefgh", 6), "abc...")
  assert_eq(truncate("abc", 6), "abc")
  assert_eq(repeat("ab", 3), "ababab")
  assert_eq(repeat("ab", 0), "")
end

cell test_search()
  assert(contains_str("hello", "ell"), "contains")
  assert(starts_with("hello", "he"), "prefix")
  assert(not starts_with("he", "hello"), "longer prefix")
  assert(ends_with("hello", "lo"), "suffix")
  assert_eq(count_occurrences("banana", "ana"), 2)
  assert_eq(remove_prefix("foobar", "foo"), "bar")
  assert_eq(remove_suffix("foobar", "bar"), "foo")
end

cell test_words()
  assert_eq(capitalize("lUMEN"), "Lumen")
  assert_eq(title_case("the big cat"), "The Big Cat")
  assert_eq(word_count("  one two three  "), 3)
  assert_eq(reverse("abc"), "cba")
  assert(is_palindrome("Level"), "palindrome")
end
```
