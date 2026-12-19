# Declarations

Top-level declarations define the structure and behavior of your program.

## Records

Structured data with typed fields:

```lumen
record User
  name: String
  age: Int
  active: Bool
end
```

### Field Constraints

Add validation with `where`:

```lumen
record Product
  name: String where length(name) > 0
  price: Float where price >= 0.0
  quantity: Int where quantity >= 0
end
```

### Default Values

```lumen
record Config
  host: String = "localhost"
  port: Int = 8080
  debug: Bool = false
end
```

### Generic Records

```lumen
record Box[T]
  value: T
end

record Pair[A, B]
  first: A
  second: B
end
```

### Public Records

```lumen
pub record User
  id: String
  name: String
end
```

## Enums

Sum types with variants:

```lumen
enum Status
  Pending
  Active
  Done
end
```

### Enums with Data

```lumen
enum Result
  Ok(value: Int)
  Err(message: String)
end

enum Option
  Some(value: String)
  None
end
```

### Complex Enums

```lumen
enum Expr
  Number(value: Float)
  String(value: String)
  Variable(name: String)
  BinOp(op: String, left: Expr, right: Expr)
  Call(func: String, args: list[Expr])
end
```

## Cells (Functions)

Functions are called "cells" in Lumen:

```lumen
cell greet(name: String) -> String
  return "Hello, {name}!"
end
```

### Parameters

```lumen
cell add(a: Int, b: Int) -> Int
  return a + b
end
```

Variadic syntax is supported with `...`:

```lumen
cell log(...parts: list[String]) -> Null
  print(parts)
  return null
end
```

The parser records variadic parameters in the AST. Full variadic expansion behavior is still being completed in type/lowering paths.

### Default Parameters

```lumen
cell power(base: Int, exp: Int = 2) -> Int
  return base ** exp
end
```

### Effects

Declare side effects:

```lumen
use tool http.get as HttpGet
bind effect http to HttpGet
grant HttpGet domain "*.example.com"

cell fetch(url: String) -> String / {http}
  return HttpGet(url: url)
end
```

Multiple effects:

```lumen
use tool http.get as HttpGet
bind effect http to HttpGet
grant HttpGet domain "*.example.com"

cell process(url: String) -> String / {http, emit}
  let data = HttpGet(url: url)
  emit("processed")
  return data
end
```

### Async Cells

```lumen
async cell fetch_async(url: String) -> String
  return await fetch(url)
end
```

### Public Cells

```lumen
pub cell helper() -> String
  return "I'm exported"
end
```

### Expression Body

Short form for simple functions:

```lumen
cell double(x: Int) -> Int = x * 2
```

## Extern Declarations

Declare foreign functions provided by the host environment. An `extern` cell has a signature but no body — the implementation is supplied externally at link time or by the runtime:

```lumen
extern cell malloc(size: Int) -> addr[Byte]
extern cell free(ptr: addr[Byte]) -> Null
extern cell syscall(num: Int, args: list[Int]) -> Int
```

Extern declarations participate in type checking like regular cells. The compiler verifies that call sites match the declared signature:

```lumen
extern cell c_strlen(s: addr[Byte]) -> Int

cell example() -> Int
  let ptr = malloc(256)
  let len = c_strlen(ptr)
  free(ptr)
  return len
end
```

Extern cells can declare effects:

```lumen
extern cell fetch_url(url: String) -> String / {http}
```

## Agents

Encapsulate AI behavior:

```lumen
use tool llm.chat as Chat
bind effect llm to Chat
grant Chat model "gpt-4o"

agent Assistant
  cell respond(message: String) -> String / {llm}
    role system: You are a helpful assistant.
    role user: {message}
    return Chat(prompt: message)
  end
end
```

### Agent Usage

```lumen
cell main() -> String / {llm}
  let bot = Assistant()
  return bot.respond("Hello!")
end
```

## Effects

Declare effect interfaces:

```lumen
effect database
  cell query(sql: String) -> list[Json]
  cell execute(sql: String) -> Int
end
```

## Handlers

Implement effects:

```lumen
handler MockDb
  handle database.query(sql: String) -> list[Json]
    return []
  end
  
  handle database.execute(sql: String) -> Int
    return 0
  end
end
```

## Effect Bindings

Map effects to tools:

```lumen
use tool postgres.query as DbQuery
bind effect database.query to DbQuery
```

## Traits

Define shared interfaces:

```lumen
trait Show
  cell show(self) -> String
end
```

## Impls

Implement traits:

```lumen
impl Show for User
  cell show(self) -> String
    return "User({self.name})"
  end
end
```

## Type Aliases

Create type shortcuts:

```lumen
type UserId = String
type Point = tuple[Float, Float]
type Handler = fn(String) -> Int
```

Generic aliases:

```lumen
type Result[T] = result[T, String]
type Map[V] = map[String, V]
```

## Constants

Compile-time constants:

```lumen
const MAX_SIZE: Int = 1000
const VERSION: String = "1.0.0"
const PI: Float = 3.14159
```

## Imports

Import from other modules:

```lumen
import math: add, subtract
import utils: *
import helpers: format as fmt
```

### Module Resolution

For `import foo: bar`, each search root (the source file's directory, project `src/`, and project root) is checked in order:
1. `foo.lm`
2. `foo.lumen`
3. `foo.lm.md`
4. `foo.lumen.md`
5. `foo/mod.lm`
6. `foo/mod.lumen`
7. `foo/mod.lm.md`
8. `foo/mod.lumen.md`
9. `foo/main.lm`
10. `foo/main.lumen`
11. `foo/main.lm.md`
12. `foo/main.lumen.md`

### Importing Dependencies

If no local module matches, the first segment names a dependency declared in the
importing package's `lumen.toml`, by its unscoped name with `-` written as `_`.
For `"@acme/http-utils"`:

```text
import http_utils: get          # the package's entry module
import http_utils.url: parse    # its url.lm (in src/, else the package root)
```

The entry module is `[package.lib] path`, else `lib`, `mod` or `main` in `src/`
or the package root. Only `pub` declarations can be imported. A package sees only
the dependencies it declares (`[dev-dependencies]` also apply to your own
project). Run `wares install` first for registry and git dependencies; `lumen`
reads them from `lumen.lock` and does not use the network.

Two dependencies with the same unscoped name, such as `@a/util` and `@b/util`,
cannot both be imported as `util`; rename one by changing its key for a path
dependency. All imported declarations still share one namespace at run time.

## Use Tool

Declare tool dependencies:

```lumen
use tool llm.chat as Chat
use tool http.get as HttpGet
use tool postgres.query as DbQuery
```

### With Version or MCP Endpoint

Tool paths may include a version suffix (`@version`), or point directly at an MCP endpoint. Provider backends are configured in `lumen.toml`:

```lumen
use tool llm.chat@1.0 as Chat
use tool mcp "https://mcp.example.com" as RemoteTools
```

## Grants

Constrain tool usage:

```lumen
grant Chat
  model "gpt-4o"
  max_tokens 1024
  temperature 0.7
  timeout_ms 30000

grant HttpGet
  domain "*.example.com"
  timeout_ms 5000
```

## Processes

### Pipeline

```lumen
pipeline DataProcessor
  stages:
    -> DataProcessor.extract
    -> DataProcessor.transform
    -> DataProcessor.load
  end

  cell extract(source: String) -> list[String]
    return split(source, ",")
  end

  cell transform(data: list[String]) -> list[String]
    return data
  end

  cell load(records: list[String]) -> Int
    return length(records)
  end
end
```

### Memory

```lumen
memory ConversationBuffer
  # Built-in methods: append, recent, recall, get, query, store
end
```

### Machine

```lumen
machine OrderWorkflow
  initial: Created
  
  state Created(order: Order)
    transition Process(order)
  end
  
  state Process(order: Order)
    transition Shipped(order.tracking)
  end
  
  state Shipped(tracking: String)
    terminal: true
  end
end
```

## Macros

```lumen
macro debug!(expr)
  print("{expr} = {expr}")
end
```

## Summary

| Declaration | Purpose |
|-------------|---------|
| `record` | Structured data |
| `enum` | Sum types |
| `cell` | Functions |
| `extern` | Foreign function declarations |
| `agent` | AI agents |
| `effect` | Effect interfaces |
| `handler` | Effect implementations |
| `trait` | Shared interfaces |
| `impl` | Trait implementations |
| `type` | Type aliases |
| `const` | Constants |
| `import` | Module imports |
| `use tool` | Tool declarations |
| `grant` | Tool constraints |
| `pipeline` | Data pipelines |
| `memory` | Stateful storage |
| `machine` | State machines |
| `macro` | Code generation |

## Next Steps

- [Tools](./tools) — Tool declarations
- [Grants](./grants) — Grant declarations
