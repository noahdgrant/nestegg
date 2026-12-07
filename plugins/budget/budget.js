// Budget page: pick a month, set what percent targets are a percent of, and
// give spending categories, groups of them, and accounts you save into a
// target (% of income or a fixed amount, or a range such as 50-60).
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
    el("button", { class: "btn ghost small", "aria-expanded": String(showPlans), onclick: () => ((showPlans = !showPlans), render()) }, "Plans"),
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
  const pct = (cents) => (s.base_cents > 0 ? ` (${Math.round((cents / s.base_cents) * 100)}%)` : "");
  const range = (lo, hi) => (hi > lo ? `${moneyText(lo)}–${moneyText(hi)}` : moneyText(lo));
  const item = (label, value, cls = "") => el("div", {}, el("span", { class: "label" }, label), el("span", { class: `value ${cls}` }, value));
  const left = (s.budgeted_max_cents ?? s.budgeted_cents) - s.spent_cents;
  return el(
    "div",
    { class: "totals" },
    item("Spending budget", `${range(s.budgeted_cents, s.budgeted_max_cents ?? s.budgeted_cents)}${pct(s.budgeted_cents)}`),
    s.saving_target_cents ? item("Saving target", `${moneyText(s.saving_target_cents)}${pct(s.saving_target_cents)}`) : null,
    item("Left to budget", moneyText(s.unbudgeted_cents), s.unbudgeted_cents < 0 ? "neg-text" : ""),
    item("Spent", moneyText(s.spent_cents)),
    item("Left to spend", moneyText(left), left < 0 ? "neg-text" : ""),
    s.saving_target_cents ? item("Saved", moneyText(s.saved_cents)) : null,
  );
}

/** "50-60" or "50–60" -> [50, 60]; "12.5" -> [12.5, null]. */
function parseTarget(raw, unit) {
  const parts = raw.split(/\s*[-–—]\s*|\s+to\s+/).filter((p) => p !== "");
  if (parts.length < 1 || parts.length > 2) return null;
  const one = (p) => {
    if (unit === "percent") {
      const v = Number(p.replace("%", ""));
      return Number.isFinite(v) ? v : null;
    }
    return parseMoney(p);
  };
  const vals = parts.map(one);
  if (vals.some((v) => v === null)) return null;
  return [vals[0], vals[1] ?? null];
}

function shownTarget(c) {
  const f = (v) => (c.kind === "percent" ? String(v) : (v / 100).toFixed(2));
  if (c.kind !== "percent" && c.kind !== "fixed") return "";
  return c.max != null ? `${f(c.value)}–${f(c.max)}` : f(c.value);
}

function targetCell(c, byId) {
  if (c.uncategorized) return el("td", { class: "muted" }, "Not budgeted");
  if (c.within != null) return el("td", { class: "muted" }, `Counted in ${byId.get(c.within)?.name ?? "its group"}`);
  const unit = el(
    "select",
    { "aria-label": `${c.name} target unit` },
    el("option", { value: "percent", selected: c.kind !== "fixed" }, "% of income"),
    el("option", { value: "fixed", selected: c.kind === "fixed" }, "$ per month"),
  );
  const input = el("input", {
    "aria-label": `${c.name} target`,
    title: "A number, or a range such as 50-60",
    value: shownTarget(c),
    placeholder: "—",
    inputmode: "decimal",
  });
  const save = () => {
    const raw = input.value.trim();
    if (raw === "") {
      if (c.kind) run("clear_target", scoped({ category_id: c.category_id }));
      else if (pending.delete(c.category_id)) render();
      return;
    }
    const parsed = parseTarget(raw, unit.value);
    if (!parsed) return nestegg.toast(`"${raw}" is not ${unit.value === "percent" ? "a percent" : "an amount"} or a range like 50-60`, "error");
    const [value, max] = parsed;
    run("set_target", scoped({ category_id: c.category_id, kind: unit.value, value, max }));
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

const amountText = (lo, hi) => (hi != null && hi > lo ? `${moneyText(lo)}–${moneyText(hi)}` : moneyText(lo));

function nameCell(c) {
  return el("td", { style: `padding-left:${12 + c.depth * 18}px`, class: c.group ? "group-name" : "" }, c.name);
}

function row(c, byId) {
  const low = c.amount_cents;
  const limit = c.max_cents ?? low; // over the top of a range is over budget
  const spent = c.spent_cents;
  const left = limit == null ? null : limit - spent;
  const ratio = limit > 0 ? Math.min(1, spent / limit) : spent > 0 && limit === 0 ? 1 : 0;
  const over = limit != null && spent > limit;
  return el(
    "tr",
    { class: c.group ? "group" : "" },
    nameCell(c),
    targetCell(c, byId),
    el("td", { class: "num" }, low == null ? el("span", { class: "muted" }, "—") : amountText(low, c.max_cents)),
    el("td", { class: "num" }, money(spent)),
    el("td", { class: "num" }, left == null ? "" : el("span", { class: left < 0 ? "neg-text amount" : "amount" }, moneyText(left))),
    el(
      "td",
      { class: "bar-cell" },
      limit == null ? null : el("div", { class: `bar${over ? " over" : ""}`, title: `${Math.round((spent / Math.max(limit, 1)) * 100)}% spent` },
        el("span", { style: `width:${(ratio * 100).toFixed(1)}%` })),
    ),
  );
}

function savingRow(c, byId) {
  const goal = c.amount_cents;
  const saved = c.saved_cents;
  const short = goal == null ? null : Math.max(0, goal - saved);
  const ratio = goal > 0 ? Math.max(0, Math.min(1, saved / goal)) : goal === 0 ? 1 : 0;
  return el(
    "tr",
    { class: c.group ? "group" : "" },
    nameCell(c),
    targetCell(c, byId),
    el("td", { class: "num" }, goal == null ? el("span", { class: "muted" }, "—") : amountText(goal, c.max_cents)),
    el("td", { class: "num" }, money(saved)),
    el("td", { class: "num" }, short == null ? "" : short === 0 ? el("span", { class: "muted" }, "Done") : moneyText(short)),
    el(
      "td",
      { class: "bar-cell" },
      goal == null ? null : el("div", { class: `bar saving${ratio >= 1 ? " done" : ""}`, title: `${Math.round(ratio * 100)}% saved` },
        el("span", { style: `width:${(ratio * 100).toFixed(1)}%` })),
    ),
  );
}

/** Accounts with a saving target, what's inside them, and ones being added. */
function savingSection(s, byId) {
  const targeted = new Set(s.saving.filter((c) => c.kind || pending.has(c.category_id)).map((c) => c.category_id));
  const inTargeted = (c) => {
    for (let p = c; p; p = byId.get(p.parent_id)) if (targeted.has(p.category_id)) return true;
    return false;
  };
  const shown = s.saving.filter(inTargeted);
  const choices = s.saving.filter((c) => !inTargeted(c) && !c.kind);
  const add = el(
    "select",
    { "aria-label": "Add a saving target" },
    el("option", { value: "" }, "Add an account you save into…"),
    choices.map((c) => el("option", { value: String(c.category_id) }, `${"  ".repeat(c.depth)}${c.name}`)),
  );
  add.addEventListener("change", () => {
    if (!add.value) return;
    pending.add(Number(add.value));
    render().then(() => document.querySelector(`input[aria-label="${CSS.escape(byId.get(Number(add.value)).name)} target"]`)?.focus());
  });
  return [
    el("h3", { style: "margin:8px 0 0" }, "Saving"),
    shown.length
      ? el(
          "table",
          { class: "data" },
          el("thead", {}, el("tr", {},
            el("th", {}, "Account"), el("th", {}, "Target"), el("th", { class: "num" }, "Goal"),
            el("th", { class: "num" }, "Saved"), el("th", { class: "num" }, "Still to save"), el("th", {}, ""))),
          el("tbody", {}, shown.map((c) => savingRow(c, byId))),
        )
      : el("p", { class: "muted", style: "margin:0" }, "Set aside part of your income for savings, investments or paying down debt. Saved is the money moved into the account this month."),
    choices.length ? el("div", {}, add) : null,
  ];
}

const pctText = (lo, hi) => (hi != null && hi > lo ? `${lo}–${hi}%` : `${lo}%`);

/** Plans (plugins providing budget_plans) to start from. */
function plansCard(p) {
  if (p.plans.length === 0) {
    return el("div", { class: "card" }, el("strong", {}, "No budget plans installed"),
      el("p", { class: "muted", style: "margin:4px 0 0" }, "A plan is a plugin that sets up groups and targets for a way of budgeting. Ask your agent to write one, or turn one on from Plugins."));
  }
  return el(
    "div",
    { class: "card stack" },
    el("div", { class: "row" }, el("strong", {}, "Start from a plan"), el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", "aria-label": "Close plans", onclick: () => ((showPlans = false), render()) }, "×")),
    el("p", { class: "muted", style: "margin:0" },
      "A plan adds a group for each part of it, with its target. Nothing you have is renamed, moved or deleted, and Undo takes it all back."),
    el("div", { class: "plans" }, p.plans.map((plan) => {
      const inUse = p.applied?.plan_id === plan.plan_id;
      return el(
        "div",
        { class: "plan" },
        el("div", { class: "row" }, el("strong", {}, plan.name), inUse ? el("span", { class: "chip" }, "In use") : null),
        el("p", { style: "margin:4px 0" }, plan.description),
        el("ul", {}, plan.items.map((it) =>
          el("li", {}, el("strong", {}, it.item), ` ${pctText(it.min_percent, it.max_percent)} `,
            el("span", { class: "muted" }, it.side === "saving" ? "saved" : "spent"), el("br"), el("span", { class: "muted small" }, it.about)))),
        el("p", { class: "muted small", style: "margin:4px 0 8px" }, plan.credit),
        el("button", { class: `btn${inUse ? " ghost" : ""}`, onclick: async () => {
          try {
            const r = await nestegg.command("apply_plan", { plan_id: plan.plan_id });
            showPlans = false;
            nestegg.toast(r.created.length ? `Added ${r.created.join(", ")}` : `${plan.name} targets set`);
          } catch (e) {
            nestegg.toast(e.message, "error");
          }
        } }, inUse ? "Apply again" : "Use this plan"),
      );
    })),
  );
}

/** After a plan is applied: move existing categories and accounts into its groups. */
function sortingCard(s, p) {
  const plan = p.applied;
  if (!plan || plan.sorting !== "open") return null;
  const groupIds = new Set(Object.values(plan.groups));
  const all = [...s.categories, ...s.saving];
  const groupsOf = (side) =>
    Object.entries(plan.groups)
      .map(([item, id]) => ({ item, id, row: all.find((c) => c.category_id === id) }))
      .filter((g) => g.row && (g.row.account_kind === "expense") === (side === "spending"));
  const loose = (list) => list.filter((c) => c.depth === 0 && !groupIds.has(c.category_id) && !c.uncategorized && c.used);
  const sections = [
    ["spending", "Spending categories", loose(s.categories)],
    ["saving", "Accounts you save into (leave your everyday accounts where they are)", loose(s.saving)],
  ].filter(([side, , list]) => list.length && groupsOf(side).length);
  if (sections.length === 0) return null;
  const pick = (c, side) => {
    const sel = el(
      "select",
      { "aria-label": `Group for ${c.name}` },
      el("option", { value: "" }, "Leave where it is"),
      groupsOf(side).map((g) => el("option", { value: String(g.id) }, g.item)),
    );
    sel.addEventListener("change", () => sel.value && run("assign", { category_id: c.category_id, group_id: Number(sel.value) }));
    return el("div", { class: "sort-row" }, el("span", {}, c.name), sel);
  };
  return el(
    "div",
    { class: "card stack" },
    el("div", { class: "row" }, el("strong", {}, `Sort what you have into ${plan.name}`), el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", onclick: () => run("dismiss_sorting", {}) }, "Done sorting")),
    sections.map(([side, title, list]) =>
      el("div", { class: "stack", style: "gap:4px" }, el("span", { class: "muted small" }, title), list.map((c) => pick(c, side)))),
  );
}

async function render() {
  const app = document.getElementById("app");
  let s;
  let p;
  try {
    [s, p] = await Promise.all([nestegg.command("summary", { month }), nestegg.command("plans", {})]);
  } catch (e) {
    app.replaceChildren(header(), el("div", { class: "empty" }, e.message));
    return;
  }
  // Same-named accounts get enough of their path to tell apart.
  const all = [...s.categories, ...s.saving];
  const labels = nestegg.accountLabels(all.map((c) => ({ id: c.category_id, path: c.path })));
  for (const c of all) c.name = labels.get(c.category_id);
  const byId = new Map(all.map((c) => [c.category_id, c]));
  for (const c of s.saving) if (c.kind) pending.delete(c.category_id);
  const noTargets = ![...s.categories, ...s.saving].some((c) => c.kind);
  const plans = showPlans || (noTargets && !p.applied && p.plans.length) ? plansCard(p) : null;
  if (s.categories.filter((c) => !c.uncategorized).length === 0) {
    app.replaceChildren(header(), plans ?? "", el("div", { class: "empty" }, "No spending categories yet. Add one from the Accounts page, or start from a plan."));
    return;
  }
  // Categories never spent from and without a target stay out of the way, and
  // so do groups with nothing shown inside.
  const isUnused = (c) => !c.used && c.kind === null && !c.uncategorized && c.within === null &&
    !s.categories.some((d) => d.kind !== null && d.path.startsWith(`${c.path}:`));
  const unused = s.categories.filter(isUnused);
  const shown = showUnused ? s.categories : s.categories.filter((c) => !isUnused(c));
  app.replaceChildren(
    header(),
    plans ?? "",
    sortingCard(s, p) ?? "",
    incomeCard(s),
    totals(s),
    el("h3", { style: "margin:8px 0 0" }, "Spending"),
    el(
      "table",
      { class: "data" },
      el("thead", {}, el("tr", {},
        el("th", {}, "Category"), el("th", {}, "Target"), el("th", { class: "num" }, "Budget"),
        el("th", { class: "num" }, "Spent"), el("th", { class: "num" }, "Left"), el("th", {}, ""))),
      el("tbody", {}, shown.map((c) => row(c, byId))),
    ),
    unused.length || showUnused
      ? el(
          "button",
          { class: "btn ghost small muted", onclick: () => ((showUnused = !showUnused), render()) },
          showUnused ? "Hide unused categories" : `Show ${unused.length} unused categor${unused.length === 1 ? "y" : "ies"}`,
        )
      : "",
    ...savingSection(s, byId),
  );
}

// Categories never spent from and without a target stay out of the way.
let showUnused = false;
// The plan chooser; it also shows by itself while nothing has a target.
let showPlans = false;
// Saving accounts picked from "Add" that don't have a target yet.
const pending = new Set();

nestegg.ready.then(render);
nestegg.onData(render);
