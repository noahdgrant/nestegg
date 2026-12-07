-- Transfers across the budget's edge: between an account the budget covers
-- and an asset or liability account it doesn't (only once some accounts are
-- chosen; see accounts.sql). One row per posting on the uncovered side.
-- direction: "out" when money left the budget, "in" when it came in.
-- category_id: what the budget counts it as, or NULL for nothing. It comes
-- from the transaction's own choice if it has one (crossings, key
-- <transaction_id> {category_id}), else the uncovered account's rule
-- (crossing_rules, key <account_id> {out, in}).
SELECT posting_id, transaction_id, date, payee, account_id, account_name, value_cents, direction,
  budget_account_id, overridden, category_id FROM (
  WITH
    crossing_doc AS MATERIALIZED (SELECT collection, key, value_json AS v FROM plugin_data WHERE plugin_id = 'budget'),
    crossing_cov AS MATERIALIZED (SELECT account_id FROM budget_accounts WHERE chosen = 1)
  SELECT p.posting_id, p.transaction_id, p.date, p.payee, p.account_id, p.account_name, p.value_cents,
    CASE WHEN p.value_cents > 0 THEN 'out' ELSE 'in' END AS direction,
    (SELECT q.account_id FROM v_postings q
     WHERE q.transaction_id = p.transaction_id AND q.account_id IN (SELECT account_id FROM crossing_cov)
     ORDER BY q.posting_id LIMIT 1) AS budget_account_id,
    o.v IS NOT NULL AS overridden,
    CASE WHEN o.v IS NOT NULL THEN json_extract(o.v, '$.category_id')
      ELSE json_extract(r.v, CASE WHEN p.value_cents > 0 THEN '$.out' ELSE '$.in' END)
    END AS category_id
  FROM v_postings p
  LEFT JOIN crossing_doc o ON o.collection = 'crossings' AND o.key = CAST(p.transaction_id AS TEXT)
  LEFT JOIN crossing_doc r ON r.collection = 'crossing_rules' AND r.key = CAST(p.account_id AS TEXT)
  WHERE p.account_kind IN ('asset', 'liability')
    AND p.account_id NOT IN (SELECT account_id FROM crossing_cov)
    AND EXISTS (
      SELECT 1 FROM v_postings q
      WHERE q.transaction_id = p.transaction_id AND q.account_id IN (SELECT account_id FROM crossing_cov)
    )
)
