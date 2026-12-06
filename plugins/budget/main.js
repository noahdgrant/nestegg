// Budget: a monthly target per spending category, either a percent of the
// month's income or a fixed amount. Amounts are computed live by the view
// budget_amounts (see amounts.sql); this file only edits the settings.

const BASES = ["last_month", "this_month", "planned"];
const MONTH = /^\d{4}-(0[1-9]|1[0-2])$/;

function checkMonth(month) {
  if (!MONTH.test(String(month))) throw new Error(`month must look like 2026-12, got ${JSON.stringify(month)}`);
  return String(month);
}

function category(id) {
  const n = Number(id);
  if (!Number.isInteger(n)) throw new Error(`category_id must be a number, got ${JSON.stringify(id)}`);
  const [row] = nestegg.query(`SELECT id, name, kind, system_key FROM v_accounts WHERE id = ${n}`);
  if (!row) throw new Error(`no category ${n}`);
  const [folder] = nestegg.query(`
    SELECT 1 AS yes FROM v_accounts c WHERE c.parent_id = ${n} AND c.archived = 0
      AND NOT EXISTS (SELECT 1 FROM v_postings p WHERE p.account_id = ${n})`);
  if (folder && row.kind === "expense") throw new Error(`${row.name} holds other categories; budget those instead`);
  if (row.kind !== "expense") throw new Error(`${row.name} is ${row.kind === "income" || row.kind === "asset" || row.kind === "equity" ? "an" : "a"} ${row.kind} account; budgets are for spending categories`);
  return row;
}

function target(kind, value) {
  if (kind === "none") return { kind };
  const v = Number(value);
  if (kind === "percent") {
    if (!(v >= 0 && v <= 100)) throw new Error(`a percent must be between 0 and 100, got ${JSON.stringify(value)}`);
    return { kind, value: v };
  }
  if (kind === "fixed") {
    if (!(Number.isInteger(v) && v >= 0)) throw new Error(`a fixed amount is whole cents, 0 or more, got ${JSON.stringify(value)}`);
    return { kind, value: v };
  }
  throw new Error(`kind must be "percent" or "fixed", got ${JSON.stringify(kind)}`);
}

plugin.commands.set_target = ({ category_id, kind, value, month }) => {
  const c = category(category_id);
  const t = target(kind, value);
  if (month === undefined || month === null) {
    if (t.kind === "none") throw new Error(`kind "none" is only for one month; use clear_target to remove a target`);
    nestegg.db.put("targets", String(c.id), t);
  } else {
    nestegg.db.put("overrides", `${checkMonth(month)}:${c.id}`, t);
  }
  return { category: c.name, ...t, month: month ?? "every month" };
};

plugin.commands.clear_target = ({ category_id, month }) => {
  const c = category(category_id);
  const [collection, key] =
    month === undefined || month === null ? ["targets", String(c.id)] : ["overrides", `${checkMonth(month)}:${c.id}`];
  if (nestegg.db.get(collection, key)) nestegg.db.delete(collection, key);
  return { category: c.name, cleared: month ?? "every month" };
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
    SELECT a.id AS category_id, a.name, a.path, a.system_key,
           b.kind, b.value, b.amount_cents,
           COALESCE((SELECT SUM(p.value_cents) FROM v_postings p
                     WHERE p.account_id = a.id AND substr(p.date, 1, 7) = '${month}'), 0) AS spent_cents,
           EXISTS (SELECT 1 FROM v_postings p WHERE p.account_id = a.id) AS used
    FROM v_accounts a
    LEFT JOIN budget_amounts b ON b.category_id = a.id AND b.month = '${month}'
    WHERE a.kind = 'expense' AND a.archived = 0
      -- Folders (accounts with sub-accounts) aren't categories unless spending
      -- was put on them directly.
      AND (NOT EXISTS (SELECT 1 FROM v_accounts c WHERE c.parent_id = a.id AND c.archived = 0)
           OR EXISTS (SELECT 1 FROM v_postings p WHERE p.account_id = a.id))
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
  const categories = rows.map((r) => ({
    category_id: r.category_id,
    name: r.name,
    path: r.path,
    used: !!r.used,
    uncategorized: r.system_key === "uncategorized",
    kind: r.kind ?? null,
    value: r.value ?? null,
    amount_cents: r.amount_cents ?? null,
    spent_cents: r.spent_cents,
    this_month_only: overrides.has(r.category_id),
  }));
  const budgeted = categories.reduce((s, c) => s + (c.amount_cents ?? 0), 0);
  const spent = categories.reduce((s, c) => s + c.spent_cents, 0);
  return {
    month,
    income_base: income.base,
    income_base_this_month_only: income.this_month_only,
    planned_cents: income.planned_cents,
    base_cents,
    income_actual_cents: actual,
    budgeted_cents: budgeted,
    spent_cents: spent,
    unbudgeted_cents: base_cents - budgeted,
    categories,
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
