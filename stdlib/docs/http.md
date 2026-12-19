# std.http

HTTP client. Cells that touch the network declare the `http` effect, so import it too: `import std.http: get, http`.

A 4xx or 5xx status is a normal response. When no response arrives, `status` is 0 and `error` explains why. Response header names are lowercase; `get_header` ignores case. Bodies are limited to 10 MiB and `LUMEN_HTTP_TIMEOUT_SECS` sets the deadline (default 60).

The HTTP builtins are not subject to `grant` policies. To restrict hosts, use `use tool http.get as ...` with a grant instead. The builtins are not available in the browser (wasm) build.

```lumen
import std.http: get, http
```

## API

| Signature | Notes |
|---|---|
| `effect http` |  |
| `record HttpResponse { status: Int, headers: map[String, String], body: String, error: String }` |  |
| `cell to_response(raw: Any) -> HttpResponse` | Build an HttpResponse from the map an HTTP builtin returns. |
| `cell request(method: String, url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}` | Any method (GET, POST, PUT, DELETE, PATCH, HEAD) with a body and headers. |
| `cell get(url: String) -> HttpResponse / {http}` |  |
| `cell get_with_headers(url: String, headers: map[String, String]) -> HttpResponse / {http}` |  |
| `cell post(url: String, body: String) -> HttpResponse / {http}` | POST with Content-Type: application/json. |
| `cell post_with_headers(url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}` |  |
| `cell put(url: String, body: String) -> HttpResponse / {http}` | PUT with Content-Type: application/json. |
| `cell put_with_headers(url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}` |  |
| `cell delete(url: String) -> HttpResponse / {http}` |  |
| `cell delete_with_headers(url: String, headers: map[String, String]) -> HttpResponse / {http}` |  |
| `cell is_success(response: HttpResponse) -> Bool` | Check if response status indicates success (2xx) |
| `cell is_redirect(response: HttpResponse) -> Bool` | Check if response status indicates redirect (3xx) |
| `cell is_client_error(response: HttpResponse) -> Bool` | Check if response status indicates client error (4xx) |
| `cell is_server_error(response: HttpResponse) -> Bool` | Check if response status indicates server error (5xx) |
| `cell get_header(response: HttpResponse, key: String) -> String` | Get a header value from response (case-insensitive), or "" when absent |

Behaviour tests: [`../tests/http_test.lm.md`](../tests/http_test.lm.md).
