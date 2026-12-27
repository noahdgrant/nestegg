// Transfer matcher: money moved between two of your own accounts comes in
// twice when you import both accounts' CSVs (a card payment is in the
// chequing CSV and the card's). This finds the two entries and merges them
// into one transfer with the core action transaction.match_transfer.
//
// A pair: same amount and currency, opposite signs, two different asset or
// liability accounts, at most `days` apart, and both uncategorized. Or one
// side was already categorized as the transfer and the other is its copy.
// When an entry matches several others equally well, it's left alone.

const DAYS = 4;

function uncategorizedId() {
  const [r] = nestegg.query("SELECT id FROM v_accounts WHERE system_key = 'uncategorized'");
  return r.id;
}

/** Pairs to merge among `ids` (new entries) or the whole book (null). */
function findPairs(ids, days = DAYS) {
  const d = Number(days);
  if (!(d >= 0 && d <= 31)) throw new Error(`days must be between 0 and 31, got ${JSON.stringify(days)}`);
  const unc = uncategorizedId();
  const only = ids === null ? "" : `AND t.transaction_id IN (${ids.map(Number).filter(Number.isInteger).join(",") || "NULL"})`;
  const rows = nestegg.query(`
    -- Worked out once: SQLite would otherwise do it again for each new entry,
    -- which takes a minute in a book of some years.
    WITH entries AS MATERIALIZED (SELECT * FROM v_transactions),
    e AS (
      SELECT t.transaction_id AS id, t.account_id, t.amount_cents, t.date, a.currency
      FROM entries t JOIN v_accounts a ON a.id = t.account_id
      WHERE t.category_id = ${unc} ${only}
    )
    SELECT e.id AS entry, c.transaction_id AS other, e.date, e.amount_cents,
           e.account_id AS entry_account, c.account_id AS other_account,
           ABS(julianday(c.date) - julianday(e.date)) AS diff,
           c.category_id <> ${unc} AS other_is_transfer
    FROM e
    JOIN entries c
      ON c.account_id <> e.account_id AND c.amount_cents = -e.amount_cents
     AND c.transaction_id <> e.id
     AND ABS(julianday(c.date) - julianday(e.date)) <= ${d}
    JOIN v_accounts ca ON ca.id = c.account_id AND ca.currency = e.currency
    WHERE c.category_id = ${unc}
       -- Already categorized as this transfer, and that side has no bank row
       -- of its own yet (else it's a second transfer of the same amount).
       OR (c.is_transfer = 1 AND c.category_id = e.account_id
           AND NOT EXISTS (SELECT 1 FROM v_import_rows r
                           WHERE r.transaction_id = c.transaction_id AND r.account_id = e.account_id))
    ORDER BY diff, e.date, e.id, c.transaction_id`);

  // The same pair shows up from both sides; keep one of each.
  const seen = new Set();
  const pairs = [];
  for (const r of rows) {
    const key = [Math.min(r.entry, r.other), Math.max(r.entry, r.other)].join(":");
    if (seen.has(key)) continue;
    seen.add(key);
    pairs.push(r);
  }

  // Closest dates first. An entry with several equally close matches is ambiguous.
  const used = new Set();
  const ambiguous = new Set();
  const chosen = [];
  const byDiff = new Map();
  for (const p of pairs) (byDiff.get(p.diff) ?? byDiff.set(p.diff, []).get(p.diff)).push(p);
  for (const diff of [...byDiff.keys()].sort((a, b) => a - b)) {
    const open = byDiff.get(diff).filter((p) => !used.has(p.entry) && !used.has(p.other));
    const count = new Map();
    for (const p of open) for (const id of [p.entry, p.other]) count.set(id, (count.get(id) ?? 0) + 1);
    for (const p of open) {
      if (count.get(p.entry) === 1 && count.get(p.other) === 1) chosen.push(p);
      // Left alone: every entry in a pair that couldn't be told apart.
      else (ambiguous.add(p.entry), ambiguous.add(p.other));
      used.add(p.entry);
      used.add(p.other);
    }
  }

  const names = new Map(nestegg.query("SELECT id, path FROM v_accounts").map((a) => [a.id, a.path]));
  return {
    pairs: chosen.map((p) => {
      // Keep the transfer if one side already is one; otherwise the older entry.
      const [kept, removed] = p.other_is_transfer
        ? [p.other, p.entry]
        : [Math.min(p.entry, p.other), Math.max(p.entry, p.other)];
      const out = p.amount_cents < 0 ? p.entry_account : p.other_account;
      const into = p.amount_cents < 0 ? p.other_account : p.entry_account;
      return {
        kept,
        removed,
        date: p.date,
        amount_cents: Math.abs(p.amount_cents),
        from: names.get(out),
        to: names.get(into),
      };
    }),
    ambiguous: [...ambiguous].sort((a, b) => a - b),
  };
}

function merge(found) {
  const merged = [];
  for (const p of found.pairs) {
    nestegg.action("transaction.match_transfer", { id: p.kept, other_id: p.removed });
    merged.push(p);
  }
  return { merged, ambiguous: found.ambiguous };
}

plugin.onEvent = (name, payload) => {
  if (name === "transaction.imported") merge(findPairs(payload.transaction_ids));
};

plugin.commands.find = ({ days } = {}) => findPairs(null, days ?? DAYS);
plugin.commands.match_all = ({ days } = {}) => merge(findPairs(null, days ?? DAYS));
