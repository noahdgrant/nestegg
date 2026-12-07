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
      -- Each published view is mentioned once: SQLite expands a view again for
      -- every mention, and limits how far a query may expand. per: this
      -- month's flow per account, leaving out opening balances and changes in
      -- an investment's value (they go against an equity account and aren't
      -- money spent or saved); an account with any posting at all is used.
      per AS (
        SELECT p.account_id,
          SUM(CASE WHEN substr(p.date, 1, 7) = '${month}' AND NOT EXISTS (
            SELECT 1 FROM v_postings e WHERE e.transaction_id = p.transaction_id AND e.account_kind = 'equity'
          ) THEN p.value_cents ELSE 0 END) AS cents
        FROM budget_postings p GROUP BY p.account_id
      ),
      roll AS (
        SELECT sub.top, SUM(per.cents) AS subtree_cents,
          SUM(CASE WHEN sub.id = sub.top THEN per.cents ELSE 0 END) AS own_cents,
          MAX(sub.id = sub.top) AS used_here
        FROM sub JOIN per ON per.account_id = sub.id GROUP BY sub.top
      )
    SELECT a.id AS category_id, a.name, a.path, a.kind AS account_kind, a.parent_id, a.system_key,
           b.kind, b.value, b.max, b.amount_cents, b.max_cents,
           COALESCE(r.own_cents, 0) AS own_cents,
           COALESCE(r.subtree_cents, 0) AS subtree_cents,
           EXISTS (SELECT 1 FROM v_accounts c WHERE c.parent_id = a.id AND c.archived = 0) AS is_group,
           COALESCE(r.used_here, 0) AS used_here,
           r.top IS NOT NULL AS used
    FROM v_accounts a
    LEFT JOIN roll r ON r.top = a.id
    LEFT JOIN budget_amounts b ON b.category_id = a.id AND b.month = '${month}'
    WHERE a.archived = 0
      AND (a.kind = 'expense' OR a.id IN (SELECT account_id FROM budget_accounts))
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
  // Amounts other plugins provide, such as a savings goal's monthly amount
  // for its account: per category, the largest of any one plugin's total. A
  // separate query, so it doesn't add to the summary's view expansion.
  const provided = new Map();
  for (const p of nestegg.query(`
    SELECT source, category_id, SUM(amount_cents) AS cents FROM i_budget_amounts
    WHERE month = '${month}' AND source <> 'budget' GROUP BY source, category_id`)) {
    provided.set(p.category_id, Math.max(provided.get(p.category_id) ?? 0, p.cents));
  }
  const depthOf = (r) => {
    let d = 0;
    for (let p = byId.get(r.parent_id); p && p.account_kind === r.account_kind; p = byId.get(p.parent_id)) d++;
    return d;
  };
  const targetedAncestor = (r) => {
    for (let p = byId.get(r.parent_id); p; p = byId.get(p.parent_id)) if (p.kind) return p.category_id;
    return null;
  };
  const shape = (r, side) => {
    // A provided amount is the target when there's no target of its own and
    // no group's target already counts it.
    const p = provided.get(r.category_id) ?? null;
    const fromOthers = !r.kind && p !== null && targetedAncestor(r) === null;
    return {
    category_id: r.category_id,
    name: r.name,
    path: r.path,
    account_kind: r.account_kind,
    parent_id: r.parent_id ?? null,
    depth: depthOf(r),
    group: !!r.is_group,
    used: !!r.used,
    uncategorized: r.system_key === "uncategorized",
    kind: r.kind ?? (fromOthers ? "provided" : null),
    value: r.value ?? null,
    max: r.max ?? null,
    amount_cents: r.amount_cents ?? (fromOthers ? p : null),
    provided_cents: p,
    max_cents: r.max_cents ?? null,
    // Spending in a category, or money moved into an account, this month,
    // including everything inside a group.
    [side === "spending" ? "spent_cents" : "saved_cents"]: r.subtree_cents,
    own_cents: r.own_cents,
    within: targetedAncestor(r),
    this_month_only: overrides.has(r.category_id),
    };
  };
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
    SELECT COALESCE(-SUM(value_cents), 0) AS cents FROM budget_postings
    WHERE account_kind = 'income' AND substr(date, 1, 7) = '${checkMonth(month)}'`);
  return r.cents;
}

function previousMonth(month) {
  const [y, m] = month.split("-").map(Number);
  return m === 1 ? `${y - 1}-12` : `${y}-${String(m - 1).padStart(2, "0")}`;
}

// ---- plans --------------------------------------------------------------
// A plan is a set of groups with targets, such as a Conscious Spending Plan or
// pay yourself first. Plans come from plugins that provide budget_plans, and
// from plans people make on the Budget page (stored here, in custom_plans).
// An item's target is a percent of income (min_percent, max_percent) or a
// fixed amount per month (min_cents, max_cents); max is NULL unless a range.

const SIDES = ["spending", "saving"];

/** Every plan: {plan_id, name, description, credit, custom, items: [{item, side, kind, value, max, about}]}. */
function allPlans() {
  const plans = new Map();
  for (const r of nestegg.query(`SELECT * FROM i_budget_plans ORDER BY plan_name, plan_id, position`)) {
    if (!plans.has(r.plan_id)) {
      plans.set(r.plan_id, { plan_id: r.plan_id, name: r.plan_name, description: r.description, credit: r.credit, custom: false, items: [] });
    }
    const fixed = r.min_cents !== null && r.min_cents !== undefined;
    plans.get(r.plan_id).items.push({
      item: r.item,
      side: r.side,
      kind: fixed ? "fixed" : "percent",
      value: fixed ? r.min_cents : r.min_percent,
      max: (fixed ? r.max_cents : r.max_percent) ?? null,
      about: r.about ?? "",
    });
  }
  const custom = nestegg.db.list("custom_plans").map((d) => ({ plan_id: d.key, ...d.value, credit: null, custom: true }));
  custom.sort((a, b) => a.name.localeCompare(b.name));
  return [...plans.values(), ...custom];
}

plugin.commands.plans = () => ({ plans: allPlans(), applied: nestegg.db.get("settings", "plan") ?? null });

/** A plan's items, checked: names, sides, and targets that add up. */
function checkItems(items) {
  if (!Array.isArray(items) || items.length === 0) throw new Error("a plan needs at least one part");
  if (items.length > 20) throw new Error("a plan can have at most 20 parts");
  const names = new Set();
  const out = items.map((it, i) => {
    const item = String(it?.item ?? "").trim();
    if (!item) throw new Error(`part ${i + 1} needs a name`);
    if (item.includes(":")) throw new Error(`${item}: a name can't contain ":"`);
    if (names.has(item.toLowerCase())) throw new Error(`two parts are called ${item}`);
    names.add(item.toLowerCase());
    if (!SIDES.includes(it.side)) throw new Error(`${item}: side must be "spending" or "saving", got ${JSON.stringify(it.side)}`);
    const kind = it.kind ?? "percent";
    if (kind !== "percent" && kind !== "fixed") throw new Error(`${item}: kind must be "percent" or "fixed"`);
    let t;
    try {
      t = target(kind, it.value, it.max);
    } catch (e) {
      throw new Error(`${item}: ${e.message}`);
    }
    return { item, side: it.side, kind, value: t.value, max: t.max ?? null, about: String(it.about ?? "").trim() };
  });
  const least = out.filter((i) => i.kind === "percent").reduce((s, i) => s + i.value, 0);
  if (least > 100) throw new Error(`the percents add up to at least ${least}% of income; keep them at 100% or less`);
  return out;
}

const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) || "plan";

plugin.commands.save_plan = ({ plan_id, name, description, items }) => {
  const n = String(name ?? "").trim();
  if (!n) throw new Error("a plan needs a name");
  const checked = checkItems(items);
  const installed = new Set(allPlans().filter((p) => !p.custom).map((p) => p.plan_id));
  let id = plan_id;
  if (id === undefined || id === null) {
    const base = `custom-${slug(n)}`;
    id = base;
    for (let i = 2; installed.has(id) || nestegg.db.get("custom_plans", id); i++) id = `${base}-${i}`;
  } else if (installed.has(id)) {
    throw new Error(`${id} comes from a plugin; save your changes as a new plan instead`);
  } else if (!nestegg.db.get("custom_plans", String(id))) {
    throw new Error(`no custom plan ${id}`);
  }
  const plan = { name: n, description: String(description ?? "").trim(), items: checked };
  nestegg.db.put("custom_plans", String(id), plan);
  return { plan_id: id, ...plan };
};

plugin.commands.delete_plan = ({ plan_id }) => {
  if (!nestegg.db.get("custom_plans", String(plan_id))) throw new Error(`no custom plan ${plan_id}`);
  nestegg.db.delete("custom_plans", String(plan_id));
  return { deleted: plan_id };
};

plugin.commands.apply_plan = ({ plan_id }) => {
  const plans = allPlans();
  const plan = plans.find((p) => p.plan_id === plan_id);
  if (!plan) throw new Error(`no plan ${JSON.stringify(plan_id)}; plans: ${plans.map((p) => p.plan_id).join(", ") || "none"}`);
  const items = checkItems(plan.items);
  const groups = {};
  const created = [];
  for (const it of items) {
    const kind = it.side === "spending" ? "expense" : "asset";
    const name = it.item.replace(/'/g, "''");
    const [row] = nestegg.query(
      `SELECT id FROM v_accounts WHERE parent_id IS NULL AND kind = '${kind}' AND archived = 0 AND name = '${name}'`,
    );
    let id = row?.id;
    if (id === undefined) {
      id = nestegg.action("account.create", { name: it.item, kind }).id;
      created.push(it.item);
    }
    checkNoOverlap({ id, name: it.item }, null);
    nestegg.db.put("targets", String(id), target(it.kind, it.value, it.max));
    groups[it.item] = id;
  }
  // A budget limited to some accounts also covers the plan's saving groups,
  // so what's moved into them counts.
  const scope = nestegg.db.get("settings", "accounts");
  if (scope) {
    const ids = new Set(scope.ids);
    for (const it of items) if (it.side === "saving") ids.add(groups[it.item]);
    nestegg.db.put("settings", "accounts", { ids: [...ids] });
  }
  const applied = { plan_id, name: plan.name, groups, sorting: "open" };
  nestegg.db.put("settings", "plan", applied);
  return { ...applied, created };
};

// ---- which accounts the budget covers

plugin.commands.accounts = () => {
  const scope = nestegg.db.get("settings", "accounts");
  const all = nestegg.query(
    `SELECT id, name, path, kind, parent_id FROM v_accounts WHERE kind IN ('asset', 'liability') AND archived = 0 ORDER BY kind, path`,
  );
  const covered = new Set(nestegg.query(`SELECT account_id FROM budget_accounts`).map((r) => r.account_id));
  return {
    chosen: !!scope,
    ids: scope?.ids ?? [],
    accounts: all.map((a) => ({ ...a, parent_id: a.parent_id ?? null, covered: covered.has(a.id) })),
  };
};

plugin.commands.set_accounts = ({ account_ids }) => {
  if (account_ids === null || account_ids === undefined) {
    if (nestegg.db.get("settings", "accounts")) nestegg.db.delete("settings", "accounts");
    return plugin.commands.accounts();
  }
  if (!Array.isArray(account_ids) || account_ids.length === 0) {
    throw new Error("pick at least one account, or pass null to cover every account");
  }
  const ids = [...new Set(account_ids.map(Number))];
  for (const id of ids) {
    if (!Number.isInteger(id)) throw new Error(`not an account id: ${id}`);
    const [a] = nestegg.query(`SELECT name, kind FROM v_accounts WHERE id = ${id}`);
    if (!a) throw new Error(`no account ${id}`);
    if (a.kind !== "asset" && a.kind !== "liability") {
      throw new Error(`${a.name} is ${a.kind === "income" ? "an income" : `an ${a.kind}`} account; a budget covers bank, card and savings accounts`);
    }
  }
  nestegg.db.put("settings", "accounts", { ids });
  return plugin.commands.accounts();
};

// ---- transfers across the budget's edge

const accountRow = (id) => nestegg.query(`SELECT id, name, kind, archived FROM v_accounts WHERE id = ${Number(id)}`)[0];
const covered = () => new Set(nestegg.query(`SELECT account_id FROM budget_accounts WHERE chosen = 1`).map((r) => r.account_id));

/** A category a crossing can count as, checked; null means not counted. */
function crossingCategory(id, direction) {
  if (id === null) return null;
  const c = accountRow(id);
  if (!c) throw new Error(`no category ${id}`);
  const ok = direction === "out" ? c.kind === "expense" : c.kind === "income" || c.kind === "expense";
  if (!ok) {
    throw new Error(direction === "out"
      ? `${c.name} isn't a spending category; money leaving the budget counts as spending`
      : `${c.name} isn't an income or spending category`);
  }
  return c.id;
}

plugin.commands.crossings = ({ month } = {}) => {
  const where = month ? `WHERE substr(x.date, 1, 7) = '${checkMonth(month)}'` : "";
  const rows = nestegg.query(`
    SELECT x.transaction_id, x.date, x.payee, x.account_id, x.account_name, x.value_cents, x.direction,
      x.budget_account_id, b.name AS budget_account_name, x.overridden, x.category_id, c.name AS category_name
    FROM budget_crossings x
    LEFT JOIN v_accounts b ON b.id = x.budget_account_id
    LEFT JOIN v_accounts c ON c.id = x.category_id
    ${where}
    ORDER BY x.date, x.transaction_id`);
  const rules = nestegg.db.list("crossing_rules").map((d) => ({ account_id: Number(d.key), out: d.value.out ?? null, in: d.value.in ?? null }));
  return {
    crossings: rows.map((r) => ({
      transaction_id: r.transaction_id,
      date: r.date,
      payee: r.payee,
      account_id: r.account_id,
      account_name: r.account_name,
      budget_account_id: r.budget_account_id,
      budget_account_name: r.budget_account_name,
      direction: r.direction,
      amount_cents: Math.abs(r.value_cents),
      overridden: !!r.overridden,
      category_id: r.category_id ?? null,
      category_name: r.category_name ?? null,
    })),
    rules,
  };
};

plugin.commands.set_crossing_rule = ({ account_id, out = null, in: into = null }) => {
  const a = accountRow(account_id);
  if (!a) throw new Error(`no account ${account_id}`);
  if (a.kind !== "asset" && a.kind !== "liability") throw new Error(`${a.name} isn't a bank, card or savings account`);
  if (covered().has(a.id)) throw new Error(`${a.name} is one of the budget's accounts; rules are for accounts outside it`);
  const rule = { out: crossingCategory(out, "out"), in: crossingCategory(into, "in") };
  if (rule.out === null && rule.in === null) {
    if (nestegg.db.get("crossing_rules", String(a.id))) nestegg.db.delete("crossing_rules", String(a.id));
  } else {
    nestegg.db.put("crossing_rules", String(a.id), rule);
  }
  return { account_id: a.id, ...rule };
};

plugin.commands.set_crossing = ({ transaction_id, category_id }) => {
  const id = Number(transaction_id);
  const [x] = nestegg.query(`SELECT direction FROM budget_crossings WHERE transaction_id = ${id} LIMIT 1`);
  if (!x) throw new Error(`transaction ${transaction_id} isn't a transfer between the budget's accounts and another account`);
  if (category_id === undefined) {
    if (nestegg.db.get("crossings", String(id))) nestegg.db.delete("crossings", String(id));
    return { transaction_id: id, follows_rule: true };
  }
  const c = crossingCategory(category_id, x.direction);
  nestegg.db.put("crossings", String(id), { category_id: c });
  return { transaction_id: id, category_id: c };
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
