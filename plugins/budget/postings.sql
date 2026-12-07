-- v_postings, limited to transactions that touch an account the budget covers
-- (see accounts.sql). With no choice made, every posting.
SELECT p.* FROM v_postings p
WHERE NOT EXISTS (SELECT 1 FROM budget_accounts WHERE chosen = 1)
   OR p.transaction_id IN (
     SELECT q.transaction_id FROM v_postings q
     WHERE q.account_id IN (SELECT account_id FROM budget_accounts)
   )
