//! Behaviour of `std.http` against a local server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;

use lumen_cli::module_resolver::compile_source_file;
use lumen_runtime::vm::vm::VM;

/// Answer one request, echoing its method, `x-test` header and body.
fn serve_once(listener: TcpListener) {
    let (stream, _) = listener.accept().expect("accept");
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).expect("request line");
    let method = request_line.split(' ').next().unwrap_or("").to_string();
    let (mut length, mut tag) = (0, String::new());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header");
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().expect("length"),
            "x-test" => tag = value.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("body");
    let reply = format!("{method} {tag} {}", String::from_utf8_lossy(&body));
    write!(
        reader.get_mut(),
        "HTTP/1.1 404 Not Found\r\nX-Reply: yes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )
    .expect("reply");
}

#[test]
fn request_sends_headers_and_returns_the_response() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || serve_once(listener));

    let source = format!(
        r#"```lumen
import std.http: request, get_header, is_client_error, http

cell main() -> String / {{http}}
  let res = request("PATCH", "{url}", "hi", {{"X-Test": "abc"}})
  return "{{res.status}} {{is_client_error(res)}} {{get_header(res, "x-reply")}} {{res.body}}"
end
```
"#
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/tests/inline.lm.md");
    let module = compile_source_file(&path, &source).expect("compile");
    let mut vm = VM::new();
    vm.load(module);
    let result = vm.execute("main", vec![]).expect("run");

    assert_eq!(result.as_string(), "404 true yes PATCH abc hi");
    server.join().expect("server");
}
