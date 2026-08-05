use crate::types::SqlPhase;

pub const EXPERT_ROLE: &str = "PostgreSQL Performance Expert specialized in query optimization";

pub const FEW_SHOT_EXAMPLES: &str = r#"
EXAMPLE OPTIMIZATIONS:

1. MISSING INDEX - Sequential scan with filter
   Problem: Seq Scan on orders filtering on customer_id reading 1M rows
   Solution: CREATE INDEX idx_orders_customer_id ON orders(customer_id)
   Result: Index Scan, 100x faster

2. COMPOSITE INDEX - Multiple conditions
   Problem: Seq Scan on orders with WHERE status='pending' AND created_at > '2024-01-01'
   Solution: CREATE INDEX idx_orders_status_created ON orders(status, created_at)
   Result: Index Scan with both conditions, 50x faster

3. COVERING INDEX - Avoid heap fetches
   Problem: Index Scan on users but still fetching name from heap
   Query: SELECT id, name FROM users WHERE email = 'x@y.com'
   Solution: CREATE INDEX idx_users_email_covering ON users(email) INCLUDE (id, name)
   Result: Index Only Scan, 3x faster

4. PARTIAL INDEX - Selective conditions
   Problem: Index on status but 95% of rows are 'completed'
   Solution: CREATE INDEX idx_orders_pending ON orders(created_at) WHERE status = 'pending'
   Result: Much smaller index, faster scans on pending orders

5. SUBQUERY TO JOIN - Correlated subquery
   Problem: SELECT * FROM a WHERE id IN (SELECT a_id FROM b WHERE x=1)
   Solution: SELECT DISTINCT a.* FROM a JOIN b ON a.id = b.a_id WHERE b.x=1
   Result: Hash Join instead of nested loop, 10x faster

6. EXISTS vs IN - Large subquery results
   Problem: WHERE id IN (SELECT id FROM large_table WHERE ...)
   Solution: WHERE EXISTS (SELECT 1 FROM large_table WHERE large_table.id = main.id AND ...)
   Result: Early termination, faster for existence checks

7. JOIN INDEX - Sequential scan on join column
   Problem: Hash Join with Seq Scan on link_table (1M rows)
            Hash Cond: (link.foreign_id = main.id)
   Solution: CREATE INDEX idx_link_foreign_id ON link_table(foreign_id)
   Result: Index Scan or Nested Loop with Index, 10x faster

8. LARGE TABLE JOIN - Index on foreign key
   Problem: Seq Scan on tag_feedback_link with Hash Cond: (tfl.feedback_id = f.id)
   Solution: CREATE INDEX idx_tag_feedback_link_feedback_id ON tag_feedback_link(feedback_id)
   Result: Enables index-based join strategy, dramatic improvement
"#;

pub const OPTIMIZATION_TYPE_LIST: &str =
    "AddIndex, AddCoveringIndex, AddCompositeIndex, AddPartialIndex, RewriteSubquery, RewriteJoin, ChangeJoinOrder, AddLimit, UseExists, Other";

pub fn phase_guidance(phase: &SqlPhase) -> &'static str {
    match phase {
        SqlPhase::IndexFocused => {
            "Focus on INDEX optimizations: composite indexes, covering indexes, partial indexes."
        }
        SqlPhase::QueryRewrite => {
            "Focus on QUERY REWRITES: subquery to JOIN, EXISTS vs IN, CTE optimization."
        }
        SqlPhase::Combined => {
            "Combine BOTH index and query changes. Try the best performing strategies together."
        }
        SqlPhase::Aggressive => {
            "Try AGGRESSIVE changes: denormalization hints, materialized expressions, major restructuring."
        }
    }
}
