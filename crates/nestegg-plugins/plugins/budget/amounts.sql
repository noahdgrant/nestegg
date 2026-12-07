-- Budget amounts per month and category, computed live from the budget's
-- settings and each month's income base (months.sql), so they never go stale.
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
    based AS (SELECT month, income_base, base_cents FROM budget_months),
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
