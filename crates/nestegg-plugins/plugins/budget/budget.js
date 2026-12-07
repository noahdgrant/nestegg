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
    value: s.planned_cents != null ? nestegg.amountText(s.planned_cents) : "",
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

/**
 * The whole month on one card: income, every spending group and every saving
 * or investing account with a target, then everything added up against the
 * income, so it's plain whether the month's plans fit inside what comes in.
 */
function wholeMonth(s) {
  const top = (list) => list.filter((c) => c.amount_cents !== null && c.within === null);
  const spending = top(s.categories);
  const saving = top(s.saving);
  const sum = (list, f) => list.reduce((t, c) => t + (f(c) ?? 0), 0);
  // Spending outside any target still came out of this month's income.
  const unbudgeted = s.spent_cents - sum(spending, (c) => c.spent_cents);
  const spendBudget = sum(spending, (c) => c.amount_cents);
  const spendActual = s.spent_cents;
  const saveBudget = sum(saving, (c) => c.amount_cents);
  const saveActual = sum(saving, (c) => c.saved_cents);
  const allBudget = spendBudget + saveBudget;
  const allActual = spendActual + saveActual;
  const leftBudget = s.base_cents - allBudget;
  const leftActual = s.income_actual_cents - allActual;
  const money = (cents, cls = "") => el("td", { class: `num ${cls}` }, moneyText(cents));
  const line = (name, budget, actual, cls = "") =>
    el("tr", { class: cls }, el("td", {}, name), budget === null ? el("td", { class: "num muted" }, "—") : money(budget), money(actual));
  const heading = (text) => el("tr", { class: "section" }, el("td", { colspan: 3 }, text));
  const left = (cents) => money(cents, cents < 0 ? "neg-text" : "");
  return el(
    "div",
    { class: "card stack whole-month" },
    el("h3", { style: "margin:0" }, "The whole month"),
    el(
      "table",
      { class: "data whole-table" },
      el("colgroup", {}, el("col", { class: "col-name" }), el("col", { class: "col-num" }), el("col", { class: "col-num" })),
      el("thead", {}, el("tr", {}, el("th", {}, ""), el("th", { class: "num" }, "Budget"), el("th", { class: "num" }, "Actual"))),
      el(
        "tbody",
        {},
        line("Income", s.base_cents, s.income_actual_cents, "income"),
        heading("Spending"),
        ...spending.map((c) => line(c.name, c.amount_cents, c.spent_cents)),
        unbudgeted !== 0 ? line("Not budgeted", null, unbudgeted, "muted") : null,
        line("All spending", spendBudget, spendActual, "subtotal"),
        saving.length ? heading("Saving and investing") : null,
        ...saving.map((c) => line(c.name, c.amount_cents, c.saved_cents)),
        saving.length ? line("All saving and investing", saveBudget, saveActual, "subtotal") : null,
      ),
      el(
        "tfoot",
        {},
        line("Everything", allBudget, allActual, "total"),
        el(
          "tr",
          { class: "total" },
          el("td", {}, leftBudget < 0 || leftActual < 0 ? "Income minus everything (over)" : "Income minus everything"),
          left(leftBudget),
          left(leftActual),
        ),
      ),
    ),
    el(
      "div",
      { class: "muted small" },
      leftBudget < 0
        ? `The plan is ${moneyText(-leftBudget)} more than the income.`
        : leftActual < 0
          ? `${s.month < thisMonthKey() ? "" : "So far "}${moneyText(-leftActual)} more ${s.month < thisMonthKey() ? "went" : "has gone"} out than came in.`
          : "Everything fits inside the income.",
    ),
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
  const f = (v) => (c.kind === "percent" ? String(v) : nestegg.amountText(v));
  if (c.kind !== "percent" && c.kind !== "fixed") return "";
  return c.max != null ? `${f(c.value)}–${f(c.max)}` : f(c.value);
}

function targetCell(c, byId) {
  if (c.uncategorized) return el("td", { class: "muted" }, "Not budgeted");
  const goals = c.provided_cents != null && c.kind !== "provided"
    ? el("div", { class: "muted small" }, `Goals: ${moneyText(c.provided_cents)} this month`)
    : null;
  if (c.within != null) return el("td", { class: "muted" }, `Counted in ${byId.get(c.within)?.name ?? "its group"}`, goals);
  if (c.kind === "provided" && !pending.has(c.category_id)) {
    return el("td", { class: "muted", title: "From your savings goals. Set a target here to use your own instead." }, "From your goals ",
      el("button", { class: "btn ghost small", onclick: () => { pending.add(c.category_id); render(); } }, "Set my own"));
  }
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
      if (c.kind && c.kind !== "provided") run("clear_target", scoped({ category_id: c.category_id }));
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
    goals,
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
          { class: "data budget-table" },
          budgetCols(),
          el("thead", {}, el("tr", {},
            el("th", {}, "Account"), el("th", {}, "Target"), el("th", { class: "num" }, "Goal"),
            el("th", { class: "num" }, "Saved"), el("th", { class: "num" }, "Still to save"), el("th", {}, ""))),
          el("tbody", {}, shown.map((c) => savingRow(c, byId))),
        )
      : el("p", { class: "muted", style: "margin:0" }, "Set aside part of your income for savings, investments or paying down debt. Saved is the money moved into the account this month."),
    choices.length ? el("div", {}, add) : null,
  ];
}

/** The spending and saving tables share column widths so their columns line up. */
const budgetCols = () =>
  el("colgroup", {}, ["name", "target", "num", "num", "num", "bar"].map((c) => el("col", { class: `col-${c}` })));

const pctText = (lo, hi) => (hi != null && hi > lo ? `${lo}–${hi}%` : `${lo}%`);
const targetText = (it) =>
  it.kind === "fixed"
    ? `${amountText(it.value, it.max)} a month`
    : `${pctText(it.value, it.max)}`;

async function applyPlan(plan) {
  try {
    const r = await nestegg.command("apply_plan", { plan_id: plan.plan_id });
    showPlans = false;
    nestegg.toast(r.created.length ? `Added ${r.created.join(", ")}` : `${plan.name} targets set`);
  } catch (e) {
    nestegg.toast(e.message, "error");
  }
}

function planCard(plan, p) {
  const inUse = p.applied?.plan_id === plan.plan_id;
  const copy = () => {
    editing = {
      plan_id: null,
      name: plan.custom ? `${plan.name} (copy)` : `My ${plan.name}`,
      description: plan.description,
      items: plan.items.map((it) => ({ ...it })),
    };
    render();
  };
  return el(
    "div",
    { class: "plan" },
    el("div", { class: "row" }, el("strong", {}, plan.name), inUse ? el("span", { class: "chip" }, "In use") : null),
    el("p", { class: "credit" }, plan.custom ? "Your plan" : plan.credit),
    plan.description ? el("p", { style: "margin:4px 0" }, plan.description) : null,
    el("ul", {}, plan.items.map((it) =>
      el("li", {}, el("strong", {}, it.item), ` ${targetText(it)} `,
        el("span", { class: "muted" }, it.side === "saving" ? "saved" : "spent"),
        it.about ? [el("br"), el("span", { class: "muted small" }, it.about)] : null))),
    el(
      "div",
      { class: "row plan-actions" },
      el("button", { class: `btn${inUse ? " ghost" : ""}`, onclick: () => applyPlan(plan) }, inUse ? "Apply again" : "Use this plan"),
      plan.custom
        ? [
            el("button", { class: "btn ghost", onclick: () => ((editing = { ...plan, items: plan.items.map((it) => ({ ...it })) }), render()) }, "Edit"),
            el("button", { class: "btn ghost", onclick: () => run("delete_plan", { plan_id: plan.plan_id }) }, "Delete"),
          ]
        : el("button", { class: "btn ghost", title: "Copy this plan into a custom plan you can change", onclick: copy }, "Customize"),
    ),
  );
}

/** Plans to start from: plugin plans, custom plans, and making a new one. */
function plansCard(p) {
  if (editing) return planEditor();
  return el(
    "div",
    { class: "card stack" },
    el("div", { class: "row" }, el("strong", {}, "Start from a plan"), el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", "aria-label": "Close plans", onclick: () => ((showPlans = false), render()) }, "×")),
    el("p", { class: "muted", style: "margin:0" },
      "A plan adds a group for each part of it, with its target. Nothing you have is renamed, moved or deleted, and Undo takes it all back."),
    el(
      "div",
      { class: "plans" },
      p.plans.map((plan) => planCard(plan, p)),
      el(
        "div",
        { class: "plan custom-new" },
        el("strong", {}, "Custom plan"),
        el("p", { class: "credit" }, "Your own"),
        el("p", { style: "margin:4px 0" }, "Name the parts of your budget and give each one a share of income or an amount per month. Or press Customize on a plan to start from it."),
        el("div", { class: "row plan-actions" },
          el("button", { class: "btn", onclick: () => ((editing = { plan_id: null, name: "", description: "", items: [blankItem("spending"), blankItem("saving")] }), render()) }, "Make your own")),
      ),
    ),
  );
}

const blankItem = (side) => ({ item: "", side, kind: "percent", value: null, max: null, about: "" });

/** Make or change a custom plan. */
function planEditor() {
  const e = editing;
  const total = () => {
    const pct = e.items.filter((it) => it.kind === "percent");
    const lo = pct.reduce((s, it) => s + (Number(it.value) || 0), 0);
    const hi = pct.reduce((s, it) => s + (Number(it.max ?? it.value) || 0), 0);
    const fixed = e.items.filter((it) => it.kind === "fixed");
    const flo = fixed.reduce((s, it) => s + (it.value || 0), 0);
    const fhi = fixed.reduce((s, it) => s + (it.max ?? it.value ?? 0), 0);
    const parts = [];
    if (pct.length) parts.push(`${pctText(Math.round(lo * 100) / 100, Math.round(hi * 100) / 100)} of income`);
    if (fixed.length) parts.push(`${amountText(flo, fhi)} a month`);
    return { text: parts.join(" plus ") || "nothing yet", over: lo > 100 };
  };
  const totalEl = el("span", {});
  const refresh = () => {
    const t = total();
    totalEl.replaceChildren(el("span", { class: t.over ? "neg-text" : "muted" }, `Adds up to ${t.text}${t.over ? " — more than all of it" : ""}`));
  };
  const shown = (it, v) => (v == null ? "" : it.kind === "fixed" ? nestegg.amountText(v) : String(v));
  const rowFor = (it, i) => {
    const name = el("input", { "aria-label": `Part ${i + 1} name`, placeholder: "Name, e.g. Fun money", value: it.item });
    name.addEventListener("input", () => (it.item = name.value));
    const side = el("select", { "aria-label": `Part ${i + 1} spent or saved` },
      el("option", { value: "spending", selected: it.side === "spending" }, "Spent"),
      el("option", { value: "saving", selected: it.side === "saving" }, "Saved"));
    side.addEventListener("change", () => (it.side = side.value));
    const amount = el("input", {
      "aria-label": `Part ${i + 1} target`,
      title: "A number, or a range such as 5-10",
      placeholder: it.kind === "fixed" ? "e.g. 200" : "e.g. 10",
      inputmode: "decimal",
      value: it.max != null && it.max > it.value ? `${shown(it, it.value)}–${shown(it, it.max)}` : shown(it, it.value),
    });
    const unit = el("select", { "aria-label": `Part ${i + 1} unit` },
      el("option", { value: "percent", selected: it.kind !== "fixed" }, "% of income"),
      el("option", { value: "fixed", selected: it.kind === "fixed" }, "$ per month"));
    const read = () => {
      it.kind = unit.value;
      const raw = amount.value.trim();
      const parsed = raw === "" ? null : parseTarget(raw, it.kind);
      amount.classList.toggle("invalid", raw !== "" && !parsed);
      [it.value, it.max] = parsed ?? [null, null];
      refresh();
    };
    amount.addEventListener("input", read);
    unit.addEventListener("change", read);
    const about = el("input", { "aria-label": `Part ${i + 1} note`, placeholder: "What goes here (optional)", value: it.about ?? "" });
    about.addEventListener("input", () => (it.about = about.value));
    return el(
      "div",
      { class: "edit-row" },
      name,
      side,
      el("span", { class: "target" }, amount, unit),
      about,
      el("button", { class: "btn ghost small", "aria-label": `Remove part ${i + 1}`, onclick: () => (e.items.splice(i, 1), render()) }, "×"),
    );
  };
  const name = el("input", { "aria-label": "Plan name", placeholder: "Plan name", value: e.name });
  name.addEventListener("input", () => (e.name = name.value));
  const desc = el("input", { "aria-label": "Plan description", placeholder: "A sentence about it (optional)", value: e.description ?? "" });
  desc.addEventListener("input", () => (e.description = desc.value));
  const save = async () => {
    try {
      const items = e.items.filter((it) => it.item.trim() !== "" || it.value != null);
      const r = await nestegg.command("save_plan", {
        ...(e.plan_id ? { plan_id: e.plan_id } : {}),
        name: e.name,
        description: e.description,
        items,
      });
      editing = null;
      nestegg.toast(`Saved ${r.name}`);
    } catch (err) {
      nestegg.toast(err.message, "error");
    }
  };
  const card = el(
    "div",
    { class: "card stack" },
    el("div", { class: "row" }, el("strong", {}, e.plan_id ? "Edit your plan" : "Make your own plan")),
    el("div", { class: "plan-meta" }, name, desc),
    el("div", { class: "stack", style: "gap:6px" }, e.items.map(rowFor)),
    el("div", { class: "row" },
      el("button", { class: "btn ghost small", onclick: () => (e.items.push(blankItem("spending")), render()) }, "+ Add a part"),
      el("span", { class: "spacer" }), totalEl),
    el("div", { class: "row" },
      el("button", { class: "btn", onclick: save }, "Save plan"),
      el("button", { class: "btn ghost", onclick: () => ((editing = null), render()) }, "Cancel")),
  );
  refresh();
  return card;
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

/** Which accounts the budget covers, and a way to choose them. */
function accountsCard(a) {
  const nameOf = new Map(a.accounts.map((x) => [x.id, x]));
  const labels = nestegg.accountLabels(a.accounts.map((x) => ({ id: x.id, path: x.path })));
  if (!pickingAccounts) {
    const chosen = a.ids.map((id) => nameOf.get(id)).filter(Boolean);
    return el(
      "div",
      { class: "covers row" },
      el("span", { class: "muted" }, "Counts money through"),
      a.chosen
        ? el("span", {}, chosen.map((x) => labels.get(x.id)).join(", "))
        : el("span", {}, "every account"),
      el("button", {
        class: "btn ghost small",
        onclick: () => ((pickingAccounts = new Set(a.chosen ? a.ids : [])), render()),
      }, "Choose accounts"),
    );
  }
  const picked = pickingAccounts;
  const box = (x) => {
    const input = el("input", { type: "checkbox", checked: picked.has(x.id) });
    input.addEventListener("change", () => (input.checked ? picked.add(x.id) : picked.delete(x.id)));
    return el("label", { class: "check" }, input, labels.get(x.id));
  };
  const save = async (ids) => {
    try {
      await nestegg.command("set_accounts", { account_ids: ids });
      pickingAccounts = null;
    } catch (e) {
      nestegg.toast(e.message, "error");
    }
  };
  return el(
    "div",
    { class: "card stack" },
    el("strong", {}, "Accounts this budget covers"),
    el("p", { class: "muted", style: "margin:0" },
      "Only spending, income and saving that go through these accounts count in the budget and on the Spending page. Other accounts stay in the app, just outside the budget. A transfer from one of them into a covered account isn't income."),
    el("div", { class: "checks" }, a.accounts.map(box)),
    el("div", { class: "row" },
      el("button", { class: "btn", onclick: () => (picked.size ? save([...picked]) : nestegg.toast("Pick at least one account", "error")) }, "Save"),
      a.chosen ? el("button", { class: "btn ghost", onclick: () => save(null) }, "Cover every account") : null,
      el("button", { class: "btn ghost", onclick: () => ((pickingAccounts = null), render()) }, "Cancel")),
  );
}

/** Transfers between the budget's accounts and the others: what they count as. */
function crossingsCard(a, x, cats) {
  const outside = a.accounts.filter((acc) => !acc.covered);
  if (!a.chosen || !outside.length) return null;
  const labels = nestegg.accountLabels([...a.accounts, ...cats].map((c) => ({ id: c.id, path: c.path })));
  const name = (id) => labels.get(id) ?? `account ${id}`;
  const options = (kinds, value) =>
    kinds.map(([label, kind]) =>
      el("optgroup", { label }, cats.filter((c) => c.kind === kind).map((c) =>
        el("option", { value: c.id, selected: String(value) === String(c.id) }, name(c.id)))));
  const spending = [["Spending", "expense"]];
  const both = [["Income", "income"], ["Spending", "expense"]];
  const ruleFor = new Map(x.rules.map((r) => [r.account_id, r]));
  const ruleRow = (acc) => {
    const r = ruleFor.get(acc.id) ?? { out: null, in: null };
    const pick = (dir, kinds) => {
      const sel = el("select", { "aria-label": `Transfers ${dir === "out" ? "to" : "from"} ${name(acc.id)} count as` },
        el("option", { value: "", selected: r[dir] === null }, "Not counted"), options(kinds, r[dir]));
      sel.addEventListener("change", () =>
        run("set_crossing_rule", { account_id: acc.id, ...r, [dir]: sel.value === "" ? null : Number(sel.value) }));
      return sel;
    };
    return el("div", { class: "rule-row" },
      el("strong", {}, name(acc.id)),
      el("label", {}, el("span", { class: "muted" }, "Money to it counts as"), pick("out", spending)),
      el("label", {}, el("span", { class: "muted" }, "Money from it counts as"), pick("in", both)));
  };
  const row = (t) => {
    const rule = ruleFor.get(t.account_id)?.[t.direction] ?? null;
    const current = t.overridden ? (t.category_id === null ? "none" : String(t.category_id)) : "rule";
    const sel = el("select", { "aria-label": `${t.payee} on ${t.date} counts as` },
      el("option", { value: "rule", selected: current === "rule" }, `As the rule: ${rule === null ? "not counted" : name(rule)}`),
      el("option", { value: "none", selected: current === "none" }, "Not counted"),
      options(t.direction === "out" ? spending : both, t.overridden ? t.category_id : null));
    sel.addEventListener("change", () =>
      run("set_crossing", sel.value === "rule" ? { transaction_id: t.transaction_id }
        : { transaction_id: t.transaction_id, category_id: sel.value === "none" ? null : Number(sel.value) }));
    return el("tr", {},
      el("td", { class: "muted" }, t.date),
      el("td", {}, t.payee, el("div", { class: "muted small" },
        `${name(t.budget_account_id)} ${t.direction === "out" ? "→" : "←"} ${name(t.account_id)}`)),
      el("td", { class: "num" }, `${t.direction === "out" ? "−" : "+"}${moneyText(t.amount_cents)}`),
      el("td", {}, sel));
  };
  return el(
    "div",
    { class: "card stack" },
    el("strong", {}, "Money in and out of the budget"),
    el("p", { class: "muted", style: "margin:0" },
      "Transfers between the budget's accounts and your other accounts. Say what they count as for each account, such as money to your own chequing counting as Fun money, and change any one transfer below. The transfers themselves stay as they are."),
    el("div", { class: "stack", style: "gap:6px" }, outside.map(ruleRow)),
    x.crossings.length
      ? el("table", { class: "data" },
          el("thead", {}, el("tr", {}, el("th", {}, "Date"), el("th", {}, "Transfer"), el("th", { class: "num" }, "Amount"), el("th", {}, "Counts as"))),
          el("tbody", {}, x.crossings.map(row)))
      : el("p", { class: "muted", style: "margin:0" }, `No transfers in or out of the budget in ${monthName(month)}.`),
  );
}

async function render() {
  const app = document.getElementById("app");
  let s;
  let p;
  let a;
  let x;
  let cats;
  try {
    [s, p, a] = await Promise.all([
      nestegg.command("summary", { month }),
      nestegg.command("plans", {}),
      nestegg.command("accounts", {}),
    ]);
    [x, cats] = await Promise.all([
      nestegg.command("crossings", { month }),
      nestegg.query(`SELECT id, path, kind FROM v_accounts WHERE kind IN ('expense', 'income') AND archived = 0 AND system_key IS NULL ORDER BY path`),
    ]);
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
  const plans = editing || showPlans || (noTargets && !p.applied) ? plansCard(p) : null;
  if (s.categories.filter((c) => !c.uncategorized).length === 0) {
    app.replaceChildren(header(), accountsCard(a), plans ?? "", el("div", { class: "empty" }, "No spending categories yet. Add one from the Accounts page, or start from a plan."));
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
    accountsCard(a),
    plans ?? "",
    sortingCard(s, p) ?? "",
    incomeCard(s),
    totals(s),
    wholeMonth(s),
    el("h3", { style: "margin:8px 0 0" }, "Spending"),
    el(
      "table",
      { class: "data budget-table" },
      budgetCols(),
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
    crossingsCard(a, x, cats) ?? "",
  );
}

// Categories never spent from and without a target stay out of the way.
let showUnused = false;
// The plan chooser; it also shows by itself while nothing has a target.
let showPlans = false;
// A custom plan being made or changed: {plan_id, name, description, items}.
let editing = null;
// Choosing which accounts the budget covers: a Set of ids while open.
let pickingAccounts = null;
// Saving accounts picked from "Add" that don't have a target yet.
const pending = new Set();

nestegg.ready.then(render);
nestegg.onData(render);

/** This month as "2026-12". */
function thisMonthKey() {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`;
}
