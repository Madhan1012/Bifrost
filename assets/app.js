/* Code Diagram Engine — macOS Minimal Light Interactive Frontend (100% offline, zero external deps) */
(function () {
  "use strict";

  const EXAMPLES = {
    py_orders: `def calculate_discount(total, is_vip):
    """Apply tiered discount rules."""
    if total >= 500:
        discount = 0.20
    elif total >= 200 or is_vip:
        discount = 0.10
    else:
        discount = 0.0
    return total * (1 - discount)

orders = [120, 350, 620]
revenue = 0
for amount in orders:
    if amount <= 0:
        continue
    final_price = calculate_discount(amount, is_vip=True)
    revenue += final_price

print(f"Total revenue: {revenue:.2f}")`,

    py_class: `import json

class DataLoader:
    """Loads and validates records from a JSON file."""

    def __init__(self, path):
        self.path = path
        self.records = []

    def load(self):
        try:
            with open(self.path, "r") as f:
                raw = json.load(f)
            for item in raw:
                if "id" in item:
                    self.records.append(item)
        except FileNotFoundError as err:
            print(f"Missing file: {err}")
        finally:
            print(f"Loaded {len(self.records)} valid records")
        return self.records

loader = DataLoader("events.json")
data = loader.load()`,

    py_match: `def evaluate_command(cmd, value):
    match cmd:
        case "double":
            return value * 2
        case "square":
            return value ** 2
        case "abs" if value < 0:
            return -value
        case _:
            return value

nums = [-3, 4, 5]
results = [evaluate_command("abs", n) for n in nums]
print(results)`,

    sql_analytics: `WITH active_customers AS (
    SELECT customer_id, region, signup_date
    FROM customers
    WHERE status = 'active'
      AND signup_date >= '2025-01-01'
),
order_totals AS (
    SELECT o.customer_id,
           COUNT(o.order_id) AS order_count,
           SUM(o.amount) AS total_spent
    FROM orders o
    INNER JOIN active_customers ac
        ON o.customer_id = ac.customer_id
    WHERE o.cancelled = FALSE
    GROUP BY o.customer_id
    HAVING SUM(o.amount) > 100
)
SELECT ac.region,
       ot.customer_id,
       ot.order_count,
       ot.total_spent,
       RANK() OVER (PARTITION BY ac.region ORDER BY ot.total_spent DESC) AS region_rank
FROM order_totals ot
LEFT JOIN active_customers ac
    ON ot.customer_id = ac.customer_id
ORDER BY ac.region ASC, region_rank ASC
LIMIT 25;`,

    sql_union: `SELECT user_id, email, 'web' AS channel
FROM web_signups
WHERE verified = TRUE
UNION ALL
SELECT user_id, email, 'mobile' AS channel
FROM (
    SELECT user_id, email
    FROM mobile_signups
    WHERE app_version >= '2.0'
) m
ORDER BY user_id DESC
LIMIT 50 OFFSET 10;`,

    sql_dml: `CREATE VIEW high_value_orders AS
SELECT order_id, customer_id, amount
FROM orders
WHERE amount >= 500;

UPDATE customers
SET tier = 'gold'
WHERE customer_id IN (SELECT customer_id FROM high_value_orders);`
  };

  // Clean macOS light pastel node palette
  const NODE_STYLES = {
    start:     { fill: "#ecfdf5", stroke: "#10b981", badge: "START",     shape: "pill" },
    end:       { fill: "#fdf2f8", stroke: "#ec4899", badge: "END",       shape: "pill" },
    process:   { fill: "#ffffff", stroke: "#3b82f6", badge: "STEP",      shape: "rect" },
    decision:  { fill: "#fffbeb", stroke: "#f59e0b", badge: "DECISION",  shape: "diamond" },
    match:     { fill: "#fff7ed", stroke: "#f97316", badge: "MATCH",     shape: "diamond" },
    loop:      { fill: "#faf5ff", stroke: "#9333ea", badge: "LOOP",      shape: "hex" },
    function:  { fill: "#eef2ff", stroke: "#6366f1", badge: "FUNCTION",  shape: "rect" },
    class:     { fill: "#eef2ff", stroke: "#4f46e5", badge: "CLASS",     shape: "rect" },
    io:        { fill: "#ecfeff", stroke: "#06b6d4", badge: "I/O",       shape: "rect" },
    return:    { fill: "#ecfdf5", stroke: "#059669", badge: "RETURN",    shape: "pill" },
    exception: { fill: "#fef2f2", stroke: "#ef4444", badge: "EXCEPTION", shape: "rect" },
    import:    { fill: "#f8fafc", stroke: "#94a3b8", badge: "IMPORT",    shape: "rect" },
    source:    { fill: "#f0f9ff", stroke: "#0284c7", badge: "SOURCE",    shape: "rect" },
    join:      { fill: "#faf5ff", stroke: "#9333ea", badge: "JOIN",      shape: "rect" },
    filter:    { fill: "#fffbeb", stroke: "#d97706", badge: "FILTER",    shape: "rect" },
    aggregate: { fill: "#eef2ff", stroke: "#4f46e5", badge: "AGGREGATE", shape: "rect" },
    window:    { fill: "#fdf4ff", stroke: "#c026d3", badge: "WINDOW",    shape: "rect" },
    project:   { fill: "#ecfdf5", stroke: "#16a34a", badge: "SELECT",    shape: "rect" },
    sort:      { fill: "#eff6ff", stroke: "#2563eb", badge: "ORDER BY",  shape: "rect" },
    limit:     { fill: "#f8fafc", stroke: "#64748b", badge: "LIMIT",     shape: "pill" },
    set_op:    { fill: "#f5f3ff", stroke: "#7c3aed", badge: "SET OP",    shape: "hex" },
    dml:       { fill: "#fff1f2", stroke: "#e11d48", badge: "WRITE/DDL", shape: "rect" }
  };

  const EDGE_COLORS = {
    normal:       { stroke: "#8e8e93", marker: "url(#arrow-normal)", dash: "" },
    true_branch:  { stroke: "#16a34a", marker: "url(#arrow-true)",   dash: "" },
    false_branch: { stroke: "#dc2626", marker: "url(#arrow-false)",  dash: "" },
    loop_back:    { stroke: "#d97706", marker: "url(#arrow-loop)",   dash: "5 4" },
    loop_exit:    { stroke: "#8e8e93", marker: "url(#arrow-normal)", dash: "" },
    exception:    { stroke: "#dc2626", marker: "url(#arrow-false)",  dash: "4 4" },
    call:         { stroke: "#7c3aed", marker: "url(#arrow-call)",   dash: "6 4" },
    data_flow:    { stroke: "#0284c7", marker: "url(#arrow-data)",   dash: "" },
    cte_ref:      { stroke: "#7c3aed", marker: "url(#arrow-call)",   dash: "6 4" }
  };

  // Application State
  const state = {
    graph: null,
    layout: null,
    selectedNodeId: null,
    activeSymbol: null,
    wtIndex: -1,
    wtTimer: null,
    codeMode: "edit",
    language: "auto",
    inspectorOpen: true,
    transform: { x: 40, y: 40, scale: 1 },
    dragging: false,
    dragStart: { x: 0, y: 0 },
    standalone: Boolean(window.__STANDALONE_MODE__)
  };

  // DOM References
  const $ = (id) => document.getElementById(id);
  const elWorkspace = $("workspace");
  const elEditor = $("code-editor");
  const elViewer = $("code-viewer");
  const elLangSelect = $("lang-select");
  const elDialectSelect = $("dialect-select");
  const elDetectedBadge = $("detected-lang-badge");
  const elTitle = $("diagram-title");
  const elSummary = $("diagram-summary");
  const elStatsPill = $("stats-pill");
  const elInspector = $("inspector-body");
  const elInspectorSubtitle = $("inspector-subtitle");
  const elSymbolsList = $("symbols-list");
  const elSymbolsTitle = $("symbols-title");
  const elClearSymbol = $("btn-clear-symbol");
  const elLegend = $("legend-bar");
  const elSvg = $("diagram-svg");
  const elViewport = $("viewport");
  const elLayerGroups = $("layer-groups");
  const elLayerEdges = $("layer-edges");
  const elLayerNodes = $("layer-nodes");
  const elCanvasWrap = $("canvas-wrap");
  const elZoomLabel = $("zoom-level");
  const elWtCounter = $("wt-counter");
  const elWtCaption = $("wt-caption");
  const elWtPlay = $("wt-play");
  const elToggleInspector = $("btn-toggle-inspector");
  const elToast = $("toast");

  function showToast(msg) {
    elToast.textContent = msg;
    elToast.classList.remove("hidden");
    clearTimeout(showToast._t);
    showToast._t = setTimeout(() => elToast.classList.add("hidden"), 2300);
  }

  function escapeHtml(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function formatInlineCode(str) {
    return escapeHtml(str).replace(/`([^`]+)`/g, '<code class="inline-code">$1</code>');
  }

  function stripBackticks(str) {
    return String(str || "").replace(/`/g, "");
  }

  function truncLabel(str, maxLen) {
    if (!str) return "";
    return str.length > maxLen ? str.slice(0, maxLen - 3) + "..." : str;
  }

  // =========================================================================
  // Deterministic Layered DAG Layout Engine
  // =========================================================================
  function computeLayout(graph) {
    const NODE_W = 228;
    const NODE_H = 58;
    const H_GAP = 50;
    const V_GAP = 64;
    const COMP_GAP = 92;

    const nodes = graph.nodes || [];
    const edges = graph.edges || [];
    const groups = graph.groups || [];
    const groupMap = new Map(groups.map((g) => [g.id, g]));

    function topGroupId(node) {
      let g = node.group_id;
      if (!g) return "__main__";
      while (groupMap.has(g) && groupMap.get(g).parent_id) {
        g = groupMap.get(g).parent_id;
      }
      return g;
    }

    const compOrder = [];
    const compNodes = new Map();
    for (const n of nodes) {
      const cid = topGroupId(n);
      if (!compNodes.has(cid)) {
        compOrder.push(cid);
        compNodes.set(cid, []);
      }
      compNodes.get(cid).push(n);
    }

    const pos = new Map();
    let cursorX = 48;

    for (const cid of compOrder) {
      const cNodes = compNodes.get(cid);
      const cSet = new Set(cNodes.map((n) => n.id));
      const adj = new Map(cNodes.map((n) => [n.id, []]));
      const orderIdx = new Map(cNodes.map((n, i) => [n.id, i]));

      for (const e of edges) {
        if (!cSet.has(e.source) || !cSet.has(e.target)) continue;
        if (e.kind === "loop_back" || e.kind === "call" || e.kind === "cte_ref") continue;
        if (e.source === e.target) continue;
        adj.get(e.source).push(e.target);
      }

      const color = new Map();
      const dagAdj = new Map(cNodes.map((n) => [n.id, []]));
      const dagRev = new Map(cNodes.map((n) => [n.id, []]));

      function dfs(u) {
        color.set(u, 1);
        for (const v of adj.get(u)) {
          const c = color.get(v) || 0;
          if (c === 1) continue;
          dagAdj.get(u).push(v);
          dagRev.get(v).push(u);
          if (c === 0) dfs(v);
        }
        color.set(u, 2);
      }
      for (const n of cNodes) {
        if (!color.get(n.id)) dfs(n.id);
      }

      const layer = new Map();
      const indeg = new Map(cNodes.map((n) => [n.id, dagRev.get(n.id).length]));
      const queue = [];
      for (const n of cNodes) {
        if (indeg.get(n.id) === 0) {
          layer.set(n.id, 0);
          queue.push(n.id);
        }
      }
      while (queue.length > 0) {
        const u = queue.shift();
        const lu = layer.get(u) || 0;
        for (const v of dagAdj.get(u)) {
          layer.set(v, Math.max(layer.get(v) || 0, lu + 1));
          indeg.set(v, indeg.get(v) - 1);
          if (indeg.get(v) === 0) queue.push(v);
        }
      }
      for (const n of cNodes) {
        if (!layer.has(n.id)) layer.set(n.id, 0);
      }

      const layers = new Map();
      let maxLayer = 0;
      for (const n of cNodes) {
        const l = layer.get(n.id);
        maxLayer = Math.max(maxLayer, l);
        if (!layers.has(l)) layers.set(l, []);
        layers.get(l).push(n.id);
      }

      const slotPos = new Map();
      for (let l = 0; l <= maxLayer; l++) {
        const ids = layers.get(l) || [];
        if (l > 0) {
          ids.sort((a, b) => {
            const pa = dagRev.get(a);
            const pb = dagRev.get(b);
            const avgA = pa.length ? pa.reduce((s, p) => s + (slotPos.get(p) || 0), 0) / pa.length : orderIdx.get(a);
            const avgB = pb.length ? pb.reduce((s, p) => s + (slotPos.get(p) || 0), 0) / pb.length : orderIdx.get(b);
            return avgA - avgB || orderIdx.get(a) - orderIdx.get(b);
          });
        }
        ids.forEach((id, idx) => slotPos.set(id, idx));
      }

      let maxCols = 1;
      for (let l = 0; l <= maxLayer; l++) {
        maxCols = Math.max(maxCols, (layers.get(l) || []).length);
      }
      const compWidth = maxCols * NODE_W + (maxCols - 1) * H_GAP;
      const topOffset = cid === "__main__" ? 44 : 80;

      for (let l = 0; l <= maxLayer; l++) {
        const ids = layers.get(l) || [];
        const rowW = ids.length * NODE_W + (ids.length - 1) * H_GAP;
        const rowStartX = cursorX + (compWidth - rowW) / 2;
        const y = topOffset + l * (NODE_H + V_GAP);
        ids.forEach((id, idx) => {
          pos.set(id, {
            x: rowStartX + idx * (NODE_W + H_GAP),
            y,
            w: NODE_W,
            h: NODE_H
          });
        });
      }

      cursorX += compWidth + COMP_GAP;
    }

    const groupBoxes = new Map();
    const depthOf = (gid) => {
      let d = 0;
      let cur = groupMap.get(gid);
      while (cur && cur.parent_id && groupMap.has(cur.parent_id)) {
        d++;
        cur = groupMap.get(cur.parent_id);
      }
      return d;
    };
    const sortedGroups = [...groups].sort((a, b) => depthOf(b.id) - depthOf(a.id));

    for (const grp of sortedGroups) {
      let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
      for (const n of nodes) {
        if (n.group_id === grp.id && pos.has(n.id)) {
          const p = pos.get(n.id);
          minX = Math.min(minX, p.x);
          minY = Math.min(minY, p.y);
          maxX = Math.max(maxX, p.x + p.w);
          maxY = Math.max(maxY, p.y + p.h);
        }
      }
      for (const child of groups) {
        if (child.parent_id === grp.id && groupBoxes.has(child.id)) {
          const b = groupBoxes.get(child.id);
          minX = Math.min(minX, b.x);
          minY = Math.min(minY, b.y);
          maxX = Math.max(maxX, b.x + b.w);
          maxY = Math.max(maxY, b.y + b.h);
        }
      }
      if (minX < Infinity) {
        const padX = 24;
        const padTop = 36;
        const padBottom = 22;
        groupBoxes.set(grp.id, {
          group: grp,
          x: minX - padX,
          y: minY - padTop,
          w: maxX - minX + padX * 2,
          h: maxY - minY + padTop + padBottom,
          depth: depthOf(grp.id)
        });
      }
    }

    let bMinX = Infinity, bMinY = Infinity, bMaxX = -Infinity, bMaxY = -Infinity;
    for (const p of pos.values()) {
      bMinX = Math.min(bMinX, p.x);
      bMinY = Math.min(bMinY, p.y);
      bMaxX = Math.max(bMaxX, p.x + p.w);
      bMaxY = Math.max(bMaxY, p.y + p.h);
    }
    for (const b of groupBoxes.values()) {
      bMinX = Math.min(bMinX, b.x);
      bMinY = Math.min(bMinY, b.y);
      bMaxX = Math.max(bMaxX, b.x + b.w);
      bMaxY = Math.max(bMaxY, b.y + b.h);
    }
    if (bMinX === Infinity) {
      bMinX = 0; bMinY = 0; bMaxX = 400; bMaxY = 300;
    }

    return {
      pos,
      groupBoxes,
      bounds: { x: bMinX, y: bMinY, w: bMaxX - bMinX, h: bMaxY - bMinY }
    };
  }

  // =========================================================================
  // SVG Rendering
  // =========================================================================
  function svgEl(tag, attrs = {}) {
    const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(attrs)) {
      el.setAttribute(k, String(v));
    }
    return el;
  }

  function renderDiagram(graph) {
    elLayerGroups.innerHTML = "";
    elLayerEdges.innerHTML = "";
    elLayerNodes.innerHTML = "";

    const layout = computeLayout(graph);
    state.layout = layout;

    // 1. Groups
    const boxes = [...layout.groupBoxes.values()].sort((a, b) => a.depth - b.depth);
    for (const b of boxes) {
      const g = svgEl("g", { class: "svg-group", "data-group-id": b.group.id });
      g.appendChild(
        svgEl("rect", {
          class: "svg-group-box",
          x: b.x,
          y: b.y,
          width: b.w,
          height: b.h
        })
      );
      const lbl = svgEl("text", {
        class: "svg-group-label",
        x: b.x + 14,
        y: b.y + 22
      });
      lbl.textContent = truncLabel(b.group.label, 42);
      g.appendChild(lbl);
      elLayerGroups.appendChild(g);
    }

    // 2. Edges
    for (const edge of graph.edges || []) {
      const s = layout.pos.get(edge.source);
      const t = layout.pos.get(edge.target);
      if (!s || !t) continue;

      const style = EDGE_COLORS[edge.kind] || EDGE_COLORS.normal;
      let d = "";
      let lx = 0, ly = 0;

      const isUpward = t.y <= s.y;
      if (edge.kind === "loop_back" || (isUpward && edge.kind !== "call" && edge.kind !== "cte_ref")) {
        const sx = s.x + s.w;
        const sy = s.y + s.h / 2;
        const tx = t.x + t.w;
        const ty = t.y + t.h / 2;
        const bulge = Math.max(sx, tx) + 48;
        d = `M ${sx} ${sy} C ${bulge} ${sy}, ${bulge} ${ty}, ${tx} ${ty}`;
        lx = bulge - 6;
        ly = (sy + ty) / 2;
      } else if (edge.kind === "call" || edge.kind === "cte_ref") {
        const goRight = t.x > s.x;
        const sx = goRight ? s.x + s.w : s.x;
        const sy = s.y + s.h / 2;
        const tx = goRight ? t.x : t.x + t.w;
        const ty = t.y + t.h / 2;
        const midX = (sx + tx) / 2;
        d = `M ${sx} ${sy} C ${midX} ${sy}, ${midX} ${ty}, ${tx} ${ty}`;
        lx = midX;
        ly = (sy + ty) / 2 - 8;
      } else {
        const sx = s.x + s.w / 2;
        const sy = s.y + s.h;
        const tx = t.x + t.w / 2;
        const ty = t.y;
        const dy = Math.max(24, (ty - sy) * 0.5);
        d = `M ${sx} ${sy} C ${sx} ${sy + dy}, ${tx} ${ty - dy}, ${tx} ${ty}`;
        lx = (sx + tx) / 2;
        ly = (sy + ty) / 2;
      }

      const eg = svgEl("g", {
        class: "svg-edge",
        "data-edge-id": edge.id,
        "data-source": edge.source,
        "data-target": edge.target
      });
      const pathAttrs = {
        class: "svg-edge-path",
        d,
        stroke: style.stroke,
        "marker-end": style.marker,
        "data-orig-marker": style.marker
      };
      if (style.dash) pathAttrs["stroke-dasharray"] = style.dash;
      eg.appendChild(svgEl("path", pathAttrs));

      if (edge.label) {
        const textStr = truncLabel(edge.label, 22);
        const pillW = Math.max(34, textStr.length * 6.2 + 14);
        const pillH = 18;
        eg.appendChild(
          svgEl("rect", {
            class: "edge-label-bg",
            x: lx - pillW / 2,
            y: ly - pillH / 2,
            width: pillW,
            height: pillH
          })
        );
        const txt = svgEl("text", {
          class: "edge-label-text",
          x: lx,
          y: ly + 3.5,
          "text-anchor": "middle"
        });
        txt.textContent = textStr;
        eg.appendChild(txt);
      }

      elLayerEdges.appendChild(eg);
    }

    // 3. Nodes
    for (const node of graph.nodes || []) {
      const p = layout.pos.get(node.id);
      if (!p) continue;
      const st = NODE_STYLES[node.kind] || NODE_STYLES.process;

      const ng = svgEl("g", {
        class: "svg-node",
        "data-node-id": node.id,
        transform: `translate(${p.x}, ${p.y})`
      });

      let shapeEl;
      if (st.shape === "pill") {
        shapeEl = svgEl("rect", {
          class: "node-shape",
          x: 0, y: 0, width: p.w, height: p.h, rx: 29, ry: 29,
          fill: st.fill, stroke: st.stroke, "stroke-width": 1.6
        });
      } else if (st.shape === "diamond") {
        const pts = `${p.w / 2},0 ${p.w},${p.h / 2} ${p.w / 2},${p.h} 0,${p.h / 2}`;
        shapeEl = svgEl("polygon", {
          class: "node-shape",
          points: pts,
          fill: st.fill, stroke: st.stroke, "stroke-width": 1.6
        });
      } else if (st.shape === "hex") {
        const inset = 16;
        const pts = `${inset},0 ${p.w - inset},0 ${p.w},${p.h / 2} ${p.w - inset},${p.h} ${inset},${p.h} 0,${p.h / 2}`;
        shapeEl = svgEl("polygon", {
          class: "node-shape",
          points: pts,
          fill: st.fill, stroke: st.stroke, "stroke-width": 1.6
        });
      } else {
        shapeEl = svgEl("rect", {
          class: "node-shape",
          x: 0, y: 0, width: p.w, height: p.h, rx: 12, ry: 12,
          fill: st.fill, stroke: st.stroke, "stroke-width": 1.6
        });
      }
      ng.appendChild(shapeEl);

      const badge = svgEl("text", {
        class: "node-kind-badge",
        x: p.w / 2,
        y: 19,
        "text-anchor": "middle"
      });
      badge.textContent = st.badge;
      ng.appendChild(badge);

      const title = svgEl("text", {
        class: "node-title",
        x: p.w / 2,
        y: 39,
        "text-anchor": "middle"
      });
      title.textContent = truncLabel(node.label, st.shape === "diamond" ? 21 : 27);
      ng.appendChild(title);

      ng.addEventListener("click", (ev) => {
        ev.stopPropagation();
        selectNode(node.id, true);
      });

      elLayerNodes.appendChild(ng);
    }

    fitToView();
    renderLegend(graph);
  }

  function renderLegend(graph) {
    const seen = new Set((graph.nodes || []).map((n) => n.kind));
    elLegend.innerHTML = "";
    for (const kind of seen) {
      const st = NODE_STYLES[kind] || NODE_STYLES.process;
      const item = document.createElement("div");
      item.className = "legend-item";
      item.innerHTML = `<span class="legend-dot" style="background:${st.stroke}"></span><span>${st.badge}</span>`;
      elLegend.appendChild(item);
    }
  }

  // =========================================================================
  // Pan & Zoom
  // =========================================================================
  function applyTransform() {
    const { x, y, scale } = state.transform;
    elViewport.setAttribute("transform", `translate(${x}, ${y}) scale(${scale})`);
    elZoomLabel.textContent = `${Math.round(scale * 100)}%`;
  }

  function fitToView() {
    if (!state.layout) return;
    const rect = elCanvasWrap.getBoundingClientRect();
    const b = state.layout.bounds;
    if (!rect.width || !rect.height) return;
    const padX = 48;
    const padTop = 36;
    const padBottom = 78; // leave breathing room for the floating macOS dock
    const scaleX = (rect.width - padX * 2) / Math.max(1, b.w);
    const scaleY = (rect.height - padTop - padBottom) / Math.max(1, b.h);
    const scale = Math.min(1.12, Math.max(0.25, Math.min(scaleX, scaleY)));
    const x = (rect.width - b.w * scale) / 2 - b.x * scale;
    const y = padTop + (rect.height - padTop - padBottom - b.h * scale) / 2 - b.y * scale;
    state.transform = { x, y, scale };
    applyTransform();
  }

  function centerOnNode(nodeId) {
    if (!state.layout || !state.layout.pos.has(nodeId)) return;
    const p = state.layout.pos.get(nodeId);
    const rect = elCanvasWrap.getBoundingClientRect();
    const scale = Math.max(0.78, Math.min(1.12, state.transform.scale));
    state.transform = {
      scale,
      x: rect.width / 2 - (p.x + p.w / 2) * scale,
      y: (rect.height - 40) / 2 - (p.y + p.h / 2) * scale
    };
    applyTransform();
  }

  elCanvasWrap.addEventListener("mousedown", (e) => {
    if (e.target.closest(".svg-node") || e.target.closest(".floating-dock")) return;
    state.dragging = true;
    state.dragStart = { x: e.clientX - state.transform.x, y: e.clientY - state.transform.y };
  });
  window.addEventListener("mousemove", (e) => {
    if (!state.dragging) return;
    state.transform.x = e.clientX - state.dragStart.x;
    state.transform.y = e.clientY - state.dragStart.y;
    applyTransform();
  });
  window.addEventListener("mouseup", () => { state.dragging = false; });

  elCanvasWrap.addEventListener("wheel", (e) => {
    e.preventDefault();
    const rect = elCanvasWrap.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;
    const factor = e.deltaY < 0 ? 1.12 : 0.89;
    const newScale = Math.min(2.5, Math.max(0.2, state.transform.scale * factor));
    const ratio = newScale / state.transform.scale;
    state.transform.x = mx - (mx - state.transform.x) * ratio;
    state.transform.y = my - (my - state.transform.y) * ratio;
    state.transform.scale = newScale;
    applyTransform();
  }, { passive: false });

  $("btn-zoom-in").addEventListener("click", () => {
    state.transform.scale = Math.min(2.5, state.transform.scale * 1.18);
    applyTransform();
  });
  $("btn-zoom-out").addEventListener("click", () => {
    state.transform.scale = Math.max(0.2, state.transform.scale * 0.85);
    applyTransform();
  });
  $("btn-fit").addEventListener("click", fitToView);

  // =========================================================================
  // Selection, Code Line Sync & Inspector
  // =========================================================================
  function renderCodeViewer(sourceCode) {
    const lines = (sourceCode || "").split("\n");
    elViewer.innerHTML = lines
      .map((line, i) => {
        const ln = i + 1;
        return `<div class="code-line" data-line="${ln}"><span class="line-num">${ln}</span><span class="line-text">${escapeHtml(line) || " "}</span></div>`;
      })
      .join("");

    elViewer.querySelectorAll(".code-line").forEach((row) => {
      row.addEventListener("click", () => {
        const ln = Number(row.dataset.line);
        if (!state.graph) return;
        const match = (state.graph.nodes || []).find(
          (n) => n.line_start && n.line_start <= ln && (n.line_end || n.line_start) >= ln
        );
        if (match) {
          selectNode(match.id, false);
          centerOnNode(match.id);
        }
      });
    });
  }

  function highlightCodeLines(start, end) {
    elViewer.querySelectorAll(".code-line").forEach((row) => {
      const ln = Number(row.dataset.line);
      const hit = start && ln >= start && ln <= (end || start);
      row.classList.toggle("highlighted", Boolean(hit));
      if (hit && ln === start) {
        row.scrollIntoView({ block: "nearest", behavior: "smooth" });
      }
    });
  }

  function setCodeMode(mode) {
    state.codeMode = mode;
    document.querySelectorAll(".tab-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.codeMode === mode);
    });
    elEditor.classList.toggle("hidden", mode !== "edit");
    elViewer.classList.toggle("hidden", mode !== "sync");
  }

  document.querySelectorAll(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => setCodeMode(btn.dataset.codeMode));
  });

  function clearEdgeHighlights() {
    elLayerEdges.querySelectorAll(".svg-edge-path").forEach((path) => {
      path.classList.remove("active");
      path.setAttribute("marker-end", path.dataset.origMarker || "url(#arrow-normal)");
    });
  }

  function selectNode(nodeId, switchToSync) {
    if (!state.graph) return;
    const node = (state.graph.nodes || []).find((n) => n.id === nodeId);
    if (!node) return;

    state.selectedNodeId = nodeId;

    elLayerNodes.querySelectorAll(".svg-node").forEach((el) => {
      el.classList.toggle("selected", el.dataset.nodeId === nodeId);
    });
    elLayerEdges.querySelectorAll(".svg-edge").forEach((el) => {
      const active = el.dataset.source === nodeId || el.dataset.target === nodeId;
      const path = el.querySelector(".svg-edge-path");
      if (path) {
        path.classList.toggle("active", active);
        path.setAttribute("marker-end", active ? "url(#arrow-active)" : (path.dataset.origMarker || "url(#arrow-normal)"));
      }
    });

    if (switchToSync && state.standalone) {
      setCodeMode("sync");
    }
    highlightCodeLines(node.line_start, node.line_end);
    renderInspector(node);

    const wtIdx = (state.graph.walkthrough || []).findIndex((w) => w.node_id === nodeId);
    if (wtIdx >= 0) {
      state.wtIndex = wtIdx;
      updateWalkthroughUI();
    }
  }

  function renderInspector(node) {
    const graph = state.graph;
    const st = NODE_STYLES[node.kind] || NODE_STYLES.process;
    const incoming = (graph.edges || []).filter((e) => e.target === node.id);
    const outgoing = (graph.edges || []).filter((e) => e.source === node.id);
    const nodeById = new Map((graph.nodes || []).map((n) => [n.id, n]));

    const lineInfo = node.line_start
      ? node.line_end && node.line_end !== node.line_start
        ? `Lines ${node.line_start}–${node.line_end}`
        : `Line ${node.line_start}`
      : "Logical stage";

    if (elInspectorSubtitle) elInspectorSubtitle.textContent = lineInfo;

    let detailsHtml = "";
    const det = node.details || {};
    if (det.writes && det.writes.length) {
      detailsHtml += `<div class="insp-card"><h3>Writes / Defines</h3><div class="chip-row">${det.writes
        .map((w) => `<span class="chip chip-write">${escapeHtml(w)}</span>`)
        .join("")}</div></div>`;
    }
    if (det.reads && det.reads.length) {
      detailsHtml += `<div class="insp-card"><h3>Reads / Uses</h3><div class="chip-row">${det.reads
        .map((r) => `<span class="chip">${escapeHtml(r)}</span>`)
        .join("")}</div></div>`;
    }
    if (det.calls && det.calls.length) {
      detailsHtml += `<div class="insp-card"><h3>Function Calls</h3><div class="chip-row">${det.calls
        .map((c) => `<span class="chip">${escapeHtml(c)}()</span>`)
        .join("")}</div></div>`;
    }
    if (det.tables && det.tables.length) {
      detailsHtml += `<div class="insp-card"><h3>Tables</h3><div class="chip-row">${det.tables
        .map((t) => `<span class="chip chip-write">${escapeHtml(t)}</span>`)
        .join("")}</div></div>`;
    }
    if (det.columns && det.columns.length) {
      detailsHtml += `<div class="insp-card"><h3>Columns / Expressions</h3><div class="chip-row">${det.columns
        .slice(0, 12)
        .map((c) => `<span class="chip">${escapeHtml(c)}</span>`)
        .join("")}</div></div>`;
    }
    if (det.aggregates && det.aggregates.length) {
      detailsHtml += `<div class="insp-card"><h3>Aggregates</h3><div class="chip-row">${det.aggregates
        .map((a) => `<span class="chip">${escapeHtml(a)}</span>`)
        .join("")}</div></div>`;
    }

    const navHtml = (list, dir) => {
      if (!list.length) return `<span class="muted-pill">None</span>`;
      return list
        .map((e) => {
          const otherId = dir === "in" ? e.source : e.target;
          const other = nodeById.get(otherId);
          const lbl = e.label ? ` · ${escapeHtml(e.label)}` : "";
          return `<button class="nav-link-btn" data-jump="${otherId}">${dir === "in" ? "&larr;" : "&rarr;"} ${escapeHtml(
            other ? other.label : otherId
          )}${lbl}</button>`;
        })
        .join("");
    };

    elInspector.innerHTML = `
      <div class="insp-card">
        <div style="display:flex;justify-content:space-between;align-items:center;">
          <span class="lang-pill" style="background:${st.fill};color:${st.stroke};border:1px solid ${st.stroke};">${st.badge}</span>
          <span class="muted-pill">${lineInfo}</span>
        </div>
        <div class="insp-node-title">${escapeHtml(node.label)}</div>
      </div>

      <div class="insp-card">
        <h3>Explanation</h3>
        <p class="insp-expl">${formatInlineCode(node.explanation)}</p>
      </div>

      <div class="insp-card">
        <h3>Code</h3>
        <pre class="insp-code">${escapeHtml(node.code || node.label)}</pre>
      </div>

      ${detailsHtml}

      <div class="insp-card">
        <h3>Incoming</h3>
        ${navHtml(incoming, "in")}
      </div>

      <div class="insp-card">
        <h3>Outgoing</h3>
        ${navHtml(outgoing, "out")}
      </div>
    `;

    elInspector.querySelectorAll("[data-jump]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const targetId = btn.dataset.jump;
        selectNode(targetId, false);
        centerOnNode(targetId);
      });
    });
  }

  // =========================================================================
  // Symbol / Table Highlighter
  // =========================================================================
  function renderSymbols(graph) {
    const syms = graph.symbols || {};
    const names = Object.keys(syms);
    elSymbolsTitle.textContent = graph.language === "sql" ? "Tables & CTEs" : "Variables & Symbols";
    elSymbolsList.innerHTML = "";
    state.activeSymbol = null;
    elClearSymbol.classList.add("hidden");

    if (!names.length) {
      elSymbolsList.innerHTML = `<span class="muted-pill">No symbols indexed</span>`;
      return;
    }

    for (const name of names.slice(0, 40)) {
      const btn = document.createElement("button");
      btn.className = "sym-pill";
      btn.textContent = `${name} (${syms[name].length})`;
      btn.addEventListener("click", () => toggleSymbolFilter(name, btn));
      elSymbolsList.appendChild(btn);
    }
  }

  function toggleSymbolFilter(name, pillEl) {
    if (state.activeSymbol === name) {
      clearSymbolFilter();
      return;
    }
    state.activeSymbol = name;
    elClearSymbol.classList.remove("hidden");
    elSymbolsList.querySelectorAll(".sym-pill").forEach((p) => p.classList.remove("active"));
    pillEl.classList.add("active");

    const hitSet = new Set((state.graph.symbols || {})[name] || []);
    elLayerNodes.querySelectorAll(".svg-node").forEach((el) => {
      const hit = hitSet.has(el.dataset.nodeId);
      el.classList.toggle("symbol-hit", hit);
      el.classList.toggle("dimmed", !hit);
    });
    elLayerEdges.querySelectorAll(".svg-edge-path").forEach((el) => {
      el.classList.add("dimmed");
    });
  }

  function clearSymbolFilter() {
    state.activeSymbol = null;
    elClearSymbol.classList.add("hidden");
    elSymbolsList.querySelectorAll(".sym-pill").forEach((p) => p.classList.remove("active"));
    elLayerNodes.querySelectorAll(".svg-node").forEach((el) => {
      el.classList.remove("symbol-hit", "dimmed");
    });
    elLayerEdges.querySelectorAll(".svg-edge-path").forEach((el) => {
      el.classList.remove("dimmed");
    });
  }
  elClearSymbol.addEventListener("click", clearSymbolFilter);

  // =========================================================================
  // Step-by-Step Walkthrough
  // =========================================================================
  function updateWalkthroughUI() {
    const wt = (state.graph && state.graph.walkthrough) || [];
    if (!wt.length || state.wtIndex < 0) {
      elWtCounter.textContent = `Step 0 / ${wt.length}`;
      elWtCaption.textContent = "Click any node or press Play to step through the code.";
      return;
    }
    const step = wt[state.wtIndex];
    elWtCounter.textContent = `Step ${step.step} / ${wt.length}`;
    elWtCaption.textContent = `${step.title} — ${stripBackticks(step.explanation)}`;
  }

  function stepTo(index) {
    const wt = (state.graph && state.graph.walkthrough) || [];
    if (!wt.length) return;
    const clamped = Math.max(0, Math.min(wt.length - 1, index));
    state.wtIndex = clamped;
    const step = wt[clamped];
    setCodeMode("sync");
    selectNode(step.node_id, false);
    centerOnNode(step.node_id);
    updateWalkthroughUI();
  }

  function stopWalkthrough() {
    if (state.wtTimer) {
      clearInterval(state.wtTimer);
      state.wtTimer = null;
      elWtPlay.textContent = "Play";
    }
  }

  $("wt-next").addEventListener("click", () => {
    stopWalkthrough();
    stepTo(state.wtIndex + 1);
  });
  $("wt-prev").addEventListener("click", () => {
    stopWalkthrough();
    stepTo(state.wtIndex <= 0 ? 0 : state.wtIndex - 1);
  });
  $("wt-reset").addEventListener("click", () => {
    stopWalkthrough();
    state.wtIndex = -1;
    state.selectedNodeId = null;
    elLayerNodes.querySelectorAll(".svg-node").forEach((el) => el.classList.remove("selected"));
    clearEdgeHighlights();
    highlightCodeLines(null, null);
    updateWalkthroughUI();
    fitToView();
  });
  elWtPlay.addEventListener("click", () => {
    const wt = (state.graph && state.graph.walkthrough) || [];
    if (!wt.length) return;
    if (state.wtTimer) {
      stopWalkthrough();
      return;
    }
    elWtPlay.textContent = "Pause";
    if (state.wtIndex >= wt.length - 1) state.wtIndex = -1;
    stepTo(state.wtIndex + 1);
    state.wtTimer = setInterval(() => {
      if (state.wtIndex >= wt.length - 1) {
        stopWalkthrough();
        return;
      }
      stepTo(state.wtIndex + 1);
    }, 1700);
  });

  // =========================================================================
  // Language Segmented Control, Examples Strip & Inspector Toggle
  // =========================================================================
  function setLanguage(lang) {
    state.language = lang;
    elLangSelect.value = lang;
    document.querySelectorAll(".seg-btn[data-lang]").forEach((b) => {
      b.classList.toggle("active", b.dataset.lang === lang);
    });
    elDialectSelect.classList.toggle("hidden", lang !== "sql");
  }

  document.querySelectorAll(".seg-btn[data-lang]").forEach((btn) => {
    btn.addEventListener("click", () => {
      setLanguage(btn.dataset.lang);
      if (!state.standalone && elEditor.value.trim()) {
        runAnalyze();
      }
    });
  });

  document.querySelectorAll(".example-chip[data-example]").forEach((chip) => {
    chip.addEventListener("click", () => {
      const key = chip.dataset.example;
      if (!key || !EXAMPLES[key]) return;
      document.querySelectorAll(".example-chip").forEach((c) => c.classList.remove("active"));
      chip.classList.add("active");
      elEditor.value = EXAMPLES[key];
      setLanguage(key.startsWith("sql_") ? "sql" : "python");
      setCodeMode("edit");
      runAnalyze();
    });
  });

  if (elToggleInspector) {
    elToggleInspector.classList.add("active");
    elToggleInspector.addEventListener("click", () => {
      state.inspectorOpen = !state.inspectorOpen;
      elWorkspace.classList.toggle("inspector-hidden", !state.inspectorOpen);
      elToggleInspector.classList.toggle("active", state.inspectorOpen);
      setTimeout(fitToView, 60);
    });
  }

  // Helpful Keyboard Shortcuts (when not typing in editor/select)
  window.addEventListener("keydown", (e) => {
    const tag = (e.target && e.target.tagName) || "";
    if (tag === "TEXTAREA" || tag === "INPUT" || tag === "SELECT") return;
    if (e.key === "ArrowRight") {
      e.preventDefault();
      stopWalkthrough();
      stepTo(state.wtIndex + 1);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      stopWalkthrough();
      stepTo(state.wtIndex <= 0 ? 0 : state.wtIndex - 1);
    } else if (e.key === "0") {
      fitToView();
    } else if (e.key === "+" || e.key === "=") {
      state.transform.scale = Math.min(2.5, state.transform.scale * 1.15);
      applyTransform();
    } else if (e.key === "-") {
      state.transform.scale = Math.max(0.2, state.transform.scale * 0.87);
      applyTransform();
    } else if (e.key === "Escape" && state.activeSymbol) {
      clearSymbolFilter();
    }
  });

  // =========================================================================
  // Load Graph & API Calls
  // =========================================================================
  function loadGraph(graph) {
    stopWalkthrough();
    state.graph = graph;
    state.selectedNodeId = null;
    state.wtIndex = -1;

    elDetectedBadge.textContent = (graph.language || "code").toUpperCase() + (graph.dialect ? ` · ${graph.dialect}` : "");
    elTitle.textContent = graph.title || "Interactive Code Diagram";
    elSummary.textContent = graph.summary || "";
    const nCount = (graph.nodes || []).length;
    const eCount = (graph.edges || []).length;
    elStatsPill.textContent = `${nCount} nodes · ${eCount} edges`;

    renderCodeViewer(graph.source_code || elEditor.value);
    renderSymbols(graph);
    renderDiagram(graph);
    updateWalkthroughUI();

    if (nCount > 0) {
      selectNode(graph.nodes[0].id, false);
    }
  }

  async function runAnalyze() {
    if (state.standalone) {
      showToast("Standalone HTML snapshot — run ./run.sh to edit & re-analyze.");
      return;
    }
    const code = elEditor.value;
    if (!code.trim()) {
      showToast("Paste Python or SQL code first.");
      return;
    }
    try {
      const res = await fetch("/api/analyze", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          code,
          language: state.language,
          dialect: elDialectSelect.value || null
        })
      });
      if (!res.ok) {
        const err = await res.json().catch(() => ({}));
        throw new Error(err.detail || `HTTP ${res.status}`);
      }
      const data = await res.json();
      loadGraph(data);
    } catch (err) {
      showToast(`Analysis error: ${err.message}`);
    }
  }

  $("btn-analyze").addEventListener("click", runAnalyze);
  elEditor.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      runAnalyze();
    }
  });
  elDialectSelect.addEventListener("change", () => {
    if (!state.standalone && elEditor.value.trim()) runAnalyze();
  });

  // Exporters
  $("btn-export-svg").addEventListener("click", () => {
    const clone = elSvg.cloneNode(true);
    clone.setAttribute("style", "background:#f6f7f9;");
    const blob = new Blob([new XMLSerializer().serializeToString(clone)], { type: "image/svg+xml" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "code-diagram.svg";
    a.click();
    URL.revokeObjectURL(url);
    showToast("Downloaded code-diagram.svg");
  });

  $("btn-export-mermaid").addEventListener("click", async () => {
    if (!state.graph) return;
    let mmd = state.graph.mermaid;
    if (!mmd && !state.standalone) {
      const res = await fetch("/api/export/mermaid", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code: elEditor.value, language: state.language, dialect: elDialectSelect.value || null })
      });
      mmd = await res.text();
    }
    if (mmd) {
      await navigator.clipboard.writeText(mmd).catch(() => {});
      showToast("Copied Mermaid diagram to clipboard");
    } else {
      showToast("Mermaid export is available from the CLI or local server.");
    }
  });

  $("btn-export-html").addEventListener("click", async () => {
    if (state.standalone) {
      showToast("Already viewing a standalone interactive HTML file.");
      return;
    }
    const res = await fetch("/api/export/html", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: elEditor.value, language: state.language, dialect: elDialectSelect.value || null })
    });
    const htmlText = await res.text();
    const blob = new Blob([htmlText], { type: "text/html" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "code-diagram.html";
    a.click();
    URL.revokeObjectURL(url);
    showToast("Downloaded standalone code-diagram.html");
  });

  // Boot
  if (window.__PRELOADED_GRAPH__) {
    elEditor.value = window.__PRELOADED_GRAPH__.source_code || "";
    if (state.standalone) {
      $("editor-controls").classList.add("hidden");
      const strip = $("examples-strip");
      if (strip) strip.classList.add("hidden");
      setCodeMode("sync");
    }
    loadGraph(window.__PRELOADED_GRAPH__);
  } else {
    elEditor.value = EXAMPLES.py_orders;
    const firstChip = document.querySelector('.example-chip[data-example="py_orders"]');
    if (firstChip) firstChip.classList.add("active");
    runAnalyze();
  }
})();
