-- The asset and liability accounts the budget covers, and everything inside
-- them. settings "accounts" {ids: [...]} holds the choice; without one, every
-- account is covered. chosen is 1 when a choice was made.
SELECT account_id, name, kind, chosen FROM (
  WITH RECURSIVE
    chosen(id) AS (
      SELECT CAST(j.value AS INTEGER)
      FROM plugin_data d, json_each(json_extract(d.value_json, '$.ids')) j
      WHERE d.plugin_id = 'budget' AND d.collection = 'settings' AND d.key = 'accounts'
    ),
    inside(id) AS (
      SELECT id FROM chosen
      UNION SELECT a.id FROM v_accounts a JOIN inside ON a.parent_id = inside.id
    )
  SELECT a.id AS account_id, a.name, a.kind, EXISTS (SELECT 1 FROM chosen) AS chosen
  FROM v_accounts a
  WHERE a.kind IN ('asset', 'liability')
    AND (NOT EXISTS (SELECT 1 FROM chosen) OR a.id IN (SELECT id FROM inside))
)
