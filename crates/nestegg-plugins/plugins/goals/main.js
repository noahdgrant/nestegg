// Savings goals: something to save for, an amount and a date, how much is set
// aside so far, and what to save each month to get there.
//
// Storage:
//   goals  key <goal_id>  {name, target_cents, due: "YYYY-MM-DD", account_id|null, saved_cents}
//
// Money for several goals can sit in one account, so a goal's progress is
// what's set aside for it (add_to_goal), not the account's balance. The
// monthly amounts come from amounts.sql, which budgets read as saving targets.
"use strict";

const int = (v, what) => {
  const n = Number(v);
  if (!Number.isInteger(n)) throw new Error(`${what} must be a whole number of cents, got ${JSON.stringify(v)}`);
  return n;
};
const thisMonth = () => new Date().toISOString().slice(0, 7);
const today = () => new Date().toISOString().slice(0, 10);

function assetAccount(id) {
  const [a] = nestegg.query(`SELECT id, name, kind, archived FROM v_accounts WHERE id = ${int(id, "account_id")}`);
  if (!a) throw new Error(`no account ${id}`);
  if (a.kind !== "asset") throw new Error(`${a.name} isn't an asset account; goals are saved in a bank or savings account`);
  return a;
}

function goal(goal_id) {
  const doc = nestegg.db.get("goals", String(goal_id ?? ""));
  if (!doc) throw new Error(`no goal ${JSON.stringify(goal_id)}`);
  return doc;
}

plugin.commands.overview = () => {
  const docs = nestegg.db.list("goals");
  const month = thisMonth();
  const amounts = new Map();
  const months = new Map();
  for (const r of nestegg.query(`SELECT goal_id, month, amount_cents FROM goals_amounts`)) {
    months.set(r.goal_id, (months.get(r.goal_id) ?? 0) + 1);
    if (r.month === month) amounts.set(r.goal_id, r.amount_cents);
  }
  const ids = [...new Set(docs.map((d) => d.value.account_id).filter((id) => id != null))];
  const accts = new Map(
    ids.length
      ? nestegg.query(`
          SELECT a.id, a.name, a.path, COALESCE((SELECT SUM(value_cents) FROM v_postings p WHERE p.account_id = a.id), 0) AS balance_cents
          FROM v_accounts a WHERE a.id IN (${ids.join(",")})`).map((r) => [r.id, r])
      : [],
  );
  const goals = docs
    .map((d) => {
      const g = d.value;
      const left = Math.max(0, g.target_cents - g.saved_cents);
      const status = left === 0 ? "done" : g.due <= today() ? "overdue" : "saving";
      return {
        goal_id: d.key,
        name: g.name,
        target_cents: g.target_cents,
        due: g.due,
        account_id: g.account_id ?? null,
        account_name: accts.get(g.account_id)?.name ?? null,
        saved_cents: g.saved_cents,
        left_cents: left,
        months_left: months.get(d.key) ?? 0,
        monthly_cents: status === "overdue" ? left : (amounts.get(d.key) ?? 0),
        status,
      };
    })
    .sort((a, b) => a.due.localeCompare(b.due) || a.name.localeCompare(b.name));
  const accounts = [...accts.values()].map((a) => {
    const set = goals.filter((g) => g.account_id === a.id).reduce((s, g) => s + g.saved_cents, 0);
    return { account_id: a.id, name: a.name, path: a.path, balance_cents: a.balance_cents, set_aside_cents: set, free_cents: a.balance_cents - set };
  });
  const candidates = nestegg.query(`SELECT id, path FROM v_accounts WHERE kind = 'asset' AND archived = 0 ORDER BY path`);
  return { goals, accounts, candidates };
};

plugin.commands.save_goal = ({ goal_id, name, target_cents, due, account_id = null, saved_cents }) => {
  const cur = goal_id ? goal(goal_id) : null;
  const n = String(name ?? "").trim();
  if (!n) throw new Error("a goal needs a name");
  const target = int(target_cents, "target_cents");
  if (target <= 0) throw new Error("target_cents must be more than 0");
  if (!/^\d{4}-\d{2}-\d{2}$/.test(String(due)) || Number.isNaN(Date.parse(due))) {
    throw new Error(`due must be a date like 2027-04-01, got ${JSON.stringify(due)}`);
  }
  const acct = account_id == null || account_id === "" ? null : assetAccount(account_id).id;
  const saved = saved_cents === undefined ? (cur?.saved_cents ?? 0) : int(saved_cents, "saved_cents");
  if (saved < 0) throw new Error("saved_cents can't be negative");
  const id = goal_id ? String(goal_id) : `g${Date.now().toString(36)}`;
  const value = { name: n, target_cents: target, due, account_id: acct, saved_cents: saved };
  nestegg.db.put("goals", id, value);
  return { goal_id: id, ...value };
};

plugin.commands.add_to_goal = ({ goal_id, amount_cents }) => {
  const g = goal(goal_id);
  const saved = g.saved_cents + int(amount_cents, "amount_cents");
  if (saved < 0) {
    const [{ decimals }] = nestegg.query("SELECT decimals FROM v_book");
    throw new Error(`only ${(g.saved_cents / 10 ** decimals).toFixed(decimals)} is set aside for ${g.name}`);
  }
  const value = { ...g, saved_cents: saved };
  nestegg.db.put("goals", String(goal_id), value);
  return { goal_id: String(goal_id), ...value };
};

plugin.commands.delete_goal = ({ goal_id }) => {
  goal(goal_id);
  nestegg.db.delete("goals", String(goal_id));
  return { goal_id: String(goal_id), deleted: true };
};
