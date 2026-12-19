# std.text

String padding, truncation, searching and casing. Pure.

```lumen
import std.text: pad_left
```

## API

| Signature | Notes |
|---|---|
| `cell pad_left(s: string, width: int, pad_char: string) -> string` | Pad a string on the left with a character |
| `cell pad_right(s: string, width: int, pad_char: string) -> string` | Pad a string on the right with a character |
| `cell truncate(s: string, max_len: int) -> string` | Truncate a string to a maximum length |
| `cell repeat(s: string, count: int) -> string` | Repeat a string n times |
| `cell contains_str(haystack: string, needle: string) -> Bool` | Check if a string contains a substring (wraps builtin) |
| `cell starts_with(s: string, prefix: string) -> Bool` | Check if a string starts with a prefix |
| `cell ends_with(s: string, suffix: string) -> Bool` | Check if a string ends with a suffix |
| `cell capitalize(s: string) -> string` | Capitalize first letter |
| `cell title_case(s: string) -> string` | Title case (capitalize each word) |
| `cell word_count(s: string) -> int` | Count words in a string |
| `cell reverse(s: string) -> string` | Reverse a string |
| `cell is_palindrome(s: string) -> Bool` | Check if string is palindrome |
| `cell remove_prefix(s: string, prefix: string) -> string` | Remove prefix if present |
| `cell remove_suffix(s: string, suffix: string) -> string` | Remove suffix if present |
| `cell count_occurrences(s: string, substring: string) -> int` | Count occurrences of a substring |

Behaviour tests: [`../tests/text_test.lm.md`](../tests/text_test.lm.md).
