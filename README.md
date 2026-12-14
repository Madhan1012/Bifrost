# Code Diagram Engine

An ultra-lightweight, **100% deterministic, zero-LLM-API** native application that converts **Python** and **SQL** code snippets into interactive explanation diagrams.

## Tech Stack (Minimal Footprint)
- **Core & CLI**: Rust (single stripped ELF binary compiled with `opt-level = "z"`, full LTO, `strip = true`, `panic = "abort"`).
- **Python Static Analyzer**: `rustpython-parser` (full Python 3.11+ AST control-flow, call graph, and variable read/write analysis).
- **SQL Pipeline Analyzer**: `sqlparser` (logical execution order: CTEs → `FROM`/Subqueries → `JOIN`s → `WHERE` → `GROUP BY`/Aggregates → `HAVING` → `WINDOW` → `SELECT` → Set Ops → `ORDER BY` → `LIMIT` → DML/DDL across ANSI, PostgreSQL, MySQL, SQLite, BigQuery, Snowflake, DuckDB, and T-SQL).
- **HTTP Server**: Zero-dependency multi-threaded HTTP/1.1 server built directly on `std::net::TcpListener` (no async runtime, no web framework).
- **Native Desktop Window**: ~75-line C shim linking the system's native `gtk4` + `webkitgtk-6.0` (gracefully falls back to web-server mode when headless).
- **Interactive Frontend**: Self-contained minimal light UI with monochrome black chrome, compiled directly into the executable via `include_str!` (zero external files or CDN requests).

## Quick Start
```bash
# Build (if needed) and launch the native desktop app (port 6015)
./run.sh

# Or run the executable directly once built
./code-diagram                        # Native desktop window
./code-diagram serve --port 6015      # Lightweight local web server (http://127.0.0.1:6015)
./code-diagram analyze script.py -f html -o diagram.html
./code-diagram analyze query.sql -l sql -d postgres -f mermaid
```

## Development & Testing
```bash
./run.sh test     # Run all integration tests
./run.sh build    # Rebuild stripped executable & remove intermediate target/ artifacts
./run.sh clean    # Clean Cargo target/ directory
```

## Optional Desktop Launcher Installation
```bash
cp code-diagram.desktop ~/.local/share/applications/
```
