// Investments: accounts that hold investments (a TFSA, an RRSP, a brokerage
// account), what was put in and taken out, what they're worth, and the
// growth in between; plus contribution room for registered accounts.
//
// Storage:
//   accounts  key <account_id>            {type, owner, before_cents}
//   room      key <owner>|<type>|<year>   {room_cents}
//   settings  key "value_account"         {id}: the equity account value changes go against
//
// Money moved in or out of an investment account is a contribution or a
// withdrawal. A change in its value is recorded against an equity account
// ("Investment value changes"), so it is growth, not a contribution, and
// budgets don't count it as saving. Opening balances (also equity) count as
// growth too; before_cents is what was contributed before the records start.
"use strict";

const TYPES = { tfsa: "TFSA", rrsp: "RRSP", fhsa: "FHSA", non_registered: "Non-registered", other: "Other" };
const REGISTERED = ["tfsa", "rrsp", "fhsa"];
const VALUE_ACCOUNT_NAME = "Investment value changes";

const int = (v, what) => {
  const n = Number(v);
  if (!Number.isInteger(n)) throw new Error(`${what} must be a whole number, got ${JSON.stringify(v)}`);
  return n;
};
const account = (id) => nestegg.query(`SELECT id, name, path, kind, archived FROM v_accounts WHERE id = ${int(id, "account_id")}`)[0];
const configured = () =>
  nestegg.db.list("accounts").map((d) => ({ account_id: Number(d.key), type: "other", owner: null, before_cents: 0, ...d.value }));
const today = () => new Date().toISOString().slice(0, 10);

/** Every posting of the investment accounts, with whether its transaction touches equity. */
function postings(ids) {
  if (!ids.length) return [];
  return nestegg.query(`
    SELECT p.transaction_id, p.date, p.account_id, p.value_cents,
      EXISTS (SELECT 1 FROM v_postings e WHERE e.transaction_id = p.transaction_id AND e.account_kind = 'equity') AS equity
    FROM v_postings p WHERE p.account_id IN (${ids.join(",")})
    ORDER BY p.date, p.transaction_id`);
}

plugin.commands.overview = () => {
  const list = configured();
  const ids = list.map((a) => a.account_id);
  const rows = postings(ids);
  const names = new Map(
    ids.length ? nestegg.query(`SELECT id, name, path FROM v_accounts WHERE id IN (${ids.join(",")})`).map((r) => [r.id, r]) : [],
  );
  const accounts = list
    .filter((a) => names.has(a.account_id))
    .map((a) => {
      const mine = rows.filter((r) => r.account_id === a.account_id);
      const value = mine.reduce((s, r) => s + r.value_cents, 0);
      const moved = mine.filter((r) => !r.equity);
      const contributed = moved.filter((r) => r.value_cents > 0).reduce((s, r) => s + r.value_cents, 0);
      const withdrawn = -moved.filter((r) => r.value_cents < 0).reduce((s, r) => s + r.value_cents, 0);
      const net = a.before_cents + contributed - withdrawn;
      const updates = mine.filter((r) => r.equity);
      const last = updates.length ? updates[updates.length - 1].date : null;
      return {
        account_id: a.account_id,
        name: names.get(a.account_id).name,
        path: names.get(a.account_id).path,
        type: a.type,
        type_name: TYPES[a.type] ?? a.type,
        owner: a.owner,
        before_cents: a.before_cents,
        contributed_cents: contributed,
        withdrawn_cents: withdrawn,
        net_cents: net,
        value_cents: value,
        growth_cents: value - net,
        growth_pct: net > 0 ? Math.round(((value - net) / net) * 10000) / 100 : null,
        last_value_update: last,
      };
    })
    .sort((x, y) => y.value_cents - x.value_cents);
  const sum = (f) => accounts.reduce((s, a) => s + f(a), 0);
  const totals = { value_cents: sum((a) => a.value_cents), net_cents: sum((a) => a.net_cents) };
  totals.growth_cents = totals.value_cents - totals.net_cents;
  totals.growth_pct = totals.net_cents > 0 ? Math.round((totals.growth_cents / totals.net_cents) * 10000) / 100 : null;

  const candidates = nestegg
    .query(`SELECT id, path FROM v_accounts WHERE kind = 'asset' AND archived = 0 ORDER BY path`)
    .filter((r) => !ids.includes(r.id));
  return { accounts, totals, candidates, history: history(accounts, rows), room: roomRows(list, rows), types: TYPES };
};

/** Month-end value per account and in total, and total net contributions. */
function history(accounts, rows) {
  if (!rows.length) return { months: [], value: {}, total: [], net: [] };
  const first = rows[0].date.slice(0, 7);
  const last = today().slice(0, 7);
  const months = [];
  for (let [y, m] = first.split("-").map(Number); `${y}-${String(m).padStart(2, "0")}` <= last; m === 12 ? ((m = 1), y++) : m++) {
    months.push(`${y}-${String(m).padStart(2, "0")}`);
  }
  const before = accounts.reduce((s, a) => s + a.before_cents, 0);
  const value = {};
  for (const a of accounts) value[a.account_id] = months.map(() => 0);
  const net = months.map(() => before);
  const total = months.map(() => 0);
  for (const r of rows) {
    const i = months.indexOf(r.date.slice(0, 7));
    if (i < 0 || !(r.account_id in value)) continue;
    for (let j = i; j < months.length; j++) {
      value[r.account_id][j] += r.value_cents;
      total[j] += r.value_cents;
      if (!r.equity) net[j] += r.value_cents;
    }
  }
  return { months, value, total, net };
}

/**
 * Room per owner, type and year: what was entered from the government's
 * figure, and what that year's contributions used. Money moved between two
 * accounts of the same owner and type (a direct transfer) uses no room.
 */
function roomRows(list, rows) {
  const out = [];
  for (const d of nestegg.db.list("room")) {
    const [owner, type, year] = d.key.split("|");
    const group = new Set(list.filter((a) => a.type === type && (a.owner ?? "") === owner).map((a) => a.account_id));
    const byTxn = new Map();
    for (const r of rows) {
      if (r.equity || !group.has(r.account_id) || r.date.slice(0, 4) !== year) continue;
      byTxn.set(r.transaction_id, (byTxn.get(r.transaction_id) ?? 0) + r.value_cents);
    }
    const used = [...byTxn.values()].filter((c) => c > 0).reduce((s, c) => s + c, 0);
    out.push({
      owner,
      type,
      type_name: TYPES[type] ?? type,
      year: Number(year),
      room_cents: d.value.room_cents,
      used_cents: used,
      left_cents: d.value.room_cents - used,
      accounts: [...group],
    });
  }
  return out.sort((a, b) => b.year - a.year || a.owner.localeCompare(b.owner) || a.type.localeCompare(b.type));
}

plugin.commands.set_account = ({ account_id, type, owner, before_cents }) => {
  const a = account(account_id);
  if (!a) throw new Error(`no account ${account_id}`);
  if (a.kind !== "asset") throw new Error(`${a.name} isn't an asset account; investments are assets`);
  const cur = nestegg.db.get("accounts", String(a.id)) ?? { type: "other", owner: null, before_cents: 0 };
  const next = { ...cur };
  if (type !== undefined) {
    if (!(type in TYPES)) throw new Error(`type must be one of ${Object.keys(TYPES).join(", ")}`);
    next.type = type;
  }
  if (owner !== undefined) next.owner = owner === null || String(owner).trim() === "" ? null : String(owner).trim();
  if (before_cents !== undefined) {
    next.before_cents = int(before_cents, "before_cents");
    if (next.before_cents < 0) throw new Error("before_cents can't be negative");
  }
  nestegg.db.put("accounts", String(a.id), next);
  return { account_id: a.id, ...next };
};

plugin.commands.remove_account = ({ account_id }) => {
  const key = String(int(account_id, "account_id"));
  if (!nestegg.db.get("accounts", key)) throw new Error(`account ${account_id} isn't an investment account here`);
  nestegg.db.delete("accounts", key);
  return { removed: Number(key) };
};

/** The equity account value changes go against: the saved one, one by that name, or a new one. */
function valueAccount() {
  const saved = nestegg.db.get("settings", "value_account");
  if (saved) {
    const a = account(saved.id);
    if (a && a.kind === "equity" && !a.archived) return a.id;
  }
  const [found] = nestegg.query(
    `SELECT id FROM v_accounts WHERE kind = 'equity' AND archived = 0 AND name = '${VALUE_ACCOUNT_NAME}' ORDER BY id LIMIT 1`,
  );
  const id = found?.id ?? nestegg.action("account.create", { name: VALUE_ACCOUNT_NAME, kind: "equity" }).id;
  nestegg.db.put("settings", "value_account", { id });
  return id;
}

plugin.commands.update_value = ({ account_id, value_cents, date }) => {
  const id = int(account_id, "account_id");
  if (!nestegg.db.get("accounts", String(id))) throw new Error(`account ${account_id} isn't an investment account here; add it first`);
  const value = int(value_cents, "value_cents");
  const when = date ?? today();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(when)) throw new Error(`date must look like 2026-12-07, got ${JSON.stringify(date)}`);
  const [{ cents }] = nestegg.query(
    `SELECT COALESCE(SUM(value_cents), 0) AS cents FROM v_postings WHERE account_id = ${id} AND date <= '${when}'`,
  );
  const change = value - cents;
  if (change === 0) return { account_id: id, value_cents: value, change_cents: 0, transaction_id: null };
  const a = account(id);
  const t = nestegg.action("transaction.create", {
    date: when,
    payee: `Value update: ${a.name}`,
    account_id: id,
    amount_cents: change,
    category_id: valueAccount(),
  });
  return { account_id: id, value_cents: value, change_cents: change, transaction_id: t.id };
};

plugin.commands.set_room = ({ owner, type, year, room_cents }) => {
  const o = String(owner ?? "").trim();
  if (!o) throw new Error("room belongs to a person: give an owner");
  if (o.includes("|")) throw new Error('an owner can\'t contain "|"');
  if (!REGISTERED.includes(type)) throw new Error(`room is for ${REGISTERED.map((t) => TYPES[t]).join(", ")}`);
  const y = int(year, "year");
  const key = `${o}|${type}|${y}`;
  if (room_cents === null) {
    if (nestegg.db.get("room", key)) nestegg.db.delete("room", key);
    return { owner: o, type, year: y, removed: true };
  }
  nestegg.db.put("room", key, { room_cents: int(room_cents, "room_cents") });
  return { owner: o, type, year: y, room_cents: Number(room_cents) };
};
