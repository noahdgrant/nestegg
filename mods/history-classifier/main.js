// History classifier.
//
// When transactions are imported, look at how you categorized the same or a
// similar payee before and suggest the category you used most. Suggestions
// are published in the view history_classifier_suggestions:
//   transaction_id, category_id, category_name, confidence (0-1), reason

// Bank payee text varies ("NO FRILLS #3412 TORONTO"), so compare a
// normalized form: uppercase letters only, numbers and symbols removed.
function normalize(payee) {
  return String(payee ?? "")
    .toUpperCase()
    .replace(/[0-9#*]+/g, " ")
    .replace(/[^A-Z&' ]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

// A looser key: the first two words. Catches "AMAZON MKTPLACE" vs "AMAZON COM".
function looseKey(payee) {
  return normalize(payee).split(" ").slice(0, 2).join(" ");
}

function tally(map, key, row) {
  if (!key) return;
  const byCat = map.get(key) ?? new Map();
  const c = byCat.get(row.category_id) ?? { n: 0, name: row.category_name };
  c.n += 1;
  byCat.set(row.category_id, c);
  map.set(key, byCat);
}

function best(byCat, excludeId) {
  if (!byCat) return null;
  let total = 0;
  let top = null;
  for (const [id, c] of byCat) {
    if (id === excludeId) continue;
    total += c.n;
    if (!top || c.n > top.n) top = { id, ...c };
  }
  return top ? { ...top, total } : null;
}

mod.onEvent = (name, payload) => {
  if (name !== "transaction.imported") return;
  const ids = payload.transaction_ids.map(Number).filter(Number.isInteger);
  if (ids.length === 0) return;
  const idList = ids.join(",");

  const history = nestegg.query(`
    SELECT payee, category_id, category_name FROM v_transactions
    WHERE category_id IS NOT NULL
      AND category_id <> (SELECT id FROM v_accounts WHERE system_key = 'uncategorized')
      AND transaction_id NOT IN (${idList})`);
  const exact = new Map();
  const loose = new Map();
  for (const row of history) {
    tally(exact, normalize(row.payee), row);
    tally(loose, looseKey(row.payee), row);
  }

  const fresh = nestegg.query(`
    SELECT transaction_id, payee, account_id FROM v_transactions
    WHERE transaction_id IN (${idList})`);
  for (const t of fresh) {
    let pick = best(exact.get(normalize(t.payee)), t.account_id);
    let how = "the same payee";
    let scale = 1;
    if (!pick) {
      pick = best(loose.get(looseKey(t.payee)), t.account_id);
      how = `payees starting "${looseKey(t.payee)}"`;
      scale = 0.7;
    }
    if (!pick) continue;
    // Agreement among past choices, discounted until there are 3 of them.
    const confidence = (pick.n / pick.total) * Math.min(1, pick.total / 3) * scale;
    nestegg.db.put("suggestions", String(t.transaction_id), {
      category_id: pick.id,
      category_name: pick.name,
      confidence: Math.round(confidence * 100) / 100,
      reason: `${how} went to ${pick.name} ${pick.n} of ${pick.total} times`,
    });
  }
};
