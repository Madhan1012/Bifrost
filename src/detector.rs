//! Deterministic Python vs. SQL language detector (zero LLM API calls, zero regex crate).

use rustpython_parser::{parse, Mode};
use sqlparser::dialect::GenericDialect;
use sqlparser::parser::Parser;

const SQL_START_KEYWORDS: &[&str] = &[
    "SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "CREATE", "ALTER", "DROP", "MERGE", "EXPLAIN",
    "REPLACE",
];

const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "CROSS", "GROUP", "ORDER",
    "HAVING", "LIMIT", "OFFSET", "UNION", "INTERSECT", "EXCEPT", "INSERT", "INTO", "VALUES",
    "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "VIEW", "PRIMARY", "OVER", "PARTITION",
];

const PY_KEYWORDS: &[&str] = &[
    "def", "class", "import", "elif", "lambda", "yield", "async", "except", "finally", "nonlocal",
    "global", "print", "range", "len", "match", "case", "None", "True", "False",
];

/// Skip leading SQL comments (`-- ...` and `/* ... */`) and whitespace to return the first word.
fn first_meaningful_word(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < bytes.len() && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        break;
    }

    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    code[start..i].to_ascii_uppercase()
}

fn tokenize_words(code: &str) -> Vec<&str> {
    code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect()
}

fn count_sql_hits(code: &str) -> usize {
    tokenize_words(code)
        .into_iter()
        .filter(|w| SQL_KEYWORDS.contains(&w.to_ascii_uppercase().as_str()))
        .count()
}

fn count_py_hits(code: &str) -> usize {
    tokenize_words(code)
        .into_iter()
        .filter(|w| PY_KEYWORDS.contains(w))
        .count()
}

/// Detect whether a code snippet is `"python"` or `"sql"`.
pub fn detect_language(code: &str) -> &'static str {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return "python";
    }

    let first_word = first_meaningful_word(trimmed);
    let sql_hits = count_sql_hits(trimmed);
    let py_hits = count_py_hits(trimmed);

    // Strong SQL start keyword (SELECT, WITH, INSERT, UPDATE, DELETE, CREATE, ...)
    if SQL_START_KEYWORDS.contains(&first_word.as_str()) {
        if parse(trimmed, Mode::Module, "<snippet>").is_ok() {
            if sql_hits >= 2 && py_hits == 0 {
                return "sql";
            }
            return "python";
        }
        return "sql";
    }

    // Valid Python module AST
    if parse(trimmed, Mode::Module, "<snippet>").is_ok() {
        return "python";
    }

    // Valid SQL AST
    if let Ok(stmts) = Parser::parse_sql(&GenericDialect {}, trimmed) {
        if !stmts.is_empty() && sql_hits >= 1 {
            return "sql";
        }
    }

    // Fallback keyword scoring
    if sql_hits > py_hits {
        "sql"
    } else {
        "python"
    }
}
