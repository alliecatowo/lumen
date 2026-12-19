# Standard Library: HTTP

HTTP client built on the runtime's HTTP builtins. No tool providers needed.
Error statuses (4xx, 5xx) are normal responses. A request that gets no response
(DNS, refused connection, timeout) has status 0 and a message in `error`.

The builtins are not subject to `grant` policies. To restrict which hosts a
program may call, use `use tool http.get as ...` with a grant instead.

Import the `http` effect along with the cells you call:
`import std.http: get, http`.

```lumen
pub effect http
end

pub record HttpResponse
  status: Int
  headers: map[String, String]
  body: String
  error: String
end

# Build an HttpResponse from the map an HTTP builtin returns.
pub cell to_response(raw: Any) -> HttpResponse
  let mut headers = {}
  if has_key(raw, "headers")
    headers = raw["headers"]
  end
  let mut error = ""
  if has_key(raw, "error")
    error = raw["error"]
  end
  return HttpResponse(status: raw["status"], headers: headers, body: raw["body"], error: error)
end

# Any method (GET, POST, PUT, DELETE, PATCH, HEAD) with a body and headers.
pub cell request(method: String, url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}
  return to_response(http_request(method, url, body, headers))
end

pub cell get(url: String) -> HttpResponse / {http}
  return to_response(http_get(url))
end

pub cell get_with_headers(url: String, headers: map[String, String]) -> HttpResponse / {http}
  return request("GET", url, "", headers)
end

# POST with Content-Type: application/json.
pub cell post(url: String, body: String) -> HttpResponse / {http}
  return to_response(http_post(url, body))
end

pub cell post_with_headers(url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}
  return request("POST", url, body, headers)
end

# PUT with Content-Type: application/json.
pub cell put(url: String, body: String) -> HttpResponse / {http}
  return to_response(http_put(url, body))
end

pub cell put_with_headers(url: String, body: String, headers: map[String, String]) -> HttpResponse / {http}
  return request("PUT", url, body, headers)
end

pub cell delete(url: String) -> HttpResponse / {http}
  return to_response(http_delete(url))
end

pub cell delete_with_headers(url: String, headers: map[String, String]) -> HttpResponse / {http}
  return request("DELETE", url, "", headers)
end

# Check if response status indicates success (2xx)
pub cell is_success(response: HttpResponse) -> Bool
  return response.status >= 200 and response.status < 300
end

# Check if response status indicates redirect (3xx)
pub cell is_redirect(response: HttpResponse) -> Bool
  return response.status >= 300 and response.status < 400
end

# Check if response status indicates client error (4xx)
pub cell is_client_error(response: HttpResponse) -> Bool
  return response.status >= 400 and response.status < 500
end

# Check if response status indicates server error (5xx)
pub cell is_server_error(response: HttpResponse) -> Bool
  return response.status >= 500 and response.status < 600
end

# Get a header value from response (case-insensitive), or "" when absent
pub cell get_header(response: HttpResponse, key: String) -> String
  let lower_key = lower(key)
  let header_keys = keys(response.headers)

  for header_key in header_keys
    if lower(header_key) == lower_key
      return response.headers[header_key]
    end
  end

  return ""
end
```
