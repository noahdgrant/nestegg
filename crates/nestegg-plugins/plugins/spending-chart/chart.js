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

// The whole month: income, each budget target (spending, then saving and
// investing) and everything added up against the income, for one month. Only
// when a budget plugin provides budget_months; counts money as the Budget page
// does, through the budget's accounts, whichever accounts the chart shows.
let wholeMonth = null; // "2026-12"; starts on this month
let whole = null;

async function loadWhole() {
  const months = await nestegg.query(`SELECT month, base_cents, income_cents FROM i_budget_months ORDER BY month`);
  if (!months.length) return (whole = null);
  const thisMonth = thisMonthKey();
  const list = months.map((m) => m.month);
  if (!list.includes(wholeMonth)) wholeMonth = list.includes(thisMonth) ? thisMonth : list[list.length - 1];
  const m = months.find((r) => r.month === wholeMonth);
  if (!/^\d{4}-\d{2}$/.test(wholeMonth)) throw new Error(`not a month: ${wholeMonth}`);
  const month = wholeMonth;
  // This month's flow per account, leaving out opening balances and changes in
  // an investment's value (they go against an equity account), rolled up into
  // each targeted account or group. The budget's own target wins over amounts
  // other plugins provide, such as a savings goal's.
  const rows = await nestegg.query(`
    WITH RECURSIVE
      sub(top, id) AS (
        SELECT id, id FROM v_accounts
        UNION ALL SELECT sub.top, a.id FROM v_accounts a JOIN sub ON a.parent_id = sub.id
      ),
      per AS MATERIALIZED (
        SELECT p.account_id, SUM(p.value_cents) AS cents FROM i_budget_postings p
        WHERE substr(p.date, 1, 7) = '${month}' AND NOT EXISTS (
          SELECT 1 FROM v_postings e WHERE e.transaction_id = p.transaction_id AND e.account_kind = 'equity')
        GROUP BY p.account_id
      ),
      amt AS (
        SELECT category_id,
          COALESCE(MAX(CASE WHEN source = 'budget' THEN amount_cents END), MAX(amount_cents)) AS amount_cents
        FROM i_budget_amounts WHERE month = '${month}' GROUP BY category_id
      )
    SELECT a.id, a.name, a.path, a.kind, a.parent_id, amt.amount_cents,
      COALESCE((SELECT SUM(per.cents) FROM sub JOIN per ON per.account_id = sub.id WHERE sub.top = a.id), 0) AS actual_cents
    FROM amt JOIN v_accounts a ON a.id = amt.category_id
    ORDER BY a.path`);
  const parents = new Map((await nestegg.query(`SELECT id, parent_id FROM v_accounts`)).map((a) => [a.id, a.parent_id]));
  const [{ cents: spent }] = await nestegg.query(`
    SELECT COALESCE(SUM(p.value_cents), 0) AS cents FROM i_budget_postings p
    WHERE p.account_kind = 'expense' AND substr(p.date, 1, 7) = '${month}' AND NOT EXISTS (
      SELECT 1 FROM v_postings e WHERE e.transaction_id = p.transaction_id AND e.account_kind = 'equity')`);
  // A target inside a group that has one is already counted in the group's.
  const ids = new Set(rows.map((r) => r.id));
  const inside = (r) => {
    for (let p = parents.get(r.id); p != null; p = parents.get(p)) if (ids.has(p)) return true;
    return false;
  };
  const top = rows.filter((r) => !inside(r));
  const labels = nestegg.accountLabels(top);
  for (const r of top) r.name = labels.get(r.id);
  whole = {
    months: list,
    base: m.base_cents,
    income: m.income_cents,
    spending: top.filter((r) => r.kind === "expense"),
    saving: top.filter((r) => r.kind !== "expense"),
    spent,
  };
}

function wholeCard() {
  if (!whole) return null;
  const { spending, saving } = whole;
  const sum = (list, f) => list.reduce((t, c) => t + f(c), 0);
  const unbudgeted = whole.spent - sum(spending, (c) => c.actual_cents);
  const spendBudget = sum(spending, (c) => c.amount_cents);
  const saveBudget = sum(saving, (c) => c.amount_cents);
  const saveActual = sum(saving, (c) => c.actual_cents);
  const allBudget = spendBudget + saveBudget;
  const allActual = whole.spent + saveActual;
  const leftBudget = whole.base - allBudget;
  const leftActual = whole.income - allActual;
  const cell = (cents, cls = "") => el("td", { class: `num ${cls}` }, moneyText(cents));
  const line = (name, budget, actual, cls = "") =>
    el("tr", { class: cls }, el("td", {}, name), budget === null ? el("td", { class: "num muted" }, "—") : cell(budget), cell(actual));
  const heading = (text) => el("tr", { class: "section" }, el("td", { colspan: 3 }, text));
  const left = (cents) => cell(cents, cents < 0 ? "neg-text" : "");
  const i = whole.months.indexOf(wholeMonth);
  const step = (d) => async () => {
    wholeMonth = whole.months[i + d];
    await loadWhole();
    draw();
  };
  return el(
    "div",
    { class: "card stack whole-month" },
    el(
      "div",
      { class: "row" },
      el("h3", { style: "margin:0" }, "The whole month"),
      el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", "aria-label": "Previous month", disabled: i <= 0, onclick: step(-1) }, "‹"),
      el("strong", { class: "whole-month-name" }, monthLabel(wholeMonth, true)),
      el("button", { class: "btn ghost small", "aria-label": "Next month", disabled: i >= whole.months.length - 1, onclick: step(1) }, "›"),
    ),
    el(
      "table",
      { class: "data whole-table" },
      el("colgroup", {}, el("col", { class: "col-name" }), el("col", { class: "col-num" }), el("col", { class: "col-num" })),
      el("thead", {}, el("tr", {}, el("th", {}, ""), el("th", { class: "num" }, "Budget"), el("th", { class: "num" }, "Actual"))),
      el(
        "tbody",
        {},
        line("Income", whole.base, whole.income, "strong"),
        heading("Spending"),
        ...spending.map((c) => line(c.name, c.amount_cents, c.actual_cents)),
        unbudgeted !== 0 ? line("Not budgeted", null, unbudgeted, "muted") : null,
        line("All spending", spendBudget, whole.spent, "strong"),
        saving.length ? heading("Saving and investing") : null,
        ...saving.map((c) => line(c.name, c.amount_cents, c.actual_cents)),
        saving.length ? line("All saving and investing", saveBudget, saveActual, "strong") : null,
      ),
      el(
        "tfoot",
        {},
        line("Everything", allBudget, allActual, "total"),
        el("tr", { class: "total" }, el("td", {}, "Income minus everything"), left(leftBudget), left(leftActual)),
      ),
    ),
    el(
      "div",
      { class: "muted small" },
      leftBudget < 0
        ? `The plan is ${moneyText(-leftBudget)} more than the income.`
        : leftActual < 0
          ? `${wholeMonth < thisMonthKey() ? "" : "So far "}${moneyText(-leftActual)} more ${wholeMonth < thisMonthKey() ? "went" : "has gone"} out than came in.`
          : "Everything fits inside the income.",
    ),
  );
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
  app.replaceChildren(...[head, el("div", { class: "card stack" }, holder, legend()), table(), wholeCard()].filter(Boolean));
  holder.append(chart(holder.clientWidth || 600));
}

async function refresh() {
  await Promise.all([load(), loadWhole()]);
  draw();
}

let resizeTimer;
window.addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => data && draw(), 150);
});
nestegg.ready.then(refresh);
nestegg.onData(refresh);

/** This month as "2026-12". */
function thisMonthKey() {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`;
}
