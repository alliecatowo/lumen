# std.collections

List helpers. Predicate-style cells (`all`, `any`, `partition_by_bool`) take a list of already computed booleans. `unique` compares items by their `hash`. Pure.

```lumen
import std.collections: chunk
```

## API

| Signature | Notes |
|---|---|
| `cell range_list(start: int, end_val: int) -> list[int]` | Generate a range of integers (wraps builtin) |
| `cell chunk(lst, size: int)` | Chunk a list into sublists of size n |
| `cell zip(list1, list2)` | Zip two lists together |
| `cell flatten(nested)` | Flatten a list of lists |
| `cell unique(lst)` | Get unique elements from a list |
| `cell partition_by_bool(lst, pred_results: list[bool])` | Partition a list based on a predicate (returns [matching, not_matching]) |
| `cell take(lst, n: int)` | Take first n elements |
| `cell drop(lst, n: int)` | Drop first n elements |
| `cell index_of(lst, item) -> int` | Find index of first occurrence |
| `cell all(pred_results: list[bool]) -> bool` | Check if all elements satisfy a condition (requires bool list) |
| `cell any(pred_results: list[bool]) -> bool` | Check if any element satisfies a condition (requires bool list) |
| `cell sum_ints(lst: list[int]) -> int` | Sum of integers |
| `cell product_ints(lst: list[int]) -> int` | Product of integers |
| `cell intersperse(lst, separator)` | Intersperse a separator between list elements |
| `cell group(lst)` | Group consecutive equal elements |

Behaviour tests: [`../tests/collections_test.lm.md`](../tests/collections_test.lm.md).
