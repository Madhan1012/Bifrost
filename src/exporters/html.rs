//! Export a `DiagramGraph` as a single self-contained, offline interactive HTML file.

use crate::exporters::mermaid::export_mermaid;
use crate::ir::DiagramGraph;

pub const INDEX_HTML: &str = include_str!("../../assets/index.html");
pub const STYLES_CSS: &str = include_str!("../../assets/styles.css");
pub const APP_JS: &str = include_str!("../../assets/app.js");

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Build a single self-contained interactive HTML document for the given `DiagramGraph`.
pub fn export_html(graph: &DiagramGraph) -> String {
    let mut payload = graph.clone();
    payload.mermaid = Some(export_mermaid(graph));

    let graph_json = serde_json::to_string(&payload)
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/");
    let safe_title = escape_html(&graph.title);

    let preload_script = format!(
        "<script>window.__STANDALONE_MODE__ = true;\nwindow.__PRELOADED_GRAPH__ = {graph_json};</script>\n"
    );

    INDEX_HTML
        .replace(
            "<title>Code Diagram Engine — Python &amp; SQL</title>",
            &format!("<title>{safe_title} — Code Diagram Engine</title>"),
        )
        .replace(
            "<link rel=\"stylesheet\" href=\"/static/styles.css\" />",
            &format!("<style>\n{STYLES_CSS}\n</style>"),
        )
        .replace(
            "<script src=\"/static/app.js\"></script>",
            &format!("{preload_script}<script>\n{APP_JS}\n</script>"),
        )
}
