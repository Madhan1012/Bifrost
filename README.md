<div align="center">

# Bifrost

**Turn Python & SQL code into interactive explanation diagrams — locally, deterministically, and without any LLM API calls.**

[![Release](https://img.shields.io/github/v/release/Madhan1012/Bifrost?style=flat-square&color=111111)](https://github.com/Madhan1012/Bifrost/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/Madhan1012/Bifrost/release.yml?style=flat-square&label=release%20build)](https://github.com/Madhan1012/Bifrost/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-111111?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/built%20with-Rust-111111?style=flat-square&logo=rust&logoColor=white)](Cargo.toml)
[![Platforms](https://img.shields.io/badge/platform-Linux%20%7C%20Windows-111111?style=flat-square)](https://github.com/Madhan1012/Bifrost/releases/latest)
[![Zero LLM](https://img.shields.io/badge/LLM%20APIs-zero-16a34a?style=flat-square)](#why-bifrost)

[Features](#features) &bull; [Screenshots](#screenshots) &bull; [Installation](#installation) &bull; [Usage](#usage) &bull; [Architecture](#architecture) &bull; [Building](#building-from-source)

<br />

<img src="docs/media/demo.gif" alt="Bifrost interactive demo showing Python control-flow, variable highlighting, SQL CTE pipeline, and walkthrough mode" width="960" />

</div>

---

## Why Bifrost?

Most code-explainer tools either send proprietary code to cloud LLMs or ship 150 MB Electron bundles. **Bifrost** takes the opposite approach:

- **100% Deterministic & Offline** — Powered by static AST parsing (`rustpython-parser` + Apache DataFusion's `sqlparser`). No network requests, no API keys, no hallucinations, and no HTTP client crate in `Cargo.toml`.
- **Featherweight Native Footprint** — Single stripped **~4.0 MB** executable (~1.6 MB compressed release archive), **< 5 ms** CLI startup, and **~4–6 MB RAM** in server mode.
- **Zero Runtime Dependencies** — No Python, Conda, Node.js, or external asset directories. The interactive UI is compiled straight into the binary.
- **Native Desktop + Server + CLI** — Double-click to open a desktop window, run as a local HTTP server (`127.0.0.1:6015`), or pipe files through the CLI to export standalone offline HTML, SVG, Mermaid, or JSON.

| Metric | Bifrost (Rust + System WebView) | Electron App | Frozen Python Web App |
| :--- | :---: | :---: | :---: |
| **Download archive** | **~1.6 MB** | 100–180 MB | 35–55 MB |
| **Executable size** | **~4.0 MB** | 150+ MB | 40+ MB (unpacks to `/tmp`) |
| **Direct dependencies** | **4 Rust crates** | 500+ npm packages | Python + ASGI + deps |
| **External API calls** | **0** | Often LLM-backed | Often LLM-backed |

---

## Features

### Python Control-Flow & Data-Flow Analysis
- Full **Python 3.11+ AST** parsing (`def` / `async def`, classes & methods, grouped imports, decorators, docstrings, type annotations).
- Complete control-flow wiring for `if` / `elif` / `else`, `for` / `async for` / `while` loops (including `break`, `continue`, and loop `else`), `try` / `except` / `else` / `finally`, `with` / `async with`, `match` / `case`, `return`, `yield`, and `raise`.
- Automatic **call-site linking** to user-defined functions/methods and **variable read/write indexing** for instant data-flow tracing.

### SQL True Logical Execution Pipeline
- Decomposes queries in SQL's **actual logical execution order**, not surface text order:
  `WITH` CTEs → `FROM` / Subqueries → `JOIN`s → `WHERE` → `GROUP BY` / Aggregates → `HAVING` → Window Functions (`OVER`) → `SELECT` / `DISTINCT` → Set Operations (`UNION` / `INTERSECT` / `EXCEPT`) → `ORDER BY` → `LIMIT` / `OFFSET` → DML/DDL targets (`INSERT`, `UPDATE`, `DELETE`, `CREATE TABLE/VIEW`).
- Supports **ANSI, PostgreSQL, MySQL, SQLite, BigQuery, Snowflake, DuckDB, and T-SQL** dialects, plus multi-statement scripts and table/CTE lineage.

### Interactive Visual Workspace & Exports
- **Custom layered DAG layout** rendered as crisp SVG with pan & zoom, floating control dock, and semantic color coding framed by a minimal monochrome light interface.
- **Bidirectional Line Sync** — Click any node to highlight its source lines; click any source line to focus its diagram node.
- **Guided Walkthrough Mode** — Step forward/backward or auto-play execution with plain-English explanations and inline code pills.
- **Symbol & Table Highlighter** — Click any variable, table, or CTE pill to spotlight every stage that touches it.
- **One-Click Exports** — Download **Standalone Offline HTML** (fully interactive, zero server required), **SVG**, **Mermaid** flowchart syntax, or **JSON IR**.

---

## Screenshots

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/python-control-flow.png" alt="Python control-flow and function call graph" />
      <p align="center"><sub><b>Python Control-Flow &amp; Call Graph</b> — loops, branches, and function subgraphs</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/sql-query-pipeline.png" alt="SQL CTE, joins, window function, and walkthrough inspector" />
      <p align="center"><sub><b>SQL Logical Pipeline &amp; Walkthrough</b> — CTEs, joins, windows, and synced Line 4 inspection</sub></p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/media/symbol-highlight.png" alt="Variable data-flow highlighting in Bifrost" width="760" /><br />
  <sub><b>Interactive Variable &amp; Table Tracing</b> — spotlighting every node that reads or writes <code>discount</code></sub>
</p>

---

## Installation

Download the latest prebuilt archive for your platform from [**GitHub Releases**](https://github.com/Madhan1012/Bifrost/releases/latest):

### Linux (x86_64)

```bash
# Desktop build (native GTK4 + WebKitGTK 6.0 window + server + CLI)
curl -L -o bifrost.tar.gz \
  https://github.com/Madhan1012/Bifrost/releases/latest/download/bifrost-v1.0.0-linux-x86_64.tar.gz
tar -xzf bifrost.tar.gz
cd bifrost-v1.0.0-linux-x86_64
./code-diagram
```

> **Minimal Linux / Headless Server?** Download `bifrost-v1.0.0-linux-x86_64-portable.tar.gz` instead — it has zero GTK/WebKit shared-library dependencies and runs on any Linux distribution.

Optional desktop launcher integration:
```bash
cp code-diagram.desktop ~/.local/share/applications/
```

### Windows (x86_64)

1. Download `bifrost-v1.0.0-windows-x86_64.zip` from [Releases](https://github.com/Madhan1012/Bifrost/releases/latest) and extract it.
2. Double-click **`code-diagram.exe`** (launches a clean frameless app window using Edge/Chrome `--app=` mode, falling back to your default browser).

Or install via PowerShell:
```powershell
Invoke-WebRequest -Uri "https://github.com/Madhan1012/Bifrost/releases/latest/download/bifrost-v1.0.0-windows-x86_64.zip" -OutFile "bifrost.zip"
Expand-Archive -Path "bifrost.zip" -DestinationPath ".\bifrost"
.\bifrost\bifrost-v1.0.0-windows-x86_64\code-diagram.exe
```

Verify checksums against `SHA256SUMS.txt` attached to every release.

---

## Usage

### Desktop App & Local Server
```bash
# Launch native desktop window (binds 127.0.0.1:6015; falls back to server if headless)
./code-diagram

# Run as a lightweight local HTTP server only
./code-diagram serve --port 6015
# Open http://127.0.0.1:6015
```

### Headless CLI Exports
```bash
# Export a self-contained offline interactive HTML diagram
./code-diagram analyze script.py -f html -o diagram.html

# Export Mermaid flowchart syntax for a PostgreSQL query
./code-diagram analyze query.sql -l sql -d postgres -f mermaid

# Pipe directly from stdin to JSON IR or Mermaid
echo "SELECT a, COUNT(*) FROM orders WHERE active = 1 GROUP BY a ORDER BY a LIMIT 5" \
  | ./code-diagram analyze -f mermaid
```

<details>
<summary><b>Example CLI Mermaid Output</b></summary>

```mermaid
flowchart TD
    sql_1[("FROM orders")]
    sql_2["WHERE active = 1"]
    sql_3["GROUP BY a"]
    sql_4["SELECT a, COUNT(*)"]
    sql_5["ORDER BY a"]
    sql_6(["LIMIT 5"])
    sql_1 -->|rows| sql_2
    sql_2 -->|filtered rows| sql_3
    sql_3 -->|rows| sql_4
    sql_4 -->|sorted| sql_5
    sql_5 -->|truncate| sql_6
```

</details>

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + Enter` / `⌘ + Enter` | Analyze code in the editor |
| `←` / `→` | Step backward / forward through walkthrough |
| `+` / `-` | Zoom diagram in / out |
| `0` | Fit entire diagram to canvas |
| `Esc` | Clear active variable / table filter |

---

## Architecture

```mermaid
flowchart LR
    Code["Python / SQL Snippet"] --> Detector["Language Detector"]
    Detector -->|Python| PyAST["rustpython-parser AST"]
    Detector -->|SQL| SqlAST["sqlparser AST"]
    PyAST --> IR["Unified DiagramGraph IR"]
    SqlAST --> IR
    IR --> Mermaid["Mermaid Exporter"]
    IR --> HTML["Offline HTML Exporter"]
    IR --> Server["std::net HTTP/1.1 Server (:6015)"]
    Server --> Desktop["Native Window (GTK4/WebKitGTK · Edge --app)"]
```

### Project Layout
- `src/detector.rs` — Deterministic Python/SQL auto-detection (no regex crate).
- `src/ir.rs` — Unified `DiagramGraph`, node, edge, group, walkthrough, and diagnostic schema.
- `src/analyzers/python.rs` — Python AST control-flow, call graph, and symbol extractor.
- `src/analyzers/sql.rs` — Multi-dialect SQL logical execution pipeline and lineage builder.
- `src/exporters/` — Mermaid `flowchart TD` and self-contained offline HTML exporters (`include_str!`).
- `src/server.rs` — Zero-dependency multi-threaded HTTP/1.1 server (`/`, `/api/health`, `/api/analyze`, `/api/export/mermaid`, `/api/export/html`).
- `src/desktop.rs` & `src/desktop.c` — Cross-platform desktop launcher (Linux GTK4/WebKitGTK 6.0 FFI + Windows standalone app window).
- `assets/` — Embedded vanilla HTML/CSS/JS interactive SVG canvas & layout engine.

---

## Building from Source

Requires **Rust** (stable). On Linux, install `pkg-config`, `libgtk-4-dev`, and `libwebkitgtk-6.0-dev` for native GTK4 window support (or set `CODE_DIAGRAM_NO_DESKTOP=1` for a zero-GTK portable build).

```bash
git clone https://github.com/Madhan1012/Bifrost.git
cd Bifrost

# Run the full integration test suite (14 tests)
./run.sh test

# Build the stripped release binary (~4 MB) and clean intermediate target/ artifacts
./run.sh build

# Launch Bifrost
./run.sh
```

---

## Contributing

Issues and pull requests are welcome! Before opening a PR:
1. Run `cargo test --locked` and verify all tests pass with zero warnings.
2. Keep the runtime dependency footprint minimal and **strictly zero-LLM / offline-first**.

## License

Released under the [MIT License](LICENSE).
