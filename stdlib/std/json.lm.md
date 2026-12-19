# Standard Library: JSON

JSON parsing and manipulation, built on the runtime's JSON builtins. No tool
providers or configuration needed.

```lumen
# Parse a JSON string. Returns null when the text is not valid JSON
# (use is_valid to tell that apart from the document "null").
pub cell parse(json_str: String) -> Json
  return parse_json(json_str)
end

# True when the text is a valid JSON document.
pub cell is_valid(json_str: String) -> Bool
  return trim(json_str) == "null" or parse_json(json_str) != null
end

# Compact JSON text for a value.
pub cell stringify(value: Any) -> String
  return to_json(value)
end

# Indented (two-space) JSON text for a value.
pub cell stringify_pretty(value: Any) -> String
  return json_pretty(value)
end

# Value at a dot-separated path of object keys, or null when any step is missing.
pub cell get_path(obj: Any, path: String) -> Any
  let mut current = obj

  for part in split(path, ".")
    if type_of(current) == "Map" and has_key(current, part)
      current = current[part]
    else
      return null
    end
  end

  return current
end

# Copy of obj with one top-level key set.
pub cell set_key(obj: Any, key: String, value: Any) -> Any
  let mut result = obj
  result[key] = value
  return result
end

# Shallow merge: keys in obj2 win.
pub cell merge_shallow(obj1: Any, obj2: Any) -> Any
  let mut result = obj1
  for key in keys(obj2)
    result[key] = obj2[key]
  end
  return result
end

# Recursive merge of nested objects: values in obj2 win.
pub cell merge_deep(obj1: Any, obj2: Any) -> Any
  let mut result = obj1

  for key in keys(obj2)
    let val2 = obj2[key]
    if has_key(obj1, key) and type_of(obj1[key]) == "Map" and type_of(val2) == "Map"
      result[key] = merge_deep(obj1[key], val2)
    else
      result[key] = val2
    end
  end

  return result
end

# Copy of obj with only the listed keys.
pub cell pick(obj: Any, keys_to_pick: list[String]) -> Any
  let mut result = {}

  for key in keys_to_pick
    if has_key(obj, key)
      result[key] = obj[key]
    end
  end

  return result
end

# Copy of obj without the listed keys.
pub cell omit(obj: Any, keys_to_omit: list[String]) -> Any
  let mut result = {}

  for key in keys(obj)
    if not contains(keys_to_omit, key)
      result[key] = obj[key]
    end
  end

  return result
end
```
