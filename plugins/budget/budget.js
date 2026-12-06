// Budget page: pick a month, set what percent targets are a percent of, and
// give each spending category a target (% of income or a fixed amount).
"use strict";
const { el, money, moneyText, parseMoney } = nestegg;

const today = new Date();
let month = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, "0")}`;
let scope = "all"; // "all": edits apply to every month; "month": only this one

const monthName = (m) => {
  const [y, mo] = m.split("-").map(Number);
  return new Date(y, mo - 1, 1).toLocaleDateString(undefined, { month: "long", year: "numeric" });
};
const shortMonth = (m) => {
  const [y, mo] = m.split("-").map(Number);
  return new Date(y, mo - 1, 1).toLocaleDateString(undefined, { month: "short" });
};
const shift = (m, by) => {
  const [y, mo] = m.split("-").map(Number);
  const d = new Date(y, mo - 1 + by, 1);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
};

async function run(command, args) {
  try {
    await nestegg.command(command, args);
  } catch (e) {
    nestegg.toast(e.message, "error");
  }
}
const scoped = (args) => (scope === "month" ? { ...args, month } : args);

function header() {
  const seg = el(
    "div",
    { class: "seg", role: "group", "aria-label": "Changes apply to" },
    el("button", { "aria-pressed": String(scope === "all"), onclick: () => ((scope = "all"), render()) }, "Every month"),
    el("button", { "aria-pressed": String(scope === "month"), onclick: () => ((scope = "month"), render()) }, `${shortMonth(month)} only`),
  );
  return el(
    "div",
    { class: "row" },
    el("h2", { style: "margin:0" }, "Budget"),
    el(
      "div",
      { class: "month-nav" },
      el("button", { class: "btn ghost small", "aria-label": "Previous month", onclick: () => ((month = shift(month, -1)), render()) }, "‹"),
      el("strong", {}, monthName(month)),
      el("button", { class: "btn ghost small", "aria-label": "Next month", onclick: () => ((month = shift(month, 1)), render()) }, "›"),
    ),
    el("div", { class: "spacer" }),
    el("span", { class: "muted", style: "font-size:12px" }, "Changes apply to"),
    seg,
  );
}

function incomeCard(s) {
  const base = el(
    "select",
    { "aria-label": "Income base" },
    el("option", { value: "last_month", selected: s.income_base === "last_month" }, "Last month's income"),
    el("option", { value: "this_month", selected: s.income_base === "this_month" }, "This month's income"),
    el("option", { value: "planned", selected: s.income_base === "planned" }, "A planned amount"),
  );
  const planned = el("input", {
    "aria-label": "Planned income",
    placeholder: "0.00",
    value: s.planned_cents != null ? (s.planned_cents / 100).toFixed(2) : "",
    style: `width:110px;text-align:right;${s.income_base === "planned" ? "" : "display:none"}`,
  });
  const save = () => {
    const args = { base: base.value };
    if (base.value === "planned") {
      const cents = parseMoney(planned.value);
      if (cents === null) {
        planned.style.display = "";
        planned.focus();
        return;
      }
      args.planned_cents = cents;
    }
    run("set_income", { ...args, month: scope === "month" ? month : "default" });
  };
  base.addEventListener("change", () => {
    if (base.value === "planned" && parseMoney(planned.value) === null) {
      planned.style.display = "";
      planned.focus();
    } else save();
  });
  planned.addEventListener("change", save);
  return el(
    "div",
    { class: "card row" },
    el("strong", {}, "Percent targets are a percent of"),
    base,
    planned,
    el("span", {}, "= ", money(s.base_cents)),
    s.income_base_this_month_only
      ? el("span", { class: "chip" }, `${shortMonth(month)} only `,
          el("button", { class: "btn ghost small", "aria-label": "Use the usual income base", onclick: () => run("clear_income", { month }) }, "×"))
      : null,
    el("span", { class: "spacer" }),
    el("span", { class: "muted" }, `Income received in ${shortMonth(month)}: `, money(s.income_actual_cents)),
  );
}

function totals(s) {
  const pct = s.base_cents > 0 ? ` (${Math.round((s.budgeted_cents / s.base_cents) * 100)}%)` : "";
  const item = (label, value, cls = "") => el("div", {}, el("span", { class: "label" }, label), el("span", { class: `value ${cls}` }, value));
  return el(
    "div",
    { class: "totals" },
    item("Budgeted", `${moneyText(s.budgeted_cents)}${pct}`),
    item("Left to budget", moneyText(s.unbudgeted_cents), s.unbudgeted_cents < 0 ? "neg-text" : ""),
    item("Spent", moneyText(s.spent_cents)),
    item("Left to spend", moneyText(s.budgeted_cents - s.spent_cents), s.budgeted_cents - s.spent_cents < 0 ? "neg-text" : ""),
  );
}

function targetCell(c) {
  if (c.uncategorized) return el("td", { class: "muted" }, "Not budgeted");
  const unit = el(
    "select",
    { "aria-label": `${c.name} target unit` },
    el("option", { value: "percent", selected: c.kind !== "fixed" }, "% of income"),
    el("option", { value: "fixed", selected: c.kind === "fixed" }, "$ per month"),
  );
  const shown = c.kind === "percent" ? String(c.value) : c.kind === "fixed" ? (c.value / 100).toFixed(2) : "";
  const input = el("input", { "aria-label": `${c.name} target`, value: shown, placeholder: "—", inputmode: "decimal" });
  const save = () => {
    const raw = input.value.trim();
    if (raw === "") {
      if (c.kind) run("clear_target", scoped({ category_id: c.category_id }));
      return;
    }
    let value;
    if (unit.value === "percent") {
      value = Number(raw.replace("%", ""));
      if (!Number.isFinite(value)) return nestegg.toast(`"${raw}" is not a percent`, "error");
    } else {
      value = parseMoney(raw);
      if (value === null) return nestegg.toast(`"${raw}" is not an amount`, "error");
    }
    run("set_target", scoped({ category_id: c.category_id, kind: unit.value, value }));
  };
  input.addEventListener("change", save);
  unit.addEventListener("change", () => input.value.trim() !== "" && save());
  return el(
    "td",
    {},
    el("span", { class: "target" }, input, unit),
    c.this_month_only
      ? el("span", { class: "chip", style: "margin-left:6px" }, `${shortMonth(month)} only `,
          el("button", { class: "btn ghost small", "aria-label": `Use the usual ${c.name} target`, onclick: () => run("clear_target", { category_id: c.category_id, month }) }, "×"))
      : null,
  );
}

function row(c) {
  const budget = c.amount_cents;
  const left = budget == null ? null : budget - c.spent_cents;
  const ratio = budget > 0 ? Math.min(1, c.spent_cents / budget) : c.spent_cents > 0 && budget === 0 ? 1 : 0;
  const over = budget != null && c.spent_cents > budget;
  return el(
    "tr",
    {},
    el("td", {}, c.name),
    targetCell(c),
    el("td", { class: "num" }, budget == null ? el("span", { class: "muted" }, "—") : money(budget)),
    el("td", { class: "num" }, money(c.spent_cents)),
    el("td", { class: "num" }, left == null ? "" : el("span", { class: left < 0 ? "neg-text amount" : "amount" }, moneyText(left))),
    el(
      "td",
      { class: "bar-cell" },
      budget == null ? null : el("div", { class: `bar${over ? " over" : ""}`, title: `${Math.round((c.spent_cents / Math.max(budget, 1)) * 100)}% spent` },
        el("span", { style: `width:${(ratio * 100).toFixed(1)}%` })),
    ),
  );
}

async function render() {
  const app = document.getElementById("app");
  let s;
  try {
    s = await nestegg.command("summary", { month });
  } catch (e) {
    app.replaceChildren(header(), el("div", { class: "empty" }, e.message));
    return;
  }
  // Same-named categories get enough of their path to tell apart.
  const labels = nestegg.accountLabels(s.categories.map((c) => ({ id: c.category_id, path: c.path })));
  for (const c of s.categories) c.name = labels.get(c.category_id);
  if (s.categories.filter((c) => !c.uncategorized).length === 0) {
    app.replaceChildren(header(), el("div", { class: "empty" }, "No spending categories yet. Add one from the Accounts page."));
    return;
  }
  const isUnused = (c) => !c.used && c.kind === null && !c.uncategorized;
  const unused = s.categories.filter(isUnused);
  const shown = showUnused ? s.categories : s.categories.filter((c) => !isUnused(c));
  app.replaceChildren(
    header(),
    incomeCard(s),
    totals(s),
    el(
      "table",
      { class: "data" },
      el("thead", {}, el("tr", {},
        el("th", {}, "Category"), el("th", {}, "Target"), el("th", { class: "num" }, "Budget"),
        el("th", { class: "num" }, "Spent"), el("th", { class: "num" }, "Left"), el("th", {}, ""))),
      el("tbody", {}, shown.map(row)),
    ),
    unused.length || showUnused
      ? el(
          "button",
          { class: "btn ghost small muted", onclick: () => ((showUnused = !showUnused), render()) },
          showUnused ? "Hide unused categories" : `Show ${unused.length} unused categor${unused.length === 1 ? "y" : "ies"}`,
        )
      : "",
  );
}

// Categories never spent from and without a target stay out of the way.
let showUnused = false;

nestegg.ready.then(render);
nestegg.onData(render);
