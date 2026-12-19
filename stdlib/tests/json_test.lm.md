# Tests: json

```lumen
import std.json: parse, is_valid, stringify, stringify_pretty, get_path, set_key, merge_shallow, merge_deep, pick, omit

cell test_parse_and_stringify()
  let doc = parse("\{\"a\":[1,true,null]}")
  assert_eq(stringify(doc), "\{\"a\":[1,true,null]}")
  assert_eq(parse("not json"), null)
  assert(is_valid("null"), "null is a document")
  assert(not is_valid("\{"), "truncated")
  assert_eq(stringify_pretty([1]), "[\n  1\n]")
end

cell test_paths_and_keys()
  let doc = parse("\{\"a\":\{\"b\":7},\"s\":\"text\"}")
  assert_eq(get_path(doc, "a.b"), 7)
  assert_eq(get_path(doc, "a.missing"), null)
  assert_eq(get_path(doc, "s.t"), null)
  assert_eq(stringify(set_key({"x": 1}, "y", 2)), "\{\"x\":1,\"y\":2}")
  assert_eq(stringify(pick({"x": 1, "y": 2}, ["y", "z"])), "\{\"y\":2}")
  assert_eq(stringify(omit({"x": 1, "y": 2}, ["y"])), "\{\"x\":1}")
end

cell test_merge()
  let a = parse("\{\"n\":\{\"x\":1,\"y\":2},\"k\":1}")
  let b = parse("\{\"n\":\{\"y\":3}}")
  assert_eq(stringify(merge_deep(a, b)), "\{\"k\":1,\"n\":\{\"x\":1,\"y\":3}}")
  assert_eq(stringify(merge_shallow(a, b)), "\{\"k\":1,\"n\":\{\"y\":3}}")
  assert_eq(get_path(a, "n.y"), 2)
end
```
