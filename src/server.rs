//! Zero-dependency multi-threaded HTTP/1.1 server built directly on `std::net::TcpListener`.

use serde::Deserialize;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::analyze_code;
use crate::exporters::{export_html, export_mermaid, APP_JS, INDEX_HTML, STYLES_CSS};

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct AnalyzeRequest {
    code: String,
    #[serde(default = "default_lang")]
    language: String,
    #[serde(default)]
    dialect: Option<String>,
}

fn default_lang() -> String {
    "auto".to_string()
}

pub fn bind_listener(host: &str, port: u16) -> io::Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind((host, port))?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

pub fn serve_listener(listener: TcpListener, shutdown: Arc<AtomicBool>) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                thread::spawn(move || {
                    let _ = handle_connection(stream);
                });
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(12));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn read_http_request(stream: &mut TcpStream) -> io::Result<Option<(String, String, Vec<u8>)>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => n,
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock
                    || e.kind() == io::ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Ok(None);
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.lines();
    let request_line = match lines.next() {
        Some(line) => line.trim(),
        None => return Ok(None),
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/").to_string();

    let mut content_length: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                if let Ok(len) = v.trim().parse::<usize>() {
                    content_length = len.min(MAX_BODY_BYTES);
                }
            }
        }
    }

    let body_start = header_end + 4;
    let mut body = Vec::with_capacity(content_length);
    if buf.len() > body_start {
        let take = (buf.len() - body_start).min(content_length);
        body.extend_from_slice(&buf[body_start..body_start + take]);
    }
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream.read(&mut chunk[..to_read])?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }

    Ok(Some((method, path, body)))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-cache\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_json_error(stream: &mut TcpStream, status: &str, detail: &str) -> io::Result<()> {
    let payload = serde_json::json!({ "detail": detail }).to_string();
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &[],
        payload.as_bytes(),
    )
}

fn handle_connection(mut stream: TcpStream) -> io::Result<()> {
    let Some((method, path, body)) = read_http_request(&mut stream)? else {
        return Ok(());
    };

    match (method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => write_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            &[],
            INDEX_HTML.as_bytes(),
        ),
        ("GET", "/static/styles.css") => write_response(
            &mut stream,
            "200 OK",
            "text/css; charset=utf-8",
            &[],
            STYLES_CSS.as_bytes(),
        ),
        ("GET", "/static/app.js") => write_response(
            &mut stream,
            "200 OK",
            "application/javascript; charset=utf-8",
            &[],
            APP_JS.as_bytes(),
        ),
        ("GET", "/api/health") => {
            let payload =
                r#"{"status":"ok","mode":"deterministic-no-llm","runtime":"rust-native"}"#;
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                &[],
                payload.as_bytes(),
            )
        }
        ("POST", "/api/analyze") => {
            let req: AnalyzeRequest = match serde_json::from_slice(&body) {
                Ok(r) => r,
                Err(e) => return write_json_error(&mut stream, "400 Bad Request", &e.to_string()),
            };
            match analyze_code(&req.code, &req.language, req.dialect.as_deref()) {
                Ok(mut graph) => {
                    graph.mermaid = Some(export_mermaid(&graph));
                    let json = serde_json::to_vec(&graph).unwrap_or_else(|_| b"{}".to_vec());
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        &[],
                        &json,
                    )
                }
                Err(msg) => write_json_error(&mut stream, "400 Bad Request", &msg),
            }
        }
        ("POST", "/api/export/mermaid") => {
            let req: AnalyzeRequest = match serde_json::from_slice(&body) {
                Ok(r) => r,
                Err(e) => return write_json_error(&mut stream, "400 Bad Request", &e.to_string()),
            };
            match analyze_code(&req.code, &req.language, req.dialect.as_deref()) {
                Ok(graph) => {
                    let mmd = export_mermaid(&graph);
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/plain; charset=utf-8",
                        &[],
                        mmd.as_bytes(),
                    )
                }
                Err(msg) => write_json_error(&mut stream, "400 Bad Request", &msg),
            }
        }
        ("POST", "/api/export/html") => {
            let req: AnalyzeRequest = match serde_json::from_slice(&body) {
                Ok(r) => r,
                Err(e) => return write_json_error(&mut stream, "400 Bad Request", &e.to_string()),
            };
            match analyze_code(&req.code, &req.language, req.dialect.as_deref()) {
                Ok(graph) => {
                    let html = export_html(&graph);
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/html; charset=utf-8",
                        &[("Content-Disposition", "attachment; filename=\"code-diagram.html\"")],
                        html.as_bytes(),
                    )
                }
                Err(msg) => write_json_error(&mut stream, "400 Bad Request", &msg),
            }
        }
        ("OPTIONS", _) => write_response(&mut stream, "204 No Content", "text/plain", &[], b""),
        _ => write_json_error(&mut stream, "404 Not Found", "Route not found"),
    }
}
