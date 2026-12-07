// Spending chart: stacked bars of spending per month by category, the month's
// total budget as a dashed line when i_budget_amounts has one, and a table.
// Click a legend entry to hide a category; the scale follows what's shown.
"use strict";
const { el, svg, money, moneyText } = nestegg;

const HEIGHT = 300;
const MARGIN = { top: 24, right: 8, bottom: 28, left: 56 };
const SLOTS = 8;
let range = 12; // months shown; 0 = all
// When a budget covers only some accounts: "budget" shows spending through
// those, "all" shows everything.
let accounts = "budget";
// "category": each category; "group": each top-level group, such as a plan's
// Fixed costs or Giving. Starts on groups when there are any.
let level = null;
const hidden = new Set();
let data = null;
let otherOpen = false; // the table's Other row shows its categories

const monthLabel = (m, withYear) => {
  const [y, mo] = m.split("-").map(Number);
  return new Date(y, mo - 1, 1).toLocaleDateString(undefined, withYear ? { month: "short", year: "numeric" } : { month: "short" });
};
const shortMoney = (cents) => {
  const d = nestegg.units(cents);
  if (Math.abs(d) >= 1000) return `$${(d / 1000).toFixed(d % 1000 === 0 ? 0 : 1)}k`;
  return `$${Math.round(d)}`;
};

/** A "nice" axis maximum and step (1, 2, 2.5 or 5 × 10^n) for about 5 ticks. */
function niceScale(max) {
  if (max <= 0) return { top: 10000, step: 2000 };
  const raw = max / 5;
  const pow = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((f) => f * pow).find((s) => s >= raw);
  return { top: Math.ceil(max / step) * step, step };
}

async function load() {
  const [{ n: chosen }] = await nestegg.query(`SELECT COUNT(*) AS n FROM i_budget_accounts WHERE chosen = 1`);
  const scoped = chosen > 0 && accounts === "budget";
  const raw = await nestegg.query(`
    SELECT substr(p.date, 1, 7) AS month, p.account_id AS category_id, p.account_name AS name,
           a.path, a.system_key = 'uncategorized' AS uncategorized, SUM(p.value_cents) AS cents
    FROM ${scoped ? "i_budget_postings" : "v_postings"} p JOIN v_accounts a ON a.id = p.account_id
    WHERE p.account_kind = 'expense'
    GROUP BY 1, 2 ORDER BY 1`);
  const tops = await nestegg.query(`
    SELECT a.id, a.name, a.system_key = 'uncategorized' AS uncategorized,
           EXISTS (SELECT 1 FROM v_accounts c WHERE c.parent_id = a.id AND c.archived = 0) AS is_group
    FROM v_accounts a WHERE a.kind = 'expense' AND a.parent_id IS NULL`);
  const hasGroups = tops.some((t) => t.is_group);
  if (level === null) level = hasGroups ? "group" : "category";
  let rows = raw;
  if (level === "group") {
    // Roll each category up into its top-level group.
    const byName = new Map(tops.map((t) => [t.name, t]));
    const sums = new Map();
    for (const r of raw) {
      const top = byName.get(r.path.split(":")[0]);
      const id = top?.id ?? r.category_id;
      const k = `${r.month}|${id}`;
      const row = sums.get(k) ?? { month: r.month, category_id: id, name: top?.name ?? r.name, path: top?.name ?? r.path,
        uncategorized: top ? top.uncategorized : r.uncategorized, cents: 0 };
      row.cents += r.cents;
      sums.set(k, row);
    }
    rows = [...sums.values()];
  }
  // Several budget plugins could provide amounts; take the largest per category.
  const budgets = await nestegg.query(`
    SELECT month, SUM(amount_cents) AS cents FROM (
      -- Spending only (a budget can also have savings targets), at the top of a range.
      SELECT b.month, b.category_id, MAX(COALESCE(b.max_cents, b.amount_cents)) AS amount_cents
      FROM i_budget_amounts b JOIN v_accounts a ON a.id = b.category_id AND a.kind = 'expense'
      GROUP BY 1, 2
    ) GROUP BY 1`);
  let months = [...new Set(rows.map((r) => r.month))].sort();
  if (range && months.length > range) months = months.slice(-range);
  const shown = rows.filter((r) => months.includes(r.month));

  // Categories by total spend, Uncategorized last; past 8, the rest are "Other".
  const totals = new Map();
  for (const r of shown) {
    const t = totals.get(r.category_id) ?? { id: r.category_id, name: r.name, path: r.path, uncategorized: !!r.uncategorized, cents: 0 };
    t.cents += r.cents;
    totals.set(r.category_id, t);
  }
  // Same-named categories (two "Wealthsimple"s) get enough path to tell apart.
  const labels = nestegg.accountLabels([...totals.values()]);
  for (const t of totals.values()) t.name = labels.get(t.id);
  let cats = [...totals.values()].sort((a, b) => a.uncategorized - b.uncategorized || b.cents - a.cents);
  const other = cats.length > SLOTS ? cats.slice(SLOTS - 1) : [];
  if (other.length) {
    const ids = new Set(other.map((c) => c.id));
    cats = [...cats.slice(0, SLOTS - 1), { id: "other", name: `Other (${other.length})`, ids, cents: 0 }];
  }
  cats.forEach((c, i) => (c.color = `var(--series-${i + 1})`));
  const key = (r) => (other.some((c) => c.id === r.category_id) ? "other" : r.category_id);
  const cell = new Map(); // `${month}|${cat}` -> cents
  const otherCell = new Map(); // `${month}|${category_id}` -> cents, for the categories in Other
  for (const r of shown) {
    const k = `${r.month}|${key(r)}`;
    cell.set(k, (cell.get(k) ?? 0) + r.cents);
    if (key(r) === "other") otherCell.set(`${r.month}|${r.category_id}`, (otherCell.get(`${r.month}|${r.category_id}`) ?? 0) + r.cents);
  }
  const budget = new Map(budgets.map((b) => [b.month, b.cents]));
  data = { months, cats, cell, other, otherCell, budget, hasBudget: months.some((m) => budget.has(m)), chosen: chosen > 0, hasGroups };
}

function legend() {
  return el(
    "div",
    { class: "legend" },
    data.cats.map((c) =>
      el(
        "button",
        {
          "aria-pressed": String(!hidden.has(c.id)),
          title: hidden.has(c.id) ? `Show ${c.name}` : `Hide ${c.name}`,
          onclick: () => {
            hidden.has(c.id) ? hidden.delete(c.id) : hidden.add(c.id);
            draw();
          },
        },
        el("span", { class: "swatch", style: `background:${c.color}` }),
        c.name,
      ),
    ),
    data.hasBudget ? el("span", { class: "row", style: "gap:6px;font-size:13px" }, el("span", { class: "budget-key" }), "Budget") : null,
  );
}

function chart(width) {
  const { months, cats, cell, budget } = data;
  const visible = cats.filter((c) => !hidden.has(c.id));
  const stackOf = (m) => visible.reduce((s, c) => s + (cell.get(`${m}|${c.id}`) ?? 0), 0);
  // Budget lines only make sense when every category is shown.
  const showBudget = data.hasBudget && hidden.size === 0;
  const max = Math.max(0, ...months.map(stackOf), ...(showBudget ? months.map((m) => budget.get(m) ?? 0) : []));
  const { top, step } = niceScale(max);
  const plotW = width - MARGIN.left - MARGIN.right;
  const plotH = HEIGHT - MARGIN.top - MARGIN.bottom;
  const y = (cents) => MARGIN.top + plotH - (cents / top) * plotH;
  const band = plotW / months.length;
  const barW = Math.min(64, band * 0.6);
  const withYear = new Set(months.map((m) => m.slice(0, 4))).size > 1;

  const parts = [];
  for (let v = 0; v <= top + 1; v += step) {
    parts.push(svg("line", { class: "grid", x1: MARGIN.left, x2: width - MARGIN.right, y1: y(v), y2: y(v) }));
    parts.push(svg("text", { x: MARGIN.left - 8, y: y(v) + 4, "text-anchor": "end" }, shortMoney(v)));
  }
  months.forEach((m, i) => {
    const x = MARGIN.left + band * i + (band - barW) / 2;
    let acc = 0;
    for (const c of visible) {
      const cents = cell.get(`${m}|${c.id}`) ?? 0;
      if (cents <= 0) continue;
      const y0 = y(acc);
      const y1 = y(acc + cents);
      // A 2px gap between segments, as long as the segment stays visible.
      const h = Math.max(1, y0 - y1 - (y0 - y1 > 3 ? 2 : 0));
      parts.push(
        svg("rect", { x, y: y1, width: barW, height: h, fill: c.color, rx: 2 },
          svg("title", {}, `${c.name}, ${monthLabel(m, true)}: ${moneyText(cents)}`)),
      );
      acc += cents;
    }
    const b = budget.get(m);
    const lineY = showBudget && b != null ? y(b) : Infinity;
    if (acc > 0) {
      // Above the bar, and above the budget line when that's higher.
      parts.push(svg("text", { class: "total", x: x + barW / 2, y: Math.min(y(acc), lineY) - 6, "text-anchor": "middle" }, moneyText(acc)));
    }
    if (showBudget && b != null) {
      parts.push(
        svg("line", { class: "budget", x1: x - 6, x2: x + barW + 6, y1: y(b), y2: y(b) },
          svg("title", {}, `Budget, ${monthLabel(m, true)}: ${moneyText(b)}`)),
      );
    }
    parts.push(svg("text", { x: x + barW / 2, y: HEIGHT - 8, "text-anchor": "middle" }, monthLabel(m, withYear)));
  });
  return svg("svg", { width, height: HEIGHT, role: "img", "aria-label": "Monthly spending by category" }, parts);
}

function table() {
  const { months, cats, cell, other, otherCell, budget, hasBudget } = data;
  const head = el("tr", {}, el("th", {}, "Category"), months.map((m) => el("th", { class: "num" }, monthLabel(m, true))), el("th", { class: "num" }, "Total"));
  const body = cats.flatMap((c) => {
    const vals = months.map((m) => cell.get(`${m}|${c.id}`) ?? 0);
    const isOther = c.id === "other";
    // Other is a stand-in for the chart's colours; in the table it opens to
    // show the categories inside it.
    const name = isOther
      ? el("button", {
          class: "other-toggle",
          "aria-expanded": String(otherOpen),
          title: otherOpen ? "Hide the categories in Other" : "Show the categories in Other",
          onclick: () => ((otherOpen = !otherOpen), draw()),
        }, `${otherOpen ? "▾" : "▸"} ${c.name}`)
      : c.name;
    const rows = [el("tr", {},
      el("td", {}, el("span", { class: "row", style: "gap:6px" }, el("span", { class: "swatch", style: `background:${c.color}` }), name)),
      vals.map((v) => el("td", { class: "num" }, money(v))),
      el("td", { class: "num" }, money(vals.reduce((a, b) => a + b, 0))))];
    if (isOther && otherOpen) {
      for (const o of other) {
        const ov = months.map((m) => otherCell.get(`${m}|${o.id}`) ?? 0);
        rows.push(el("tr", { class: "other-item" },
          el("td", {}, o.name),
          ov.map((v) => el("td", { class: "num" }, v ? money(v) : "")),
          el("td", { class: "num" }, money(ov.reduce((a, b) => a + b, 0)))));
      }
    }
    return rows;
  });
  const monthTotals = months.map((m) => cats.reduce((s, c) => s + (cell.get(`${m}|${c.id}`) ?? 0), 0));
  const rows = [...body, el("tr", {}, el("td", {}, el("strong", {}, "Total")),
    monthTotals.map((v) => el("td", { class: "num" }, el("strong", {}, money(v)))),
    el("td", { class: "num" }, el("strong", {}, money(monthTotals.reduce((a, b) => a + b, 0)))))];
  if (hasBudget) {
    const b = months.map((m) => budget.get(m));
    rows.push(el("tr", {}, el("td", { class: "muted" }, "Budget"),
      b.map((v) => el("td", { class: "num muted" }, v == null ? "—" : moneyText(v))),
      el("td", { class: "num muted" }, moneyText(b.reduce((a, v) => a + (v ?? 0), 0)))));
  }
  return el("div", { class: "table-wrap" }, el("table", { class: "data" }, el("thead", {}, head), el("tbody", {}, rows)));
}

function draw() {
  const app = document.getElementById("app");
  const picker = el(
    "select",
    { "aria-label": "Months shown", onchange: async (e) => ((range = Number(e.target.value)), await load(), draw()) },
    [6, 12, 0].map((n) => el("option", { value: n, selected: n === range }, n ? `Last ${n} months` : "All months")),
  );
  const which = data.chosen
    ? el(
        "select",
        { "aria-label": "Accounts shown", onchange: async (e) => ((accounts = e.target.value), await load(), draw()) },
        el("option", { value: "budget", selected: accounts === "budget" }, "Budget accounts"),
        el("option", { value: "all", selected: accounts === "all" }, "All accounts"),
      )
    : null;
  const by = data.hasGroups
    ? el(
        "select",
        { "aria-label": "Show spending by", onchange: async (e) => ((level = e.target.value), hidden.clear(), await load(), draw()) },
        el("option", { value: "group", selected: level === "group" }, "By group"),
        el("option", { value: "category", selected: level === "category" }, "By category"),
      )
    : null;
  const title = level === "group" ? "Spending by group" : "Spending by category";
  const head = el("div", { class: "row" }, el("h2", { style: "margin:0" }, title), el("span", { class: "spacer" }), by, which, picker);
  if (!data.months.length) {
    app.replaceChildren(head, el("div", { class: "empty" }, "No spending yet. Import a bank file or add transactions."));
    return;
  }
  const holder = el("div", { id: "chart" });
  app.replaceChildren(head, el("div", { class: "card stack" }, holder, legend()), table());
  holder.append(chart(holder.clientWidth || 600));
}

async function refresh() {
  await load();
  draw();
}

let resizeTimer;
window.addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => data && draw(), 150);
});
nestegg.ready.then(refresh);
nestegg.onData(refresh);
