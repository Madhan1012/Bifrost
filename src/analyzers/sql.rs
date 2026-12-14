//! Deterministic SQL logical execution pipeline analyzer powered by `sqlparser`.

use serde_json::{json, Value};
use sqlparser::ast::{
    BinaryOperator, CreateTable, CreateView, Delete, Expr, FromTable, FunctionArg,
    FunctionArgExpr, FunctionArguments, GroupByExpr, InTarget, Insert, JoinConstraint,
    JoinOperator, LimitClause, ObjectName, OrderByKind, Query, Select, SelectItem, SetExpr,
    SetQuantifier, Statement, TableFactor, TableObject, Update,
};
use sqlparser::dialect::{
    AnsiDialect, BigQueryDialect, Dialect, DuckDbDialect, GenericDialect, MsSqlDialect,
    MySqlDialect, PostgreSqlDialect, SQLiteDialect, SnowflakeDialect,
};
use sqlparser::parser::Parser;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ir::{
    compact_trunc, DiagramEdge, DiagramGraph, DiagramGroup, DiagramNode, Diagnostic,
    WalkthroughStep,
};

const AGGREGATE_FN_NAMES: &[&str] = &[
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "ARRAY_AGG",
    "STRING_AGG",
    "GROUP_CONCAT",
    "JSON_AGG",
    "STDDEV",
    "VARIANCE",
    "MEDIAN",
    "BOOL_AND",
    "BOOL_OR",
    "EVERY",
    "ANY_VALUE",
];

fn select_dialect(name: Option<&str>) -> (Box<dyn Dialect>, String) {
    let key = name.unwrap_or("").trim().to_ascii_lowercase();
    match key.as_str() {
        "postgres" | "postgresql" => (Box::new(PostgreSqlDialect {}), "postgres".to_string()),
        "mysql" => (Box::new(MySqlDialect {}), "mysql".to_string()),
        "sqlite" => (Box::new(SQLiteDialect {}), "sqlite".to_string()),
        "bigquery" => (Box::new(BigQueryDialect {}), "bigquery".to_string()),
        "snowflake" => (Box::new(SnowflakeDialect {}), "snowflake".to_string()),
        "duckdb" => (Box::new(DuckDbDialect {}), "duckdb".to_string()),
        "tsql" | "mssql" => (Box::new(MsSqlDialect {}), "tsql".to_string()),
        "ansi" => (Box::new(AnsiDialect {}), "ansi".to_string()),
        _ => (Box::new(GenericDialect {}), "ansi".to_string()),
    }
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Case-insensitive whole-word / multi-word phrase search returning the 1-based line number.
fn find_line_for_phrase(lines: &[&str], phrase: &str, start_after: usize) -> Option<usize> {
    let tokens: Vec<String> = phrase
        .split_whitespace()
        .map(|t| t.to_ascii_uppercase())
        .collect();
    if tokens.is_empty() {
        return None;
    }

    let matches_line = |line: &str| -> bool {
        let upper = line.to_ascii_uppercase();
        if tokens.len() == 1 {
            let needle = &tokens[0];
            let bytes = upper.as_bytes();
            let nb = needle.as_bytes();
            if nb.is_empty() || nb.len() > bytes.len() {
                return false;
            }
            for i in 0..=(bytes.len() - nb.len()) {
                if &bytes[i..i + nb.len()] == nb {
                    let left_ok = i == 0 || !is_word_char(bytes[i - 1]);
                    let right_ok =
                        i + nb.len() == bytes.len() || !is_word_char(bytes[i + nb.len()]);
                    if left_ok && right_ok {
                        return true;
                    }
                }
            }
            false
        } else {
            let line_words: Vec<&str> = upper
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|w| !w.is_empty())
                .collect();
            line_words.windows(tokens.len()).any(|win| {
                win.iter()
                    .zip(tokens.iter())
                    .all(|(a, b)| *a == b.as_str())
            })
        }
    };

    let start_idx = start_after.saturating_sub(1).min(lines.len());
    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        if matches_line(line) {
            return Some(idx + 1);
        }
    }
    for (idx, line) in lines.iter().enumerate() {
        if matches_line(line) {
            return Some(idx + 1);
        }
    }
    None
}

fn find_line_for_over(lines: &[&str]) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate() {
        let up = line.to_ascii_uppercase();
        if up.contains("OVER (") || up.contains("OVER(") {
            return Some(idx + 1);
        }
    }
    find_line_for_phrase(lines, "OVER", 1)
}

fn object_short_name(name: &ObjectName) -> String {
    name.0
        .last()
        .map(|part| part.to_string().trim_matches('"').trim_matches('`').to_string())
        .unwrap_or_else(|| name.to_string())
}

fn collect_columns_in_expr(expr: &Expr, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    match expr {
        Expr::Identifier(id) => {
            let name = id.value.clone();
            if seen.insert(name.clone()) {
                out.push(name);
            }
        }
        Expr::CompoundIdentifier(ids) => {
            let name = ids
                .iter()
                .map(|i| i.value.as_str())
                .collect::<Vec<_>>()
                .join(".");
            if seen.insert(name.clone()) {
                out.push(name);
            }
        }
        Expr::BinaryOp { left, right, .. } => {
            collect_columns_in_expr(left, out, seen);
            collect_columns_in_expr(right, out, seen);
        }
        Expr::UnaryOp { expr, .. }
        | Expr::Nested(expr)
        | Expr::IsNull(expr)
        | Expr::IsNotNull(expr)
        | Expr::IsTrue(expr)
        | Expr::IsFalse(expr)
        | Expr::Cast { expr, .. } => collect_columns_in_expr(expr, out, seen),
        Expr::Between {
            expr, low, high, ..
        } => {
            collect_columns_in_expr(expr, out, seen);
            collect_columns_in_expr(low, out, seen);
            collect_columns_in_expr(high, out, seen);
        }
        Expr::In { expr, target, .. } => {
            collect_columns_in_expr(expr, out, seen);
            match target {
                InTarget::List(list) => {
                    for item in list {
                        collect_columns_in_expr(item, out, seen);
                    }
                }
                InTarget::Unnest(arr) => collect_columns_in_expr(arr, out, seen),
                InTarget::Subquery(_) | InTarget::Table { .. } => {}
            }
        }
        Expr::Like { expr, pattern, .. } | Expr::ILike { expr, pattern, .. } => {
            collect_columns_in_expr(expr, out, seen);
            collect_columns_in_expr(pattern, out, seen);
        }
        Expr::Function(f) => {
            if let FunctionArguments::List(list) = &f.args {
                for arg in &list.args {
                    if let FunctionArg::Unnamed(FunctionArgExpr::Expr(e))
                    | FunctionArg::Named {
                        arg: FunctionArgExpr::Expr(e),
                        ..
                    } = arg
                    {
                        collect_columns_in_expr(e, out, seen);
                    }
                }
            }
        }
        Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } => {
            if let Some(op) = operand {
                collect_columns_in_expr(op, out, seen);
            }
            for cw in conditions {
                collect_columns_in_expr(&cw.condition, out, seen);
                collect_columns_in_expr(&cw.result, out, seen);
            }
            if let Some(el) = else_result {
                collect_columns_in_expr(el, out, seen);
            }
        }
        _ => {}
    }
}

fn collect_aggs_and_windows(expr: &Expr, aggs: &mut Vec<String>, windows: &mut Vec<String>) {
    match expr {
        Expr::Function(f) => {
            if f.over.is_some() {
                windows.push(compact_trunc(&f.to_string(), 65));
                return;
            }
            let fn_name = object_short_name(&f.name).to_ascii_uppercase();
            if AGGREGATE_FN_NAMES.contains(&fn_name.as_str()) {
                aggs.push(compact_trunc(&f.to_string(), 50));
            }
            if let FunctionArguments::List(list) = &f.args {
                for arg in &list.args {
                    if let FunctionArg::Unnamed(FunctionArgExpr::Expr(e))
                    | FunctionArg::Named {
                        arg: FunctionArgExpr::Expr(e),
                        ..
                    } = arg
                    {
                        collect_aggs_and_windows(e, aggs, windows);
                    }
                }
            }
        }
        Expr::BinaryOp { left, right, .. } => {
            collect_aggs_and_windows(left, aggs, windows);
            collect_aggs_and_windows(right, aggs, windows);
        }
        Expr::UnaryOp { expr, .. }
        | Expr::Nested(expr)
        | Expr::Cast { expr, .. } => collect_aggs_and_windows(expr, aggs, windows),
        Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } => {
            if let Some(op) = operand {
                collect_aggs_and_windows(op, aggs, windows);
            }
            for cw in conditions {
                collect_aggs_and_windows(&cw.condition, aggs, windows);
                collect_aggs_and_windows(&cw.result, aggs, windows);
            }
            if let Some(el) = else_result {
                collect_aggs_and_windows(el, aggs, windows);
            }
        }
        _ => {}
    }
}

fn split_and_predicates(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => {
            split_and_predicates(left, out);
            split_and_predicates(right, out);
        }
        Expr::Nested(inner) => split_and_predicates(inner, out),
        _ => out.push(compact_trunc(&expr.to_string(), 80)),
    }
}

fn explain_predicate(pred: &Expr) -> String {
    let mut clauses = Vec::new();
    split_and_predicates(pred, &mut clauses);
    if clauses.len() <= 1 {
        let single = clauses
            .into_iter()
            .next()
            .unwrap_or_else(|| compact_trunc(&pred.to_string(), 80));
        return format!("Keeps only rows where `{single}`.");
    }
    let preview: Vec<String> = clauses.iter().take(4).map(|c| format!("`{c}`")).collect();
    let mut joined = preview.join("; and ");
    if clauses.len() > 4 {
        joined.push_str(&format!(" (and {} more condition(s))", clauses.len() - 4));
    }
    format!("Keeps rows satisfying all {} conditions: {joined}.", clauses.len())
}

fn join_type_and_constraint(op: &JoinOperator) -> (&'static str, Option<&JoinConstraint>) {
    match op {
        JoinOperator::Join(c) => ("JOIN", Some(c)),
        JoinOperator::Inner(c) => ("INNER JOIN", Some(c)),
        JoinOperator::Left(c) => ("LEFT JOIN", Some(c)),
        JoinOperator::LeftOuter(c) => ("LEFT OUTER JOIN", Some(c)),
        JoinOperator::Right(c) => ("RIGHT JOIN", Some(c)),
        JoinOperator::RightOuter(c) => ("RIGHT OUTER JOIN", Some(c)),
        JoinOperator::FullOuter(c) => ("FULL OUTER JOIN", Some(c)),
        JoinOperator::CrossJoin(c) => ("CROSS JOIN", Some(c)),
        JoinOperator::Semi(c) => ("SEMI JOIN", Some(c)),
        JoinOperator::LeftSemi(c) => ("LEFT SEMI JOIN", Some(c)),
        JoinOperator::RightSemi(c) => ("RIGHT SEMI JOIN", Some(c)),
        JoinOperator::Anti(c) => ("ANTI JOIN", Some(c)),
        JoinOperator::LeftAnti(c) => ("LEFT ANTI JOIN", Some(c)),
        JoinOperator::RightAnti(c) => ("RIGHT ANTI JOIN", Some(c)),
        JoinOperator::CrossApply => ("CROSS APPLY", None),
        JoinOperator::OuterApply => ("OUTER APPLY", None),
        JoinOperator::AsOf { constraint, .. } => ("ASOF JOIN", Some(constraint)),
        JoinOperator::StraightJoin(c) => ("STRAIGHT JOIN", Some(c)),
        JoinOperator::ArrayJoin => ("ARRAY JOIN", None),
        JoinOperator::LeftArrayJoin => ("LEFT ARRAY JOIN", None),
        JoinOperator::InnerArrayJoin => ("INNER ARRAY JOIN", None),
    }
}

struct SqlPipelineBuilder<'a> {
    source: &'a str,
    dialect_name: String,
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
}

impl<'a> SqlPipelineBuilder<'a> {
    fn new(source: &'a str, dialect_name: String) -> Self {
        Self {
            source,
            dialect_name,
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

    fn register_symbols(&mut self, node_id: &str, names: &[String]) {
        for raw in names {
            let clean = raw.trim();
            if clean.is_empty() {
                continue;
            }
            let bucket = self.symbols.entry(clean.to_string()).or_default();
            if !bucket.iter().any(|id| id == node_id) {
                bucket.push(node_id.to_string());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_node(
        &mut self,
        kind: &str,
        label: String,
        code: String,
        explanation: String,
        line: Option<usize>,
        group_id: Option<&str>,
        details: BTreeMap<String, Value>,
        symbols: &[String],
    ) -> String {
        self.order_counter += 1;
        let id = self.next_node_id("sql");
        self.nodes.push(DiagramNode {
            id: id.clone(),
            kind: kind.to_string(),
            label,
            code,
            explanation,
            line_start: line,
            line_end: line,
            col_start: None,
            col_end: None,
            group_id: group_id.map(str::to_string),
            order_index: self.order_counter,
            details,
        });
        self.register_symbols(&id, symbols);
        id
    }

    fn add_edge(&mut self, source: &str, target: &str, label: &str, kind: &str) {
        if source == target {
            return;
        }
        if self
            .edges
            .iter()
            .any(|e| e.source == source && e.target == target && e.label == label)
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

    fn add_group(
        &mut self,
        label: String,
        kind: &str,
        explanation: String,
        parent_id: Option<&str>,
        line: Option<usize>,
    ) -> String {
        let id = self.next_group_id(kind);
        self.groups.push(DiagramGroup {
            id: id.clone(),
            label,
            kind: kind.to_string(),
            explanation,
            parent_id: parent_id.map(str::to_string),
            line_start: line,
            line_end: line,
        });
        id
    }

    fn build(mut self, statements: &[Statement]) -> DiagramGraph {
        if statements.is_empty() {
            let mut g = DiagramGraph::empty(
                "sql",
                Some(self.dialect_name.clone()),
                self.source,
                "Empty SQL Script",
                "No executable SQL statements found in this snippet.",
            );
            g.stats.insert("nodes".into(), json!(0));
            g.stats.insert("edges".into(), json!(0));
            g.stats.insert("groups".into(), json!(0));
            g.stats.insert("statements".into(), json!(0));
            return g;
        }

        let multi = statements.len() > 1;
        for (idx, stmt) in statements.iter().enumerate() {
            let stmt_grp = if multi {
                let kind_name = Self::stmt_kind_name(stmt);
                Some(self.add_group(
                    format!("Statement {}: {kind_name}", idx + 1),
                    "statement",
                    format!("SQL statement #{} in the script.", idx + 1),
                    None,
                    None,
                ))
            } else {
                None
            };
            let cte_outputs = HashMap::new();
            self.build_statement(stmt, stmt_grp.as_deref(), &cte_outputs);
        }

        let walkthrough: Vec<WalkthroughStep> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| WalkthroughStep {
                step: i + 1,
                node_id: n.id.clone(),
                title: n.label.clone(),
                explanation: n.explanation.clone(),
                line_start: n.line_start,
                line_end: n.line_end,
            })
            .collect();

        let cte_count = self.groups.iter().filter(|g| g.kind == "cte").count();
        let join_count = self.nodes.iter().filter(|n| n.kind == "join").count();
        let filter_count = self.nodes.iter().filter(|n| n.kind == "filter").count();
        let source_count = self.nodes.iter().filter(|n| n.kind == "source").count();

        let title = Self::derive_title(statements);
        let summary = self.derive_summary(
            statements.len(),
            source_count,
            join_count,
            filter_count,
            cte_count,
        );

        let mut stats = BTreeMap::new();
        stats.insert("nodes".into(), json!(self.nodes.len()));
        stats.insert("edges".into(), json!(self.edges.len()));
        stats.insert("groups".into(), json!(self.groups.len()));
        stats.insert("statements".into(), json!(statements.len()));
        stats.insert("tables".into(), json!(source_count));
        stats.insert("joins".into(), json!(join_count));
        stats.insert("filters".into(), json!(filter_count));
        stats.insert("ctes".into(), json!(cte_count));
        stats.insert("lines".into(), json!(self.lines.len()));

        DiagramGraph {
            language: "sql".to_string(),
            dialect: Some(self.dialect_name),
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

    fn stmt_kind_name(stmt: &Statement) -> &'static str {
        match stmt {
            Statement::Query(q) => match q.body.as_ref() {
                SetExpr::SetOperation { .. } => "UNION",
                _ => "SELECT",
            },
            Statement::Insert(_) => "INSERT",
            Statement::Update(_) => "UPDATE",
            Statement::Delete(_) => "DELETE",
            Statement::CreateView(_) => "CREATE VIEW",
            Statement::CreateTable(_) => "CREATE TABLE",
            Statement::AlterTable(_) => "ALTER TABLE",
            Statement::Drop { .. } => "DROP",
            _ => "SQL",
        }
    }

    fn derive_title(stmts: &[Statement]) -> String {
        if stmts.len() > 1 {
            return format!("SQL Script ({} Statements)", stmts.len());
        }
        match &stmts[0] {
            Statement::Query(q) => match q.body.as_ref() {
                SetExpr::SetOperation { .. } => "SQL Set Operation Pipeline".to_string(),
                _ => "SQL SELECT Query Execution Pipeline".to_string(),
            },
            Statement::Insert(ins) => {
                format!("SQL INSERT into {}", compact_trunc(&ins.table.to_string(), 40))
            }
            Statement::Update(upd) => {
                format!("SQL UPDATE on {}", compact_trunc(&upd.table.to_string(), 40))
            }
            Statement::Delete(del) => {
                let target = match &del.from {
                    FromTable::WithFromKeyword(t) | FromTable::WithoutKeyword(t) => t
                        .first()
                        .map(|x| compact_trunc(&x.to_string(), 40))
                        .unwrap_or_else(|| "table".to_string()),
                };
                format!("SQL DELETE from {target}")
            }
            Statement::CreateView(cv) => {
                format!("SQL CREATE VIEW {}", compact_trunc(&cv.name.to_string(), 40))
            }
            Statement::CreateTable(ct) => {
                format!(
                    "SQL CREATE TABLE {}",
                    compact_trunc(&ct.name.to_string(), 40)
                )
            }
            other => format!("SQL {} Pipeline", Self::stmt_kind_name(other)),
        }
    }

    fn derive_summary(
        &self,
        stmt_count: usize,
        sources: usize,
        joins: usize,
        filters: usize,
        ctes: usize,
    ) -> String {
        let mut parts = vec![format!(
            "Decomposed {stmt_count} SQL statement{} into {} logical execution stages",
            if stmt_count != 1 { "s" } else { "" },
            self.nodes.len()
        )];
        let mut highlights = Vec::new();
        if ctes > 0 {
            highlights.push(format!("{ctes} CTE{}", if ctes != 1 { "s" } else { "" }));
        }
        if sources > 0 {
            highlights.push(format!(
                "{sources} table source{}",
                if sources != 1 { "s" } else { "" }
            ));
        }
        if joins > 0 {
            highlights.push(format!("{joins} join{}", if joins != 1 { "s" } else { "" }));
        }
        if filters > 0 {
            highlights.push(format!(
                "{filters} filter{}",
                if filters != 1 { "s" } else { "" }
            ));
        }
        if !highlights.is_empty() {
            parts.push(format!("({})", highlights.join(", ")));
        }
        format!(
            "{} ordered by SQL's true logical execution sequence.",
            parts.join(" ")
        )
    }

    fn build_statement(
        &mut self,
        stmt: &Statement,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> Option<String> {
        match stmt {
            Statement::Query(q) => self.build_query(q, group_id, cte_outputs),
            Statement::Insert(ins) => Some(self.build_insert(ins, group_id, cte_outputs)),
            Statement::Update(upd) => Some(self.build_update(upd, group_id, cte_outputs)),
            Statement::Delete(del) => Some(self.build_delete(del, group_id, cte_outputs)),
            Statement::CreateView(cv) => Some(self.build_create_view(cv, group_id, cte_outputs)),
            Statement::CreateTable(ct) => Some(self.build_create_table(ct, group_id, cte_outputs)),
            other => {
                let code = compact_trunc(&other.to_string(), 140);
                let kind_name = Self::stmt_kind_name(other);
                let id = self.add_node(
                    "dml",
                    format!("{kind_name}: {}", compact_trunc(&code, 42)),
                    code.clone(),
                    format!("Executes SQL `{kind_name}` statement: `{code}`."),
                    Some(1),
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                Some(id)
            }
        }
    }

    fn build_query(
        &mut self,
        query: &Query,
        group_id: Option<&str>,
        parent_ctes: &HashMap<String, String>,
    ) -> Option<String> {
        let mut local_ctes = parent_ctes.clone();
        if let Some(with) = &query.with {
            for cte in &with.cte_tables {
                let cte_name = cte.alias.name.value.clone();
                let line = find_line_for_phrase(&self.lines, &format!("{cte_name} AS"), 1);
                let cte_grp = self.add_group(
                    format!("CTE: {cte_name}"),
                    "cte",
                    format!(
                        "Common Table Expression `{cte_name}` computes an intermediate result set reusable by later stages."
                    ),
                    group_id,
                    line,
                );
                if let Some(tail) = self.build_query(&cte.query, Some(&cte_grp), &local_ctes) {
                    local_ctes.insert(cte_name.to_ascii_lowercase(), tail.clone());
                    self.register_symbols(&tail, &[cte_name]);
                }
            }
        }

        let mut tail = self.build_set_expr(&query.body, group_id, &local_ctes)?;
        tail = self.append_order_and_limit(query, tail, group_id);
        Some(tail)
    }

    fn build_set_expr(
        &mut self,
        expr: &SetExpr,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> Option<String> {
        match expr {
            SetExpr::Select(sel) => Some(self.build_select(sel, group_id, cte_outputs)),
            SetExpr::Query(sub) => self.build_query(sub, group_id, cte_outputs),
            SetExpr::SetOperation {
                op,
                set_quantifier,
                left,
                right,
            } => {
                let left_tail = self.build_set_expr(left, group_id, cte_outputs);
                let right_tail = self.build_set_expr(right, group_id, cte_outputs);

                let op_name = match set_quantifier {
                    SetQuantifier::All | SetQuantifier::AllByName => format!("{op} ALL"),
                    _ => op.to_string(),
                };
                let line = find_line_for_phrase(&self.lines, &op.to_string(), 1);
                let expl = match op_name.as_str() {
                    "UNION ALL" => {
                        "Combines all rows from both query branches, keeping duplicates."
                            .to_string()
                    }
                    "UNION" => {
                        "Combines rows from both query branches and removes duplicate rows."
                            .to_string()
                    }
                    "INTERSECT" => {
                        "Keeps only rows that appear in both query branches.".to_string()
                    }
                    "EXCEPT" | "MINUS" => {
                        "Returns rows from the left branch that do not appear in the right branch."
                            .to_string()
                    }
                    other => format!("Combines two result sets using `{other}`."),
                };

                let set_id = self.add_node(
                    "set_op",
                    op_name.clone(),
                    op_name,
                    expl,
                    line,
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                if let Some(lt) = left_tail {
                    self.add_edge(&lt, &set_id, "left rows", "data_flow");
                }
                if let Some(rt) = right_tail {
                    self.add_edge(&rt, &set_id, "right rows", "data_flow");
                }
                Some(set_id)
            }
            SetExpr::Values(v) => {
                let code = compact_trunc(&v.to_string(), 120);
                let line = find_line_for_phrase(&self.lines, "VALUES", 1);
                let id = self.add_node(
                    "source",
                    format!("VALUES ({} row(s))", v.rows.len()),
                    code,
                    format!(
                        "Provides {} literal row(s) of inline values.",
                        v.rows.len()
                    ),
                    line,
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                Some(id)
            }
            _ => None,
        }
    }

    fn build_table_factor(
        &mut self,
        factor: &TableFactor,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> (String, String) {
        match factor {
            TableFactor::Derived {
                subquery, alias, ..
            } => {
                let alias_name = alias
                    .as_ref()
                    .map(|a| a.name.value.clone())
                    .unwrap_or_else(|| "subquery".to_string());
                let sub_grp = self.add_group(
                    format!("Subquery: {alias_name}"),
                    "subquery",
                    format!("Derived table subquery aliased as `{alias_name}`."),
                    group_id,
                    None,
                );
                if let Some(tail) = self.build_query(subquery, Some(&sub_grp), cte_outputs) {
                    return (tail, alias_name);
                }
                let fallback = self.add_node(
                    "source",
                    format!("Subquery: {alias_name}"),
                    compact_trunc(&factor.to_string(), 60),
                    format!("Produces rows from derived subquery `{alias_name}`."),
                    None,
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                (fallback, alias_name)
            }
            TableFactor::Table { name, alias, .. } => {
                let table_name = object_short_name(name);
                let alias_str = alias.as_ref().map(|a| a.name.value.clone());
                let display = match &alias_str {
                    Some(a) if a != &table_name => format!("{table_name} ({a})"),
                    _ => table_name.clone(),
                };

                if let Some(cte_tail) = cte_outputs.get(&table_name.to_ascii_lowercase()) {
                    let mut syms = vec![table_name];
                    if let Some(a) = alias_str {
                        syms.push(a);
                    }
                    self.register_symbols(cte_tail, &syms);
                    return (cte_tail.clone(), display);
                }

                let line = find_line_for_phrase(&self.lines, &table_name, 1);
                let expl = match &alias_str {
                    Some(a) if a != &table_name => {
                        format!("Reads rows from table `{table_name}` aliased as `{a}`.")
                    }
                    _ => format!("Reads rows from table `{table_name}`."),
                };
                let mut details = BTreeMap::new();
                details.insert("tables".into(), json!([table_name]));
                details.insert(
                    "alias".into(),
                    json!(alias_str.as_deref().unwrap_or(&table_name)),
                );
                let mut syms = vec![table_name];
                if let Some(a) = alias_str {
                    syms.push(a);
                }
                let id = self.add_node(
                    "source",
                    format!("FROM {display}"),
                    compact_trunc(&factor.to_string(), 60),
                    expl,
                    line,
                    group_id,
                    details,
                    &syms,
                );
                (id, display)
            }
            other => {
                let code = compact_trunc(&other.to_string(), 60);
                let id = self.add_node(
                    "source",
                    format!("Source: {}", compact_trunc(&code, 38)),
                    code.clone(),
                    format!("Produces input rows from `{code}`."),
                    None,
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                (id, code)
            }
        }
    }

    fn edge_kind_from(&self, src: &str, cte_outputs: &HashMap<String, String>) -> &'static str {
        if cte_outputs.values().any(|v| v == src) {
            "cte_ref"
        } else {
            "data_flow"
        }
    }

    fn build_select(
        &mut self,
        sel: &Select,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let mut current: Option<String> = None;

        // Steps 1 & 2: FROM and JOINs
        for (twj_idx, twj) in sel.from.iter().enumerate() {
            let (rel_id, rel_name) = self.build_table_factor(&twj.relation, group_id, cte_outputs);
            if twj_idx == 0 {
                current = Some(rel_id);
            } else {
                // Comma-separated FROM acts as a CROSS JOIN
                let join_id = self.add_node(
                    "join",
                    format!("CROSS JOIN: {rel_name}"),
                    format!("CROSS JOIN {rel_name}"),
                    format!("Combines rows via implicit CROSS JOIN with `{rel_name}`."),
                    find_line_for_phrase(&self.lines, "FROM", 1),
                    group_id,
                    BTreeMap::new(),
                    &[],
                );
                if let Some(cur) = current.as_deref() {
                    let ek = self.edge_kind_from(cur, cte_outputs);
                    self.add_edge(cur, &join_id, "left", ek);
                }
                let rek = self.edge_kind_from(&rel_id, cte_outputs);
                self.add_edge(&rel_id, &join_id, "right", rek);
                current = Some(join_id);
            }

            for join in &twj.joins {
                let (right_id, right_name) =
                    self.build_table_factor(&join.relation, group_id, cte_outputs);
                let (join_type, constraint) = join_type_and_constraint(&join.join_operator);
                let mut cond_cols = Vec::new();
                let mut seen_cols = HashSet::new();
                let cond_text = match constraint {
                    Some(JoinConstraint::On(expr)) => {
                        collect_columns_in_expr(expr, &mut cond_cols, &mut seen_cols);
                        format!("ON {}", compact_trunc(&expr.to_string(), 90))
                    }
                    Some(JoinConstraint::Using(cols)) | Some(JoinConstraint::UsingAlias(cols, _)) => {
                        let list: Vec<String> = cols.iter().map(|c| c.to_string()).collect();
                        cond_cols.extend(list.clone());
                        format!("USING ({})", list.join(", "))
                    }
                    Some(JoinConstraint::Natural) => "NATURAL".to_string(),
                    _ => "(Cartesian / cross join)".to_string(),
                };

                let mut expl =
                    format!("Combines rows using `{join_type}` with `{right_name}` {cond_text}.");
                if join_type.contains("LEFT") {
                    expl.push_str(
                        " Preserves all left-side rows even when no match exists on the right.",
                    );
                } else if join_type.contains("RIGHT") {
                    expl.push_str(
                        " Preserves all right-side rows even when no match exists on the left.",
                    );
                } else if join_type.contains("FULL") {
                    expl.push_str(" Preserves unmatched rows from both sides.");
                } else if join_type.contains("CROSS") {
                    expl.push_str(" Produces every combination of left and right rows.");
                } else {
                    expl.push_str(" Keeps only rows matching on both sides.");
                }

                let mut details = BTreeMap::new();
                details.insert("join_type".into(), json!(join_type));
                details.insert("condition".into(), json!(cond_text));
                if !cond_cols.is_empty() {
                    details.insert("columns".into(), json!(cond_cols));
                }

                let right_sym = right_name
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let line = find_line_for_phrase(&self.lines, "JOIN", 1);
                let join_id = self.add_node(
                    "join",
                    format!("{join_type}: {}", compact_trunc(&cond_text, 44)),
                    format!("{join_type} {right_name} {cond_text}"),
                    expl,
                    line,
                    group_id,
                    details,
                    &[right_sym],
                );
                if let Some(cur) = current.as_deref() {
                    let ek = self.edge_kind_from(cur, cte_outputs);
                    self.add_edge(cur, &join_id, "left", ek);
                }
                let rek = self.edge_kind_from(&right_id, cte_outputs);
                self.add_edge(&right_id, &join_id, "right", rek);
                current = Some(join_id);
            }
        }

        // Step 3: WHERE filter
        if let Some(selection) = &sel.selection {
            let pred_sql = compact_trunc(&selection.to_string(), 120);
            let mut cols = Vec::new();
            let mut seen = HashSet::new();
            collect_columns_in_expr(selection, &mut cols, &mut seen);
            let mut details = BTreeMap::new();
            details.insert("condition".into(), json!(pred_sql));
            if !cols.is_empty() {
                details.insert("columns".into(), json!(cols));
            }
            let line = find_line_for_phrase(&self.lines, "WHERE", 1);
            let where_id = self.add_node(
                "filter",
                format!("WHERE {}", compact_trunc(&pred_sql, 46)),
                format!("WHERE {pred_sql}"),
                explain_predicate(selection),
                line,
                group_id,
                details,
                &[],
            );
            if let Some(cur) = current.as_deref() {
                let ek = self.edge_kind_from(cur, cte_outputs);
                self.add_edge(cur, &where_id, "rows", ek);
            }
            current = Some(where_id);
        }

        // Inspect projection for row-collapsing aggregates vs. window functions
        let mut agg_funcs = Vec::new();
        let mut window_funcs = Vec::new();
        for item in &sel.projection {
            match item {
                SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => {
                    collect_aggs_and_windows(e, &mut agg_funcs, &mut window_funcs);
                }
                _ => {}
            }
        }

        // Step 4: GROUP BY (or implicit row-collapsing aggregation)
        let group_keys: Vec<String> = match &sel.group_by {
            GroupByExpr::Expressions(exprs, _) => exprs
                .iter()
                .map(|e| compact_trunc(&e.to_string(), 40))
                .collect(),
            GroupByExpr::All(_) => vec!["ALL".to_string()],
        };
        if !group_keys.is_empty() {
            let keys_str = group_keys.join(", ");
            let agg_note = if agg_funcs.is_empty() {
                String::new()
            } else {
                let preview: Vec<&str> = agg_funcs.iter().take(5).map(|s| s.as_str()).collect();
                format!(" Computes aggregates: {}.", preview.join(", "))
            };
            let mut details = BTreeMap::new();
            details.insert("group_keys".into(), json!(group_keys));
            if !agg_funcs.is_empty() {
                details.insert("aggregates".into(), json!(agg_funcs));
            }
            let line = find_line_for_phrase(&self.lines, "GROUP BY", 1);
            let grp_id = self.add_node(
                "aggregate",
                format!("GROUP BY {}", compact_trunc(&keys_str, 44)),
                format!("GROUP BY {keys_str}"),
                format!(
                    "Groups rows sharing identical values of `{keys_str}` into summary buckets.{agg_note}"
                ),
                line,
                group_id,
                details,
                &[],
            );
            if let Some(cur) = current.as_deref() {
                self.add_edge(cur, &grp_id, "filtered rows", "data_flow");
            }
            current = Some(grp_id);
        } else if !agg_funcs.is_empty() {
            let preview: Vec<&str> = agg_funcs.iter().take(2).map(|s| s.as_str()).collect();
            let mut details = BTreeMap::new();
            details.insert("aggregates".into(), json!(agg_funcs));
            let line = find_line_for_phrase(&self.lines, "SELECT", 1);
            let agg_id = self.add_node(
                "aggregate",
                format!(
                    "Aggregate ({}{})",
                    preview.join(", "),
                    if agg_funcs.len() > 2 { "..." } else { "" }
                ),
                agg_funcs.join(", "),
                format!(
                    "Collapses all input rows into a single summary row computing: {}.",
                    agg_funcs.join(", ")
                ),
                line,
                group_id,
                details,
                &[],
            );
            if let Some(cur) = current.as_deref() {
                self.add_edge(cur, &agg_id, "rows", "data_flow");
            }
            current = Some(agg_id);
        }

        // Step 5: HAVING
        if let Some(having) = &sel.having {
            let h_sql = compact_trunc(&having.to_string(), 120);
            let mut cols = Vec::new();
            let mut seen = HashSet::new();
            collect_columns_in_expr(having, &mut cols, &mut seen);
            let mut details = BTreeMap::new();
            details.insert("condition".into(), json!(h_sql));
            if !cols.is_empty() {
                details.insert("columns".into(), json!(cols));
            }
            let line = find_line_for_phrase(&self.lines, "HAVING", 1);
            let having_id = self.add_node(
                "filter",
                format!("HAVING {}", compact_trunc(&h_sql, 45)),
                format!("HAVING {h_sql}"),
                format!("Filters aggregated groups, keeping only groups where `{h_sql}`."),
                line,
                group_id,
                details,
                &[],
            );
            if let Some(cur) = current.as_deref() {
                self.add_edge(cur, &having_id, "groups", "data_flow");
            }
            current = Some(having_id);
        }

        // Step 6: Window functions (OVER (...))
        if !window_funcs.is_empty() {
            let mut details = BTreeMap::new();
            details.insert("windows".into(), json!(window_funcs));
            let preview: Vec<String> = window_funcs
                .iter()
                .take(3)
                .map(|w| format!("`{w}`"))
                .collect();
            let line = find_line_for_over(&self.lines);
            let win_id = self.add_node(
                "window",
                format!(
                    "WINDOW ({} fn{})",
                    window_funcs.len(),
                    if window_funcs.len() != 1 { "s" } else { "" }
                ),
                window_funcs.join("\n"),
                format!(
                    "Evaluates {} window function(s) across row partitions without collapsing rows: {}.",
                    window_funcs.len(),
                    preview.join("; ")
                ),
                line,
                group_id,
                details,
                &[],
            );
            if let Some(cur) = current.as_deref() {
                self.add_edge(cur, &win_id, "rows", "data_flow");
            }
            current = Some(win_id);
        }

        // Step 7: SELECT Projection (+ DISTINCT)
        let distinct = sel.distinct.is_some();
        let proj_items: Vec<String> = sel
            .projection
            .iter()
            .map(|p| compact_trunc(&p.to_string(), 60))
            .collect();
        let proj_summary = {
            let head: Vec<&str> = proj_items.iter().take(3).map(|s| s.as_str()).collect();
            if proj_items.len() > 3 {
                format!("{} (+{} more)", head.join(", "), proj_items.len() - 3)
            } else {
                head.join(", ")
            }
        };
        let sel_prefix = if distinct { "SELECT DISTINCT" } else { "SELECT" };
        let preview_cols: Vec<String> = proj_items
            .iter()
            .take(6)
            .map(|c| format!("`{c}`"))
            .collect();
        let mut proj_expl = format!(
            "Projects {} output column(s): {}",
            proj_items.len(),
            preview_cols.join(", ")
        );
        if proj_items.len() > 6 {
            proj_expl.push_str(&format!(" and {} more", proj_items.len() - 6));
        }
        if distinct {
            proj_expl.push_str(" and deduplicates identical output rows (DISTINCT).");
        } else {
            proj_expl.push('.');
        }

        let mut details = BTreeMap::new();
        details.insert("distinct".into(), json!(distinct));
        details.insert("columns".into(), json!(proj_items));
        let line = find_line_for_phrase(&self.lines, "SELECT", 1);
        let proj_id = self.add_node(
            "project",
            format!("{sel_prefix} {}", compact_trunc(&proj_summary, 42)),
            format!("{sel_prefix} {}", proj_items.join(", ")),
            proj_expl,
            line,
            group_id,
            details,
            &[],
        );
        if let Some(cur) = current.as_deref() {
            let ek = self.edge_kind_from(cur, cte_outputs);
            self.add_edge(cur, &proj_id, "rows", ek);
        }
        proj_id
    }

    fn append_order_and_limit(
        &mut self,
        query: &Query,
        mut current: String,
        group_id: Option<&str>,
    ) -> String {
        if let Some(order_by) = &query.order_by {
            let keys: Vec<String> = match &order_by.kind {
                OrderByKind::Expressions(exprs) => exprs
                    .iter()
                    .map(|o| compact_trunc(&o.to_string(), 45))
                    .collect(),
                OrderByKind::All(_) => vec!["ALL".to_string()],
            };
            if !keys.is_empty() {
                let keys_str = keys.join(", ");
                let mut details = BTreeMap::new();
                details.insert("order_keys".into(), json!(keys));
                let line = find_line_for_phrase(&self.lines, "ORDER BY", 1);
                let sort_id = self.add_node(
                    "sort",
                    format!("ORDER BY {}", compact_trunc(&keys_str, 44)),
                    format!("ORDER BY {keys_str}"),
                    format!("Sorts the result set by `{keys_str}`."),
                    line,
                    group_id,
                    details,
                    &[],
                );
                self.add_edge(&current, &sort_id, "sorted", "data_flow");
                current = sort_id;
            }
        }

        let mut lim_parts = Vec::new();
        if let Some(lc) = &query.limit_clause {
            match lc {
                LimitClause::LimitOffset { limit, offset, .. } => {
                    if let Some(l) = limit {
                        lim_parts.push(format!("LIMIT {}", compact_trunc(&l.to_string(), 30)));
                    }
                    if let Some(o) = offset {
                        lim_parts.push(compact_trunc(&o.to_string(), 30));
                    }
                }
                LimitClause::OffsetCommaLimit { offset, limit } => {
                    lim_parts.push(format!("LIMIT {offset}, {limit}"));
                }
            }
        }
        if let Some(fetch) = &query.fetch {
            lim_parts.push(compact_trunc(&fetch.to_string(), 40));
        }

        if !lim_parts.is_empty() {
            let lim_str = lim_parts.join(" ");
            let line = find_line_for_phrase(&self.lines, "LIMIT", 1)
                .or_else(|| find_line_for_phrase(&self.lines, "OFFSET", 1))
                .or_else(|| find_line_for_phrase(&self.lines, "FETCH", 1));
            let lim_id = self.add_node(
                "limit",
                lim_str.clone(),
                lim_str.clone(),
                format!("Restricts the final output rows using `{lim_str}`."),
                line,
                group_id,
                BTreeMap::new(),
                &[],
            );
            self.add_edge(&current, &lim_id, "truncate", "data_flow");
            current = lim_id;
        }

        current
    }

    fn build_insert(
        &mut self,
        ins: &Insert,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let source_tail = ins
            .source
            .as_deref()
            .and_then(|q| self.build_query(q, group_id, cte_outputs));

        let target_sql = compact_trunc(&ins.table.to_string(), 60);
        let tbl_name = match &ins.table {
            TableObject::TableName(name) => object_short_name(name),
            TableObject::TableFunction(f) => compact_trunc(&f.to_string(), 40),
            TableObject::TableQuery(q) => compact_trunc(&q.to_string(), 40),
        };
        let mut details = BTreeMap::new();
        details.insert("tables".into(), json!([tbl_name]));
        let line = find_line_for_phrase(&self.lines, "INSERT", 1);
        let ins_id = self.add_node(
            "dml",
            format!("INSERT INTO {}", compact_trunc(&target_sql, 40)),
            format!("INSERT INTO {target_sql}"),
            format!("Inserts the produced rows into target table `{target_sql}`."),
            line,
            group_id,
            details,
            &[tbl_name],
        );
        if let Some(src) = source_tail {
            self.add_edge(&src, &ins_id, "insert rows", "data_flow");
        }
        ins_id
    }

    fn build_update(
        &mut self,
        upd: &Update,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let (src_id, tbl_name) = self.build_table_factor(&upd.table.relation, group_id, cte_outputs);
        let mut current = src_id;

        if let Some(selection) = &upd.selection {
            let pred_sql = compact_trunc(&selection.to_string(), 100);
            let line = find_line_for_phrase(&self.lines, "WHERE", 1);
            let w_id = self.add_node(
                "filter",
                format!("WHERE {}", compact_trunc(&pred_sql, 46)),
                format!("WHERE {pred_sql}"),
                explain_predicate(selection),
                line,
                group_id,
                BTreeMap::new(),
                &[],
            );
            self.add_edge(&current, &w_id, "rows", "data_flow");
            current = w_id;
        }

        let sets: Vec<String> = upd
            .assignments
            .iter()
            .map(|a| compact_trunc(&a.to_string(), 50))
            .collect();
        let set_str = sets.join(", ");
        let preview: Vec<String> = sets.iter().map(|s| format!("`{s}`")).collect();
        let mut details = BTreeMap::new();
        details.insert("assignments".into(), json!(sets));
        details.insert("tables".into(), json!([tbl_name]));
        let line = find_line_for_phrase(&self.lines, "SET", 1);
        let upd_id = self.add_node(
            "dml",
            format!("UPDATE SET {}", compact_trunc(&set_str, 40)),
            format!("UPDATE {tbl_name} SET {set_str}"),
            format!(
                "Modifies matching rows in `{tbl_name}`, updating: {}.",
                preview.join(", ")
            ),
            line,
            group_id,
            details,
            &[tbl_name],
        );
        self.add_edge(&current, &upd_id, "modify", "data_flow");
        upd_id
    }

    fn build_delete(
        &mut self,
        del: &Delete,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let from_tables = match &del.from {
            FromTable::WithFromKeyword(t) | FromTable::WithoutKeyword(t) => t,
        };
        let (mut current, tbl_name) = if let Some(first) = from_tables.first() {
            let (id, name) = self.build_table_factor(&first.relation, group_id, cte_outputs);
            (Some(id), name)
        } else {
            (None, "table".to_string())
        };

        if let Some(selection) = &del.selection {
            let pred_sql = compact_trunc(&selection.to_string(), 100);
            let line = find_line_for_phrase(&self.lines, "WHERE", 1);
            let w_id = self.add_node(
                "filter",
                format!("WHERE {}", compact_trunc(&pred_sql, 46)),
                format!("WHERE {pred_sql}"),
                explain_predicate(selection),
                line,
                group_id,
                BTreeMap::new(),
                &[],
            );
            if let Some(cur) = current.as_deref() {
                self.add_edge(cur, &w_id, "rows", "data_flow");
            }
            current = Some(w_id);
        }

        let mut details = BTreeMap::new();
        details.insert("tables".into(), json!([tbl_name]));
        let line = find_line_for_phrase(&self.lines, "DELETE", 1);
        let del_id = self.add_node(
            "dml",
            format!("DELETE FROM {tbl_name}"),
            format!("DELETE FROM {tbl_name}"),
            format!("Permanently removes the selected rows from `{tbl_name}`."),
            line,
            group_id,
            details,
            &[tbl_name],
        );
        if let Some(cur) = current.as_deref() {
            self.add_edge(cur, &del_id, "delete", "data_flow");
        }
        del_id
    }

    fn build_create_view(
        &mut self,
        cv: &CreateView,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let source_tail = self.build_query(&cv.query, group_id, cte_outputs);
        let target_sql = compact_trunc(&cv.name.to_string(), 60);
        let tbl_name = object_short_name(&cv.name);
        let mut details = BTreeMap::new();
        details.insert("kind".into(), json!("VIEW"));
        details.insert("tables".into(), json!([tbl_name]));
        let line = find_line_for_phrase(&self.lines, "CREATE", 1);
        let node_id = self.add_node(
            "dml",
            format!("CREATE VIEW {}", compact_trunc(&target_sql, 36)),
            compact_trunc(&cv.to_string(), 140),
            format!("Creates VIEW `{target_sql}` populated from the upstream query pipeline."),
            line,
            group_id,
            details,
            &[tbl_name],
        );
        if let Some(src) = source_tail {
            self.add_edge(&src, &node_id, "populates", "data_flow");
        }
        node_id
    }

    fn build_create_table(
        &mut self,
        ct: &CreateTable,
        group_id: Option<&str>,
        cte_outputs: &HashMap<String, String>,
    ) -> String {
        let source_tail = ct
            .query
            .as_deref()
            .and_then(|q| self.build_query(q, group_id, cte_outputs));
        let target_sql = compact_trunc(&ct.name.to_string(), 60);
        let tbl_name = object_short_name(&ct.name);
        let col_defs: Vec<String> = ct
            .columns
            .iter()
            .map(|c| compact_trunc(&c.to_string(), 50))
            .collect();
        let expl = if !col_defs.is_empty() {
            let preview: Vec<&str> = col_defs.iter().take(6).map(|s| s.as_str()).collect();
            format!(
                "Creates TABLE `{target_sql}` with {} column(s): {}.",
                col_defs.len(),
                preview.join(", ")
            )
        } else if source_tail.is_some() {
            format!("Creates TABLE `{target_sql}` populated from the upstream query pipeline.")
        } else {
            format!("Creates TABLE `{target_sql}`.")
        };

        let mut details = BTreeMap::new();
        details.insert("kind".into(), json!("TABLE"));
        details.insert("tables".into(), json!([tbl_name]));
        if !col_defs.is_empty() {
            details.insert("columns".into(), json!(col_defs));
        }
        let line = find_line_for_phrase(&self.lines, "CREATE", 1);
        let node_id = self.add_node(
            "dml",
            format!("CREATE TABLE {}", compact_trunc(&target_sql, 36)),
            compact_trunc(&ct.to_string(), 140),
            expl,
            line,
            group_id,
            details,
            &[tbl_name],
        );
        if let Some(src) = source_tail {
            self.add_edge(&src, &node_id, "populates", "data_flow");
        }
        node_id
    }
}

/// Parse SQL source code deterministically into a logical execution pipeline `DiagramGraph`.
pub fn analyze_sql(source_code: &str, dialect: Option<&str>) -> DiagramGraph {
    let (dialect_impl, dialect_name) = select_dialect(dialect);
    if source_code.trim().is_empty() {
        let mut g = DiagramGraph::empty(
            "sql",
            Some(dialect_name),
            source_code,
            "Empty SQL Script",
            "No executable SQL statements found in this snippet.",
        );
        g.stats.insert("nodes".into(), json!(0));
        g.stats.insert("edges".into(), json!(0));
        g.stats.insert("groups".into(), json!(0));
        g.stats.insert("statements".into(), json!(0));
        return g;
    }

    match Parser::parse_sql(dialect_impl.as_ref(), source_code) {
        Ok(stmts) => SqlPipelineBuilder::new(source_code, dialect_name).build(&stmts),
        Err(err) => {
            let msg = format!("SQL parse error: {err}");
            let err_node = DiagramNode {
                id: "sql_err_1".to_string(),
                kind: "exception".to_string(),
                label: "SQL Parse Error".to_string(),
                code: compact_trunc(source_code, 120),
                explanation: format!("Could not parse SQL snippet: {err}"),
                line_start: Some(1),
                line_end: Some(1),
                col_start: Some(1),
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
                line_start: Some(1),
                line_end: Some(1),
            };
            let mut stats = BTreeMap::new();
            stats.insert("nodes".into(), json!(1));
            stats.insert("edges".into(), json!(0));
            stats.insert("groups".into(), json!(0));
            stats.insert("errors".into(), json!(1));

            DiagramGraph {
                language: "sql".to_string(),
                dialect: Some(dialect_name),
                source_code: source_code.to_string(),
                title: "SQL Parse Error".to_string(),
                summary: msg.clone(),
                nodes: vec![err_node],
                edges: Vec::new(),
                groups: Vec::new(),
                walkthrough: vec![wt],
                symbols: BTreeMap::new(),
                diagnostics: vec![Diagnostic {
                    severity: "error".to_string(),
                    message: msg,
                    line: Some(1),
                    col: Some(1),
                }],
                stats,
                mermaid: None,
            }
        }
    }
}
