-- v_postings as the budget sees them: limited to transactions that touch an
-- account the budget covers (see accounts.sql), plus a posting to a category
-- for each transfer across the budget's edge that counts as one (see
-- crossings.sql; its posting_id is the negated id of the uncovered side).
-- With no choice of accounts, every posting.
SELECT posting_id, transaction_id, date, payee, transaction_memo, account_id, account_name,
  account_kind, amount_cents, memo, cleared, currency, value_cents FROM (
  WITH
    bp_cov AS MATERIALIZED (SELECT account_id, chosen FROM budget_accounts),
    bp_scoped AS MATERIALIZED (SELECT EXISTS (SELECT 1 FROM bp_cov WHERE chosen = 1) AS on_)
  SELECT p.posting_id, p.transaction_id, p.date, p.payee, p.transaction_memo, p.account_id, p.account_name,
    p.account_kind, p.amount_cents, p.memo, p.cleared, p.currency, p.value_cents
  FROM v_postings p
  WHERE NOT (SELECT on_ FROM bp_scoped)
     OR p.transaction_id IN (
       SELECT q.transaction_id FROM v_postings q
       WHERE q.account_id IN (SELECT account_id FROM bp_cov)
     )
  UNION ALL
  SELECT -p.posting_id, p.transaction_id, p.date, p.payee, p.transaction_memo, c.id, c.name,
    c.kind, p.value_cents, p.memo, p.cleared, c.currency, p.value_cents
  FROM budget_crossings x
  JOIN v_postings p ON p.posting_id = x.posting_id
  JOIN accounts c ON c.id = x.category_id
)
