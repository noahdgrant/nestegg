// Budget: a monthly target per spending category, group of categories, or
// account money is saved into, either a percent of the month's income or a
// fixed amount, optionally a range (50 to 60%). Amounts are computed live by the view
// budget_amounts (see amounts.sql); this file only edits the settings.

const BASES = ["last_month", "this_month", "planned"];
const MONTH = /^\d{4}-(0[1-9]|1[0-2])$/;

function checkMonth(month) {
  if (!MONTH.test(String(month))) throw new Error(`month must look like 2026-12, got ${JSON.stringify(month)}`);
  return String(month);
}

/** The account a target is for: a spending category or a group of them
 * (expense), or an account or group money is saved into (asset or liability). */
function targetAccount(id) {
  const n = Number(id);
  if (!Number.isInteger(n)) throw new Error(`category_id must be a number, got ${JSON.stringify(id)}`);
  const [row] = nestegg.query(`SELECT id, name, kind, system_key FROM v_accounts WHERE id = ${n}`);
  if (!row) throw new Error(`no category or account ${n}`);
  if (row.kind === "income" || row.kind === "equity") {
    throw new Error(`${row.name} is ${row.kind === "income" ? "an income" : "an equity"} account; budgets are for spending categories and for accounts you save into`);
  }
  return { ...row, side: row.kind === "expense" ? "spending" : "saving" };
}

/** Ids of an account's ancestors and of its descendants. */
function lineage(id) {
  const up = nestegg.query(`
    WITH RECURSIVE up(id) AS (
      SELECT parent_id FROM v_accounts WHERE id = ${id} AND parent_id IS NOT NULL
      UNION ALL SELECT a.parent_id FROM v_accounts a JOIN up ON a.id = up.id WHERE a.parent_id IS NOT NULL
    ) SELECT id FROM up`).map((r) => r.id);
  const down = nestegg.query(`
    WITH RECURSIVE down(id) AS (
      SELECT id FROM v_accounts WHERE parent_id = ${id}
      UNION ALL SELECT a.id FROM v_accounts a JOIN down ON a.parent_id = down.id
    ) SELECT id FROM down`).map((r) => r.id);
  return { up, down };
}

/** A group and a category inside it can't both have a target, or the money
 * would count twice. Checks every-month targets, and that month's overrides. */
function checkNoOverlap(account, month) {
  const { up, down } = lineage(account.id);
  // Overrides that budget something (kind "none" removes a budget).
  const overrides = nestegg.db
    .list("overrides")
    .filter((d) => d.value.kind !== "none" && (month == null || d.key.startsWith(`${month}:`)))
    .map((d) => Number(d.key.slice(8)));
  const has = (id) => !!nestegg.db.get("targets", String(id)) || overrides.includes(id);
  const name = (id) => nestegg.query(`SELECT name FROM v_accounts WHERE id = ${id}`)[0]?.name ?? `account ${id}`;
  const above = up.find(has);
  if (above !== undefined) {
    throw new Error(`${account.name} is inside ${name(above)}, which has a target; clear that target first, or change it instead`);
  }
  const below = down.find(has);
  if (below !== undefined) {
    throw new Error(`${name(below)}, inside ${account.name}, has a target; clear it first, or give the target to ${name(below)} instead`);
  }
}

function target(kind, value, max) {
  if (kind === "none") return { kind };
  const one = (x, what) => {
    const v = Number(x);
    if (kind === "percent") {
      if (!(v >= 0 && v <= 100)) throw new Error(`a percent must be between 0 and 100, got ${JSON.stringify(x)}${what}`);
      return v;
    }
    if (kind === "fixed") {
      if (!(Number.isInteger(v) && v >= 0)) throw new Error(`a fixed amount is whole cents, 0 or more, got ${JSON.stringify(x)}${what}`);
      return v;
    }
    throw new Error(`kind must be "percent" or "fixed", got ${JSON.stringify(kind)}`);
  };
  const t = { kind, value: one(value, "") };
  if (max !== undefined && max !== null) {
    t.max = one(max, " for max");
    if (t.max < t.value) throw new Error(`max (${t.max}) must be at least value (${t.value})`);
    if (t.max === t.value) delete t.max;
  }
  return t;
}

plugin.commands.set_target = ({ category_id, kind, value, max, month }) => {
  const a = targetAccount(category_id);
  const t = target(kind, value, max);
  if (month === undefined || month === null) {
    if (t.kind === "none") throw new Error(`kind "none" is only for one month; use clear_target to remove a target`);
    checkNoOverlap(a, null);
    nestegg.db.put("targets", String(a.id), t);
  } else {
    const m = checkMonth(month);
    if (t.kind !== "none") checkNoOverlap(a, m);
    nestegg.db.put("overrides", `${m}:${a.id}`, t);
  }
  return { category: a.name, side: a.side, ...t, month: month ?? "every month" };
};

plugin.commands.clear_target = ({ category_id, month }) => {
  const a = targetAccount(category_id);
  const [collection, key] =
    month === undefined || month === null ? ["targets", String(a.id)] : ["overrides", `${checkMonth(month)}:${a.id}`];
  if (nestegg.db.get(collection, key)) nestegg.db.delete(collection, key);
  return { category: a.name, cleared: month ?? "every month" };
};

plugin.commands.set_income = ({ month = "default", base, planned_cents }) => {
  const key = month === "default" ? "default" : checkMonth(month);
  if (!BASES.includes(base)) throw new Error(`base must be one of ${BASES.join(", ")}, got ${JSON.stringify(base)}`);
  const value = { base };
  if (base === "planned") {
    const p = Number(planned_cents);
    if (!(Number.isInteger(p) && p >= 0)) throw new Error("a planned base needs planned_cents, whole cents");
    value.planned_cents = p;
  }
  nestegg.db.put("income", key, value);
  return { month: key, ...value };
};

plugin.commands.clear_income = ({ month }) => {
  const key = checkMonth(month);
  if (nestegg.db.get("income", key)) nestegg.db.delete("income", key);
  return { month: key, cleared: true };
};

plugin.commands.summary = ({ month }) => {
  month = checkMonth(month);
  const rows = nestegg.query(`
    WITH RECURSIVE
      sub(top, id) AS (
        SELECT id, id FROM v_accounts
        UNION ALL SELECT sub.top, a.id FROM v_accounts a JOIN sub ON a.parent_id = sub.id
      ),
      flow AS (
        SELECT account_id, SUM(value_cents) AS cents FROM v_postings
        WHERE substr(date, 1, 7) = '${month}' GROUP BY account_id
      ),
      used AS (SELECT DISTINCT account_id FROM v_postings)
    SELECT a.id AS category_id, a.name, a.path, a.kind AS account_kind, a.parent_id, a.system_key,
           b.kind, b.value, b.max, b.amount_cents, b.max_cents,
           COALESCE((SELECT cents FROM flow WHERE account_id = a.id), 0) AS own_cents,
           (SELECT COALESCE(SUM(f.cents), 0) FROM sub JOIN flow f ON f.account_id = sub.id WHERE sub.top = a.id) AS subtree_cents,
           EXISTS (SELECT 1 FROM v_accounts c WHERE c.parent_id = a.id AND c.archived = 0) AS is_group,
           EXISTS (SELECT 1 FROM used WHERE account_id = a.id) AS used_here,
           EXISTS (SELECT 1 FROM sub JOIN used u ON u.account_id = sub.id WHERE sub.top = a.id) AS used
    FROM v_accounts a
    LEFT JOIN budget_amounts b ON b.category_id = a.id AND b.month = '${month}'
    WHERE a.kind IN ('expense', 'asset', 'liability') AND a.archived = 0
    ORDER BY a.system_key IS NOT NULL, a.path`);
  const income = income_settings(month);
  const actual = incomeIn(month);
  const base_cents =
    income.base === "planned" ? income.planned_cents ?? 0
    : income.base === "this_month" ? actual
    : incomeIn(previousMonth(month));
  const overrides = new Set(
    nestegg.db.list("overrides").filter((d) => d.key.startsWith(`${month}:`)).map((d) => Number(d.key.slice(8))),
  );
  const byId = new Map(rows.map((r) => [r.category_id, r]));
  const depthOf = (r) => {
    let d = 0;
    for (let p = byId.get(r.parent_id); p && p.account_kind === r.account_kind; p = byId.get(p.parent_id)) d++;
    return d;
  };
  const targetedAncestor = (r) => {
    for (let p = byId.get(r.parent_id); p; p = byId.get(p.parent_id)) if (p.kind) return p.category_id;
    return null;
  };
  const shape = (r, side) => ({
    category_id: r.category_id,
    name: r.name,
    path: r.path,
    account_kind: r.account_kind,
    parent_id: r.parent_id ?? null,
    depth: depthOf(r),
    group: !!r.is_group,
    used: !!r.used,
    uncategorized: r.system_key === "uncategorized",
    kind: r.kind ?? null,
    value: r.value ?? null,
    max: r.max ?? null,
    amount_cents: r.amount_cents ?? null,
    max_cents: r.max_cents ?? null,
    // Spending in a category, or money moved into an account, this month,
    // including everything inside a group.
    [side === "spending" ? "spent_cents" : "saved_cents"]: r.subtree_cents,
    own_cents: r.own_cents,
    within: targetedAncestor(r),
    this_month_only: overrides.has(r.category_id),
  });
  // Categories, and groups of them; a group with spending of its own is both.
  const categories = rows
    .filter((r) => r.account_kind === "expense")
    .map((r) => shape(r, "spending"));
  const saving = rows
    .filter((r) => r.account_kind !== "expense")
    .map((r) => shape(r, "saving"));

  const targeted = (list) => list.filter((c) => c.amount_cents !== null);
  const sum = (list, f) => list.reduce((s, c) => s + f(c), 0);
  const budgeted = sum(targeted(categories), (c) => c.amount_cents);
  const budgetedMax = sum(targeted(categories), (c) => c.max_cents ?? c.amount_cents);
  const spent = sum(categories, (c) => c.own_cents);
  const savingTarget = sum(targeted(saving), (c) => c.amount_cents);
  const saved = sum(targeted(saving), (c) => c.saved_cents);
  return {
    month,
    income_base: income.base,
    income_base_this_month_only: income.this_month_only,
    planned_cents: income.planned_cents,
    base_cents,
    income_actual_cents: actual,
    budgeted_cents: budgeted,
    budgeted_max_cents: budgetedMax,
    spent_cents: spent,
    saving_target_cents: savingTarget,
    saved_cents: saved,
    unbudgeted_cents: base_cents - budgeted - savingTarget,
    categories,
    saving,
  };
};

/** The income setting that applies to a month, and whether it's specific to it. */
function income_settings(month) {
  const own = nestegg.db.get("income", month);
  const dflt = nestegg.db.get("income", "default");
  const s = own ?? dflt ?? { base: "last_month" };
  return { base: s.base, planned_cents: s.planned_cents ?? null, this_month_only: !!own };
}

function incomeIn(month) {
  const [r] = nestegg.query(`
    SELECT COALESCE(-SUM(value_cents), 0) AS cents FROM v_postings
    WHERE account_kind = 'income' AND substr(date, 1, 7) = '${checkMonth(month)}'`);
  return r.cents;
}

function previousMonth(month) {
  const [y, m] = month.split("-").map(Number);
  return m === 1 ? `${y - 1}-12` : `${y}-${String(m - 1).padStart(2, "0")}`;
}

// ---- plans --------------------------------------------------------------
// A plan is a plugin that provides budget_plans: groups with percent targets,
// such as a Conscious Spending Plan or pay yourself first.

function planRows() {
  return nestegg.query(`SELECT * FROM i_budget_plans ORDER BY plan_name, plan_id, position`);
}

plugin.commands.plans = () => {
  const plans = new Map();
  for (const r of planRows()) {
    if (!plans.has(r.plan_id)) {
      plans.set(r.plan_id, { plan_id: r.plan_id, name: r.plan_name, description: r.description, credit: r.credit, items: [] });
    }
    plans.get(r.plan_id).items.push({
      item: r.item,
      side: r.side,
      min_percent: r.min_percent,
      max_percent: r.max_percent ?? null,
      about: r.about,
    });
  }
  return { plans: [...plans.values()], applied: nestegg.db.get("settings", "plan") ?? null };
};

plugin.commands.apply_plan = ({ plan_id }) => {
  const items = planRows().filter((r) => r.plan_id === plan_id);
  if (items.length === 0) {
    const ids = [...new Set(planRows().map((r) => r.plan_id))];
    throw new Error(`no plan ${JSON.stringify(plan_id)}; installed plans: ${ids.join(", ") || "none"}`);
  }
  const groups = {};
  const created = [];
  for (const it of items) {
    if (it.side !== "spending" && it.side !== "saving") throw new Error(`plan item ${it.item}: side must be "spending" or "saving"`);
    const kind = it.side === "spending" ? "expense" : "asset";
    const name = String(it.item).replace(/'/g, "''");
    let [row] = nestegg.query(
      `SELECT id FROM v_accounts WHERE parent_id IS NULL AND kind = '${kind}' AND archived = 0 AND name = '${name}'`,
    );
    let id = row?.id;
    if (id === undefined) {
      id = nestegg.action("account.create", { name: it.item, kind }).id;
      created.push(it.item);
    }
    const t = target("percent", it.min_percent, it.max_percent);
    checkNoOverlap({ id, name: it.item }, null);
    nestegg.db.put("targets", String(id), t);
    groups[it.item] = id;
  }
  const plan = { plan_id, name: items[0].plan_name, groups, sorting: "open" };
  nestegg.db.put("settings", "plan", plan);
  return { ...plan, created };
};

plugin.commands.assign = ({ category_id, group_id }) => {
  const a = targetAccount(category_id);
  const g = targetAccount(group_id);
  const kinds = (k) => (k === "expense" ? "spending" : "saving");
  if (kinds(a.kind) !== kinds(g.kind)) throw new Error(`${a.name} is ${a.kind === "expense" ? "a spending category" : "an account"}; it can't go in ${g.name}`);
  if (a.id === g.id || lineage(a.id).down.includes(g.id)) throw new Error(`${g.name} is inside ${a.name}`);
  // The group's target counts it now; a target of its own would count twice.
  let cleared = false;
  const ids = [a.id, ...lineage(a.id).down];
  for (const d of nestegg.db.list("targets")) {
    if (ids.includes(Number(d.key))) (nestegg.db.delete("targets", d.key), (cleared = true));
  }
  for (const d of nestegg.db.list("overrides")) {
    if (ids.includes(Number(d.key.slice(8)))) (nestegg.db.delete("overrides", d.key), (cleared = true));
  }
  nestegg.action("account.update", { id: a.id, parent_id: g.id });
  return { category: a.name, group: g.name, cleared_target: cleared };
};

plugin.commands.dismiss_sorting = () => {
  const plan = nestegg.db.get("settings", "plan");
  if (plan) nestegg.db.put("settings", "plan", { ...plan, sorting: "dismissed" });
  return { dismissed: !!plan };
};
