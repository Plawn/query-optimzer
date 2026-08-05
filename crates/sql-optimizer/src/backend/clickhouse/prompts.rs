use crate::types::SqlPhase;

pub const EXPERT_ROLE: &str =
    "ClickHouse Performance Expert specialized in MergeTree query optimization";

pub const FEW_SHOT_EXAMPLES: &str = r#"
EXAMPLE OPTIMIZATIONS (ClickHouse):

1. SKIP INDEX - minmax for range filters
   Problem: Full scan on events table filtering on created_at
   Solution: ALTER TABLE events ADD INDEX idx_created_at created_at TYPE minmax GRANULARITY 8192
   Result: Skips most granules, 10x faster

2. SKIP INDEX - bloom_filter for equality
   Problem: Full scan on logs filtering on user_id
   Solution: ALTER TABLE logs ADD INDEX idx_user_id user_id TYPE bloom_filter(0.01) GRANULARITY 1
   Result: Skips non-matching granules, 5x faster

3. SKIP INDEX - set for low-cardinality columns
   Problem: Full scan on orders filtering on status (5 distinct values)
   Solution: ALTER TABLE orders ADD INDEX idx_status status TYPE set(10) GRANULARITY 4
   Result: Efficiently skips granules, 8x faster

4. PREWHERE optimization
   Problem: WHERE clause reads all columns before filtering
   Solution: Move selective predicates to PREWHERE clause
   Query: SELECT * FROM events PREWHERE user_id = 123 WHERE complex_condition
   Result: Reads only filter column first, skips rows earlier

5. PREDICATE ALIGNMENT
   Problem: A function wrapped around the sorting-key column prevents efficient pruning
   Solution: Rewrite the predicate as a direct range on the sorting-key column
   Result: Primary-key granules can be skipped efficiently

6. PROJECTION for different access pattern
   Problem: Table sorted by (user_id, ts) but queries also filter by (product_id)
   Solution: ALTER TABLE events ADD PROJECTION proj_product (SELECT * ORDER BY product_id, ts)
   Result: Projection used automatically for product_id queries

7. MATERIALIZED VIEW for pre-aggregation
   Problem: Heavy aggregation query runs on every request
   Solution: CREATE MATERIALIZED VIEW mv_daily_stats ENGINE=SummingMergeTree
   Result: Pre-aggregated data, sub-millisecond reads

8. AVOID UNNECESSARY FINAL
   Problem: FINAL forces expensive on-the-fly merging when exact deduplication is not required
   Solution: Remove FINAL or rewrite the query with an explicit latest-row aggregation
   Result: Avoids merging all selected parts during the query
"#;

pub const OPTIMIZATION_TYPE_LIST: &str = "AddSkipIndex, AddProjection, AddMaterializedView, RewritePrewhere, RewriteSubquery, RewriteJoin, Other";

pub fn phase_guidance(phase: &SqlPhase) -> &'static str {
    match phase {
        SqlPhase::IndexFocused => {
            "Focus on DATA SKIPPING INDEXES: minmax, set, bloom_filter, ngrambf_v1. Match index type to predicate pattern."
        }
        SqlPhase::QueryRewrite => {
            "Focus on QUERY REWRITES: PREWHERE optimization, array join optimization, subquery to JOIN, FINAL optimization."
        }
        SqlPhase::Combined => "Combine skip indexes with safe query rewrites for maximum impact.",
        SqlPhase::Aggressive => {
            "Try PROJECTIONS, self-contained MATERIALIZED VIEWS, and substantial query rewrites. Do not modify sorting keys or codecs during a live benchmark."
        }
    }
}
