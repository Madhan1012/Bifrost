#!/usr/bin/env bash
set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="$PROJECT_DIR/code-diagram"
HOST="${HOST:-127.0.0.1}"
PORT="${PORT:-6015}"

cd "$PROJECT_DIR"

needs_build() {
    [[ ! -x "$BIN" ]] && return 0
    if [[ -n "$(find src assets Cargo.toml build.rs -newer "$BIN" -print -quit 2>/dev/null)" ]]; then
        return 0
    fi
    return 1
}

build_binary() {
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Error: cargo not found. Install Rust to build code-diagram." >&2
        exit 1
    fi
    echo "Building optimized native executable (code-diagram)..."
    cargo build --release --locked 2>/dev/null || cargo build --release
    cp target/release/code-diagram "$BIN"
    chmod +x "$BIN"
    cargo clean
    echo "Built $BIN ($(du -h "$BIN" | awk '{print $1}')) and cleaned intermediate build artifacts."
}

usage() {
    cat <<EOF
Usage: ./run.sh [command] [options]

Commands:
  (default)             Launch the native desktop application (falls back to server on :$PORT if headless)
  serve [--port PORT]   Start the lightweight local HTTP server (default: http://$HOST:$PORT)
  analyze <args...>     Analyze a Python/SQL file or stdin (HTML / Mermaid / JSON)
  build                 Rebuild the stripped native executable and clean build artifacts
  test                  Run the full Rust test suite
  clean                 Remove temporary Cargo target/ build artifacts
  -h, --help            Show this help message

Environment variables:
  HOST (default: 127.0.0.1)
  PORT (default: 6015)
EOF
}

CMD="${1:-default}"
case "$CMD" in
    -h|--help|help)
        usage
        exit 0
        ;;
    build)
        build_binary
        ;;
    clean)
        cargo clean
        echo "Cleaned intermediate build artifacts."
        ;;
    test)
        shift
        cargo test "$@"
        ;;
    serve)
        shift
        needs_build && build_binary
        exec "$BIN" serve --host "$HOST" --port "$PORT" "$@"
        ;;
    analyze)
        shift
        needs_build && build_binary
        exec "$BIN" analyze "$@"
        ;;
    desktop|app)
        shift
        needs_build && build_binary
        exec "$BIN" desktop --host "$HOST" --port "$PORT" "$@"
        ;;
    default)
        needs_build && build_binary
        exec "$BIN" desktop --host "$HOST" --port "$PORT"
        ;;
    *)
        needs_build && build_binary
        exec "$BIN" "$@"
        ;;
esac
