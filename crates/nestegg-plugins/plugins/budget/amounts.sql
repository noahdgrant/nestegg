-- Budget amounts per month and category, computed live from the budget's
-- settings and actual income, so they never go stale.
--   targets    key <category_id>          {kind: "percent"|"fixed", value, max?}
--   overrides  key <YYYY-MM>:<category_id> same shape, for one month
--   income     key <YYYY-MM> or "default"  {base: "last_month"|"this_month"|"planned", planned_cents}
-- percent: value is a % of the month's income base; fixed: value is cents.
-- max makes the target a range from value to max; max_cents is NULL without.
-- category_id is a spending category or group (expense), or an account or
-- group money is saved into (asset or liability).
SELECT month, category_id, kind, value, max, income_base, base_cents, amount_cents, max_cents FROM (
  WITH RECURSIVE
    doc AS (
      SELECT collection, key, value_json AS v FROM plugin_data WHERE plugin_id = 'budget'
    ),
    bounds AS (
      SELECT
        COALESCE((SELECT MIN(substr(date, 1, 7)) FROM v_postings), strftime('%Y-%m', 'now')) AS first,
        MAX(
          strftime('%Y-%m', 'now', 'start of month', '+1 month'),
          COALESCE((SELECT MAX(substr(key, 1, 7)) FROM doc WHERE collection IN ('overrides', 'income') AND key GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]*'), '')
        ) AS last
    ),
    months(month) AS (
      SELECT first FROM bounds
      UNION ALL
      SELECT strftime('%Y-%m', month || '-01', '+1 month') FROM months, bounds WHERE month < bounds.last
    ),
    income(month, cents) AS (
      SELECT substr(date, 1, 7), -SUM(value_cents) FROM budget_postings
      WHERE account_kind = 'income' GROUP BY 1
    ),
    settings AS (
      SELECT m.month,
        COALESCE(
          (SELECT json_extract(v, '$.base') FROM doc WHERE collection = 'income' AND key = m.month),
          (SELECT json_extract(v, '$.base') FROM doc WHERE collection = 'income' AND key = 'default'),
          'last_month') AS income_base,
        COALESCE(
          (SELECT json_extract(v, '$.planned_cents') FROM doc WHERE collection = 'income' AND key = m.month),
          (SELECT json_extract(v, '$.planned_cents') FROM doc WHERE collection = 'income' AND key = 'default'),
          0) AS planned_cents
      FROM months m
    ),
    -- income is read once: SQLite expands a view again for every mention.
    based AS (
      SELECT s.month, s.income_base,
        CASE s.income_base WHEN 'planned' THEN s.planned_cents ELSE COALESCE(i.cents, 0) END AS base_cents
      FROM settings s
      LEFT JOIN income i ON s.income_base <> 'planned' AND i.month = CASE s.income_base
        WHEN 'this_month' THEN s.month
        ELSE strftime('%Y-%m', s.month || '-01', '-1 month')
      END
    ),
    targets AS (
      SELECT CAST(key AS INTEGER) AS category_id, json_extract(v, '$.kind') AS kind, json_extract(v, '$.value') AS value,
        json_extract(v, '$.max') AS max
      FROM doc WHERE collection = 'targets'
    ),
    overrides AS (
      SELECT substr(key, 1, 7) AS month, CAST(substr(key, 9) AS INTEGER) AS category_id,
        json_extract(v, '$.kind') AS kind, json_extract(v, '$.value') AS value,
        json_extract(v, '$.max') AS max
      FROM doc WHERE collection = 'overrides'
    ),
    cells AS (
      SELECT b.month, c.category_id, b.income_base, b.base_cents,
        COALESCE(o.kind, t.kind) AS kind,
        CASE WHEN o.kind IS NOT NULL THEN o.value ELSE t.value END AS value,
        CASE WHEN o.kind IS NOT NULL THEN o.max ELSE t.max END AS max
      FROM based b
      CROSS JOIN (SELECT category_id FROM targets UNION SELECT category_id FROM overrides) c
      LEFT JOIN targets t ON t.category_id = c.category_id
      LEFT JOIN overrides o ON o.month = b.month AND o.category_id = c.category_id
    )
  -- Percent targets share the month's income by largest remainder: each gets
  -- its whole cents, and the cents left over go to those with the biggest
  -- fractions, so targets adding up to 100% come to exactly the income
  -- (rounding each on its own can leave a cent over or short).
  SELECT month, category_id, kind, value, max, income_base, base_cents,
    CASE kind
      WHEN 'percent' THEN whole + (CASE WHEN rank_in_month <= spare THEN 1 ELSE 0 END)
      ELSE CAST(value AS INTEGER)
    END AS amount_cents,
    CASE
      WHEN max IS NULL THEN NULL
      WHEN kind = 'percent' THEN CAST(ROUND(base_cents * max / 100.0) AS INTEGER)
      ELSE CAST(max AS INTEGER)
    END AS max_cents
  FROM (
    SELECT *,
      CAST(ROUND(SUM(exact) OVER (PARTITION BY month, kind)) AS INTEGER)
        - SUM(whole) OVER (PARTITION BY month, kind) AS spare,
      ROW_NUMBER() OVER (PARTITION BY month, kind ORDER BY exact - whole DESC, category_id) AS rank_in_month
    FROM (
      SELECT *, base_cents * value / 100.0 AS exact, CAST(base_cents * value / 100.0 AS INTEGER) AS whole
      FROM cells
      WHERE kind IN ('percent', 'fixed')
    )
  )
)
