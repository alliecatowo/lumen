# Tests: http

```lumen
import std.http: HttpResponse, to_response, get, is_success, is_redirect, is_client_error, is_server_error, get_header, http

cell response(status: Int) -> HttpResponse
  return HttpResponse(status: status, headers: {"content-type": "text/plain"}, body: "", error: "")
end

cell test_status_classes()
  assert(is_success(response(204)), "2xx")
  assert(is_redirect(response(301)), "3xx")
  assert(is_client_error(response(404)), "4xx")
  assert(is_server_error(response(503)), "5xx")
  assert(not is_success(response(404)), "404 is not success")
end

cell test_headers_are_case_insensitive()
  assert_eq(get_header(response(200), "Content-Type"), "text/plain")
  assert_eq(get_header(response(200), "X-Missing"), "")
end

cell test_unreachable_server_reports_error() / {http}
  let res = get("http://127.0.0.1:1/")
  assert_eq(res.status, 0)
  assert(len(res.error) > 0, "has an error message")
end
```
