use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use code_diagram::analyze_code;
use code_diagram::analyzers::python::analyze_python;
use code_diagram::analyzers::sql::analyze_sql;
use code_diagram::detector::detect_language;
use code_diagram::exporters::{export_html, export_mermaid};
use code_diagram::server::{bind_listener, serve_listener};

// =========================================================================
// Detector Tests
// =========================================================================

#[test]
fn test_detect_python() {
    assert_eq!(
        detect_language("def greet(name):\n    if name:\n        return name\n"),
        "python"
    );
    assert_eq!(
        detect_language("x = [i * 2 for i in range(10)]"),
        "python"
    );
    assert_eq!(detect_language("   "), "python");
}

#[test]
fn test_detect_sql() {
    assert_eq!(
        detect_language("SELECT id, name FROM users WHERE active = TRUE ORDER BY id DESC;"),
        "sql"
    );
    assert_eq!(
        detect_language("WITH r AS (SELECT * FROM events) SELECT COUNT(*) FROM r;"),
        "sql"
    );
    assert_eq!(
        detect_language("UPDATE accounts SET balance = balance + 10 WHERE id = 1;"),
        "sql"
    );
    assert_eq!(
        detect_language("DELETE FROM sessions WHERE expired = 1;"),
        "sql"
    );
    assert_eq!(
        detect_language("CREATE TABLE items (id INT PRIMARY KEY, name TEXT);"),
        "sql"
    );
}

// =========================================================================
// Python Analyzer Tests
// =========================================================================

#[test]
fn test_python_if_elif_else_and_loops() {
    let code = r#"
total = 0
for x in range(10):
    if x % 2 == 0:
        total += x
    elif x == 5:
        continue
    else:
        break
print(total)
"#;
    let graph = analyze_python(code);
    assert_eq!(graph.language, "python");
    assert!(graph.diagnostics.is_empty());

    let kinds: HashSet<&str> = graph.nodes.iter().map(|n| n.kind.as_str()).collect();
    for expected in ["start", "end", "loop", "decision", "process", "io"] {
        assert!(kinds.contains(expected), "missing node kind {expected}");
    }

    let edge_kinds: HashSet<&str> = graph.edges.iter().map(|e| e.kind.as_str()).collect();
    for expected in ["true_branch", "false_branch", "loop_back", "loop_exit"] {
        assert!(
            edge_kinds.contains(expected),
            "missing edge kind {expected}"
        );
    }

    assert!(graph.symbols.contains_key("total"));
    assert!(graph.symbols.contains_key("x"));
    assert_eq!(graph.walkthrough.len(), graph.nodes.len());
}

#[test]
fn test_python_functions_and_call_edges() {
    let code = "def helper(a, b):\n    return a + b\n\nres = helper(2, 3)\n";
    let graph = analyze_python(code);
    assert!(graph
        .groups
        .iter()
        .any(|g| g.kind == "function" && g.label.contains("helper")));
    let calls: Vec<_> = graph.edges.iter().filter(|e| e.kind == "call").collect();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].label.contains("helper"));
}

#[test]
fn test_python_class_try_with_and_imports() {
    let code = r#"
import os
import json

class Reader:
    def read(self, path):
        try:
            with open(path) as f:
                return json.load(f)
        except OSError as e:
            raise RuntimeError("failed") from e
        finally:
            print("done")
"#;
    let graph = analyze_python(code);
    assert!(graph.diagnostics.is_empty());
    assert!(graph
        .groups
        .iter()
        .any(|g| g.kind == "class" && g.label.contains("Reader")));
    assert!(graph
        .groups
        .iter()
        .any(|g| g.kind == "function" && g.label.contains("Reader.read")));
    assert!(graph.nodes.iter().any(|n| n.kind == "import"));
    assert!(graph.nodes.iter().any(|n| n.kind == "exception"));
    assert!(graph.nodes.iter().any(|n| n.kind == "io"));
}

#[test]
fn test_python_match_case() {
    let code = r#"
def classify(val):
    match val:
        case 0:
            return "zero"
        case x if x > 0:
            return "positive"
        case _:
            return "negative"
"#;
    let graph = analyze_python(code);
    assert!(graph.diagnostics.is_empty());
    assert!(graph.nodes.iter().any(|n| n.kind == "match"));
    let ret_count = graph.nodes.iter().filter(|n| n.kind == "return").count();
    assert_eq!(ret_count, 3);
}

#[test]
fn test_python_syntax_error_and_empty() {
    let err_graph = analyze_python("def broken(:\n    pass");
    assert_eq!(err_graph.diagnostics.len(), 1);
    assert_eq!(err_graph.diagnostics[0].severity, "error");
    assert_eq!(err_graph.nodes.len(), 1);
    assert_eq!(err_graph.nodes[0].kind, "exception");

    let empty = analyze_python("");
    assert!(empty.nodes.is_empty());
    assert!(empty.edges.is_empty());
}

// =========================================================================
// SQL Analyzer Tests
// =========================================================================

#[test]
fn test_sql_full_select_pipeline_logical_order() {
    let sql = r#"
WITH active_users AS (
    SELECT user_id, country
    FROM users
    WHERE active = TRUE
)
SELECT au.country,
       COUNT(o.id) AS orders_cnt,
       RANK() OVER (PARTITION BY au.country ORDER BY COUNT(o.id) DESC) AS rnk
FROM active_users au
INNER JOIN orders o ON au.user_id = o.user_id
WHERE o.amount > 20
GROUP BY au.country
HAVING COUNT(o.id) >= 5
ORDER BY orders_cnt DESC
LIMIT 10;
"#;
    let graph = analyze_sql(sql, Some("postgres"));
    assert_eq!(graph.language, "sql");
    assert_eq!(graph.dialect.as_deref(), Some("postgres"));
    assert!(graph.diagnostics.is_empty());
    assert!(graph
        .groups
        .iter()
        .any(|g| g.kind == "cte" && g.label.contains("active_users")));

    let kinds: HashSet<&str> = graph.nodes.iter().map(|n| n.kind.as_str()).collect();
    for expected in [
        "source",
        "join",
        "filter",
        "aggregate",
        "window",
        "project",
        "sort",
        "limit",
    ] {
        assert!(kinds.contains(expected), "missing SQL stage {expected}");
    }
    assert!(graph.edges.iter().any(|e| e.kind == "cte_ref"));
    assert!(graph.symbols.contains_key("users"));
    assert!(graph.symbols.contains_key("orders"));
    assert!(graph.symbols.contains_key("active_users"));
}

#[test]
fn test_sql_window_without_group_by_has_no_spurious_aggregate() {
    let sql = r#"
SELECT region, customer_id,
       RANK() OVER (PARTITION BY region ORDER BY total DESC) AS rnk
FROM sales
ORDER BY region;
"#;
    let graph = analyze_sql(sql, None);
    assert!(graph.diagnostics.is_empty());
    let kinds: Vec<&str> = graph.nodes.iter().map(|n| n.kind.as_str()).collect();
    assert!(kinds.contains(&"window"));
    assert!(!kinds.contains(&"aggregate"));
}

#[test]
fn test_sql_subquery_and_union_all() {
    let sql = r#"
SELECT id, name FROM (SELECT id, name FROM tbl_a WHERE x = 1) sub
UNION ALL
SELECT id, name FROM tbl_b
ORDER BY id ASC
LIMIT 5;
"#;
    let graph = analyze_sql(sql, None);
    assert!(graph.diagnostics.is_empty());
    assert!(graph.groups.iter().any(|g| g.kind == "subquery"));
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.kind == "set_op" && n.label.contains("UNION ALL")));
    assert!(graph.nodes.iter().any(|n| n.kind == "sort"));
    assert!(graph.nodes.iter().any(|n| n.kind == "limit"));
}

#[test]
fn test_sql_dml_and_multi_statement() {
    let sql = r#"
CREATE VIEW v_sales AS
SELECT id, total FROM sales WHERE total > 100;

UPDATE customers
SET vip = TRUE
WHERE id IN (SELECT id FROM v_sales);

DELETE FROM temp_logs WHERE created_at < '2025-01-01';
"#;
    let graph = analyze_sql(sql, None);
    assert!(graph.diagnostics.is_empty());
    let stmt_groups = graph
        .groups
        .iter()
        .filter(|g| g.kind == "statement")
        .count();
    assert_eq!(stmt_groups, 3);
    let dml_nodes = graph.nodes.iter().filter(|n| n.kind == "dml").count();
    assert_eq!(dml_nodes, 3);
}

#[test]
fn test_sql_insert_values_and_empty() {
    let graph = analyze_sql("INSERT INTO items (id, name) VALUES (1, 'a'), (2, 'b');", None);
    assert!(graph.diagnostics.is_empty());
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.kind == "source" && n.label.contains("VALUES")));
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.kind == "dml" && n.label.contains("INSERT")));

    let empty = analyze_sql("   ", None);
    assert!(empty.nodes.is_empty());
}

// =========================================================================
// Exporter Tests
// =========================================================================

#[test]
fn test_exporters_mermaid_and_standalone_html() {
    let py_graph = analyze_code(
        "def f(x):\n    if x > 0:\n        return x\n    return -x",
        "python",
        None,
    )
    .unwrap();
    let mmd = export_mermaid(&py_graph);
    assert!(mmd.starts_with("flowchart TD"));
    assert!(mmd.contains("subgraph"));
    assert!(mmd.contains("-->|True|"));
    assert!(mmd.contains("-->|False|"));

    let sql_graph = analyze_code("SELECT a, COUNT(*) FROM orders GROUP BY a", "sql", None).unwrap();
    let doc = export_html(&sql_graph);
    assert!(doc.contains("<!DOCTYPE html>"));
    assert!(doc.contains("window.__STANDALONE_MODE__ = true;"));
    assert!(doc.contains("window.__PRELOADED_GRAPH__ ="));
    assert!(!doc.contains("<link rel=\"stylesheet\" href="));
    assert!(!doc.contains("<script src="));
    assert!(doc.contains("<style>"));
    assert!(doc.contains("computeLayout"));
}

// =========================================================================
// Live HTTP Server Tests
// =========================================================================

fn send_http(addr: std::net::SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).expect("connect test server");
    stream.write_all(request.as_bytes()).unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    resp
}

#[test]
fn test_http_server_routes() {
    let (listener, addr) = bind_listener("127.0.0.1", 0).unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let bg_flag = Arc::clone(&shutdown);
    let handle = thread::spawn(move || {
        let _ = serve_listener(listener, bg_flag);
    });

    // Health
    let health = send_http(addr, "GET /api/health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(health.starts_with("HTTP/1.1 200 OK"));
    assert!(health.contains("deterministic-no-llm"));

    // Index HTML & static assets
    let index = send_http(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(index.starts_with("HTTP/1.1 200 OK"));
    assert!(index.contains("Code Diagram"));

    let css = send_http(
        addr,
        "GET /static/styles.css HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    assert!(css.starts_with("HTTP/1.1 200 OK"));
    assert!(css.contains("--mono-black"));

    // POST /api/analyze (auto-detected SQL)
    let body = r#"{"code":"SELECT id FROM users WHERE active = 1 LIMIT 5","language":"auto"}"#;
    let req = format!(
        "POST /api/analyze HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let res = send_http(addr, &req);
    assert!(res.starts_with("HTTP/1.1 200 OK"));
    assert!(res.contains("\"language\":\"sql\""));
    assert!(res.contains("\"mermaid\":"));

    // Invalid language -> 400
    let bad = r#"{"code":"x = 1","language":"cobol"}"#;
    let bad_req = format!(
        "POST /api/analyze HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        bad.len(),
        bad
    );
    let bad_res = send_http(addr, &bad_req);
    assert!(bad_res.starts_with("HTTP/1.1 400 Bad Request"));

    // Export HTML
    let exp_req = format!(
        "POST /api/export/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let exp_res = send_http(addr, &exp_req);
    assert!(exp_res.starts_with("HTTP/1.1 200 OK"));
    assert!(exp_res.contains("window.__PRELOADED_GRAPH__"));

    shutdown.store(true, Ordering::Relaxed);
    let _ = handle.join();
}
