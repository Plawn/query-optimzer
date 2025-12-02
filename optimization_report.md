# ⚡ SQL Optimization Report
**Date:** 2025-12-02 18:13:45
**Total Iterations:** 10

## 🏆 Best Optimization Strategy
**Strategy Name:** Composite Index on tag_feedback_link
- **Average Time:** `41.0321 ms`
- **Speedup:** `6.76x` faster

### Optimized SQL
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```
### Required Indexes
```sql
CREATE INDEX idx_tag_feedback_link_feedback_id_tag_id ON tag_feedback_link (feedback_id, tag_id);
```

---
## 🗄️ Database Context
<details><summary>Click to view Schema</summary>

```
DATABASE SCHEMA:
TABLE: processed_feedback (Rows: ~231850)
  Columns: feeling integer, feedback_id bigint, id bigint, project_id bigint
  Indexes:
    - CREATE UNIQUE INDEX processed_feedback_pkey ON public.processed_feedback USING btree (id)
    - CREATE INDEX idx_processed_feedback_id_feedback ON public.processed_feedback USING btree (id, feedback_id)
    - CREATE INDEX idx_processed_feedback_project_id_id ON public.processed_feedback USING btree (project_id, id)
    - CREATE INDEX idx8yif864mvs1wcau23awh2227r ON public.processed_feedback USING btree (project_id)

TABLE: tag (Rows: ~16498)
  Columns: order_number integer, filter_id bigint, id bigint, description text, name character varying, created_at timestamp with time zone, icon text, pretty_description text, updated_at timestamp with time zone
  Indexes:
    - CREATE UNIQUE INDEX tag_pkey ON public.tag USING btree (id)
    - CREATE INDEX idx_tag_filter_id ON public.tag USING btree (filter_id)
    - CREATE INDEX idxo7qciidj8x4q0vb0omd2atchr ON public.tag USING btree (filter_id)

TABLE: feedback (Rows: ~275928)
  Columns: date timestamp with time zone, id bigint, source_id bigint, content character varying, external_id character varying, external_user_id character varying, created_at timestamp with time zone, rating integer
  Indexes:
    - CREATE UNIQUE INDEX feedback_pkey ON public.feedback USING btree (id)
    - CREATE INDEX date_index ON public.feedback USING btree (date)
    - CREATE INDEX feedback_source_id_idx ON public.feedback USING btree (source_id)
    - CREATE INDEX idx_f_id_date ON public.feedback USING btree (id, date)
    - CREATE INDEX idx_feedback_source ON public.feedback USING btree (source_id)
    - CREATE INDEX idx_feedback_source_id ON public.feedback USING btree (source_id)
    - CREATE INDEX idx_my_feedback_date ON public.feedback USING btree (date)
    - CREATE INDEX source_feedback_index ON public.feedback USING btree (source_id)
    - CREATE INDEX idxb5cewwhe0gnfy9548i6k9ri74 ON public.feedback USING btree (source_id, date)

TABLE: filter (Rows: ~589)
  Columns: auto boolean, journey boolean, company_id bigint, id bigint, description character varying, name character varying, created_at timestamp with time zone, kind character varying, parent_source_id bigint, critical boolean, updated_at timestamp with time zone
  Indexes:
    - CREATE UNIQUE INDEX filter_pkey ON public.filter USING btree (id)

TABLE: tag_feedback_link (Rows: ~990273)
  Columns: feedback_id bigint, id bigint, tag_id bigint
  Indexes:
    - CREATE UNIQUE INDEX tag_feedback_link_pkey ON public.tag_feedback_link USING btree (id)
    - CREATE INDEX idx_tag_id_timeline ON public.tag_feedback_link USING btree (tag_id)

TABLE: insight (Rows: ~465240)
  Columns: level integer, date timestamp with time zone, feedback_id bigint, id bigint, insight_type_id bigint, project_id bigint, name character varying, embedding USER-DEFINED, citation character varying, long_description character varying, attribute1 character varying, attribute1embedding USER-DEFINED, attribute2 character varying, attribute2embedding USER-DEFINED, source_id bigint, rating integer, intensity integer, requires_update boolean
  Indexes:
    - CREATE UNIQUE INDEX insight_pkey ON public.insight USING btree (id)
    - CREATE INDEX idx25fe47s30q69xd58oi1fjjxed ON public.insight USING btree (date)
    - CREATE INDEX idx_insight_child_level ON public.insight USING btree (id, level)
    - CREATE INDEX idx_insight_feedback_id ON public.insight USING btree (feedback_id)
    - CREATE INDEX idx_insight_id_feedback_id_level ON public.insight USING btree (id, feedback_id, level)
    - CREATE INDEX idx_insight_id_level ON public.insight USING btree (id, level)
    - CREATE INDEX idx_insight_level0_id ON public.insight USING btree (id) WHERE (level = 0)
    - CREATE INDEX idx_insight_level_date_id_composite ON public.insight USING btree (level, date, id) WHERE (level = 0)
    - CREATE INDEX idx_insight_level_id ON public.insight USING btree (level, id)
    - CREATE INDEX idx_insight_project_date_level ON public.insight USING btree (project_id, date, level)
    - CREATE INDEX idx_insight_project_level ON public.insight USING btree (project_id, level)
    - CREATE INDEX idx_insight_project_level_id ON public.insight USING btree (project_id, level, id)
    - CREATE INDEX idx_insight_requires_update ON public.insight USING btree (project_id, requires_update) WHERE (requires_update = true)
    - CREATE INDEX idx_my_insight_level ON public.insight USING btree (level)
    - CREATE INDEX idxdtqu60pl21xpnlma3yxhvhd7d ON public.insight USING btree (level, date)
    - CREATE INDEX idxni36vncfuusco7g8gw120x7vt ON public.insight USING btree (level)
    - CREATE INDEX insight_id_date_idx ON public.insight USING btree (id, date)
    - CREATE INDEX idxkjxs66bfab1neucgy87obopx1 ON public.insight USING btree (project_id, level)
    - CREATE INDEX idx_insight_project_id_insight_type_id ON public.insight USING btree (project_id, insight_type_id)


```
</details>

## 🏁 Baseline
- **Time:** 277.20 ms
<details><summary>Baseline Plan</summary>

```text
Limit  (cost=30875.62..30945.62 rows=100 width=270) (actual time=483.697..498.017 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188374.38 rows=225020 width=270) (actual time=483.696..498.004 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187811.83 rows=225020 width=270) (actual time=483.695..497.952 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179936.13 rows=225020 width=346) (actual time=483.657..492.841 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173016.16 rows=225020 width=346) (actual time=483.296..489.715 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167237.35 rows=225020 width=327) (actual time=483.264..485.417 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=225020 width=303) (actual time=483.246..484.718 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=483.155..483.734 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.011..58.769 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=415.849..415.994 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=22.098..311.770 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.007..87.970 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=8.551..8.552 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.009..4.586 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=80
Planning Time: 2.394 ms
Execution Time: 498.809 ms
```
</details>

## 📝 Iteration Log
### ❌ Round 1: Composite Index on processed_feedback and tag_feedback_link

**🧠 LLM Analysis:**
> The most expensive node in the plan is the Hash Join between tag_feedback_link and processed_feedback, which is followed by a Sort operation. The Hash Join is costly due to the large number of rows in tag_feedback_link and the subsequent Sort operation on processed_feedback. Creating a composite index on tag_feedback_link(feedback_id, tag_id) and processed_feedback(project_id, id) can help reduce the number of rows processed and improve the join efficiency.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_tag_feedback_link_feedback_id_tag_id ON tag_feedback_link(feedback_id, tag_id);
CREATE INDEX idx_processed_feedback_project_id_id ON processed_feedback(project_id, id);
```
</details>

**Failed:** Runtime Error: error returned from database: current transaction is aborted, commands ignored until end of transaction block

---

### ⚠️ Round 2: Rewrite Query with Subquery for Filtering

**🧠 LLM Analysis:**
> The current query performs multiple joins and aggregations, which can be optimized by filtering the data earlier in the process. By using a subquery to filter the feedback and processed_feedback tables before performing the joins, we can reduce the number of rows processed in subsequent operations. This approach minimizes the data set size early, reducing the overall execution time.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  (
    SELECT
      *
    FROM
      processed_feedback
    WHERE
      project_id = 1401
  ) f
  JOIN (
    SELECT
      *
    FROM
      feedback
    WHERE
      date >= '2000-01-01' :: date
      AND date <= '2030-01-01' :: date
  ) raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```
</details>

**Result:** <span style='color:orange'>Avg: 284.44ms (Improvement: -2.61%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30875.62..30945.62 rows=100 width=270) (actual time=446.871..462.543 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188374.38 rows=225020 width=270) (actual time=446.870..462.529 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187811.83 rows=225020 width=270) (actual time=446.869..462.485 rows=100 loops=1)
              Group Key: processed_feedback.id, feedback.content, feedback.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179936.13 rows=225020 width=346) (actual time=446.837..456.908 rows=1802 loops=1)
                    Sort Key: processed_feedback.id, feedback.content, feedback.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: processed_feedback.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173016.16 rows=225020 width=346) (actual time=446.582..453.490 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167237.35 rows=225020 width=327) (actual time=446.550..448.850 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=225020 width=303) (actual time=446.531..448.113 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=446.438..447.062 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = processed_feedback.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.009..80.512 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=356.944..357.106 rows=1894 loops=1)
                                                  Sort Key: processed_feedback.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=18.431..246.632 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = processed_feedback.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.005..59.608 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=6.852..6.853 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.008..3.856 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: processed_feedback.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback  (cost=0.42..1.92 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = processed_feedback.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=80
Planning Time: 1.781 ms
Execution Time: 463.623 ms
```
</details>

---

### ✅ Round 3: Composite Index on tag_feedback_link

**🧠 LLM Analysis:**
> The most expensive node in the plan is the Sequential Scan on the tag_feedback_link table, which is causing a high number of buffer hits. By creating a composite index on (feedback_id, tag_id), we can optimize the hash join between tag_feedback_link and processed_feedback, allowing for a more efficient index scan.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_tag_feedback_link_feedback_id_tag_id ON tag_feedback_link (feedback_id, tag_id);
```
</details>

**Result:** <span style='color:green'>Avg: 41.03ms (Improvement: +85.20%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=3.49..81.33 rows=100 width=270) (actual time=0.694..14.018 rows=100 loops=1)
  Buffers: shared hit=1505
  ->  Unique  (cost=3.49..175159.04 rows=225025 width=270) (actual time=0.694..14.006 rows=100 loops=1)
        Buffers: shared hit=1505
        ->  GroupAggregate  (cost=3.49..174596.48 rows=225025 width=270) (actual time=0.693..13.960 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=1505
              ->  Incremental Sort  (cost=3.49..166720.60 rows=225025 width=346) (actual time=0.661..8.387 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=1505
                    ->  Nested Loop  (cost=2.28..159800.58 rows=225025 width=346) (actual time=0.289..6.858 rows=1824 loops=1)
                          Join Filter: (f.id = i.feedback_id)
                          Buffers: shared hit=1505
                          ->  Nested Loop  (cost=1.85..99555.01 rows=113303 width=265) (actual time=0.052..1.842 rows=1116 loops=1)
                                Buffers: shared hit=1067
                                ->  Nested Loop  (cost=1.56..96566.28 rows=113303 width=246) (actual time=0.044..1.464 rows=1116 loops=1)
                                      Buffers: shared hit=1025
                                      ->  Nested Loop  (cost=1.27..93059.12 rows=113303 width=222) (actual time=0.028..0.925 rows=1116 loops=1)
                                            Buffers: shared hit=887
                                            ->  Nested Loop  (cost=0.84..56867.78 rows=26802 width=206) (actual time=0.021..0.458 rows=110 loops=1)
                                                  Buffers: shared hit=553
                                                  ->  Index Scan using idx_processed_feedback_project_id_id on processed_feedback f  (cost=0.42..5095.89 rows=27002 width=16) (actual time=0.013..0.182 rows=110 loops=1)
                                                        Index Cond: (project_id = 1401)
                                                        Buffers: shared hit=113
                                                  ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=110)
                                                        Index Cond: (id = f.feedback_id)
                                                        Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                        Buffers: shared hit=440
                                            ->  Index Only Scan using idx_tag_feedback_link_feedback_id_tag_id on tag_feedback_link tfl  (cost=0.42..1.25 rows=10 width=16) (actual time=0.002..0.003 rows=10 loops=110)
                                                  Index Cond: (feedback_id = f.id)
                                                  Heap Fetches: 0
                                                  Buffers: shared hit=334
                                      ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1116)
                                            Cache Key: tfl.tag_id
                                            Cache Mode: logical
                                            Hits: 1070  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                            Buffers: shared hit=138
                                            ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                                  Index Cond: (id = tfl.tag_id)
                                                  Buffers: shared hit=138
                                ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1116)
                                      Cache Key: t.filter_id
                                      Cache Mode: logical
                                      Hits: 1102  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                      Buffers: shared hit=42
                                      ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                            Index Cond: (id = t.filter_id)
                                            Buffers: shared hit=42
                          ->  Memoize  (cost=0.43..0.56 rows=3 width=97) (actual time=0.001..0.001 rows=2 loops=1116)
                                Cache Key: tfl.feedback_id
                                Cache Mode: logical
                                Hits: 1006  Misses: 110  Evictions: 0  Overflows: 0  Memory Usage: 19kB
                                Buffers: shared hit=438
                                ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..0.55 rows=3 width=97) (actual time=0.002..0.002 rows=2 loops=110)
                                      Index Cond: (feedback_id = tfl.feedback_id)
                                      Buffers: shared hit=438
Planning:
  Buffers: shared hit=98
Planning Time: 2.543 ms
Execution Time: 14.127 ms
```
</details>

---

### ⚠️ Round 4: Composite Index on feedback

**🧠 LLM Analysis:**
> The Merge Join between insight and processed_feedback is another costly operation. By creating a composite index on feedback (id, date), we can improve the performance of the join operation between feedback and processed_feedback, as well as the filtering by date range.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_feedback_id_date ON feedback (id, date);
```
</details>

**Result:** <span style='color:orange'>Avg: 284.15ms (Improvement: -592.51%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30875.62..30945.62 rows=100 width=273) (actual time=299.380..312.919 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188372.74 rows=225003 width=273) (actual time=299.379..312.907 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187810.23 rows=225003 width=273) (actual time=299.378..312.872 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179935.13 rows=225003 width=349) (actual time=299.337..307.966 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173015.33 rows=225003 width=349) (actual time=299.094..305.044 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167236.95 rows=225003 width=330) (actual time=299.062..300.989 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=225003 width=306) (actual time=299.044..300.335 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=298.968..299.491 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.009..57.203 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=233.329..233.466 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=28.651..179.275 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.005..51.147 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=11.226..11.227 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.009..8.460 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=209) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=209) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=75
Planning Time: 1.700 ms
Execution Time: 313.585 ms
```
</details>

---

### ⚠️ Round 5: Composite Index on processed_feedback and feedback

**🧠 LLM Analysis:**
> The most expensive node in the plan is the Nested Loop Join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used, but the join with feedback could be optimized. By creating a composite index on processed_feedback that includes both project_id and feedback_id, we can improve the efficiency of the join operation. This allows the database to quickly locate the relevant rows in both tables, reducing the need for additional filtering and sorting.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_processed_feedback_project_id_feedback_id ON public.processed_feedback USING btree (project_id, feedback_id);
```
</details>

**Result:** <span style='color:orange'>Avg: 346.06ms (Improvement: -743.38%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30497.63..30568.91 rows=100 width=270) (actual time=417.036..475.898 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30497.63..187158.53 rows=219798 width=270) (actual time=417.035..475.886 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30497.63..186609.03 rows=219798 width=270) (actual time=417.034..475.849 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30497.63..178916.10 rows=219798 width=346) (actual time=417.007..466.285 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30496.56..172048.35 rows=219798 width=346) (actual time=416.765..422.702 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30496.28..166399.96 rows=219798 width=327) (actual time=416.737..418.709 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30495.98..160211.84 rows=219798 width=303) (actual time=416.718..418.044 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30495.55..104133.69 rows=221446 width=113) (actual time=416.635..417.179 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.010..179.793 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30494.53..30771.15 rows=110651 width=32) (actual time=201.619..201.775 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1934.87..21224.37 rows=110651 width=32) (actual time=17.810..159.290 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.94 rows=990294 width=16) (actual time=0.007..49.756 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1610.18..1610.18 rows=25975 width=16) (actual time=6.247..6.248 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1610.18 rows=25975 width=16) (actual time=0.008..3.419 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.99 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.98 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=84
Planning Time: 1.886 ms
Execution Time: 475.976 ms
```
</details>

---

### ⚠️ Round 6: Covering Index on feedback

**🧠 LLM Analysis:**
> The Nested Loop Join between processed_feedback and feedback is costly due to the filtering on the date range. By creating a covering index on feedback that includes the date and id columns, we can reduce the need for filtering and improve the efficiency of the join. This index allows the database to quickly locate the relevant feedback rows that match the date criteria, reducing the overall execution time.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_feedback_date_id ON public.feedback USING btree (date, id);
```
</details>

**Result:** <span style='color:orange'>Avg: 310.70ms (Improvement: -657.22%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30875.62..30945.63 rows=100 width=271) (actual time=308.593..349.383 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188371.08 rows=224986 width=271) (actual time=308.592..349.370 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187808.62 rows=224986 width=271) (actual time=308.591..349.333 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179934.11 rows=224986 width=347) (actual time=308.565..324.408 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173014.48 rows=224986 width=347) (actual time=308.253..314.516 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167236.52 rows=224986 width=328) (actual time=308.212..310.335 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=224986 width=304) (actual time=308.193..309.656 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=308.110..308.690 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.011..73.941 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=225.724..225.885 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=20.317..182.290 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.006..60.456 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=7.983..7.984 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.008..4.551 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=207) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=207) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.002..0.002 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=75
Planning Time: 1.879 ms
Execution Time: 350.467 ms
```
</details>

---

### ⚠️ Round 7: Composite Index on processed_feedback and feedback

**🧠 LLM Analysis:**
> The most expensive node in the plan is the Nested Loop Join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used for filtering by project_id, but the subsequent join with feedback is not optimized. By creating a composite index on processed_feedback(feedback_id, project_id), we can optimize the join condition and reduce the number of rows scanned.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_processed_feedback_feedback_id_project_id ON processed_feedback(feedback_id, project_id);
```
</details>

**Result:** <span style='color:orange'>Avg: 318.55ms (Improvement: -676.34%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30866.02..30935.66 rows=100 width=270) (actual time=418.607..432.424 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30866.02..188791.31 rows=226750 width=270) (actual time=418.606..432.412 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30866.02..188224.44 rows=226750 width=270) (actual time=418.605..432.378 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30866.02..180288.19 rows=226750 width=346) (actual time=418.571..427.242 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30864.94..173350.92 rows=226750 width=346) (actual time=418.316..424.296 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30864.65..167528.90 rows=226750 width=327) (actual time=418.284..420.235 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30864.36..161167.00 rows=226750 width=303) (actual time=418.266..419.582 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30863.92..104595.75 rows=228445 width=113) (actual time=418.180..418.715 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.012..58.384 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30862.89..31148.26 rows=114148 width=32) (actual time=351.222..351.358 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1984.64..21274.14 rows=114148 width=32) (actual time=17.751..285.605 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.94 rows=990294 width=16) (actual time=0.007..132.061 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1649.69..1649.69 rows=26796 width=16) (actual time=6.642..6.643 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1649.69 rows=26796 width=16) (actual time=0.010..3.699 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.94 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.93 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=89
Planning Time: 2.017 ms
Execution Time: 432.509 ms
```
</details>

---

### ✅ Round 8: Composite Index on feedback and processed_feedback

**🧠 LLM Analysis:**
> Another costly operation is the filtering of feedback by date after joining with processed_feedback. By creating a composite index on feedback(id, date), we can optimize both the join condition and the date filter. This allows for a more efficient Index Scan on feedback, reducing the number of rows processed.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_feedback_id_date ON feedback(id, date);
```
</details>

**Result:** <span style='color:orange'>Avg: 276.27ms (Improvement: -573.31%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30875.62..30945.63 rows=100 width=270) (actual time=286.484..301.027 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188369.43 rows=224969 width=270) (actual time=286.483..301.014 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187807.00 rows=224969 width=270) (actual time=286.482..300.976 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179933.09 rows=224969 width=346) (actual time=286.453..295.690 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173013.63 rows=224969 width=346) (actual time=286.209..292.636 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167236.10 rows=224969 width=327) (actual time=286.179..288.348 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=224969 width=303) (actual time=286.161..287.638 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=286.070..286.639 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.009..60.693 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=216.781..216.934 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=18.099..170.496 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.005..51.554 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=6.559..6.560 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.007..3.668 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=75
Planning Time: 1.872 ms
Execution Time: 302.052 ms
```
</details>

---

### ✅ Round 9: Composite Index on processed_feedback and feedback

**🧠 LLM Analysis:**
> The most expensive node in the plan is the Nested Loop join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used to filter by project_id, but the subsequent join with feedback is costly. Creating a composite index on processed_feedback that includes both project_id and feedback_id can optimize this join by allowing a more efficient index scan.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
SELECT
  DISTINCT ON (f.id) f.id AS feedback_id,
  raw_f.date AS raw_date,
  raw_f.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  processed_feedback f
  JOIN feedback raw_f ON f.feedback_id = raw_f.id
  JOIN insight i ON i.feedback_id = f.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = f.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
WHERE
  f.project_id = 1401
  AND raw_f.date >= '2000-01-01' :: date
  AND raw_f.date <= '2030-01-01' :: date
GROUP BY
  f.id,
  raw_f.content,
  raw_f.date
ORDER BY
  f.id
LIMIT
  100
```

**Indexes:**
```sql
CREATE INDEX idx_processed_feedback_project_id_feedback_id ON public.processed_feedback USING btree (project_id, feedback_id);
```
</details>

**Result:** <span style='color:orange'>Avg: 272.18ms (Improvement: -563.34%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30729.41..30799.68 rows=100 width=270) (actual time=268.830..282.621 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30729.41..188035.11 rows=223866 width=270) (actual time=268.829..282.610 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30729.41..187475.44 rows=223866 width=270) (actual time=268.828..282.575 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30729.41..179640.13 rows=223866 width=346) (actual time=268.799..277.557 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30728.34..172731.70 rows=223866 width=346) (actual time=268.488..274.583 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30728.05..166981.71 rows=223866 width=327) (actual time=268.457..270.449 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30727.75..160691.90 rows=223866 width=303) (actual time=268.437..269.784 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30727.32..104421.42 rows=225536 width=113) (actual time=268.343..268.889 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.008..59.627 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30726.29..31008.03 rows=112696 width=32) (actual time=200.260..200.414 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1980.42..21269.93 rows=112696 width=32) (actual time=18.098..159.216 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.94 rows=990294 width=16) (actual time=0.006..51.118 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1649.73..1649.73 rows=26455 width=16) (actual time=6.540..6.540 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1649.73 rows=26455 width=16) (actual time=0.008..3.599 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.96 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.95 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.002..0.002 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.002..0.002 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=80
Planning Time: 1.758 ms
Execution Time: 282.691 ms
```
</details>

---

### ⚠️ Round 10: Rewrite with Subquery for Filtering

**🧠 LLM Analysis:**
> The current query performs multiple joins and aggregations, which can be costly. By rewriting the query to use a subquery for filtering the feedback records first, we can reduce the number of rows processed in subsequent joins. This approach leverages the existing indexes on feedback and processed_feedback, reducing the overall cost of the query.

**Proposed Strategy:**
<details><summary>Show SQL & Indexes</summary>

**SQL:**
```sql
WITH filtered_feedback AS (
  SELECT
    f.id,
    f.feedback_id,
    raw_f.date,
    raw_f.content
  FROM
    processed_feedback f
    JOIN feedback raw_f ON f.feedback_id = raw_f.id
  WHERE
    f.project_id = 1401
    AND raw_f.date >= '2000-01-01' :: date
    AND raw_f.date <= '2030-01-01' :: date
)
SELECT
  DISTINCT ON (ff.id) ff.id AS feedback_id,
  ff.date AS raw_date,
  ff.content AS raw_content,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      filter.id,
      'name',
      filter.name,
      'tags',
      jsonb_build_object('id', t.id, 'name', t.name)
    )
  ) AS filters,
  jsonb_agg(
    DISTINCT jsonb_build_object(
      'id',
      i.id,
      'name',
      i.long_description,
      'type',
      i.insight_type_id
    )
  ) AS insights
FROM
  filtered_feedback ff
  JOIN insight i ON i.feedback_id = ff.id
  JOIN tag_feedback_link tfl ON tfl.feedback_id = ff.id
  JOIN tag t ON t.id = tfl.tag_id
  JOIN filter filter ON filter.id = t.filter_id
GROUP BY
  ff.id,
  ff.content,
  ff.date
ORDER BY
  ff.id
LIMIT
  100
```
</details>

**Result:** <span style='color:orange'>Avg: 280.95ms (Improvement: -584.70%)</span>
<details><summary>Execution Plan</summary>

```text
Limit  (cost=30875.62..30945.62 rows=100 width=270) (actual time=257.422..270.791 rows=100 loops=1)
  Buffers: shared hit=98318
  ->  Unique  (cost=30875.62..188373.51 rows=225011 width=270) (actual time=257.421..270.781 rows=100 loops=1)
        Buffers: shared hit=98318
        ->  GroupAggregate  (cost=30875.62..187810.98 rows=225011 width=270) (actual time=257.420..270.749 rows=100 loops=1)
              Group Key: f.id, raw_f.content, raw_f.date
              Buffers: shared hit=98318
              ->  Incremental Sort  (cost=30875.62..179935.59 rows=225011 width=346) (actual time=257.392..266.002 rows=1802 loops=1)
                    Sort Key: f.id, raw_f.content, raw_f.date, (jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name)))
                    Presorted Key: f.id
                    Full-sort Groups: 44  Sort Method: quicksort  Average Memory: 52kB  Peak Memory: 116kB
                    Pre-sorted Groups: 5  Sort Method: quicksort  Average Memory: 48kB  Peak Memory: 129kB
                    Buffers: shared hit=98318
                    ->  Nested Loop  (cost=30874.55..173015.71 rows=225011 width=346) (actual time=257.153..263.105 rows=1824 loops=1)
                          Buffers: shared hit=98318
                          ->  Nested Loop  (cost=30874.26..167237.13 rows=225011 width=327) (actual time=257.122..259.001 rows=1824 loops=1)
                                Buffers: shared hit=98276
                                ->  Nested Loop  (cost=30873.97..160918.70 rows=225011 width=303) (actual time=257.105..258.370 rows=1824 loops=1)
                                      Buffers: shared hit=98138
                                      ->  Merge Join  (cost=30873.53..104281.23 rows=226698 width=113) (actual time=257.017..257.518 rows=1824 loops=1)
                                            Merge Cond: (i.feedback_id = f.id)
                                            Buffers: shared hit=97726
                                            ->  Index Scan using idx_insight_feedback_id on insight i  (cost=0.42..80562.34 rows=465240 width=97) (actual time=0.009..54.657 rows=172844 loops=1)
                                                  Buffers: shared hit=90340
                                            ->  Sort  (cost=30872.49..31157.86 rows=114146 width=32) (actual time=194.253..194.386 rows=1894 loops=1)
                                                  Sort Key: f.id
                                                  Sort Method: quicksort  Memory: 18053kB
                                                  Buffers: shared hit=7386
                                                  ->  Hash Join  (cost=1994.69..21283.93 rows=114146 width=32) (actual time=17.065..153.793 rows=254053 loops=1)
                                                        Hash Cond: (tfl.feedback_id = f.id)
                                                        Buffers: shared hit=7386
                                                        ->  Seq Scan on tag_feedback_link tfl  (cost=0.00..16689.73 rows=990273 width=16) (actual time=0.005..48.401 rows=990294 loops=1)
                                                              Buffers: shared hit=6787
                                                        ->  Hash  (cost=1657.16..1657.16 rows=27002 width=16) (actual time=5.949..5.949 rows=26246 loops=1)
                                                              Buckets: 32768  Batches: 1  Memory Usage: 1487kB
                                                              Buffers: shared hit=599
                                                              ->  Index Scan using idx8yif864mvs1wcau23awh2227r on processed_feedback f  (cost=0.29..1657.16 rows=27002 width=16) (actual time=0.008..3.272 rows=26246 loops=1)
                                                                    Index Cond: (project_id = 1401)
                                                                    Buffers: shared hit=599
                                      ->  Memoize  (cost=0.43..1.93 rows=1 width=206) (actual time=0.000..0.000 rows=1 loops=1824)
                                            Cache Key: f.feedback_id
                                            Cache Mode: logical
                                            Hits: 1721  Misses: 103  Evictions: 0  Overflows: 0  Memory Usage: 32kB
                                            Buffers: shared hit=412
                                            ->  Index Scan using feedback_pkey on feedback raw_f  (cost=0.42..1.92 rows=1 width=206) (actual time=0.002..0.002 rows=1 loops=103)
                                                  Index Cond: (id = f.feedback_id)
                                                  Filter: ((date >= '2000-01-01'::date) AND (date <= '2030-01-01'::date))
                                                  Buffers: shared hit=412
                                ->  Memoize  (cost=0.30..0.32 rows=1 width=32) (actual time=0.000..0.000 rows=1 loops=1824)
                                      Cache Key: tfl.tag_id
                                      Cache Mode: logical
                                      Hits: 1778  Misses: 46  Evictions: 0  Overflows: 0  Memory Usage: 7kB
                                      Buffers: shared hit=138
                                      ->  Index Scan using tag_pkey on tag t  (cost=0.29..0.31 rows=1 width=32) (actual time=0.001..0.001 rows=1 loops=46)
                                            Index Cond: (id = tfl.tag_id)
                                            Buffers: shared hit=138
                          ->  Memoize  (cost=0.29..0.31 rows=1 width=27) (actual time=0.000..0.000 rows=1 loops=1824)
                                Cache Key: t.filter_id
                                Cache Mode: logical
                                Hits: 1810  Misses: 14  Evictions: 0  Overflows: 0  Memory Usage: 2kB
                                Buffers: shared hit=42
                                ->  Index Scan using filter_pkey on filter  (cost=0.28..0.30 rows=1 width=27) (actual time=0.001..0.001 rows=1 loops=14)
                                      Index Cond: (id = t.filter_id)
                                      Buffers: shared hit=42
Planning:
  Buffers: shared hit=80
Planning Time: 1.649 ms
Execution Time: 271.783 ms
```
</details>

---

## 📊 Performance Timeline (JSON)
Raw data for visualization tools.
```json
[
  {
    "analysis": "The most expensive node in the plan is the Hash Join between tag_feedback_link and processed_feedback, which is followed by a Sort operation. The Hash Join is costly due to the large number of rows in tag_feedback_link and the subsequent Sort operation on processed_feedback. Creating a composite index on tag_feedback_link(feedback_id, tag_id) and processed_feedback(project_id, id) can help reduce the number of rows processed and improve the join efficiency.",
    "average_time_ms": null,
    "improvement_pct": null,
    "indexes_count": 2,
    "name": "Composite Index on processed_feedback and tag_feedback_link",
    "round": 1,
    "valid": false
  },
  {
    "analysis": "The current query performs multiple joins and aggregations, which can be optimized by filtering the data earlier in the process. By using a subquery to filter the feedback and processed_feedback tables before performing the joins, we can reduce the number of rows processed in subsequent operations. This approach minimizes the data set size early, reducing the overall execution time.",
    "average_time_ms": 284.44223320000003,
    "improvement_pct": -2.6115338699489765,
    "indexes_count": 0,
    "name": "Rewrite Query with Subquery for Filtering",
    "round": 2,
    "valid": true
  },
  {
    "analysis": "The most expensive node in the plan is the Sequential Scan on the tag_feedback_link table, which is causing a high number of buffer hits. By creating a composite index on (feedback_id, tag_id), we can optimize the hash join between tag_feedback_link and processed_feedback, allowing for a more efficient index scan.",
    "average_time_ms": 41.032075,
    "improvement_pct": 85.19782345170822,
    "indexes_count": 1,
    "name": "Composite Index on tag_feedback_link",
    "round": 3,
    "valid": true
  },
  {
    "analysis": "The Merge Join between insight and processed_feedback is another costly operation. By creating a composite index on feedback (id, date), we can improve the performance of the join operation between feedback and processed_feedback, as well as the filtering by date range.",
    "average_time_ms": 284.15061660000003,
    "improvement_pct": -592.5085231492682,
    "indexes_count": 1,
    "name": "Composite Index on feedback",
    "round": 4,
    "valid": true
  },
  {
    "analysis": "The most expensive node in the plan is the Nested Loop Join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used, but the join with feedback could be optimized. By creating a composite index on processed_feedback that includes both project_id and feedback_id, we can improve the efficiency of the join operation. This allows the database to quickly locate the relevant rows in both tables, reducing the need for additional filtering and sorting.",
    "average_time_ms": 346.05555799999996,
    "improvement_pct": -743.3781572099388,
    "indexes_count": 1,
    "name": "Composite Index on processed_feedback and feedback",
    "round": 5,
    "valid": true
  },
  {
    "analysis": "The Nested Loop Join between processed_feedback and feedback is costly due to the filtering on the date range. By creating a covering index on feedback that includes the date and id columns, we can reduce the need for filtering and improve the efficiency of the join. This index allows the database to quickly locate the relevant feedback rows that match the date criteria, reducing the overall execution time.",
    "average_time_ms": 310.70275819999995,
    "improvement_pct": -657.2192198420381,
    "indexes_count": 1,
    "name": "Covering Index on feedback",
    "round": 6,
    "valid": true
  },
  {
    "analysis": "The most expensive node in the plan is the Nested Loop Join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used for filtering by project_id, but the subsequent join with feedback is not optimized. By creating a composite index on processed_feedback(feedback_id, project_id), we can optimize the join condition and reduce the number of rows scanned.",
    "average_time_ms": 318.54730839999996,
    "improvement_pct": -676.3373126998816,
    "indexes_count": 1,
    "name": "Composite Index on processed_feedback and feedback",
    "round": 7,
    "valid": true
  },
  {
    "analysis": "Another costly operation is the filtering of feedback by date after joining with processed_feedback. By creating a composite index on feedback(id, date), we can optimize both the join condition and the date filter. This allows for a more efficient Index Scan on feedback, reducing the number of rows processed.",
    "average_time_ms": 276.2742334,
    "improvement_pct": -573.3128495207712,
    "indexes_count": 1,
    "name": "Composite Index on feedback and processed_feedback",
    "round": 8,
    "valid": true
  },
  {
    "analysis": "The most expensive node in the plan is the Nested Loop join between processed_feedback and feedback. The current index on processed_feedback (idx_processed_feedback_project_id_id) is used to filter by project_id, but the subsequent join with feedback is costly. Creating a composite index on processed_feedback that includes both project_id and feedback_id can optimize this join by allowing a more efficient index scan.",
    "average_time_ms": 272.1828336,
    "improvement_pct": -563.3416262765165,
    "indexes_count": 1,
    "name": "Composite Index on processed_feedback and feedback",
    "round": 9,
    "valid": true
  },
  {
    "analysis": "The current query performs multiple joins and aggregations, which can be costly. By rewriting the query to use a subquery for filtering the feedback records first, we can reduce the number of rows processed in subsequent joins. This approach leverages the existing indexes on feedback and processed_feedback, reducing the overall cost of the query.",
    "average_time_ms": 280.9478584,
    "improvement_pct": -584.7030241585394,
    "indexes_count": 0,
    "name": "Rewrite with Subquery for Filtering",
    "round": 10,
    "valid": true
  }
]
```
