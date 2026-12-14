//! Unified Intermediate Representation (IR) for interactive code diagrams.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagramNode {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub code: String,
    pub explanation: String,
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
    pub col_start: Option<usize>,
    pub col_end: Option<usize>,
    pub group_id: Option<String>,
    pub order_index: usize,
    pub details: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagramEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagramGroup {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub explanation: String,
    pub parent_id: Option<String>,
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkthroughStep {
    pub step: usize,
    pub node_id: String,
    pub title: String,
    pub explanation: String,
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: String,
    pub message: String,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagramGraph {
    pub language: String,
    pub dialect: Option<String>,
    pub source_code: String,
    pub title: String,
    pub summary: String,
    pub nodes: Vec<DiagramNode>,
    pub edges: Vec<DiagramEdge>,
    pub groups: Vec<DiagramGroup>,
    pub walkthrough: Vec<WalkthroughStep>,
    pub symbols: BTreeMap<String, Vec<String>>,
    pub diagnostics: Vec<Diagnostic>,
    pub stats: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mermaid: Option<String>,
}

impl DiagramGraph {
    pub fn empty(language: &str, dialect: Option<String>, source_code: &str, title: &str, summary: &str) -> Self {
        Self {
            language: language.to_string(),
            dialect,
            source_code: source_code.to_string(),
            title: title.to_string(),
            summary: summary.to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
            groups: Vec::new(),
            walkthrough: Vec::new(),
            symbols: BTreeMap::new(),
            diagnostics: Vec::new(),
            stats: BTreeMap::new(),
            mermaid: None,
        }
    }
}

/// Truncate a string to `max_chars` Unicode characters, collapsing whitespace.
pub fn compact_trunc(text: &str, max_chars: usize) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = compact.chars().count();
    if count <= max_chars {
        return compact;
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = compact.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// Compute 1-based (line, col) from a UTF-8 byte offset inside `source`.
pub fn offset_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(source.len());
    let mut line = 1usize;
    let mut col = 1usize;
    for (idx, ch) in source.char_indices() {
        if idx >= clamped {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}
