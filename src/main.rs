use anyhow::{anyhow, Context, Result};
use async_openai::{
    config::AzureConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, ChatCompletionResponseFormat,
        ChatCompletionResponseFormatType, CreateChatCompletionRequestArgs,
    },
    Client,
};
use chrono::Local;
use dotenv::dotenv;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlformat::{format, FormatOptions, QueryParams}; // NEW IMPORT
use sqlparser::{ast::{SetExpr, Statement, TableFactor}, dialect::PostgreSqlDialect, parser::Parser};
use sqlx::{
    postgres::{PgPoolOptions},
    PgPool, Row,
};
use std::{
    collections::HashSet,
    env,
    fs::{self, File},
    io::Write,
    sync::Arc,
    time::{Instant},
};
use tracing::{error, info, instrument, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

// --- CONFIGURATION ---

#[derive(Debug, Deserialize, Clone)]
struct AppConfig {
    #[serde(default = "default_query")]
    query: String,
    database_url: String,
    #[serde(default = "default_warmup")]
    warmup_runs: usize,
    #[serde(default = "default_measure")]
    measure_runs: usize,
    #[serde(default = "default_rounds")]
    max_rounds: usize,
    #[serde(default = "default_timeout_sec")]
    bench_timeout_sec: u64,
    #[serde(default = "default_use_hypopg")]
    use_hypopg: bool,
}

fn default_query() -> String { "SELECT 1".to_string() }
fn default_warmup() -> usize { 2 }
fn default_measure() -> usize { 5 }
fn default_rounds() -> usize { 5 }
fn default_timeout_sec() -> u64 { 30 }
fn default_use_hypopg() -> bool { false }

// --- DATA STRUCTURES ---

#[derive(Debug, Serialize, Clone)]
struct BenchmarkMetrics {
    average_time_ms: f64,
    min_time_ms: f64,
    max_time_ms: f64,
    execution_plan: String,
    rows_returned: i64,
}

#[derive(Debug, Serialize, Clone)]
enum FailureReason {
    None,
    Syntax(String),
    Logic(String),
    Runtime(String),
    HypotheticalReject,
}

impl std::fmt::Display for FailureReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FailureReason::None => write!(f, "Success"),
            FailureReason::Syntax(s) => write!(f, "Syntax Error: {}", s),
            FailureReason::Logic(s) => write!(f, "Logic Error: {}", s),
            FailureReason::Runtime(s) => write!(f, "Runtime Error: {}", s),
            FailureReason::HypotheticalReject => write!(f, "Planner Rejected Index (HypoPG)"),
        }
    }
}

#[derive(Debug, Serialize, Clone)]
struct CandidateResult {
    id: usize,
    name: String,
    analysis: String, // NEW: Store the LLM thought
    sql: String,
    indexes: Vec<String>,
    metrics: Option<BenchmarkMetrics>,
    is_valid: bool,
    failure_reason: FailureReason,
    improvement_pct: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct LlmProposal {
    candidates: Vec<LlmCandidate>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct LlmCandidate {
    name: String,
    #[serde(default)]
    analysis: String, 
    sql: String,
    indexes: Vec<String>,
}

struct AppContext {
    pool: PgPool,
    llm_client: Client<AzureConfig>,
    config: AppConfig,
}

// --- REPORTING GENERATOR ---

struct ReportGenerator {
    baseline: Option<CandidateResult>,
    best_candidate: Option<CandidateResult>,
    attempts: Vec<CandidateResult>,
    start_time: chrono::DateTime<Local>,
    schema_snapshot: String,
}

impl ReportGenerator {
    fn new(schema: String) -> Self {
        Self {
            baseline: None,
            best_candidate: None,
            attempts: Vec::new(),
            start_time: Local::now(),
            schema_snapshot: schema,
        }
    }

    fn set_baseline(&mut self, res: CandidateResult) {
        self.baseline = Some(res.clone());
        self.best_candidate = Some(res); 
    }

    fn add_attempt(&mut self, res: CandidateResult) {
        if res.is_valid {
            if let Some(current_best) = &self.best_candidate {
                let current_time = current_best.metrics.as_ref().map(|m| m.average_time_ms).unwrap_or(f64::MAX);
                let new_time = res.metrics.as_ref().unwrap().average_time_ms;
                
                if new_time < current_time {
                    self.best_candidate = Some(res.clone());
                }
            } else {
                self.best_candidate = Some(res.clone());
            }
        }
        self.attempts.push(res);
    }

    fn format_sql_display(sql: &str) -> String {
        // Use sqlformat to beautify the SQL
        let formatted = format(
            sql,
            &QueryParams::None,
            FormatOptions {
                indent: sqlformat::Indent::Spaces(2),
                uppercase: true,
                lines_between_queries: 1,
            }
        );
        formatted
    }

    fn generate_markdown(&self) -> Result<()> {
        let mut file = File::create("optimization_report.md")?;
        
        writeln!(file, "# ⚡ SQL Optimization Report")?;
        writeln!(file, "**Date:** {}", self.start_time.format("%Y-%m-%d %H:%M:%S"))?;
        writeln!(file, "**Total Iterations:** {}\n", self.attempts.len())?;

        // 1. BEST RESULT SECTION
        if let Some(best) = &self.best_candidate {
            writeln!(file, "## 🏆 Best Optimization Strategy")?;
            writeln!(file, "**Strategy Name:** {}", best.name)?;
            
            if let Some(m) = &best.metrics {
                writeln!(file, "- **Average Time:** `{:.4} ms`", m.average_time_ms)?;
                if let Some(base) = &self.baseline {
                    let base_time = base.metrics.as_ref().unwrap().average_time_ms;
                    let speedup = base_time / m.average_time_ms;
                    writeln!(file, "- **Speedup:** `{:.2}x` faster", speedup)?;
                }
            }

            writeln!(file, "\n### Optimized SQL")?;
            writeln!(file, "```sql\n{}\n```", Self::format_sql_display(&best.sql))?;

            if !best.indexes.is_empty() {
                writeln!(file, "### Required Indexes")?;
                writeln!(file, "```sql")?;
                for idx in &best.indexes {
                    writeln!(file, "{};", idx)?;
                }
                writeln!(file, "```")?;
            }
            writeln!(file, "\n---")?;
        }

        // 2. SCHEMA
        writeln!(file, "## 🗄️ Database Context")?;
        writeln!(file, "<details><summary>Click to view Schema</summary>\n\n```\n{}\n```\n</details>\n", self.schema_snapshot)?;

        // 3. BASELINE
        if let Some(base) = &self.baseline {
            writeln!(file, "## 🏁 Baseline")?;
            if let Some(m) = &base.metrics {
                writeln!(file, "- **Time:** {:.2} ms", m.average_time_ms)?;
                writeln!(file, "<details><summary>Baseline Plan</summary>\n\n```text\n{}\n```\n</details>\n", m.execution_plan)?;
            }
        }

        // 4. TIMELINE
        writeln!(file, "## 📝 Iteration Log")?;
        
        for attempt in &self.attempts {
            let icon = if attempt.is_valid { 
                if attempt.metrics.as_ref().unwrap().average_time_ms < self.baseline.as_ref().unwrap().metrics.as_ref().unwrap().average_time_ms { "✅" } else { "⚠️" }
            } else { "❌" };
            
            writeln!(file, "### {} Round {}: {}", icon, attempt.id, attempt.name)?;
            
            // --- NEW: Add Analysis Thought ---
            writeln!(file, "\n**🧠 LLM Analysis:**")?;
            writeln!(file, "> {}", attempt.analysis.replace('\n', "\n> "))?;
            writeln!(file, "")?;

            // --- NEW: Add Proposed SQL & Indexes for every step ---
            writeln!(file, "**Proposed Strategy:**")?;
            writeln!(file, "<details><summary>Show SQL & Indexes</summary>\n")?;
            
            writeln!(file, "**SQL:**")?;
            writeln!(file, "```sql\n{}\n```", Self::format_sql_display(&attempt.sql))?;
            
            if !attempt.indexes.is_empty() {
                writeln!(file, "\n**Indexes:**")?;
                writeln!(file, "```sql")?;
                for idx in &attempt.indexes {
                    writeln!(file, "{};", idx)?;
                }
                writeln!(file, "```")?;
            }
            writeln!(file, "</details>\n")?;

            // --- Result ---
            match &attempt.failure_reason {
                FailureReason::None => {
                    let m = attempt.metrics.as_ref().unwrap();
                    let color = if attempt.improvement_pct.unwrap_or(0.0) > 0.0 { "green" } else { "orange" };
                    writeln!(file, "**Result:** <span style='color:{}'>Avg: {:.2}ms (Improvement: {:+.2}%)</span>", color, m.average_time_ms, attempt.improvement_pct.unwrap_or(0.0))?;
                    
                    writeln!(file, "<details><summary>Execution Plan</summary>\n\n```text\n{}\n```\n</details>", m.execution_plan)?;
                },
                reason => {
                    writeln!(file, "**Failed:** {}", reason)?;
                    // Show the SQL that failed if it was a syntax error (redundant now that we show SQL above, but okay for context)
                    if matches!(reason, FailureReason::Syntax(_)) {
                         writeln!(file, "> *SQL failed to parse or execute.*")?;
                    }
                }
            }
            writeln!(file, "\n---\n")?;
        }

        // 5. JSON DATA SECTION
        writeln!(file, "## 📊 Performance Timeline (JSON)")?;
        writeln!(file, "Raw data for visualization tools.")?;
        
        let json_data: Vec<_> = self.attempts.iter().map(|a| {
            json!({
                "round": a.id,
                "name": a.name,
                "valid": a.is_valid,
                "average_time_ms": a.metrics.as_ref().map(|m| m.average_time_ms),
                "improvement_pct": a.improvement_pct,
                "indexes_count": a.indexes.len(),
                "analysis": a.analysis
            })
        }).collect();

        writeln!(file, "```json\n{}\n```", serde_json::to_string_pretty(&json_data)?)?;

        info!("Report generated: optimization_report.md");
        Ok(())
    }
}

// --- UTILS ---

fn extract_json(content: &str) -> Result<String> {
    let start = content.find('{').ok_or_else(|| anyhow!("No JSON start found"))?;
    let end = content.rfind('}').ok_or_else(|| anyhow!("No JSON end found"))?;
    if start >= end { return Err(anyhow!("Malformed JSON boundaries")); }
    Ok(content[start..=end].to_string())
}

fn clean_sql(sql: &str) -> String {
    let mut cleaned = sql.trim().to_string();
    while cleaned.ends_with(';') { cleaned.pop(); }
    cleaned.replace("```sql", "").replace("```", "").replace("...", "")
}

// AST helper to find tables
fn visit_table_factor(factor: &TableFactor, tables: &mut HashSet<String>) {
    match factor {
        TableFactor::Table { name, .. } => {
            let t = name.to_string();
            let clean = t.replace('"', "").split('.').last().unwrap_or(&t).to_string();
            tables.insert(clean);
        }
        TableFactor::Derived { subquery, .. } => visit_query(subquery, tables),
        TableFactor::NestedJoin { table_with_joins, .. } => {
            visit_table_factor(&table_with_joins.relation, tables);
            for join in &table_with_joins.joins {
                visit_table_factor(&join.relation, tables);
            }
        },
        _ => {}
    }
}
fn visit_query(query: &sqlparser::ast::Query, tables: &mut HashSet<String>) {
    if let SetExpr::Select(select) = &*query.body {
        for table in &select.from {
            visit_table_factor(&table.relation, tables);
            for join in &table.joins {
                visit_table_factor(&join.relation, tables);
            }
        }
    }
}
fn extract_tables_from_sql(sql: &str) -> HashSet<String> {
    let dialect = PostgreSqlDialect {};
    let mut tables = HashSet::new();
    if let Ok(ast) = Parser::parse_sql(&dialect, sql) {
        for statement in ast {
            if let Statement::Query(q) = statement {
                visit_query(&q, &mut tables);
            }
        }
    }
    tables
}

// --- DB LAYER ---

async fn get_filtered_schema_summary(pool: &PgPool, query: &str) -> Result<String> {
    let relevant_tables = extract_tables_from_sql(query);
    let mut schema = String::from("DATABASE SCHEMA:\n");
    
    // If AST parsing fails, query pg_stat_user_tables for top 5 busiest tables
    let tables_to_scan: Vec<String> = if relevant_tables.is_empty() {
        sqlx::query_scalar("SELECT relname FROM pg_stat_user_tables ORDER BY n_tup_ins + n_tup_upd DESC LIMIT 5")
            .fetch_all(pool).await.unwrap_or_default()
    } else {
        relevant_tables.into_iter().collect()
    };

    for table in tables_to_scan {
        let row_est: Option<i64> = sqlx::query_scalar("SELECT reltuples::bigint FROM pg_class WHERE relname = $1")
            .bind(&table).fetch_optional(pool).await.unwrap_or(None);

        if let Some(rows) = row_est {
            schema.push_str(&format!("TABLE: {} (Rows: ~{})\n", table, rows));
            
            let cols = sqlx::query("SELECT column_name, data_type FROM information_schema.columns WHERE table_name = $1 AND table_schema = 'public'")
                .bind(&table).fetch_all(pool).await?;
            
            schema.push_str("  Columns: ");
            let col_strs: Vec<String> = cols.iter().map(|r| format!("{} {}", r.get::<String, _>("column_name"), r.get::<String, _>("data_type"))).collect();
            schema.push_str(&col_strs.join(", "));
            schema.push('\n');

            let indexes = sqlx::query("SELECT indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = $1")
                .bind(&table).fetch_all(pool).await?;
            if !indexes.is_empty() {
                schema.push_str("  Indexes:\n");
                for idx in indexes {
                    schema.push_str(&format!("    - {}\n", idx.get::<String, _>("indexdef")));
                }
            }
            schema.push('\n');
        }
    }
    Ok(schema)
}

async fn get_query_plan(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, sql: &str) -> Result<String> {
    let explain_sql = format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT) {}", sql);
    let rows = sqlx::query(&explain_sql).fetch_all(&mut **tx).await?;
    let plan = rows.iter().map(|r| r.get::<String, _>(0)).collect::<Vec<_>>().join("\n");
    Ok(plan)
}

async fn get_checksum(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, query: &str) -> Result<(i64, i64)> {
    let upper = query.trim().to_uppercase();
    if upper.starts_with("DROP") || upper.starts_with("ALTER") || upper.starts_with("TRUNCATE") {
        return Err(anyhow!("Unsafe DDL detected"));
    }
    let wrapper = format!("SELECT count(*) as cnt, COALESCE(bit_xor(hashtext(sub_q::text)::bigint), 0) as chk FROM ({}) as sub_q", query);
    let row = sqlx::query(&wrapper).fetch_one(&mut **tx).await?;
    Ok((row.get("cnt"), row.get("chk")))
}

async fn check_hypothetical_utility(ctx: &Arc<AppContext>, sql: &str, index_def: &str) -> Result<bool> {
    if !ctx.config.use_hypopg { return Ok(true); }
    let mut tx = ctx.pool.begin().await?;
    let _ = sqlx::query("CREATE EXTENSION IF NOT EXISTS hypopg").execute(&mut *tx).await;
    
    let safe_def = index_def.replace("'", "''");
    if let Err(e) = sqlx::query(&format!("SELECT * FROM hypopg_create_index('{}')", safe_def)).execute(&mut *tx).await {
        return Err(anyhow!("HypoPG Error: {}", e));
    }

    let explain = get_query_plan(&mut tx, sql).await?;
    tx.rollback().await?;
    Ok(explain.contains("Index Scan") || explain.contains("Index Only Scan") || explain.contains("Bitmap Index Scan"))
}

// --- BENCHMARK ENGINE ---

#[instrument(skip(ctx, candidate), fields(candidate = %candidate.name))]
async fn benchmark_candidate(
    ctx: &Arc<AppContext>,
    candidate: &LlmCandidate,
    baseline_targets: Option<(i64, i64)>, 
    baseline_time: Option<f64>,
    attempt_id: usize,
) -> Result<CandidateResult> {
    let clean_sql_str = clean_sql(&candidate.sql);
    let mut res = CandidateResult {
        id: attempt_id,
        name: candidate.name.clone(),
        analysis: candidate.analysis.clone(), // Capture analysis
        sql: clean_sql_str.clone(),
        indexes: candidate.indexes.clone(),
        metrics: None,
        is_valid: false,
        failure_reason: FailureReason::None,
        improvement_pct: None,
    };

    // 1. HypoPG Check
    if !candidate.indexes.is_empty() && ctx.config.use_hypopg {
        for idx in &candidate.indexes {
            match check_hypothetical_utility(ctx, &clean_sql_str, idx).await {
                Ok(used) => if !used { 
                    res.failure_reason = FailureReason::HypotheticalReject; 
                    return Ok(res); 
                },
                Err(e) => { 
                    res.failure_reason = FailureReason::Syntax(format!("HypoPG check failed: {}", e)); 
                    return Ok(res); 
                }
            }
        }
    }

    // 2. Real Execution
    let mut tx = ctx.pool.begin().await?;
    let _ = sqlx::query(&format!("SET LOCAL statement_timeout = '{}'", ctx.config.bench_timeout_sec * 1000)).execute(&mut *tx).await;

    // Create Indexes
    for idx_sql in &candidate.indexes {
        if let Err(e) = sqlx::query(idx_sql).execute(&mut *tx).await {
            let err_msg = e.to_string();
            // Ignore "relation already exists" errors, otherwise fail
            if !err_msg.contains("already exists") && !err_msg.contains("42P07") {
                res.failure_reason = FailureReason::Runtime(format!("Index Creation Failed: {}", err_msg));
                return Ok(res);
            }
        }
        // Try to analyze table for stats update
        if let Some(caps) = Regex::new(r"(?i)ON\s+([a-zA-Z0-9_.\x22]+)").unwrap().captures(idx_sql) {
             let _ = sqlx::query(&format!("ANALYZE {}", &caps[1])).execute(&mut *tx).await;
        }
    }

    // 3. Logic Check
    let (cnt, hash) = match get_checksum(&mut tx, &clean_sql_str).await {
        Ok(v) => v,
        Err(e) => {
            res.failure_reason = if e.to_string().contains("syntax") { FailureReason::Syntax(e.to_string()) } else { FailureReason::Runtime(e.to_string()) };
            return Ok(res);
        }
    };

    if let Some((base_cnt, base_hash)) = baseline_targets {
        if cnt != base_cnt || hash != base_hash {
            res.failure_reason = FailureReason::Logic(format!("Data Mismatch! Got {} rows, expected {}", cnt, base_cnt));
            return Ok(res);
        }
    }

    // 4. Plan & Benchmark
    let plan = get_query_plan(&mut tx, &clean_sql_str).await.unwrap_or_else(|_| "Plan Failed".into());

    for _ in 0..ctx.config.warmup_runs {
        let _ = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await;
    }

    let mut durations = Vec::new();
    for _ in 0..ctx.config.measure_runs {
        let t0 = Instant::now();
        if let Err(e) = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await {
             res.failure_reason = FailureReason::Runtime(e.to_string());
             return Ok(res);
        }
        durations.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    tx.rollback().await?;

    durations.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = durations.iter().sum::<f64>() / durations.len() as f64;
    
    if let Some(base_ms) = baseline_time {
        res.improvement_pct = Some((base_ms - avg) / base_ms * 100.0);
    }

    res.is_valid = true;
    res.metrics = Some(BenchmarkMetrics {
        average_time_ms: avg,
        min_time_ms: *durations.first().unwrap_or(&0.0),
        max_time_ms: *durations.last().unwrap_or(&0.0),
        execution_plan: plan,
        rows_returned: cnt,
    });

    Ok(res)
}

// --- LLM GENERATOR ---

async fn generate_candidates(
    ctx: &Arc<AppContext>,
    schema: &str,
    current_best: &CandidateResult,
    previous_attempts: &[CandidateResult],
) -> Result<Vec<LlmCandidate>> {
    
    // Construct concise history focused on errors
    let mut history_log = String::new();
    for att in previous_attempts.iter().rev().take(4) {
        match &att.failure_reason {
            FailureReason::Syntax(s) => history_log.push_str(&format!("- FAIL (Syntax): '{}' -> Error: {}\n", att.name, s)),
            FailureReason::Logic(_) => history_log.push_str(&format!("- FAIL (Logic): '{}' -> Result mismatch.\n", att.name)),
            FailureReason::None => {
                if let Some(imp) = att.improvement_pct {
                    if imp < 0.0 { history_log.push_str(&format!("- SLOWER: '{}' was slower.\n", att.name)); }
                }
            },
            _ => {}
        }
    }

    let best_plan_snippet = current_best.metrics.as_ref()
        .map(|m| &m.execution_plan[..m.execution_plan.len().min(4000)])
        .unwrap_or("N/A");

    // ENHANCED PROMPT FOR BETTER ANALYSIS
    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.
        
        SCHEMA:
        {}

        YOUR GOAL:
        Optimize the provided SQL query to reduce execution time.

        RULES:
        1. JSON OUTPUT ONLY.
        2. Format: {{ "candidates": [ {{ "name": "Short Descriptive Name", "analysis": "Detailed Chain of Thought", "sql": "Valid SQL", "indexes": ["CREATE INDEX ..."] }} ] }}
        3. "analysis": You MUST:
           - Identify specific costly nodes in the plan (e.g., "Sequential Scan on users filter=(age > 50)").
           - Explain WHY the optimization works (e.g., "Composite index allows Index Only Scan").
           - Mention trade-offs if any.
        4. "sql": Must be semantically equivalent (same result set). NO '...' placeholders.
        5. "indexes": Use `CONCURRENTLY` is FORBIDDEN inside this tool. Just `CREATE INDEX`.
        "#, 
        schema
    );

    let user_content = format!(
        r#"CURRENT BEST SQL: {}
        AVG TIME: {:.2}ms
        
        CURRENT EXPLAIN PLAN:
        {}
        
        FAILURES TO AVOID:
        {}
        
        TASK:
        Identify the most expensive node in the plan.
        Propose 2 different strategies (e.g., composite index vs covering index vs rewrite).
        "#,
        current_best.sql, 
        current_best.metrics.as_ref().map(|m| m.average_time_ms).unwrap_or(0.0),
        best_plan_snippet,
        history_log
    );

    let request = CreateChatCompletionRequestArgs::default()
        .messages(vec![
            ChatCompletionRequestMessage::System(ChatCompletionRequestSystemMessageArgs::default().content(system_prompt).build()?),
            ChatCompletionRequestMessage::User(ChatCompletionRequestUserMessageArgs::default().content(user_content).build()?)
        ])
        .response_format(ChatCompletionResponseFormat{ r#type: ChatCompletionResponseFormatType::JsonObject })
        .temperature(0.2) 
        .build()?;

    let response = ctx.llm_client.chat().create(request).await.context("LLM API Error")?;
    let content = response.choices.first().context("No content")?.message.content.clone().unwrap_or_default();
    
    let clean = extract_json(&content)?;
    let proposal: LlmProposal = serde_json::from_str(&clean).map_err(|e| anyhow!("JSON Error: {}. Raw: {}", e, content))?;
    Ok(proposal.candidates)
}

// --- MAIN ---

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
    dotenv().ok();

    // Load Config
    let config_content = fs::read_to_string("config.yaml").unwrap_or_default();
    let mut config: AppConfig = serde_yaml::from_str(&config_content).unwrap_or_else(|_| {
        AppConfig {
            query: "SELECT 1".into(),
            database_url: env::var("DATABASE_URL").expect("DATABASE_URL required"),
            warmup_runs: default_warmup(),
            measure_runs: default_measure(),
            max_rounds: default_rounds(),
            bench_timeout_sec: default_timeout_sec(),
            use_hypopg: default_use_hypopg(),
        }
    });
    if let Ok(q) = env::var("TARGET_QUERY") { config.query = q; }

    info!("🚀 Starting Optimizer for: {:.50}...", config.query);

    let pool = PgPoolOptions::new().max_connections(5).connect(&config.database_url).await?;
    let azure_config = AzureConfig::new()
        .with_api_base(env::var("AZURE_OPENAI_ENDPOINT").expect("Endpoint Not Set"))
        .with_api_version("2024-02-15-preview")
        .with_deployment_id(env::var("AZURE_DEPLOYMENT_ID").expect("Deployment ID Not Set"))
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").expect("API Key Not Set"));
    
    let ctx = Arc::new(AppContext { pool, llm_client: Client::with_config(azure_config), config: config.clone() });

    // --- BASELINE ---
    let schema = get_filtered_schema_summary(&ctx.pool, &ctx.config.query).await?;
    let mut report = ReportGenerator::new(schema.clone());

    info!("Running Baseline...");
    let baseline_cand = LlmCandidate { name: "Baseline".into(), analysis: "Initial Baseline Execution".into(), sql: config.query.clone(), indexes: vec![] };
    let mut best_result = benchmark_candidate(&ctx, &baseline_cand, None, None, 0).await?;
    
    if !best_result.is_valid {
        error!("Baseline Failed: {}", best_result.failure_reason);
        return Err(anyhow!("Baseline failed"));
    }
    
    report.set_baseline(best_result.clone());
    
    // Baseline targets for logic verification
    let baseline_targets = (best_result.metrics.as_ref().unwrap().rows_returned, {
        let mut tx = ctx.pool.begin().await?;
        let (_, h) = get_checksum(&mut tx, &config.query).await?;
        tx.rollback().await?;
        h
    });

    let mut attempts_history: Vec<CandidateResult> = Vec::new();
    let mut attempt_counter = 0;

    info!("Baseline: {:.2}ms. Optimizing...", best_result.metrics.as_ref().unwrap().average_time_ms);

    // --- LOOP ---
    for round in 1..=config.max_rounds {
        info!("--- Round {}/{} ---", round, config.max_rounds);

        let candidates = match generate_candidates(&ctx, &schema, &best_result, &attempts_history).await {
            Ok(c) => c,
            Err(e) => { error!("LLM Error: {}", e); continue; }
        };

        for cand in candidates {
            attempt_counter += 1;
            info!("Evaluating: {}", cand.name);
            
            let best_time = best_result.metrics.as_ref().unwrap().average_time_ms;
            let result = benchmark_candidate(&ctx, &cand, Some(baseline_targets), Some(best_time), attempt_counter).await?;

            report.add_attempt(result.clone());
            attempts_history.push(result.clone());

            if result.is_valid {
                let m = result.metrics.as_ref().unwrap();
                if m.average_time_ms < best_time {
                    let imp = result.improvement_pct.unwrap_or(0.0);
                    info!(">>> ⚡ NEW BEST: {} ({:.2}ms, {:+.2}%)", cand.name, m.average_time_ms, imp);
                    best_result = result;
                } else {
                    info!("    Slower ({:.2}ms)", m.average_time_ms);
                }
            } else {
                warn!("    Failed: {}", result.failure_reason);
            }
        }
    }

    info!("Generating Report...");
    report.generate_markdown()?;
    info!("Done.");
    Ok(())
}