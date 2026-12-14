//! Deterministic Python AST static analyzer powered by `rustpython-parser`.

use rustpython_parser::ast::{
    self, BoolOp, Constant, ExceptHandler, Expr, ExprContext, Mod, Operator, Pattern, Ranged, Stmt,
    UnaryOp,
};
use rustpython_parser::text_size::TextRange;
use rustpython_parser::{parse, Mode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ir::{
    compact_trunc, offset_to_line_col, DiagramEdge, DiagramGraph, DiagramGroup, DiagramNode,
    Diagnostic, WalkthroughStep,
};

type ExitEdge = (String, String, String); // (source_node_id, edge_label, edge_kind)

const IO_CALL_NAMES: &[&str] = &[
    "print",
    "input",
    "open",
    "read",
    "write",
    "readline",
    "readlines",
];

struct LoopContext {
    header_id: String,
    break_exits: Vec<ExitEdge>,
}

fn aug_op_desc(op: Operator) -> &'static str {
    match op {
        Operator::Add => "adds to",
        Operator::Sub => "subtracts from",
        Operator::Mult => "multiplies",
        Operator::Div => "divides",
        Operator::FloorDiv => "floor-divides",
        Operator::Mod => "takes modulo of",
        Operator::Pow => "raises to a power",
        Operator::BitAnd => "bitwise-ANDs",
        Operator::BitOr => "bitwise-ORs",
        Operator::BitXor => "bitwise-XORs",
        Operator::LShift => "left-shifts",
        Operator::RShift => "right-shifts",
        Operator::MatMult => "matrix-multiplies",
    }
}

fn call_target_name(expr: &Expr) -> String {
    match expr {
        Expr::Name(n) => n.id.to_string(),
        Expr::Attribute(a) => {
            let base = call_target_name(&a.value);
            if base.is_empty() {
                a.attr.to_string()
            } else {
                format!("{base}.{}", a.attr)
            }
        }
        _ => String::new(),
    }
}

fn push_unique(vec: &mut Vec<String>, seen: &mut HashSet<String>, val: String) {
    if !val.is_empty() && seen.insert(val.clone()) {
        vec.push(val);
    }
}

fn walk_expr_symbols(
    expr: &Expr,
    reads: &mut Vec<String>,
    writes: &mut Vec<String>,
    calls: &mut Vec<String>,
    seen_r: &mut HashSet<String>,
    seen_w: &mut HashSet<String>,
    seen_c: &mut HashSet<String>,
) {
    match expr {
        Expr::Name(n) => match n.ctx {
            ExprContext::Store => push_unique(writes, seen_w, n.id.to_string()),
            ExprContext::Load => push_unique(reads, seen_r, n.id.to_string()),
            ExprContext::Del => push_unique(writes, seen_w, n.id.to_string()),
        },
        Expr::Call(c) => {
            let name = call_target_name(&c.func);
            push_unique(calls, seen_c, name);
            walk_expr_symbols(&c.func, reads, writes, calls, seen_r, seen_w, seen_c);
            for a in &c.args {
                walk_expr_symbols(a, reads, writes, calls, seen_r, seen_w, seen_c);
            }
            for kw in &c.keywords {
                walk_expr_symbols(&kw.value, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::BoolOp(b) => {
            for v in &b.values {
                walk_expr_symbols(v, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::NamedExpr(ne) => {
            walk_expr_symbols(&ne.target, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&ne.value, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::BinOp(b) => {
            walk_expr_symbols(&b.left, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&b.right, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::UnaryOp(u) => {
            walk_expr_symbols(&u.operand, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Lambda(l) => {
            walk_expr_symbols(&l.body, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::IfExp(ie) => {
            walk_expr_symbols(&ie.test, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&ie.body, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&ie.orelse, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Dict(d) => {
            for k in d.keys.iter().flatten() {
                walk_expr_symbols(k, reads, writes, calls, seen_r, seen_w, seen_c);
            }
            for v in &d.values {
                walk_expr_symbols(v, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::Set(s) => {
            for e in &s.elts {
                walk_expr_symbols(e, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::List(l) => {
            for e in &l.elts {
                walk_expr_symbols(e, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::Tuple(t) => {
            for e in &t.elts {
                walk_expr_symbols(e, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::ListComp(lc) => {
            walk_expr_symbols(&lc.elt, reads, writes, calls, seen_r, seen_w, seen_c);
            for g in &lc.generators {
                walk_expr_symbols(&g.target, reads, writes, calls, seen_r, seen_w, seen_c);
                walk_expr_symbols(&g.iter, reads, writes, calls, seen_r, seen_w, seen_c);
                for f in &g.ifs {
                    walk_expr_symbols(f, reads, writes, calls, seen_r, seen_w, seen_c);
                }
            }
        }
        Expr::SetComp(sc) => {
            walk_expr_symbols(&sc.elt, reads, writes, calls, seen_r, seen_w, seen_c);
            for g in &sc.generators {
                walk_expr_symbols(&g.target, reads, writes, calls, seen_r, seen_w, seen_c);
                walk_expr_symbols(&g.iter, reads, writes, calls, seen_r, seen_w, seen_c);
                for f in &g.ifs {
                    walk_expr_symbols(f, reads, writes, calls, seen_r, seen_w, seen_c);
                }
            }
        }
        Expr::DictComp(dc) => {
            walk_expr_symbols(&dc.key, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&dc.value, reads, writes, calls, seen_r, seen_w, seen_c);
            for g in &dc.generators {
                walk_expr_symbols(&g.target, reads, writes, calls, seen_r, seen_w, seen_c);
                walk_expr_symbols(&g.iter, reads, writes, calls, seen_r, seen_w, seen_c);
                for f in &g.ifs {
                    walk_expr_symbols(f, reads, writes, calls, seen_r, seen_w, seen_c);
                }
            }
        }
        Expr::GeneratorExp(ge) => {
            walk_expr_symbols(&ge.elt, reads, writes, calls, seen_r, seen_w, seen_c);
            for g in &ge.generators {
                walk_expr_symbols(&g.target, reads, writes, calls, seen_r, seen_w, seen_c);
                walk_expr_symbols(&g.iter, reads, writes, calls, seen_r, seen_w, seen_c);
                for f in &g.ifs {
                    walk_expr_symbols(f, reads, writes, calls, seen_r, seen_w, seen_c);
                }
            }
        }
        Expr::Await(a) => walk_expr_symbols(&a.value, reads, writes, calls, seen_r, seen_w, seen_c),
        Expr::Yield(y) => {
            if let Some(v) = &y.value {
                walk_expr_symbols(v, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::YieldFrom(yf) => {
            walk_expr_symbols(&yf.value, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Compare(c) => {
            walk_expr_symbols(&c.left, reads, writes, calls, seen_r, seen_w, seen_c);
            for comp in &c.comparators {
                walk_expr_symbols(comp, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::FormattedValue(fv) => {
            walk_expr_symbols(&fv.value, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::JoinedStr(js) => {
            for v in &js.values {
                walk_expr_symbols(v, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::Attribute(a) => {
            walk_expr_symbols(&a.value, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Subscript(s) => {
            walk_expr_symbols(&s.value, reads, writes, calls, seen_r, seen_w, seen_c);
            walk_expr_symbols(&s.slice, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Starred(s) => {
            walk_expr_symbols(&s.value, reads, writes, calls, seen_r, seen_w, seen_c);
        }
        Expr::Slice(s) => {
            if let Some(l) = &s.lower {
                walk_expr_symbols(l, reads, writes, calls, seen_r, seen_w, seen_c);
            }
            if let Some(u) = &s.upper {
                walk_expr_symbols(u, reads, writes, calls, seen_r, seen_w, seen_c);
            }
            if let Some(st) = &s.step {
                walk_expr_symbols(st, reads, writes, calls, seen_r, seen_w, seen_c);
            }
        }
        Expr::Constant(_) => {}
    }
}

fn extract_expr_symbols(expr: &Expr) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut r = Vec::new();
    let mut w = Vec::new();
    let mut c = Vec::new();
    let mut sr = HashSet::new();
    let mut sw = HashSet::new();
    let mut sc = HashSet::new();
    walk_expr_symbols(expr, &mut r, &mut w, &mut c, &mut sr, &mut sw, &mut sc);
    (r, w, c)
}

fn extract_docstring(body: &[Stmt]) -> Option<String> {
    if let Some(Stmt::Expr(expr_stmt)) = body.first() {
        if let Expr::Constant(c) = expr_stmt.value.as_ref() {
            if let Constant::Str(s) = &c.value {
                return Some(s.trim().to_string());
            }
        }
    }
    None
}

fn is_docstring_stmt(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::Expr(e) if matches!(e.value.as_ref(), Expr::Constant(c) if matches!(c.value, Constant::Str(_)))
    )
}

struct PythonCfgBuilder<'a> {
    source: &'a str,
    lines: Vec<&'a str>,
    nodes: Vec<DiagramNode>,
    edges: Vec<DiagramEdge>,
    groups: Vec<DiagramGroup>,
    symbols: BTreeMap<String, Vec<String>>,
    diagnostics: Vec<Diagnostic>,

    node_counter: usize,
    edge_counter: usize,
    group_counter: usize,
    order_counter: usize,

    loop_stack: Vec<LoopContext>,
    return_targets: Vec<String>,
    defined_functions: HashMap<String, String>,
    call_sites: Vec<(String, Vec<String>)>,
}

impl<'a> PythonCfgBuilder<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            lines: source.lines().collect(),
            nodes: Vec::new(),
            edges: Vec::new(),
            groups: Vec::new(),
            symbols: BTreeMap::new(),
            diagnostics: Vec::new(),
            node_counter: 0,
            edge_counter: 0,
            group_counter: 0,
            order_counter: 0,
            loop_stack: Vec::new(),
            return_targets: Vec::new(),
            defined_functions: HashMap::new(),
            call_sites: Vec::new(),
        }
    }

    fn slice_range(&self, range: TextRange, max_len: usize) -> String {
        let start = usize::from(range.start()).min(self.source.len());
        let end = usize::from(range.end()).min(self.source.len());
        if start >= end {
            return String::new();
        }
        compact_trunc(&self.source[start..end], max_len)
    }

    fn raw_slice_lines(&self, line_start: usize, line_end: usize) -> String {
        if self.lines.is_empty() || line_start == 0 {
            return String::new();
        }
        let s = line_start.saturating_sub(1).min(self.lines.len());
        let e = line_end.max(line_start).min(self.lines.len());
        self.lines[s..e].join("\n").trim().to_string()
    }

    fn range_lines(&self, range: TextRange) -> (usize, usize, usize, usize) {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).saturating_sub(1).max(start);
        let (ls, cs) = offset_to_line_col(self.source, start);
        let (le, ce) = offset_to_line_col(self.source, end);
        (ls, le, cs, ce)
    }

    fn explain_expr(&self, expr: &Expr) -> String {
        let text = self.slice_range(expr.range(), 100);
        match expr {
            Expr::Compare(_) => format!("whether `{text}` holds"),
            Expr::BoolOp(b) => {
                let word = match b.op {
                    BoolOp::And => "all",
                    BoolOp::Or => "any",
                };
                format!("whether {word} of `{text}` is true")
            }
            Expr::UnaryOp(u) if matches!(u.op, UnaryOp::Not) => {
                let inner = self.slice_range(u.operand.range(), 90);
                format!("whether `{inner}` is falsy")
            }
            Expr::ListComp(_) => format!("a new list built by comprehension `{text}`"),
            Expr::DictComp(_) => format!("a new dictionary built by comprehension `{text}`"),
            Expr::SetComp(_) => format!("a new set built by comprehension `{text}`"),
            Expr::GeneratorExp(_) => format!("a lazy generator `{text}`"),
            Expr::Lambda(_) => format!("an anonymous function `{text}`"),
            Expr::Call(c) => {
                let cname = call_target_name(&c.func);
                let name = if cname.is_empty() {
                    self.slice_range(c.func.range(), 40)
                } else {
                    cname
                };
                let mut parts: Vec<String> = c
                    .args
                    .iter()
                    .map(|a| self.slice_range(a.range(), 30))
                    .collect();
                for kw in &c.keywords {
                    let val = self.slice_range(kw.value.range(), 30);
                    if let Some(arg) = &kw.arg {
                        parts.push(format!("{arg}={val}"));
                    } else {
                        parts.push(format!("**{val}"));
                    }
                }
                if parts.is_empty() {
                    format!("the result of calling `{name}()`")
                } else {
                    format!("the result of calling `{name}({})`", parts.join(", "))
                }
            }
            _ => format!("`{text}`"),
        }
    }

    fn next_node_id(&mut self, prefix: &str) -> String {
        self.node_counter += 1;
        format!("{prefix}_{}", self.node_counter)
    }

    fn next_edge_id(&mut self) -> String {
        self.edge_counter += 1;
        format!("e_{}", self.edge_counter)
    }

    fn next_group_id(&mut self, prefix: &str) -> String {
        self.group_counter += 1;
        format!("{prefix}_{}", self.group_counter)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_node(
        &mut self,
        prefix: &str,
        kind: &str,
        label: String,
        code: String,
        explanation: String,
        line_start: Option<usize>,
        line_end: Option<usize>,
        col_start: Option<usize>,
        col_end: Option<usize>,
        group_id: Option<&str>,
        reads: Vec<String>,
        writes: Vec<String>,
        calls: Vec<String>,
        mut extra_details: BTreeMap<String, Value>,
    ) -> String {
        self.order_counter += 1;
        let id = self.next_node_id(prefix);

        for sym in writes.iter().chain(reads.iter()) {
            if !sym.is_empty() && !sym.starts_with("__") {
                let bucket = self.symbols.entry(sym.clone()).or_default();
                if !bucket.contains(&id) {
                    bucket.push(id.clone());
                }
            }
        }
        if !calls.is_empty() {
            self.call_sites.push((id.clone(), calls.clone()));
        }

        if !reads.is_empty() {
            extra_details.insert("reads".to_string(), json!(reads));
        }
        if !writes.is_empty() {
            extra_details.insert("writes".to_string(), json!(writes));
        }
        if !calls.is_empty() {
            extra_details.insert("calls".to_string(), json!(calls));
        }

        self.nodes.push(DiagramNode {
            id: id.clone(),
            kind: kind.to_string(),
            label,
            code,
            explanation,
            line_start,
            line_end,
            col_start,
            col_end,
            group_id: group_id.map(str::to_string),
            order_index: self.order_counter,
            details: extra_details,
        });
        id
    }

    fn add_edge(&mut self, source: &str, target: &str, label: &str, kind: &str) {
        if source == target && kind != "loop_back" {
            return;
        }
        if self
            .edges
            .iter()
            .any(|e| e.source == source && e.target == target && e.label == label && e.kind == kind)
        {
            return;
        }
        let id = self.next_edge_id();
        self.edges.push(DiagramEdge {
            id,
            source: source.to_string(),
            target: target.to_string(),
            label: label.to_string(),
            kind: kind.to_string(),
        });
    }

    fn connect_exits(&mut self, exits: &[ExitEdge], target_id: &str) {
        for (src, lbl, kind) in exits {
            self.add_edge(src, target_id, lbl, kind);
        }
    }

    fn add_group(
        &mut self,
        label: String,
        kind: &str,
        explanation: String,
        parent_id: Option<&str>,
        line_start: Option<usize>,
        line_end: Option<usize>,
    ) -> String {
        let id = self.next_group_id(kind);
        self.groups.push(DiagramGroup {
            id: id.clone(),
            label,
            kind: kind.to_string(),
            explanation,
            parent_id: parent_id.map(str::to_string),
            line_start,
            line_end,
        });
        id
    }

    fn build(mut self, body: &[Stmt]) -> DiagramGraph {
        if body.is_empty() {
            let mut g = DiagramGraph::empty(
                "python",
                None,
                self.source,
                "Empty Python Module",
                "No executable statements found in this Python snippet.",
            );
            g.stats.insert("nodes".into(), json!(0));
            g.stats.insert("edges".into(), json!(0));
            g.stats.insert("groups".into(), json!(0));
            return g;
        }

        let has_module_flow = body.iter().any(|s| {
            !matches!(
                s,
                Stmt::FunctionDef(_) | Stmt::AsyncFunctionDef(_) | Stmt::ClassDef(_)
            )
        });

        let mut module_exits: Vec<ExitEdge> = Vec::new();
        if has_module_flow {
            let start_id = self.add_node(
                "start",
                "start",
                "Start".to_string(),
                "# Module entry".to_string(),
                "Execution begins at the top of the Python script.".to_string(),
                Some(1),
                Some(1),
                None,
                None,
                None,
                vec![],
                vec![],
                vec![],
                BTreeMap::new(),
            );
            module_exits.push((start_id, String::new(), "normal".to_string()));
        }

        self.return_targets.push("__MODULE_END__".to_string());
        module_exits = self.build_block(body, module_exits, None, true, "");
        self.return_targets.pop();

        if has_module_flow {
            let last_line = self.lines.len().max(1);
            let end_id = self.add_node(
                "end",
                "end",
                "End".to_string(),
                "# Module exit".to_string(),
                "Script execution finishes.".to_string(),
                Some(last_line),
                Some(last_line),
                None,
                None,
                None,
                vec![],
                vec![],
                vec![],
                BTreeMap::new(),
            );
            self.connect_exits(&module_exits, &end_id);
            for edge in &mut self.edges {
                if edge.target == "__MODULE_END__" {
                    edge.target = end_id.clone();
                }
            }
        }

        // Link call sites to user-defined functions/classes in this snippet
        let call_sites = std::mem::take(&mut self.call_sites);
        for (caller_id, call_names) in call_sites {
            for cname in call_names {
                let mut target_fn = self.defined_functions.get(&cname).cloned();
                if target_fn.is_none() && cname.contains('.') {
                    if let Some(method_short) = cname.rsplit('.').next() {
                        let suffix = format!(".{method_short}");
                        let matches: Vec<String> = self
                            .defined_functions
                            .iter()
                            .filter(|(k, _)| k.ends_with(&suffix))
                            .map(|(_, v)| v.clone())
                            .collect();
                        if matches.len() == 1 {
                            target_fn = Some(matches[0].clone());
                        }
                    }
                }
                if let Some(tid) = target_fn {
                    if tid != caller_id {
                        self.add_edge(&caller_id, &tid, &format!("calls {cname}()"), "call");
                    }
                }
            }
        }

        let walkthrough: Vec<WalkthroughStep> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(idx, n)| WalkthroughStep {
                step: idx + 1,
                node_id: n.id.clone(),
                title: n.label.clone(),
                explanation: n.explanation.clone(),
                line_start: n.line_start,
                line_end: n.line_end,
            })
            .collect();

        let fn_count = self.groups.iter().filter(|g| g.kind == "function").count();
        let cls_count = self.groups.iter().filter(|g| g.kind == "class").count();
        let branch_count = self
            .nodes
            .iter()
            .filter(|n| n.kind == "decision" || n.kind == "match")
            .count();
        let loop_count = self.nodes.iter().filter(|n| n.kind == "loop").count();

        let title = Self::derive_title(body, fn_count, cls_count);
        let summary = self.derive_summary(fn_count, cls_count, branch_count, loop_count);

        let mut stats = BTreeMap::new();
        stats.insert("nodes".into(), json!(self.nodes.len()));
        stats.insert("edges".into(), json!(self.edges.len()));
        stats.insert("groups".into(), json!(self.groups.len()));
        stats.insert("functions".into(), json!(fn_count));
        stats.insert("classes".into(), json!(cls_count));
        stats.insert("branches".into(), json!(branch_count));
        stats.insert("loops".into(), json!(loop_count));
        stats.insert("lines".into(), json!(self.lines.len()));

        DiagramGraph {
            language: "python".to_string(),
            dialect: None,
            source_code: self.source.to_string(),
            title,
            summary,
            nodes: self.nodes,
            edges: self.edges,
            groups: self.groups,
            walkthrough,
            symbols: self.symbols,
            diagnostics: self.diagnostics,
            stats,
            mermaid: None,
        }
    }

    fn derive_title(body: &[Stmt], fn_count: usize, cls_count: usize) -> String {
        let funcs: Vec<&str> = body
            .iter()
            .filter_map(|s| match s {
                Stmt::FunctionDef(f) => Some(f.name.as_str()),
                Stmt::AsyncFunctionDef(f) => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        let classes: Vec<&str> = body
            .iter()
            .filter_map(|s| match s {
                Stmt::ClassDef(c) => Some(c.name.as_str()),
                _ => None,
            })
            .collect();

        if classes.len() == 1 && funcs.is_empty() {
            return format!("Python Class: {}", classes[0]);
        }
        if funcs.len() == 1 && classes.is_empty() {
            return format!("Python Function: {}()", funcs[0]);
        }
        if !funcs.is_empty() || !classes.is_empty() {
            let mut parts = Vec::new();
            if cls_count > 0 {
                parts.push(format!(
                    "{cls_count} class{}",
                    if cls_count != 1 { "es" } else { "" }
                ));
            }
            if fn_count > 0 {
                parts.push(format!(
                    "{fn_count} function{}",
                    if fn_count != 1 { "s" } else { "" }
                ));
            }
            return format!("Python Module ({})", parts.join(", "));
        }
        "Python Script Control Flow".to_string()
    }

    fn derive_summary(
        &self,
        fn_count: usize,
        cls_count: usize,
        branch_count: usize,
        loop_count: usize,
    ) -> String {
        let mut parts = vec![format!(
            "Analyzed {} lines of Python into {} interactive steps",
            self.lines.len(),
            self.nodes.len()
        )];
        let mut details = Vec::new();
        if cls_count > 0 {
            details.push(format!(
                "{cls_count} class{}",
                if cls_count != 1 { "es" } else { "" }
            ));
        }
        if fn_count > 0 {
            details.push(format!(
                "{fn_count} function{}",
                if fn_count != 1 { "s" } else { "" }
            ));
        }
        if branch_count > 0 {
            details.push(format!(
                "{branch_count} decision branch{}",
                if branch_count != 1 { "es" } else { "" }
            ));
        }
        if loop_count > 0 {
            details.push(format!(
                "{loop_count} loop{}",
                if loop_count != 1 { "s" } else { "" }
            ));
        }
        if !details.is_empty() {
            parts.push(format!("containing {}", details.join(", ")));
        }
        format!("{}.", parts.join(" "))
    }

    fn build_block(
        &mut self,
        stmts: &[Stmt],
        incoming: Vec<ExitEdge>,
        group_id: Option<&str>,
        is_top_level: bool,
        class_prefix: &str,
    ) -> Vec<ExitEdge> {
        let mut exits = incoming;
        let mut idx = 0;
        while idx < stmts.len() {
            let stmt = &stmts[idx];

            // Group consecutive imports
            if matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)) {
                let start_idx = idx;
                while idx + 1 < stmts.len()
                    && matches!(stmts[idx + 1], Stmt::Import(_) | Stmt::ImportFrom(_))
                {
                    idx += 1;
                }
                exits = self.handle_imports(&stmts[start_idx..=idx], &exits, group_id);
                idx += 1;
                continue;
            }

            // Skip standalone docstring at start of block
            if idx == 0 && is_docstring_stmt(stmt) {
                idx += 1;
                continue;
            }

            match stmt {
                Stmt::FunctionDef(f) => {
                    self.handle_function(
                        f.name.as_str(),
                        &f.args,
                        &f.body,
                        &f.decorator_list,
                        f.returns.as_deref(),
                        f.range,
                        false,
                        group_id,
                        class_prefix,
                    );
                    if !is_top_level && class_prefix.is_empty() {
                        let (ls, _, _, _) = self.range_lines(f.range);
                        let nid = self.add_node(
                            "py",
                            "process",
                            format!("define {}()", f.name),
                            format!("def {}(...):", f.name),
                            format!("Defines inner function `{}` inside the current scope.", f.name),
                            Some(ls),
                            Some(ls),
                            None,
                            None,
                            group_id,
                            vec![],
                            vec![f.name.to_string()],
                            vec![],
                            BTreeMap::new(),
                        );
                        self.connect_exits(&exits, &nid);
                        exits = vec![(nid, String::new(), "normal".to_string())];
                    }
                }
                Stmt::AsyncFunctionDef(f) => {
                    self.handle_function(
                        f.name.as_str(),
                        &f.args,
                        &f.body,
                        &f.decorator_list,
                        f.returns.as_deref(),
                        f.range,
                        true,
                        group_id,
                        class_prefix,
                    );
                    if !is_top_level && class_prefix.is_empty() {
                        let (ls, _, _, _) = self.range_lines(f.range);
                        let nid = self.add_node(
                            "py",
                            "process",
                            format!("define async {}()", f.name),
                            format!("async def {}(...):", f.name),
                            format!(
                                "Defines inner async function `{}` inside the current scope.",
                                f.name
                            ),
                            Some(ls),
                            Some(ls),
                            None,
                            None,
                            group_id,
                            vec![],
                            vec![f.name.to_string()],
                            vec![],
                            BTreeMap::new(),
                        );
                        self.connect_exits(&exits, &nid);
                        exits = vec![(nid, String::new(), "normal".to_string())];
                    }
                }
                Stmt::ClassDef(c) => {
                    self.handle_class(c, group_id);
                }
                _ => {
                    exits = self.handle_stmt(stmt, exits, group_id);
                }
            }
            idx += 1;
        }
        exits
    }

    fn handle_imports(
        &mut self,
        stmts: &[Stmt],
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let mut modules = Vec::new();
        let mut bound_names = Vec::new();
        for st in stmts {
            match st {
                Stmt::Import(imp) => {
                    for alias in &imp.names {
                        modules.push(alias.name.to_string());
                        let bound = alias
                            .asname
                            .as_ref()
                            .map(|a| a.to_string())
                            .unwrap_or_else(|| {
                                alias
                                    .name
                                    .as_str()
                                    .split('.')
                                    .next()
                                    .unwrap_or("")
                                    .to_string()
                            });
                        bound_names.push(bound);
                    }
                }
                Stmt::ImportFrom(imp) => {
                    let level = imp.level.map(|l| usize::from(l.to_u32())).unwrap_or(0);
                    let dots = ".".repeat(level);
                    let mod_name = imp
                        .module
                        .as_ref()
                        .map(|m| m.as_str())
                        .unwrap_or("");
                    let names: Vec<&str> = imp.names.iter().map(|a| a.name.as_str()).collect();
                    modules.push(format!("{dots}{mod_name} ({})", names.join(", ")));
                    for alias in &imp.names {
                        if alias.name.as_str() != "*" {
                            let bound = alias
                                .asname
                                .as_ref()
                                .map(|a| a.to_string())
                                .unwrap_or_else(|| alias.name.to_string());
                            bound_names.push(bound);
                        }
                    }
                }
                _ => {}
            }
        }

        let (ls, _, _, _) = self.range_lines(stmts[0].range());
        let (_, le, _, _) = self.range_lines(stmts[stmts.len() - 1].range());
        let label = if bound_names.is_empty() {
            "Import modules".to_string()
        } else {
            let preview: Vec<&str> = bound_names.iter().take(3).map(|s| s.as_str()).collect();
            format!(
                "Import {}{}",
                preview.join(", "),
                if bound_names.len() > 3 { "..." } else { "" }
            )
        };
        let mut extra = BTreeMap::new();
        extra.insert("modules".into(), json!(modules));
        let nid = self.add_node(
            "py",
            "import",
            label,
            self.raw_slice_lines(ls, le),
            format!("Imports external/standard modules: {}.", modules.join(", ")),
            Some(ls),
            Some(le),
            None,
            None,
            group_id,
            vec![],
            bound_names,
            vec![],
            extra,
        );
        self.connect_exits(incoming, &nid);
        vec![(nid, String::new(), "normal".to_string())]
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_function(
        &mut self,
        name: &str,
        args: &ast::Arguments,
        body: &[Stmt],
        decorators: &[Expr],
        returns: Option<&Expr>,
        range: TextRange,
        is_async: bool,
        parent_group_id: Option<&str>,
        class_prefix: &str,
    ) {
        let full_name = if class_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{class_prefix}.{name}")
        };

        let mut params = Vec::new();
        for a in &args.posonlyargs {
            params.push(a.def.arg.to_string());
        }
        for a in &args.args {
            params.push(a.def.arg.to_string());
        }
        for a in &args.kwonlyargs {
            params.push(a.def.arg.to_string());
        }
        if let Some(va) = &args.vararg {
            params.push(format!("*{}", va.arg));
        }
        if let Some(ka) = &args.kwarg {
            params.push(format!("**{}", ka.arg));
        }

        let param_str = params.join(", ");
        let ret_ann = returns
            .map(|r| format!(" -> {}", self.slice_range(r.range(), 30)))
            .unwrap_or_default();
        let doc = extract_docstring(body).unwrap_or_default();
        let async_kw = if is_async { "async " } else { "" };
        let (ls, le, _, _) = self.range_lines(range);

        let grp_expl = if doc.is_empty() {
            format!(
                "Function `{full_name}` taking ({}).",
                if param_str.is_empty() {
                    "no parameters"
                } else {
                    &param_str
                }
            )
        } else {
            doc.clone()
        };

        let grp_id = self.add_group(
            format!("{async_kw}def {full_name}({param_str}){ret_ann}"),
            "function",
            grp_expl,
            parent_group_id,
            Some(ls),
            Some(le),
        );

        let mut entry_expl = format!(
            "Entry point of {}function `{full_name}`{}",
            if is_async { "async " } else { "" },
            if params.is_empty() {
                " taking no parameters.".to_string()
            } else {
                format!(" receiving parameters: {}.", params.join(", "))
            }
        );
        if let Some(first_doc) = doc.lines().next() {
            if !first_doc.is_empty() {
                entry_expl.push_str(&format!(" Docstring: {first_doc}"));
            }
        }

        let mut extra = BTreeMap::new();
        extra.insert("params".into(), json!(params));
        let decs: Vec<String> = decorators
            .iter()
            .map(|d| self.slice_range(d.range(), 40))
            .collect();
        if !decs.is_empty() {
            extra.insert("decorators".into(), json!(decs));
        }
        if let Some(r) = returns {
            extra.insert("returns".into(), json!(self.slice_range(r.range(), 40)));
        }

        let writes: Vec<String> = params
            .iter()
            .map(|p| p.trim_start_matches('*').to_string())
            .collect();

        let entry_id = self.add_node(
            "fn",
            "function",
            format!("{async_kw}{full_name}({param_str})"),
            self.raw_slice_lines(ls, ls),
            entry_expl,
            Some(ls),
            Some(ls),
            None,
            None,
            Some(&grp_id),
            vec![],
            writes,
            vec![],
            extra,
        );

        self.defined_functions
            .insert(full_name.clone(), entry_id.clone());
        if class_prefix.is_empty() {
            self.defined_functions
                .insert(name.to_string(), entry_id.clone());
        }

        let end_placeholder = format!("__FN_END_{entry_id}__");
        self.return_targets.push(end_placeholder.clone());
        let body_exits = self.build_block(
            body,
            vec![(entry_id.clone(), String::new(), "normal".to_string())],
            Some(&grp_id),
            false,
            "",
        );
        self.return_targets.pop();

        let has_explicit_returns = self.edges.iter().any(|e| e.target == end_placeholder);
        if !body_exits.is_empty() || has_explicit_returns {
            let fn_end = self.add_node(
                "fn_end",
                "end",
                format!("Exit {name}()"),
                format!("# end of {name}"),
                format!("Control returns from `{full_name}` back to its caller."),
                Some(le),
                Some(le),
                None,
                None,
                Some(&grp_id),
                vec![],
                vec![],
                vec![],
                BTreeMap::new(),
            );
            self.connect_exits(&body_exits, &fn_end);
            for edge in &mut self.edges {
                if edge.target == end_placeholder {
                    edge.target = fn_end.clone();
                }
            }
        }
    }

    fn handle_class(&mut self, stmt: &ast::StmtClassDef, parent_group_id: Option<&str>) {
        let bases: Vec<String> = stmt
            .bases
            .iter()
            .map(|b| self.slice_range(b.range(), 30))
            .collect();
        let base_str = if bases.is_empty() {
            String::new()
        } else {
            format!("({})", bases.join(", "))
        };
        let doc = extract_docstring(&stmt.body).unwrap_or_default();
        let (ls, le, _, _) = self.range_lines(stmt.range);

        let grp_id = self.add_group(
            format!("class {}{base_str}", stmt.name),
            "class",
            if doc.is_empty() {
                format!("Class definition `{}`.", stmt.name)
            } else {
                doc.clone()
            },
            parent_group_id,
            Some(ls),
            Some(le),
        );

        let mut expl = format!("Defines class `{}`", stmt.name);
        if !bases.is_empty() {
            expl.push_str(&format!(" inheriting from {}", bases.join(", ")));
        }
        expl.push('.');
        if let Some(first_doc) = doc.lines().next() {
            if !first_doc.is_empty() {
                expl.push_str(&format!(" {first_doc}"));
            }
        }

        let mut extra = BTreeMap::new();
        if !bases.is_empty() {
            extra.insert("bases".into(), json!(bases));
        }

        let cls_id = self.add_node(
            "cls",
            "class",
            format!("class {}{base_str}", stmt.name),
            self.raw_slice_lines(ls, ls),
            expl,
            Some(ls),
            Some(ls),
            None,
            None,
            Some(&grp_id),
            vec![],
            vec![stmt.name.to_string()],
            vec![],
            extra,
        );
        self.defined_functions
            .insert(stmt.name.to_string(), cls_id.clone());

        let mut class_attrs: Vec<Stmt> = stmt
            .body
            .iter()
            .filter(|s| {
                !matches!(
                    s,
                    Stmt::FunctionDef(_) | Stmt::AsyncFunctionDef(_) | Stmt::ClassDef(_)
                )
            })
            .cloned()
            .collect();
        if !class_attrs.is_empty() && is_docstring_stmt(&class_attrs[0]) {
            class_attrs.remove(0);
        }
        if !class_attrs.is_empty() {
            self.build_block(
                &class_attrs,
                vec![(cls_id, "attributes".to_string(), "normal".to_string())],
                Some(&grp_id),
                false,
                stmt.name.as_str(),
            );
        }

        for member in &stmt.body {
            match member {
                Stmt::FunctionDef(f) => self.handle_function(
                    f.name.as_str(),
                    &f.args,
                    &f.body,
                    &f.decorator_list,
                    f.returns.as_deref(),
                    f.range,
                    false,
                    Some(&grp_id),
                    stmt.name.as_str(),
                ),
                Stmt::AsyncFunctionDef(f) => self.handle_function(
                    f.name.as_str(),
                    &f.args,
                    &f.body,
                    &f.decorator_list,
                    f.returns.as_deref(),
                    f.range,
                    true,
                    Some(&grp_id),
                    stmt.name.as_str(),
                ),
                Stmt::ClassDef(nested) => self.handle_class(nested, Some(&grp_id)),
                _ => {}
            }
        }
    }

    fn handle_stmt(
        &mut self,
        stmt: &Stmt,
        incoming: Vec<ExitEdge>,
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        match stmt {
            Stmt::If(s) => self.handle_if(s, &incoming, group_id),
            Stmt::For(s) => self.handle_for(&s.target, &s.iter, &s.body, &s.orelse, s.range, false, &incoming, group_id),
            Stmt::AsyncFor(s) => self.handle_for(&s.target, &s.iter, &s.body, &s.orelse, s.range, true, &incoming, group_id),
            Stmt::While(s) => self.handle_while(s, &incoming, group_id),
            Stmt::Try(s) => self.handle_try(&s.body, &s.handlers, &s.orelse, &s.finalbody, s.range, &incoming, group_id),
            Stmt::TryStar(s) => self.handle_try(&s.body, &s.handlers, &s.orelse, &s.finalbody, s.range, &incoming, group_id),
            Stmt::With(s) => self.handle_with(&s.items, &s.body, s.range, false, &incoming, group_id),
            Stmt::AsyncWith(s) => self.handle_with(&s.items, &s.body, s.range, true, &incoming, group_id),
            Stmt::Match(s) => self.handle_match(s, &incoming, group_id),
            Stmt::Return(s) => self.handle_return(s, &incoming, group_id),
            Stmt::Raise(s) => self.handle_raise(s, &incoming, group_id),
            Stmt::Break(s) => self.handle_break(s.range, &incoming, group_id),
            Stmt::Continue(s) => self.handle_continue(s.range, &incoming, group_id),
            _ => self.handle_simple_stmt(stmt, &incoming, group_id),
        }
    }

    fn handle_if(
        &mut self,
        stmt: &ast::StmtIf,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let cond_text = self.slice_range(stmt.test.range(), 60);
        let cond_full = self.slice_range(stmt.test.range(), 120);
        let (reads, writes, calls) = extract_expr_symbols(&stmt.test);
        let (ls, _, _, _) = self.range_lines(stmt.range);
        let (_, test_le, _, _) = self.range_lines(stmt.test.range());

        let mut extra = BTreeMap::new();
        extra.insert("condition".into(), json!(cond_text));
        let dec_id = self.add_node(
            "py",
            "decision",
            format!("if {cond_text}?"),
            format!("if {cond_full}:"),
            format!(
                "Evaluates {}. Takes the True branch if satisfied, otherwise the False branch.",
                self.explain_expr(&stmt.test)
            ),
            Some(ls),
            Some(test_le),
            None,
            None,
            group_id,
            reads,
            writes,
            calls,
            extra,
        );
        self.connect_exits(incoming, &dec_id);

        let mut true_exits = self.build_block(
            &stmt.body,
            vec![(dec_id.clone(), "True".to_string(), "true_branch".to_string())],
            group_id,
            false,
            "",
        );

        let false_exits = if stmt.orelse.is_empty() {
            vec![(dec_id, "False".to_string(), "false_branch".to_string())]
        } else if stmt.orelse.len() == 1 {
            if let Stmt::If(elif_stmt) = &stmt.orelse[0] {
                self.handle_if(
                    elif_stmt,
                    &[(dec_id, "False".to_string(), "false_branch".to_string())],
                    group_id,
                )
            } else {
                self.build_block(
                    &stmt.orelse,
                    vec![(dec_id, "False".to_string(), "false_branch".to_string())],
                    group_id,
                    false,
                    "",
                )
            }
        } else {
            self.build_block(
                &stmt.orelse,
                vec![(dec_id, "False".to_string(), "false_branch".to_string())],
                group_id,
                false,
                "",
            )
        };

        true_exits.extend(false_exits);
        true_exits
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_for(
        &mut self,
        target: &Expr,
        iter: &Expr,
        body: &[Stmt],
        orelse: &[Stmt],
        range: TextRange,
        is_async: bool,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let target_str = self.slice_range(target.range(), 40);
        let iter_str = self.slice_range(iter.range(), 50);
        let (reads_iter, _, calls_iter) = extract_expr_symbols(iter);
        let (_, writes_target, _) = extract_expr_symbols(target);
        let (ls, _, _, _) = self.range_lines(range);
        let (_, iter_le, _, _) = self.range_lines(iter.range());
        let kw = if is_async { "async for" } else { "for" };

        let mut extra = BTreeMap::new();
        extra.insert(
            "loop_type".into(),
            json!(if is_async { "async_for" } else { "for" }),
        );
        extra.insert("target".into(), json!(target_str));
        extra.insert("iterable".into(), json!(iter_str));

        let header_id = self.add_node(
            "py",
            "loop",
            format!("{kw} {target_str} in {iter_str}"),
            format!("{kw} {target_str} in {iter_str}:"),
            format!(
                "Iterates over {}, binding each element to `{target_str}` and executing the loop body until exhausted.",
                self.explain_expr(iter)
            ),
            Some(ls),
            Some(iter_le),
            None,
            None,
            group_id,
            reads_iter,
            writes_target,
            calls_iter,
            extra,
        );
        self.connect_exits(incoming, &header_id);

        self.loop_stack.push(LoopContext {
            header_id: header_id.clone(),
            break_exits: Vec::new(),
        });
        let body_exits = self.build_block(
            body,
            vec![(
                header_id.clone(),
                "next item".to_string(),
                "true_branch".to_string(),
            )],
            group_id,
            false,
            "",
        );
        let loop_ctx = self.loop_stack.pop().unwrap();

        for (src, lbl, _) in &body_exits {
            let edge_lbl = if lbl.is_empty() { "repeat" } else { lbl.as_str() };
            self.add_edge(src, &header_id, edge_lbl, "loop_back");
        }

        let mut normal_exit = vec![(header_id, "done".to_string(), "loop_exit".to_string())];
        if !orelse.is_empty() {
            normal_exit = self.build_block(orelse, normal_exit, group_id, false, "");
        }
        normal_exit.extend(loop_ctx.break_exits);
        normal_exit
    }

    fn handle_while(
        &mut self,
        stmt: &ast::StmtWhile,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let cond_str = self.slice_range(stmt.test.range(), 60);
        let cond_full = self.slice_range(stmt.test.range(), 120);
        let (reads, writes, calls) = extract_expr_symbols(&stmt.test);
        let (ls, _, _, _) = self.range_lines(stmt.range);
        let (_, test_le, _, _) = self.range_lines(stmt.test.range());

        let mut extra = BTreeMap::new();
        extra.insert("loop_type".into(), json!("while"));
        extra.insert("condition".into(), json!(cond_str));

        let header_id = self.add_node(
            "py",
            "loop",
            format!("while {cond_str}"),
            format!("while {cond_full}:"),
            format!(
                "Repeatedly checks {}. Runs the loop body while true and exits once the condition becomes false.",
                self.explain_expr(&stmt.test)
            ),
            Some(ls),
            Some(test_le),
            None,
            None,
            group_id,
            reads,
            writes,
            calls,
            extra,
        );
        self.connect_exits(incoming, &header_id);

        self.loop_stack.push(LoopContext {
            header_id: header_id.clone(),
            break_exits: Vec::new(),
        });
        let body_exits = self.build_block(
            &stmt.body,
            vec![(header_id.clone(), "True".to_string(), "true_branch".to_string())],
            group_id,
            false,
            "",
        );
        let loop_ctx = self.loop_stack.pop().unwrap();

        for (src, lbl, _) in &body_exits {
            let edge_lbl = if lbl.is_empty() { "repeat" } else { lbl.as_str() };
            self.add_edge(src, &header_id, edge_lbl, "loop_back");
        }

        let mut normal_exit = vec![(header_id, "False".to_string(), "loop_exit".to_string())];
        if !stmt.orelse.is_empty() {
            normal_exit = self.build_block(&stmt.orelse, normal_exit, group_id, false, "");
        }
        normal_exit.extend(loop_ctx.break_exits);
        normal_exit
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_try(
        &mut self,
        body: &[Stmt],
        handlers: &[ExceptHandler],
        orelse: &[Stmt],
        finalbody: &[Stmt],
        range: TextRange,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, _, _, _) = self.range_lines(range);
        let try_id = self.add_node(
            "py",
            "exception",
            "try".to_string(),
            "try:".to_string(),
            "Enters a protected `try` block to catch and handle runtime exceptions.".to_string(),
            Some(ls),
            Some(ls),
            None,
            None,
            group_id,
            vec![],
            vec![],
            vec![],
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &try_id);

        let body_exits = self.build_block(
            body,
            vec![(try_id.clone(), "try".to_string(), "normal".to_string())],
            group_id,
            false,
            "",
        );

        let normal_exits = if !orelse.is_empty() {
            let labeled: Vec<ExitEdge> = body_exits
                .into_iter()
                .map(|(s, _, k)| (s, "no error".to_string(), k))
                .collect();
            self.build_block(orelse, labeled, group_id, false, "")
        } else {
            body_exits
        };

        let mut handler_exits = Vec::new();
        for h in handlers {
            let ExceptHandler::ExceptHandler(eh) = h;
            let exc_type = eh
                .type_
                .as_ref()
                .map(|t| self.slice_range(t.range(), 50))
                .unwrap_or_else(|| "Exception".to_string());
            let alias = eh
                .name
                .as_ref()
                .map(|n| format!(" as {n}"))
                .unwrap_or_default();
            let (hls, _, _, _) = self.range_lines(eh.range);
            let writes = eh
                .name
                .as_ref()
                .map(|n| vec![n.to_string()])
                .unwrap_or_default();
            let expl = match &eh.name {
                Some(name) => format!(
                    "Catches `{exc_type}` exceptions raised inside the `try` block and binds the error to `{name}`."
                ),
                None => format!("Catches `{exc_type}` exceptions raised inside the `try` block."),
            };

            let h_id = self.add_node(
                "py",
                "exception",
                format!("except {exc_type}{alias}"),
                format!("except {exc_type}{alias}:"),
                expl,
                Some(hls),
                Some(hls),
                None,
                None,
                group_id,
                vec![],
                writes,
                vec![],
                BTreeMap::new(),
            );
            self.add_edge(&try_id, &h_id, &format!("on {exc_type}"), "exception");
            let he = self.build_block(
                &eh.body,
                vec![(h_id, String::new(), "normal".to_string())],
                group_id,
                false,
                "",
            );
            handler_exits.extend(he);
        }

        let mut all_exits = normal_exits;
        all_exits.extend(handler_exits);

        if !finalbody.is_empty() {
            let (fls, _, _, _) = self.range_lines(finalbody[0].range());
            let fin_id = self.add_node(
                "py",
                "exception",
                "finally".to_string(),
                "finally:".to_string(),
                "Always executes cleanup steps whether an exception occurred or not.".to_string(),
                Some(fls),
                Some(fls),
                None,
                None,
                group_id,
                vec![],
                vec![],
                vec![],
                BTreeMap::new(),
            );
            self.connect_exits(&all_exits, &fin_id);
            return self.build_block(
                finalbody,
                vec![(fin_id, String::new(), "normal".to_string())],
                group_id,
                false,
                "",
            );
        }
        all_exits
    }

    fn handle_with(
        &mut self,
        items: &[ast::WithItem],
        body: &[Stmt],
        range: TextRange,
        is_async: bool,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let mut items_desc = Vec::new();
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        let mut calls = Vec::new();

        for item in items {
            let ctx_str = self.slice_range(item.context_expr.range(), 50);
            let (r, _, c) = extract_expr_symbols(&item.context_expr);
            reads.extend(r);
            calls.extend(c);
            if let Some(vars) = &item.optional_vars {
                let var_str = self.slice_range(vars.range(), 30);
                let (_, w, _) = extract_expr_symbols(vars);
                writes.extend(w);
                items_desc.push(format!("{ctx_str} as {var_str}"));
            } else {
                items_desc.push(ctx_str);
            }
        }

        let joined = items_desc.join(", ");
        let kw = if is_async { "async with" } else { "with" };
        let (ls, _, _, _) = self.range_lines(range);
        let nid = self.add_node(
            "py",
            "io",
            format!("{kw} {joined}"),
            format!("{kw} {joined}:"),
            format!(
                "Enters context manager `{joined}`, ensuring automatic resource cleanup when the block exits."
            ),
            Some(ls),
            Some(ls),
            None,
            None,
            group_id,
            reads,
            writes,
            calls,
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        self.build_block(
            body,
            vec![(nid, "context".to_string(), "normal".to_string())],
            group_id,
            false,
            "",
        )
    }

    fn handle_match(
        &mut self,
        stmt: &ast::StmtMatch,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let subj = self.slice_range(stmt.subject.range(), 50);
        let (reads, _, calls) = extract_expr_symbols(&stmt.subject);
        let (ls, _, _, _) = self.range_lines(stmt.range);

        let match_id = self.add_node(
            "py",
            "match",
            format!("match {subj}"),
            format!("match {subj}:"),
            format!(
                "Matches `{subj}` against {} structural pattern case(s).",
                stmt.cases.len()
            ),
            Some(ls),
            Some(ls),
            None,
            None,
            group_id,
            reads,
            vec![],
            calls,
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &match_id);

        let mut all_exits = Vec::new();
        let mut has_wildcard = false;
        for case in &stmt.cases {
            let pat = self.slice_range(case.pattern.range(), 40);
            if matches!(&case.pattern, Pattern::MatchAs(ma) if ma.pattern.is_none() && case.guard.is_none())
            {
                has_wildcard = true;
            }
            let guard = case
                .guard
                .as_ref()
                .map(|g| format!(" if {}", self.slice_range(g.range(), 30)))
                .unwrap_or_default();
            let case_label = format!("case {pat}{guard}");
            let ce = self.build_block(
                &case.body,
                vec![(match_id.clone(), case_label, "true_branch".to_string())],
                group_id,
                false,
                "",
            );
            all_exits.extend(ce);
        }

        if !has_wildcard {
            all_exits.push((
                match_id,
                "no match".to_string(),
                "false_branch".to_string(),
            ));
        }
        all_exits
    }

    fn handle_return(
        &mut self,
        stmt: &ast::StmtReturn,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, le, _, _) = self.range_lines(stmt.range);
        let (val_str, reads, calls, expl) = match &stmt.value {
            Some(v) => {
                let (r, _, c) = extract_expr_symbols(v);
                (
                    self.slice_range(v.range(), 60),
                    r,
                    c,
                    format!(
                        "Returns {} to the caller and exits the current function.",
                        self.explain_expr(v)
                    ),
                )
            }
            None => (
                String::new(),
                vec![],
                vec![],
                "Exits the current function returning `None`.".to_string(),
            ),
        };
        let label = if val_str.is_empty() {
            "return".to_string()
        } else {
            format!("return {val_str}")
        };
        let nid = self.add_node(
            "py",
            "return",
            label,
            self.raw_slice_lines(ls, le),
            expl,
            Some(ls),
            Some(le),
            None,
            None,
            group_id,
            reads,
            vec![],
            calls,
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        if let Some(ret_target) = self.return_targets.last().cloned() {
            self.add_edge(&nid, &ret_target, "return", "normal");
        }
        vec![]
    }

    fn handle_raise(
        &mut self,
        stmt: &ast::StmtRaise,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, le, _, _) = self.range_lines(stmt.range);
        let (exc_str, reads, calls) = match &stmt.exc {
            Some(e) => {
                let (r, _, c) = extract_expr_symbols(e);
                (self.slice_range(e.range(), 60), r, c)
            }
            None => ("current exception".to_string(), vec![], vec![]),
        };
        let nid = self.add_node(
            "py",
            "exception",
            format!("raise {exc_str}"),
            self.raw_slice_lines(ls, le),
            format!("Raises `{exc_str}`, immediately aborting normal control flow."),
            Some(ls),
            Some(le),
            None,
            None,
            group_id,
            reads,
            vec![],
            calls,
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        vec![]
    }

    fn handle_break(
        &mut self,
        range: TextRange,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, _, _, _) = self.range_lines(range);
        let nid = self.add_node(
            "py",
            "process",
            "break".to_string(),
            "break".to_string(),
            "Immediately exits the innermost enclosing loop.".to_string(),
            Some(ls),
            Some(ls),
            None,
            None,
            group_id,
            vec![],
            vec![],
            vec![],
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        if let Some(loop_ctx) = self.loop_stack.last_mut() {
            loop_ctx
                .break_exits
                .push((nid, "break".to_string(), "loop_exit".to_string()));
        }
        vec![]
    }

    fn handle_continue(
        &mut self,
        range: TextRange,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, _, _, _) = self.range_lines(range);
        let nid = self.add_node(
            "py",
            "process",
            "continue".to_string(),
            "continue".to_string(),
            "Skips the rest of the current iteration and jumps back to the loop header.".to_string(),
            Some(ls),
            Some(ls),
            None,
            None,
            group_id,
            vec![],
            vec![],
            vec![],
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        if let Some(header_id) = self.loop_stack.last().map(|l| l.header_id.clone()) {
            self.add_edge(&nid, &header_id, "continue", "loop_back");
        }
        vec![]
    }

    fn handle_simple_stmt(
        &mut self,
        stmt: &Stmt,
        incoming: &[ExitEdge],
        group_id: Option<&str>,
    ) -> Vec<ExitEdge> {
        let (ls, le, cs, ce) = self.range_lines(stmt.range());
        let code = self.raw_slice_lines(ls, le);
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        let mut calls = Vec::new();
        let mut kind = "process";
        let mut label = self.slice_range(stmt.range(), 55);
        let mut explanation = format!("Executes `{}`.", self.slice_range(stmt.range(), 100));

        match stmt {
            Stmt::Assign(a) => {
                let mut t_strs = Vec::new();
                for t in &a.targets {
                    t_strs.push(self.slice_range(t.range(), 35));
                    let (r, w, c) = extract_expr_symbols(t);
                    reads.extend(r);
                    writes.extend(w);
                    calls.extend(c);
                }
                let (r, _, c) = extract_expr_symbols(&a.value);
                reads.extend(r);
                calls.extend(c);
                let targets = t_strs.join(", ");
                label = format!("{targets} = {}", self.slice_range(a.value.range(), 40));
                explanation = format!("Assigns {} to `{targets}`.", self.explain_expr(&a.value));
            }
            Stmt::AnnAssign(a) => {
                let (_, w, _) = extract_expr_symbols(&a.target);
                writes.extend(w);
                let target = self.slice_range(a.target.range(), 35);
                let ann = self.slice_range(a.annotation.range(), 30);
                if let Some(v) = &a.value {
                    let (r, _, c) = extract_expr_symbols(v);
                    reads.extend(r);
                    calls.extend(c);
                    label = format!("{target}: {ann} = {}", self.slice_range(v.range(), 35));
                    explanation = format!(
                        "Declares `{target}` (type `{ann}`) and initializes it to {}.",
                        self.explain_expr(v)
                    );
                } else {
                    label = format!("{target}: {ann}");
                    explanation = format!("Annotates variable `{target}` with type `{ann}`.");
                }
            }
            Stmt::AugAssign(a) => {
                let (_, w, _) = extract_expr_symbols(&a.target);
                let (r, _, c) = extract_expr_symbols(&a.value);
                writes.extend(w.clone());
                reads.extend(w);
                reads.extend(r);
                calls.extend(c);
                let target = self.slice_range(a.target.range(), 35);
                let op_desc = aug_op_desc(a.op);
                explanation = format!(
                    "In-place {op_desc} `{target}` using {}.",
                    self.explain_expr(&a.value)
                );
            }
            Stmt::Assert(a) => {
                let (r, w, c) = extract_expr_symbols(&a.test);
                reads.extend(r);
                writes.extend(w);
                calls.extend(c);
                kind = "decision";
                label = format!("assert {}", self.slice_range(a.test.range(), 55));
                explanation = format!(
                    "Verifies {}; raises `AssertionError` if false.",
                    self.explain_expr(&a.test)
                );
            }
            Stmt::Delete(d) => {
                let mut t_strs = Vec::new();
                for t in &d.targets {
                    t_strs.push(self.slice_range(t.range(), 30));
                    let (r, w, c) = extract_expr_symbols(t);
                    reads.extend(r);
                    writes.extend(w);
                    calls.extend(c);
                }
                let joined = t_strs.join(", ");
                label = format!("del {joined}");
                explanation = format!("Deletes `{joined}` from scope or container.");
            }
            Stmt::Pass(_) => {
                label = "pass".to_string();
                explanation = "No-op placeholder statement.".to_string();
            }
            Stmt::Expr(e) => {
                let (r, w, c) = extract_expr_symbols(&e.value);
                reads.extend(r);
                writes.extend(w);
                calls.extend(c);
                match e.value.as_ref() {
                    Expr::Yield(y) => {
                        kind = "return";
                        if let Some(v) = &y.value {
                            label = format!("yield {}", self.slice_range(v.range(), 45));
                            explanation = format!(
                                "Yields {} from the generator and pauses execution.",
                                self.explain_expr(v)
                            );
                        } else {
                            label = "yield".to_string();
                            explanation =
                                "Yields `None` from the generator and pauses execution.".to_string();
                        }
                    }
                    Expr::Call(call) => {
                        let cname = call_target_name(&call.func);
                        let short = cname.rsplit('.').next().unwrap_or("");
                        if IO_CALL_NAMES.contains(&short) {
                            kind = "io";
                        }
                        label = self.slice_range(call.range, 55);
                        explanation = format!("Calls {}.", self.explain_expr(&e.value));
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        let nid = self.add_node(
            "py",
            kind,
            label,
            code,
            explanation,
            Some(ls),
            Some(le),
            Some(cs),
            Some(ce),
            group_id,
            reads,
            writes,
            calls,
            BTreeMap::new(),
        );
        self.connect_exits(incoming, &nid);
        vec![(nid, String::new(), "normal".to_string())]
    }
}

/// Parse Python source code deterministically into a `DiagramGraph`.
pub fn analyze_python(source_code: &str) -> DiagramGraph {
    match parse(source_code, Mode::Module, "<snippet>") {
        Ok(Mod::Module(module)) => PythonCfgBuilder::new(source_code).build(&module.body),
        Ok(_) => DiagramGraph::empty(
            "python",
            None,
            source_code,
            "Empty Python Module",
            "No executable statements found in this Python snippet.",
        ),
        Err(err) => {
            let offset = usize::from(err.offset);
            let (line, col) = offset_to_line_col(source_code, offset);
            let msg = format!("Python syntax error: {}", err.error);
            let snippet = source_code
                .lines()
                .nth(line.saturating_sub(1))
                .map(|l| l.trim().to_string())
                .unwrap_or_else(|| compact_trunc(source_code, 120));

            let err_node = DiagramNode {
                id: "py_err_1".to_string(),
                kind: "exception".to_string(),
                label: format!("Syntax Error (line {line})"),
                code: snippet,
                explanation: format!(
                    "Could not parse Python snippet: {} at line {line}, column {col}.",
                    err.error
                ),
                line_start: Some(line),
                line_end: Some(line),
                col_start: Some(col),
                col_end: None,
                group_id: None,
                order_index: 1,
                details: BTreeMap::new(),
            };
            let wt = WalkthroughStep {
                step: 1,
                node_id: err_node.id.clone(),
                title: err_node.label.clone(),
                explanation: err_node.explanation.clone(),
                line_start: Some(line),
                line_end: Some(line),
            };
            let mut stats = BTreeMap::new();
            stats.insert("nodes".into(), json!(1));
            stats.insert("edges".into(), json!(0));
            stats.insert("groups".into(), json!(0));
            stats.insert("errors".into(), json!(1));

            DiagramGraph {
                language: "python".to_string(),
                dialect: None,
                source_code: source_code.to_string(),
                title: "Python Syntax Error".to_string(),
                summary: msg.clone(),
                nodes: vec![err_node],
                edges: Vec::new(),
                groups: Vec::new(),
                walkthrough: vec![wt],
                symbols: BTreeMap::new(),
                diagnostics: vec![Diagnostic {
                    severity: "error".to_string(),
                    message: msg,
                    line: Some(line),
                    col: Some(col),
                }],
                stats,
                mermaid: None,
            }
        }
    }
}
