//! Zero-dependency CLI & native desktop launcher for Code Diagram Engine.

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use code_diagram::analyze_code;
use code_diagram::desktop::{desktop_available, launch_desktop_window};
use code_diagram::exporters::{export_html, export_mermaid};
use code_diagram::server::{bind_listener, serve_listener};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 6015;
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "Code Diagram Engine v{VERSION} (Deterministic Python & SQL — Zero LLM API)\n\
\n\
USAGE:\n\
  code-diagram [COMMAND] [OPTIONS]\n\
\n\
COMMANDS:\n\
  desktop (default)   Launch the native desktop window (falls back to web server if headless)\n\
  serve               Start the lightweight local HTTP server (default: http://{DEFAULT_HOST}:{DEFAULT_PORT})\n\
  analyze [FILE]      Analyze a Python or SQL file (or stdin) and export HTML / Mermaid / JSON\n\
\n\
SERVE / DESKTOP OPTIONS:\n\
  --host <ADDR>       Bind host (default: {DEFAULT_HOST})\n\
  --port <PORT>       Bind port (default: {DEFAULT_PORT})\n\
\n\
ANALYZE OPTIONS:\n\
  -l, --language <L>  auto | python | sql (default: auto)\n\
  -d, --dialect <D>   SQL dialect: ansi, postgres, mysql, sqlite, bigquery, snowflake, duckdb, tsql\n\
  -f, --format <F>    html | mermaid | json (default: html)\n\
  -o, --output <PATH> Write output to file instead of stdout\n\
\n\
FLAGS:\n\
  -h, --help          Show this help message\n\
  -V, --version       Show version"
    );
}

fn parse_host_port(args: &[String]) -> Result<(String, u16), String> {
    let mut host = env::var("HOST").unwrap_or_else(|_| DEFAULT_HOST.to_string());
    let mut port = env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" => {
                i += 1;
                host = args
                    .get(i)
                    .ok_or_else(|| "Missing value for --host".to_string())?
                    .clone();
            }
            "--port" | "-p" => {
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "Missing value for --port".to_string())?;
                port = raw
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid port number: {raw}"))?;
            }
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("Unknown option: {other}")),
        }
        i += 1;
    }
    Ok((host, port))
}

fn run_serve(args: &[String]) -> Result<(), String> {
    let (host, port) = parse_host_port(args)?;
    let (listener, addr) =
        bind_listener(&host, port).map_err(|e| format!("Failed to bind {host}:{port}: {e}"))?;
    println!("Code Diagram Engine running at http://{addr} (Ctrl+C to stop)");
    let shutdown = Arc::new(AtomicBool::new(false));
    serve_listener(listener, shutdown).map_err(|e| format!("Server error: {e}"))
}

fn run_desktop(args: &[String]) -> Result<(), String> {
    let (host, port) = parse_host_port(args)?;
    if !desktop_available() {
        return run_serve(args);
    }

    let (listener, addr) =
        bind_listener(&host, port).map_err(|e| format!("Failed to bind {host}:{port}: {e}"))?;
    let url = format!("http://{addr}");
    let shutdown = Arc::new(AtomicBool::new(false));
    let bg_shutdown = Arc::clone(&shutdown);

    let handle = thread::spawn(move || {
        let _ = serve_listener(listener, bg_shutdown);
    });

    println!("Code Diagram Engine desktop window opened ({url})");
    let should_exit = launch_desktop_window(&url, "Bifrost — Code Diagram", 1380, 860).unwrap_or(false);

    if should_exit {
        shutdown.store(true, Ordering::Relaxed);
    } else {
        println!("Server running at {url} (Press Ctrl+C to stop)");
    }
    let _ = handle.join();
    Ok(())
}

fn run_analyze(args: &[String]) -> Result<(), String> {
    let mut input_path: Option<String> = None;
    let mut language = "auto".to_string();
    let mut dialect: Option<String> = None;
    let mut format = "html".to_string();
    let mut output_path: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-l" | "--language" => {
                i += 1;
                language = args
                    .get(i)
                    .ok_or_else(|| "Missing value for --language".to_string())?
                    .clone();
            }
            "-d" | "--dialect" => {
                i += 1;
                dialect = Some(
                    args.get(i)
                        .ok_or_else(|| "Missing value for --dialect".to_string())?
                        .clone(),
                );
            }
            "-f" | "--format" => {
                i += 1;
                format = args
                    .get(i)
                    .ok_or_else(|| "Missing value for --format".to_string())?
                    .to_ascii_lowercase();
            }
            "-o" | "--output" => {
                i += 1;
                output_path = Some(
                    args.get(i)
                        .ok_or_else(|| "Missing value for --output".to_string())?
                        .clone(),
                );
            }
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            arg if arg.starts_with('-') => {
                return Err(format!("Unknown option: {arg}"));
            }
            path => {
                if input_path.is_some() {
                    return Err(format!("Unexpected positional argument: {path}"));
                }
                input_path = Some(path.to_string());
            }
        }
        i += 1;
    }

    let code = if let Some(ref p) = input_path {
        let path = Path::new(p);
        if !path.is_file() {
            return Err(format!("Input file not found: {p}"));
        }
        if language == "auto" {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                match ext.to_ascii_lowercase().as_str() {
                    "py" => language = "python".to_string(),
                    "sql" => language = "sql".to_string(),
                    _ => {}
                }
            }
        }
        fs::read_to_string(path).map_err(|e| format!("Failed to read {p}: {e}"))?
    } else {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("Failed to read stdin: {e}"))?;
        buf
    };

    let graph = analyze_code(&code, &language, dialect.as_deref())?;

    let rendered = match format.as_str() {
        "json" => {
            let mut s = serde_json::to_string_pretty(&graph)
                .map_err(|e| format!("JSON serialization error: {e}"))?;
            s.push('\n');
            s
        }
        "mermaid" => export_mermaid(&graph),
        "html" => export_html(&graph),
        other => {
            return Err(format!(
                "Unsupported format '{other}'. Use html, mermaid, or json."
            ))
        }
    };

    if let Some(out) = output_path {
        let out_path = Path::new(&out);
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create output directory: {e}"))?;
            }
        }
        fs::write(out_path, rendered.as_bytes())
            .map_err(|e| format!("Failed to write {out}: {e}"))?;
        println!("Wrote {} diagram to {out}", format.to_ascii_uppercase());
    } else {
        io::stdout()
            .write_all(rendered.as_bytes())
            .map_err(|e| format!("Failed to write stdout: {e}"))?;
    }

    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();

    let result = match args.first().map(String::as_str) {
        None => run_desktop(&[]),
        Some("-h") | Some("--help") | Some("help") => {
            print_help();
            Ok(())
        }
        Some("-V") | Some("--version") => {
            println!("code-diagram {VERSION}");
            Ok(())
        }
        Some("desktop") | Some("app") => run_desktop(&args[1..]),
        Some("serve") => run_serve(&args[1..]),
        Some("analyze") => run_analyze(&args[1..]),
        Some(flag) if flag.starts_with('-') => run_desktop(&args),
        Some(other) => Err(format!("Unknown command: '{other}'. Run --help for usage.")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("Error: {msg}");
            ExitCode::FAILURE
        }
    }
}
