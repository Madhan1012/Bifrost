//! Export a `DiagramGraph` into Mermaid `flowchart TD` syntax.

use std::collections::HashMap;

use crate::ir::{DiagramGraph, DiagramGroup, DiagramNode};

fn escape_mermaid(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "'")
        .replace('\n', " ")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn node_shape(node: &DiagramNode) -> String {
    let lbl = escape_mermaid(&node.label);
    match node.kind.as_str() {
        "start" | "end" => format!("{}([\"{lbl}\"])", node.id),
        "decision" | "match" => format!("{}{{\"{lbl}\"}}", node.id),
        "loop" => format!("{}{{{{\"{lbl}\"}}}}", node.id),
        "source" | "dml" => format!("{}[(\"{lbl}\")]", node.id),
        "io" | "return" => format!("{}[/\"{lbl}\"/]", node.id),
        _ => format!("{}[\"{lbl}\"]", node.id),
    }
}

fn render_group(
    grp: &DiagramGroup,
    indent: &str,
    nodes_by_group: &HashMap<Option<&str>, Vec<&DiagramNode>>,
    children_by_parent: &HashMap<Option<&str>, Vec<&DiagramGroup>>,
    lines: &mut Vec<String>,
) {
    lines.push(format!(
        "{indent}subgraph {} [\"{}\"]",
        grp.id,
        escape_mermaid(&grp.label)
    ));
    let child_indent = format!("{indent}    ");
    if let Some(nodes) = nodes_by_group.get(&Some(grp.id.as_str())) {
        for n in nodes {
            lines.push(format!("{child_indent}{}", node_shape(n)));
        }
    }
    if let Some(children) = children_by_parent.get(&Some(grp.id.as_str())) {
        for child in children {
            render_group(child, &child_indent, nodes_by_group, children_by_parent, lines);
        }
    }
    lines.push(format!("{indent}end"));
}

/// Convert a `DiagramGraph` into a Mermaid `flowchart TD` document.
pub fn export_mermaid(graph: &DiagramGraph) -> String {
    let mut lines = vec!["flowchart TD".to_string()];

    let mut nodes_by_group: HashMap<Option<&str>, Vec<&DiagramNode>> = HashMap::new();
    for node in &graph.nodes {
        nodes_by_group
            .entry(node.group_id.as_deref())
            .or_default()
            .push(node);
    }

    let mut children_by_parent: HashMap<Option<&str>, Vec<&DiagramGroup>> = HashMap::new();
    for grp in &graph.groups {
        children_by_parent
            .entry(grp.parent_id.as_deref())
            .or_default()
            .push(grp);
    }

    if let Some(top_nodes) = nodes_by_group.get(&None) {
        for n in top_nodes {
            lines.push(format!("    {}", node_shape(n)));
        }
    }

    if let Some(top_groups) = children_by_parent.get(&None) {
        for g in top_groups {
            render_group(g, "    ", &nodes_by_group, &children_by_parent, &mut lines);
        }
    }

    for edge in &graph.edges {
        let lbl = escape_mermaid(&edge.label);
        let arrow = match edge.kind.as_str() {
            "call" | "cte_ref" | "exception" => {
                if lbl.is_empty() {
                    "-.->".to_string()
                } else {
                    format!("-. {lbl} .->")
                }
            }
            _ => {
                if lbl.is_empty() {
                    "-->".to_string()
                } else {
                    format!("-->|{lbl}|")
                }
            }
        };
        lines.push(format!("    {} {arrow} {}", edge.source, edge.target));
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}
