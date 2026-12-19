# Tests: collections

```lumen
import std.collections: range_list, chunk, zip, flatten, unique, partition_by_bool, take, drop, index_of, all, any, sum_ints, product_ints, intersperse, group

cell test_chunk_zip_flatten()
  assert_eq(range_list(0, 3), [0, 1, 2])
  assert_eq(chunk([1, 2, 3, 4, 5], 2), [[1, 2], [3, 4], [5]])
  assert_eq(zip([1, 2], [3, 4, 5]), [[1, 3], [2, 4]])
  assert_eq(flatten([[1], [2, 3]]), [1, 2, 3])
end

cell test_selection()
  assert_eq(unique([1, 2, 1, 3, 2]), [1, 2, 3])
  assert_eq(take([1, 2, 3], 2), [1, 2])
  assert_eq(drop([1, 2, 3], 2), [3])
  assert_eq(index_of([5, 6], 6), 1)
  assert_eq(index_of([5, 6], 7), -1)
  assert_eq(partition_by_bool([1, 2, 3], [true, false, true]), [[1, 3], [2]])
end

cell test_folds()
  assert(all([true, true]), "all")
  assert(not any([false, false]), "any")
  assert_eq(sum_ints([1, 2, 3]), 6)
  assert_eq(product_ints([2, 3, 4]), 24)
  assert_eq(intersperse([1, 2, 3], 0), [1, 0, 2, 0, 3])
  assert_eq(group([1, 1, 2, 1]), [[1, 1], [2], [1]])
end
```
