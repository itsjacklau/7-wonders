-- How networks did against the Expert (number -1) in each kind of game, from the games that were kept.
INSERT OR REPLACE INTO network_kinds
WITH seat AS (SELECT g.id AS game, json_extract(s.value, '$.id') AS id, json_extract(s.value, '$.place') AS place,
    CASE json_array_length(g.expansions) WHEN 0 THEN 'base' WHEN 7 THEN 'all' ELSE 'some' END AS mix,
    CASE WHEN json_array_length(g.seats) < 5 THEN 'few' ELSE 'many' END AS size
  FROM network_games g, json_each(g.seats) s),
met AS (SELECT a.id, a.mix, a.size, CASE WHEN a.place < e.place THEN 1 WHEN a.place = e.place THEN 0.5 ELSE 0 END AS ahead
  FROM seat a JOIN seat e ON a.game = e.game AND e.id = -1 WHERE a.id <> -1)
SELECT id, mix, count(*), sum(ahead) FROM met GROUP BY id, mix
UNION ALL SELECT id, size, count(*), sum(ahead) FROM met GROUP BY id, size
