// Import review.
//
// Every imported transaction waits here until you approve its category.
// Commands (run with `nestegg run import-review <command> '<json>'`):
//   list                                   pending transactions + suggestions
//   approve     {transaction_id, category_id?}
//               category_id defaults to the current category if one is set,
//               otherwise the suggestion
//   approve_all {min_confidence?}          approve every suggestion at or
//                                          above min_confidence (default 0.8)
//
// Suggestions come from i_suggestions: every installed plugin that provides the
// "suggestions" interface. When several suggest a category for the same
// transaction, the most confident one wins.

plugin.onEvent = (name, payload) => {
  if (name === "transaction.imported") {
    for (const id of payload.transaction_ids) {
      nestegg.db.put("pending", String(id), { batch_id: payload.batch_id });
    }
  } else if (name === "transaction.changed" && payload.kind === "deleted") {
    const key = String(payload.transaction_id);
    if (nestegg.db.get("pending", key)) nestegg.db.delete("pending", key);
  }
};

function suggestions() {
  const map = new Map();
  for (const s of nestegg.query("SELECT * FROM i_suggestions")) {
    const prev = map.get(s.transaction_id);
    if (!prev || s.confidence > prev.confidence) map.set(s.transaction_id, s);
  }
  return map;
}

function pending() {
  const ids = nestegg.db
    .list("pending")
    .map((d) => Number(d.key))
    .filter(Number.isInteger);
  if (ids.length === 0) return [];
  const sugg = suggestions();
  const rows = nestegg.query(`
    SELECT t.transaction_id, t.date, t.payee, t.account_id, t.account_name, t.amount_cents, t.currency,
           t.category_id, t.category_name,
           (a.system_key = 'uncategorized') AS uncategorized
    FROM v_transactions t
    LEFT JOIN v_accounts a ON a.id = t.category_id
    -- A transfer has a row in each account; show it from the account it was
    -- imported into.
    LEFT JOIN v_import_rows r ON r.import_row_id = t.import_row_id
    WHERE t.transaction_id IN (${ids.join(",")})
      AND (r.account_id IS NULL OR r.account_id = t.account_id)
    ORDER BY t.date, t.transaction_id`);
  return rows.map((r) => {
    const s = sugg.get(r.transaction_id);
    return {
      ...r,
      uncategorized: !!r.uncategorized,
      suggestion: s
        ? { category_id: s.category_id, category_name: s.category_name,
            confidence: s.confidence, reason: s.reason, source: s.source }
        : null,
    };
  });
}

function approveOne(item, categoryId) {
  const chosen =
    categoryId ??
    (item.uncategorized ? item.suggestion?.category_id : item.category_id);
  if (chosen === undefined || chosen === null) {
    throw new Error(
      `transaction ${item.transaction_id} (${item.payee}) has no suggestion; pass category_id`,
    );
  }
  if (chosen !== item.category_id) {
    nestegg.action("transaction.set_category", {
      id: item.transaction_id,
      category_id: chosen,
    });
  }
  nestegg.db.delete("pending", String(item.transaction_id));
  return { transaction_id: item.transaction_id, category_id: chosen };
}

plugin.commands.list = () => pending();

plugin.commands.approve = ({ transaction_id, category_id, items }) => {
  const queue = pending();
  const one = ({ transaction_id, category_id }) => {
    const item = queue.find((p) => p.transaction_id === Number(transaction_id));
    if (!item) throw new Error(`transaction ${transaction_id} is not waiting for review`);
    return approveOne(item, category_id ?? null);
  };
  if (Array.isArray(items)) return { approved: items.map(one) };
  return one({ transaction_id, category_id });
};

plugin.commands.approve_all = ({ min_confidence = 0.8 } = {}) => {
  const approved = [];
  let left = 0;
  for (const item of pending()) {
    const s = item.suggestion;
    if (item.uncategorized && s && s.confidence >= min_confidence) {
      approved.push(approveOne(item, s.category_id));
    } else left += 1;
  }
  return { approved: approved.length, still_pending: left };
};
