//! Ultra-lightweight deterministic Python & SQL Code-to-Interactive-Diagram Engine.

pub mod analyzers;
pub mod desktop;
pub mod detector;
pub mod exporters;
pub mod ir;
pub mod server;

use crate::analyzers::python::analyze_python;
use crate::analyzers::sql::analyze_sql;
use crate::detector::detect_language;
use crate::ir::DiagramGraph;

/// Analyze a Python or SQL code snippet into a `DiagramGraph` (zero LLM API calls).
pub fn analyze_code(
    code: &str,
    language: &str,
    dialect: Option<&str>,
) -> Result<DiagramGraph, String> {
    let lang = language.trim().to_ascii_lowercase();
    let resolved = if lang.is_empty() || lang == "auto" {
        detect_language(code)
    } else {
        lang.as_str()
    };

    match resolved {
        "python" | "py" => Ok(analyze_python(code)),
        "sql" => Ok(analyze_sql(code, dialect)),
        other => Err(format!(
            "Unsupported language '{other}'. Supported languages: auto, python, sql."
        )),
    }
}
