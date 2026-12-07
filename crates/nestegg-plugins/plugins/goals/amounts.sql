-- What to save toward each goal each month, from this month until its due
-- date: what's left, spread evenly over the months that start before the
-- date (due April 1: December to March). One row per goal and month;
-- category_id is the goal's account. Goals without an account, done ones and
-- overdue ones have no rows.
SELECT goal_id, name, month, category_id, amount_cents, max_cents FROM (
  WITH RECURSIVE
    g AS (
      SELECT key AS goal_id, json_extract(value_json, '$.name') AS name,
        json_extract(value_json, '$.account_id') AS category_id,
        json_extract(value_json, '$.target_cents') AS target,
        COALESCE(json_extract(value_json, '$.saved_cents'), 0) AS saved,
        json_extract(value_json, '$.due') AS due
      FROM plugin_data WHERE plugin_id = 'goals' AND collection = 'goals'
    ),
    m(goal_id, due, month) AS (
      SELECT goal_id, due, strftime('%Y-%m', 'now') FROM g
      WHERE category_id IS NOT NULL AND target > saved AND strftime('%Y-%m', 'now') || '-01' < due
      UNION ALL
      SELECT goal_id, due, strftime('%Y-%m', month || '-01', '+1 month') FROM m
      WHERE strftime('%Y-%m', month || '-01', '+1 month') || '-01' < due
    ),
    n AS (SELECT goal_id, COUNT(*) AS k FROM m GROUP BY goal_id)
  SELECT g.goal_id, g.name, m.month, g.category_id,
    (g.target - g.saved + n.k - 1) / n.k AS amount_cents, NULL AS max_cents
  FROM g JOIN m ON m.goal_id = g.goal_id JOIN n ON n.goal_id = g.goal_id
)
