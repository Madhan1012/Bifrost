# Bifrost — Code Diagram Engine

An ultra-lightweight, **100% deterministic, zero-LLM-API** native application for **Linux and Windows** that converts **Python** and **SQL** code snippets into interactive explanation diagrams.

## Downloads
Grab the prebuilt native binary for your platform from [GitHub Releases](https://github.com/Madhan1012/Bifrost/releases):
- **Linux Desktop (`bifrost-*-linux-x86_64.tar.gz`)**: Single ~4 MB executable with native GTK4 + WebKitGTK 6.0 window, local server (`127.0.0.1:6015`), and CLI.
- **Linux Portable (`bifrost-*-linux-x86_64-portable.tar.gz`)**: Zero GTK/WebKit dependency build for minimal distros and headless servers.
- **Windows (`bifrost-*-windows-x86_64.zip`)**: Single ~4 MB `code-diagram.exe` — double-click to open a frameless standalone app window (Edge/Chrome `--app=` mode with default-browser fallback), or run from PowerShell/CMD.

## Tech Stack (Minimal Footprint)
- **Core & CLI**: Rust (single stripped executable compiled with `opt-level = "z"`, full LTO, `strip = true`, `panic = "abort"`).
- **Python Static Analyzer**: `rustpython-parser` (full Python 3.11+ AST control-flow, call graph, and variable read/write analysis).
- **SQL Pipeline Analyzer**: `sqlparser` (logical execution order: CTEs → `FROM`/Subqueries → `JOIN`s → `WHERE` → `GROUP BY`/Aggregates → `HAVING` → `WINDOW` → `SELECT` → Set Ops → `ORDER BY` → `LIMIT` → DML/DDL across ANSI, PostgreSQL, MySQL, SQLite, BigQuery, Snowflake, DuckDB, and T-SQL).
- **HTTP Server**: Zero-dependency multi-threaded HTTP/1.1 server built directly on `std::net::TcpListener` (no async runtime, no web framework).
- **Desktop Integration**:
  - **Linux**: 76-line C shim linking the system's native `gtk4` + `webkitgtk-6.0`.
  - **Windows**: Native standalone frameless Edge/Chrome `--app=` window launcher with default-browser fallback.
- **Interactive Frontend**: Self-contained minimal light UI with monochrome black chrome, compiled directly into the executable via `include_str!` (zero external files or CDN requests).

## Usage
```bash
# Linux (or build from source automatically via ./run.sh)
./code-diagram                        # Launch native desktop app (port 6015)
./code-diagram serve --port 6015      # Run local web server (http://127.0.0.1:6015)
./code-diagram analyze script.py -f html -o diagram.html
./code-diagram analyze query.sql -l sql -d postgres -f mermaid

# Windows (PowerShell / CMD)
.\code-diagram.exe                    # Launch standalone app window
.\code-diagram.exe serve              # Run local web server (http://127.0.0.1:6015)
.\code-diagram.exe analyze query.sql -f html -o diagram.html
```

## Building from Source
```bash
./run.sh test     # Run full Rust integration test suite
./run.sh build    # Build stripped executable & clean intermediate target/ artifacts
./run.sh          # Build (if needed) and launch
```

## Optional Linux Desktop Launcher
```bash
cp code-diagram.desktop ~/.local/share/applications/
```
