# std.json

JSON parsing and object manipulation using runtime builtins. No providers needed. `parse` returns `null` for invalid text; use `is_valid` to tell that from the document `null`. `get_path` follows object keys only, not list indexes.

```lumen
import std.json: parse, get_path
```

## API

| Signature | Notes |
|---|---|
| `cell parse(json_str: String) -> Json` | Parse a JSON string. Returns null when the text is not valid JSON (use is_valid to tell that apart from the document "null"). |
| `cell is_valid(json_str: String) -> Bool` | True when the text is a valid JSON document. |
| `cell stringify(value: Any) -> String` | Compact JSON text for a value. |
| `cell stringify_pretty(value: Any) -> String` | Indented (two-space) JSON text for a value. |
| `cell get_path(obj: Any, path: String) -> Any` | Value at a dot-separated path of object keys, or null when any step is missing. |
| `cell set_key(obj: Any, key: String, value: Any) -> Any` | Copy of obj with one top-level key set. |
| `cell merge_shallow(obj1: Any, obj2: Any) -> Any` | Shallow merge: keys in obj2 win. |
| `cell merge_deep(obj1: Any, obj2: Any) -> Any` | Recursive merge of nested objects: values in obj2 win. |
| `cell pick(obj: Any, keys_to_pick: list[String]) -> Any` | Copy of obj with only the listed keys. |
| `cell omit(obj: Any, keys_to_omit: list[String]) -> Any` | Copy of obj without the listed keys. |

Behaviour tests: [`../tests/json_test.lm.md`](../tests/json_test.lm.md).
