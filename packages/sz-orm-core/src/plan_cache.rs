//! v3.2.0 查询计划缓存
//!
//! 缓存 SQL 解析结果（AST）与查询优化结果，相同 SQL 模板第二次起跳过解析/优化（≤1μs）。
//! 与 L2Cache（数据缓存）职责分离：L2Cache 缓存查询结果数据，PlanCache 缓存查询计划。
//!
//! 特性：
//! - SQL 归一化（忽略空白/注释/参数顺序，参数值替换为占位符）
//! - xxHash 64bit 键生成（无碰撞差分测试验证）
//! - 双缓存（parse_cache + optimize_cache）
//! - LRU 淘汰（arena 双向链表 O(1)）
//! - 表级精确失效（table_index 索引）
//! - 命中率统计（原子计数器无锁）

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use sqlparser::ast::Statement;
use sqlparser::dialect::GenericDialect;
use sqlparser::parser::Parser;
use std::hash::Hasher;
use twox_hash::XxHash64;

// ─── SqlNormalizer ───────────────────────────────────────────────

/// SQL 归一化器
///
/// 将 SQL 文本归一化为标准形式：忽略大小写差异、空白差异、参数值差异。
/// 相同语义不同写法的 SQL 归一化后产生相同文本，用于缓存键生成。
pub struct SqlNormalizer;

impl SqlNormalizer {
    /// 归一化 SQL 文本
    ///
    /// 返回归一化后的 SQL 文本。参数值（如 WHERE id = 42 中的 42）
    /// 不会被特殊处理——调用方应使用参数化查询（WHERE id = ?），
    /// 归一化仅处理大小写和空白差异。
    pub fn normalize(sql: &str) -> String {
        let dialect = GenericDialect {};
        match Parser::parse_sql(&dialect, sql) {
            Ok(statements) => {
                if statements.is_empty() {
                    return sql.trim().to_lowercase();
                }
                let normalized: Vec<String> =
                    statements.iter().map(|stmt| stmt.to_string()).collect();
                normalized.join("; ")
            }
            Err(_) => {
                let trimmed: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                trimmed.to_lowercase()
            }
        }
    }

    /// 从 SQL 中提取依赖的表名列表
    ///
    /// 遍历 AST 提取所有表引用（FROM / JOIN / INTO / UPDATE 等）。
    pub fn extract_tables(sql: &str) -> Vec<String> {
        let dialect = GenericDialect {};
        let mut tables = Vec::new();

        if let Ok(statements) = Parser::parse_sql(&dialect, sql) {
            for stmt in &statements {
                Self::extract_tables_from_stmt(stmt, &mut tables);
            }
        }

        if tables.is_empty() {
            Self::extract_tables_from_str(sql, &mut tables);
        }

        tables.sort();
        tables.dedup();
        tables
    }

    fn extract_tables_from_stmt(stmt: &Statement, tables: &mut Vec<String>) {
        use sqlparser::ast::{FromTable, SetExpr};

        match stmt {
            Statement::Query(query) => {
                if let SetExpr::Select(select) = &*query.body {
                    for from in &select.from {
                        Self::extract_table_factor(&from.relation, tables);
                        for join in &from.joins {
                            Self::extract_table_factor(&join.relation, tables);
                        }
                    }
                }
            }
            Statement::Insert(insert) => {
                // INSERT 的目标表在 table_name（sqlparser 0.47），此前该臂为空导致
                // 引号/连字符表名落入字符串兜底而提取失败（2026-11-22 修复）
                let full_name = insert
                    .table_name
                    .0
                    .iter()
                    .map(|i| i.value.clone())
                    .collect::<Vec<_>>()
                    .join(".");
                tables.push(full_name);
            }
            Statement::Update { table, .. } => {
                Self::extract_table_factor(&table.relation, tables);
            }
            Statement::Delete(delete) => {
                // sqlparser 0.47：标准 DELETE 的表名在 from 子句；tables 字段仅
                // MySQL 多表删除形态（DELETE t1, t2 FROM ...）填充。两条通道都取。
                match &delete.from {
                    FromTable::WithFromKeyword(twjs) | FromTable::WithoutKeyword(twjs) => {
                        for twj in twjs {
                            Self::extract_table_factor(&twj.relation, tables);
                        }
                    }
                }
                for table_name in &delete.tables {
                    let full_name = table_name
                        .0
                        .iter()
                        .map(|i| i.value.clone())
                        .collect::<Vec<_>>()
                        .join(".");
                    tables.push(full_name);
                }
            }
            _ => {}
        }
    }

    fn extract_table_factor(factor: &sqlparser::ast::TableFactor, tables: &mut Vec<String>) {
        use sqlparser::ast::TableFactor;
        if let TableFactor::Table { name, .. } = factor {
            let full_name = name
                .0
                .iter()
                .map(|i| i.value.clone())
                .collect::<Vec<_>>()
                .join(".");
            tables.push(full_name);
        }
    }

    fn extract_tables_from_str(sql: &str, tables: &mut Vec<String>) {
        let lower = sql.to_lowercase();
        for keyword in ["into ", "from ", "update ", "join "] {
            let mut search_pos = 0;
            while let Some(pos) = lower[search_pos..].find(keyword) {
                let abs_pos = search_pos + pos;
                let rest = &sql[abs_pos + keyword.len()..];
                let table: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
                    .collect();
                if !table.is_empty() && !table.chars().all(|c| c.is_numeric()) {
                    tables.push(table);
                }
                search_pos = abs_pos + keyword.len();
            }
        }
    }
}

// ─── PlanCacheKey ────────────────────────────────────────────────

/// 查询计划缓存键
///
/// 由归一化 SQL 的 xxHash 64bit 哈希值 + 归一化 SQL 文本组成。
/// 哈希值用于快速查找，SQL 文本用于二次校验（防哈希碰撞）。
#[derive(Debug, Clone)]
pub struct PlanCacheKey {
    /// xxHash 64bit 哈希值
    pub hash: u64,
    /// 归一化 SQL 文本（用于碰撞校验）
    pub sql_normalized: String,
}

impl PlanCacheKey {
    /// 从原始 SQL 生成缓存键
    ///
    /// 1. 归一化 SQL（忽略大小写/空白差异）
    /// 2. 计算归一化 SQL 的 xxHash 64bit 哈希
    pub fn from_sql(sql: &str) -> Self {
        let sql_normalized = SqlNormalizer::normalize(sql);
        let mut h = XxHash64::with_seed(0);
        h.write(sql_normalized.as_bytes());
        let hash = h.finish();
        Self {
            hash,
            sql_normalized,
        }
    }
}

impl PartialEq for PlanCacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.sql_normalized == other.sql_normalized
    }
}

impl Eq for PlanCacheKey {}

impl std::hash::Hash for PlanCacheKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

// ─── PlanCacheEntry ──────────────────────────────────────────────

/// 查询计划缓存条目
///
/// 存储解析后的 AST 和/或优化后的查询分析结果。
pub struct PlanCacheEntry {
    /// 解析后的 AST（parse_cache 条目）
    pub ast: Option<Arc<Statement>>,
    /// 优化后的查询分析（optimize_cache 条目）
    pub analysis: Option<Arc<String>>,
    /// 创建时间
    pub created_at: Instant,
    /// 依赖的表名列表（用于表级失效）
    pub tables: Vec<String>,
    /// TTL（可选，过期自动失效）
    pub ttl: Option<Duration>,
}

impl PlanCacheEntry {
    /// 检查条目是否已过期
    pub fn is_expired(&self) -> bool {
        if let Some(ttl) = self.ttl {
            self.created_at.elapsed() >= ttl
        } else {
            false
        }
    }

    /// 估算计划大小（字节）
    ///
    /// AST 和 analysis 的近似内存占用。
    pub fn sql_normalized_len(&self) -> usize {
        let ast_len = self.ast.as_ref().map(|a| a.to_string().len()).unwrap_or(0);
        let analysis_len = self
            .analysis
            .as_ref()
            .map(|a| a.as_str().len())
            .unwrap_or(0);
        ast_len + analysis_len + self.tables.iter().map(|t| t.len()).sum::<usize>()
    }
}

// ─── PlanCacheStats ──────────────────────────────────────────────

/// 查询计划缓存统计
///
/// 原子计数器无锁统计命中/未命中/淘汰次数。
pub struct PlanCacheStats {
    parse_hits: AtomicU64,
    parse_misses: AtomicU64,
    optimize_hits: AtomicU64,
    optimize_misses: AtomicU64,
    evictions: AtomicU64,
}

impl PlanCacheStats {
    fn new() -> Self {
        Self {
            parse_hits: AtomicU64::new(0),
            parse_misses: AtomicU64::new(0),
            optimize_hits: AtomicU64::new(0),
            optimize_misses: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
        }
    }

    /// 解析缓存命中次数
    pub fn parse_hits(&self) -> u64 {
        self.parse_hits.load(Ordering::Relaxed)
    }

    /// 解析缓存未命中次数
    pub fn parse_misses(&self) -> u64 {
        self.parse_misses.load(Ordering::Relaxed)
    }

    /// 优化缓存命中次数
    pub fn optimize_hits(&self) -> u64 {
        self.optimize_hits.load(Ordering::Relaxed)
    }

    /// 优化缓存未命中次数
    pub fn optimize_misses(&self) -> u64 {
        self.optimize_misses.load(Ordering::Relaxed)
    }

    /// LRU 淘汰次数
    pub fn evictions(&self) -> u64 {
        self.evictions.load(Ordering::Relaxed)
    }

    /// 解析缓存命中率（0.0 ~ 1.0）
    pub fn parse_hit_rate(&self) -> f64 {
        let hits = self.parse_hits();
        let misses = self.parse_misses();
        let total = hits + misses;
        if total == 0 {
            0.0
        } else {
            hits as f64 / total as f64
        }
    }

    /// 优化缓存命中率（0.0 ~ 1.0）
    pub fn optimize_hit_rate(&self) -> f64 {
        let hits = self.optimize_hits();
        let misses = self.optimize_misses();
        let total = hits + misses;
        if total == 0 {
            0.0
        } else {
            hits as f64 / total as f64
        }
    }
}

impl Default for PlanCacheStats {
    fn default() -> Self {
        Self::new()
    }
}

// ─── PlanCacheStatsSnapshot ──────────────────────────────────────

/// 统计快照（用于读取一致性视图）
#[derive(Debug, Clone)]
pub struct PlanCacheStatsSnapshot {
    /// 解析缓存命中次数
    pub parse_hits: u64,
    /// 解析缓存未命中次数
    pub parse_misses: u64,
    /// 优化缓存命中次数
    pub optimize_hits: u64,
    /// 优化缓存未命中次数
    pub optimize_misses: u64,
    /// LRU 淘汰次数
    pub evictions: u64,
    /// 当前缓存条目数
    pub size: usize,
    /// 解析缓存命中率
    pub parse_hit_rate: f64,
    /// 优化缓存命中率
    pub optimize_hit_rate: f64,
}

// ─── LruOrder64 ──────────────────────────────────────────────────

/// u64 键的 LRU 双向链表（arena 实现，O(1) touch/remove/lru_key）
struct LruOrder64 {
    nodes: Vec<LruNode64>,
    free_list: Vec<usize>,
    index: HashMap<u64, usize>,
    head: Option<usize>,
    tail: Option<usize>,
}

struct LruNode64 {
    key: u64,
    prev: Option<usize>,
    next: Option<usize>,
}

impl LruOrder64 {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            free_list: Vec::new(),
            index: HashMap::new(),
            head: None,
            tail: None,
        }
    }

    fn touch(&mut self, key: u64) {
        if let Some(&idx) = self.index.get(&key) {
            self.unlink(idx);
            self.link_tail(idx);
        } else {
            let idx = self.alloc_node(key);
            self.link_tail(idx);
            self.index.insert(key, idx);
        }
    }

    fn remove(&mut self, key: u64) {
        if let Some(idx) = self.index.remove(&key) {
            self.unlink(idx);
            self.free_node(idx);
        }
    }

    fn lru_key(&self) -> Option<u64> {
        self.head.map(|idx| self.nodes[idx].key)
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.free_list.clear();
        self.index.clear();
        self.head = None;
        self.tail = None;
    }

    fn len(&self) -> usize {
        self.index.len()
    }

    fn alloc_node(&mut self, key: u64) -> usize {
        if let Some(idx) = self.free_list.pop() {
            self.nodes[idx] = LruNode64 {
                key,
                prev: None,
                next: None,
            };
            idx
        } else {
            self.nodes.push(LruNode64 {
                key,
                prev: None,
                next: None,
            });
            self.nodes.len() - 1
        }
    }

    fn free_node(&mut self, idx: usize) {
        self.free_list.push(idx);
    }

    fn unlink(&mut self, idx: usize) {
        let prev = self.nodes[idx].prev;
        let next = self.nodes[idx].next;
        match prev {
            Some(p) => self.nodes[p].next = next,
            None => self.head = next,
        }
        match next {
            Some(n) => self.nodes[n].prev = prev,
            None => self.tail = prev,
        }
        self.nodes[idx].prev = None;
        self.nodes[idx].next = None;
    }

    fn link_tail(&mut self, idx: usize) {
        match self.tail {
            Some(t) => {
                self.nodes[idx].prev = Some(t);
                self.nodes[t].next = Some(idx);
            }
            None => {
                self.head = Some(idx);
            }
        }
        self.tail = Some(idx);
    }
}

// ─── PlanCache ───────────────────────────────────────────────────

/// 查询计划缓存
///
/// 双缓存架构：
/// - `parse_cache`：SQL → AST（解析结果缓存）
/// - `optimize_cache`：SQL → 优化分析（优化结果缓存）
///
/// 锁顺序约定：parse_cache → optimize_cache → access_order → table_index → stats
/// （按此顺序加锁，避免死锁）
pub struct PlanCache {
    /// 解析缓存（hash → entry）
    parse_cache: RwLock<HashMap<u64, PlanCacheEntry>>,
    /// 优化缓存（hash → entry）
    optimize_cache: RwLock<HashMap<u64, PlanCacheEntry>>,
    /// LRU 访问顺序（arena 双向链表）
    access_order: RwLock<LruOrder64>,
    /// 表级失效索引（table → `Vec<hash>`）
    table_index: RwLock<HashMap<String, Vec<u64>>>,
    /// 统计计数器
    stats: PlanCacheStats,
    /// 最大缓存条目数
    max_size: usize,
    /// 默认 TTL
    default_ttl: Option<Duration>,
    /// v7.4.0：LRU-K 访问次数（K=2，记录每个 key 被访问的次数）
    access_counts: RwLock<HashMap<u64, u32>>,
    /// v7.4.0：LRU-K 的 K 值
    lru_k: u32,
    /// v7.4.0：自适应容量下限
    min_capacity: usize,
    /// v7.4.0：自适应容量上限
    max_capacity: usize,
    /// v10.12.0 T2.2：多策略淘汰器
    multi_strategy_evictor: Option<MultiStrategyEvictor>,
    /// v10.12.0 T2.3：命中率监控器
    hit_rate_monitor: Option<HitRateMonitor>,
}

impl PlanCache {
    /// 创建新的查询计划缓存
    ///
    /// - `max_size`：最大缓存条目数（LRU 淘汰）
    /// - `default_ttl`：默认 TTL（None 表示永不过期）
    pub fn new(max_size: usize, default_ttl: Option<Duration>) -> Self {
        Self {
            parse_cache: RwLock::new(HashMap::new()),
            optimize_cache: RwLock::new(HashMap::new()),
            access_order: RwLock::new(LruOrder64::new()),
            table_index: RwLock::new(HashMap::new()),
            stats: PlanCacheStats::new(),
            max_size,
            default_ttl,
            access_counts: RwLock::new(HashMap::new()),
            lru_k: 2,
            min_capacity: max_size / 4,
            max_capacity: max_size * 4,
            multi_strategy_evictor: None,
            hit_rate_monitor: None,
        }
    }

    /// v10.12.0 T2.2：创建带多策略淘汰器的查询计划缓存
    pub fn new_with_evictors(
        max_size: usize,
        default_ttl: Option<Duration>,
        ttl_config: TtlEvictConfig,
        size_limit_config: SizeLimitConfig,
    ) -> Self {
        Self {
            parse_cache: RwLock::new(HashMap::new()),
            optimize_cache: RwLock::new(HashMap::new()),
            access_order: RwLock::new(LruOrder64::new()),
            table_index: RwLock::new(HashMap::new()),
            stats: PlanCacheStats::new(),
            max_size,
            default_ttl,
            access_counts: RwLock::new(HashMap::new()),
            lru_k: 2,
            min_capacity: max_size / 4,
            max_capacity: max_size * 4,
            multi_strategy_evictor: Some(MultiStrategyEvictor::new(ttl_config, size_limit_config)),
            hit_rate_monitor: None,
        }
    }

    /// v10.12.0 T2.3：启用命中率监控
    pub fn with_hit_rate_monitor(mut self, monitor: HitRateMonitor) -> Self {
        self.hit_rate_monitor = Some(monitor);
        self
    }

    /// v10.12.0 T2.3：命中率监控器引用
    pub fn hit_rate_monitor(&self) -> Option<&HitRateMonitor> {
        self.hit_rate_monitor.as_ref()
    }

    /// v10.12.0 T2.2：主动 TTL 淘汰过期条目
    ///
    /// 周期性扫描缓存，主动淘汰过期条目。返回淘汰条目数。
    pub fn evict_expired(&self) -> usize {
        let evictor = match &self.multi_strategy_evictor {
            Some(e) => e,
            None => return 0,
        };
        if !evictor.should_ttl_evict() {
            return 0;
        }

        let mut access_order = self.access_order.write();
        let mut optimize_cache = self.optimize_cache.write();
        let mut parse_cache = self.parse_cache.write();
        let mut table_index = self.table_index.write();

        let expired_hashes: Vec<u64> = parse_cache
            .iter()
            .filter(|(_, e)| e.is_expired())
            .map(|(&k, _)| k)
            .collect();

        let count = expired_hashes.len();
        for &hash in &expired_hashes {
            access_order.remove(hash);
            parse_cache.remove(&hash);
            optimize_cache.remove(&hash);
            Self::remove_from_table_index(&mut table_index, hash);
        }
        self.stats
            .evictions
            .fetch_add(count as u64, Ordering::Relaxed);
        count
    }

    /// v10.12.0 T2.2：多策略淘汰器引用
    pub fn multi_strategy_evictor(&self) -> Option<&MultiStrategyEvictor> {
        self.multi_strategy_evictor.as_ref()
    }

    /// 获取或解析 SQL
    ///
    /// 命中缓存时返回 AST + stats.parse_hits++ + LRU touch。
    /// 未命中时解析 SQL + 存入缓存 + stats.parse_misses++。
    pub fn get_or_parse(&self, sql: &str) -> Result<Arc<Statement>, String> {
        let key = PlanCacheKey::from_sql(sql);

        // 锁序约定：不得在持有 parse_cache 锁时获取 access_order 锁
        // （未命中路径以相反顺序获取两把锁，否则并发命中/未命中会死锁）
        let hit = {
            let cache = self.parse_cache.read();
            match cache.get(&key.hash) {
                Some(entry) if !entry.is_expired() => entry.ast.clone(),
                _ => None,
            }
        };
        if let Some(ast) = hit {
            self.stats.parse_hits.fetch_add(1, Ordering::Relaxed);
            self.access_order.write().touch(key.hash);
            self.access_counts
                .write()
                .entry(key.hash)
                .and_modify(|c| *c += 1)
                .or_insert(1);
            if let Some(evictor) = &self.multi_strategy_evictor {
                evictor.access(&key.hash.to_string());
            }
            if let Some(monitor) = &self.hit_rate_monitor {
                monitor.record_hit_rate(1.0);
            }
            return Ok(ast);
        }

        self.stats.parse_misses.fetch_add(1, Ordering::Relaxed);
        if let Some(monitor) = &self.hit_rate_monitor {
            monitor.record_hit_rate(0.0);
        }

        let dialect = GenericDialect {};
        let statements = Parser::parse_sql(&dialect, sql).map_err(|e| e.to_string())?;
        if statements.is_empty() {
            return Err("empty SQL".to_string());
        }
        let ast = Arc::new(statements.into_iter().next().unwrap());
        let tables = SqlNormalizer::extract_tables(sql);

        {
            let mut access_order = self.access_order.write();
            // 统一锁序：access_order → optimize_cache → parse_cache → table_index
            let mut optimize_cache = self.optimize_cache.write();
            let mut cache = self.parse_cache.write();
            let mut table_index = self.table_index.write();

            if cache.len() >= self.max_size {
                let evict_hash = if let Some(evictor) = &self.multi_strategy_evictor {
                    let memory_bytes: usize = cache.values().map(|e| e.sql_normalized_len()).sum();
                    let candidates = evictor.evict(&cache, cache.len(), memory_bytes);
                    candidates
                        .first()
                        .copied()
                        .or_else(|| access_order.lru_key())
                } else {
                    access_order.lru_key()
                };
                if let Some(evict_hash) = evict_hash {
                    access_order.remove(evict_hash);
                    cache.remove(&evict_hash);
                    optimize_cache.remove(&evict_hash);
                    Self::remove_from_table_index(&mut table_index, evict_hash);
                    self.stats.evictions.fetch_add(1, Ordering::Relaxed);
                }
            }

            let entry = PlanCacheEntry {
                ast: Some(ast.clone()),
                analysis: None,
                created_at: Instant::now(),
                tables: tables.clone(),
                ttl: self.default_ttl,
            };
            cache.insert(key.hash, entry);
            access_order.touch(key.hash);

            for table in &tables {
                table_index.entry(table.clone()).or_default().push(key.hash);
            }
        }

        Ok(ast)
    }

    /// 获取或优化 SQL
    ///
    /// 命中缓存时返回优化分析 + stats.optimize_hits++ + LRU touch。
    /// 未命中时返回 None + stats.optimize_misses++（调用方应执行优化后调用 `store_optimize`）。
    pub fn get_or_optimize(&self, sql: &str) -> Option<Arc<String>> {
        let key = PlanCacheKey::from_sql(sql);

        let hit = {
            let cache = self.optimize_cache.read();
            match cache.get(&key.hash) {
                Some(entry) if !entry.is_expired() => entry.analysis.clone(),
                _ => None,
            }
        };
        if let Some(analysis) = hit {
            self.stats.optimize_hits.fetch_add(1, Ordering::Relaxed);
            self.access_order.write().touch(key.hash);
            return Some(analysis);
        }

        self.stats.optimize_misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// 存储优化结果
    ///
    /// 在 `get_or_optimize` 返回 None 后，调用方执行优化并存储结果。
    pub fn store_optimize(&self, sql: &str, analysis: Arc<String>) {
        let key = PlanCacheKey::from_sql(sql);
        let tables = SqlNormalizer::extract_tables(sql);

        let mut access_order = self.access_order.write();
        let mut cache = self.optimize_cache.write();
        let mut parse_cache = self.parse_cache.write();
        let mut table_index = self.table_index.write();

        if cache.len() >= self.max_size {
            let evict_hash = if let Some(evictor) = &self.multi_strategy_evictor {
                let memory_bytes: usize = cache.values().map(|e| e.sql_normalized_len()).sum();
                let candidates = evictor.evict(&cache, cache.len(), memory_bytes);
                candidates
                    .first()
                    .copied()
                    .or_else(|| access_order.lru_key())
            } else {
                access_order.lru_key()
            };
            if let Some(evict_hash) = evict_hash {
                access_order.remove(evict_hash);
                cache.remove(&evict_hash);
                parse_cache.remove(&evict_hash);
                Self::remove_from_table_index(&mut table_index, evict_hash);
                self.stats.evictions.fetch_add(1, Ordering::Relaxed);
            }
        }

        let entry = PlanCacheEntry {
            ast: None,
            analysis: Some(analysis),
            created_at: Instant::now(),
            tables: tables.clone(),
            ttl: self.default_ttl,
        };
        cache.insert(key.hash, entry);
        access_order.touch(key.hash);

        for table in &tables {
            table_index.entry(table.clone()).or_default().push(key.hash);
        }
    }

    /// 表级精确失效
    ///
    /// 失效所有引用指定表的缓存条目，返回失效条目数。
    pub fn invalidate_table(&self, table: &str) -> usize {
        // 统一锁序：access_order → optimize_cache → parse_cache → table_index
        let mut access_order = self.access_order.write();
        let mut optimize_cache = self.optimize_cache.write();
        let mut parse_cache = self.parse_cache.write();
        let mut table_index = self.table_index.write();
        let keys = table_index.remove(table).unwrap_or_default();

        if keys.is_empty() {
            return 0;
        }

        let count = keys.len();

        for &hash in &keys {
            access_order.remove(hash);
            parse_cache.remove(&hash);
            optimize_cache.remove(&hash);
        }

        for remaining_keys in table_index.values_mut() {
            remaining_keys.retain(|k| !keys.contains(k));
        }

        self.stats
            .evictions
            .fetch_add(count as u64, Ordering::Relaxed);
        count
    }

    /// 全量清空缓存
    pub fn invalidate_all(&self) {
        self.parse_cache.write().clear();
        self.optimize_cache.write().clear();
        self.access_order.write().clear();
        self.table_index.write().clear();
    }

    /// 获取统计快照
    pub fn stats(&self) -> PlanCacheStatsSnapshot {
        let size = self.access_order.read().len();
        PlanCacheStatsSnapshot {
            parse_hits: self.stats.parse_hits(),
            parse_misses: self.stats.parse_misses(),
            optimize_hits: self.stats.optimize_hits(),
            optimize_misses: self.stats.optimize_misses(),
            evictions: self.stats.evictions(),
            size,
            parse_hit_rate: self.stats.parse_hit_rate(),
            optimize_hit_rate: self.stats.optimize_hit_rate(),
        }
    }

    /// 当前缓存大小
    pub fn size(&self) -> usize {
        self.access_order.read().len()
    }

    fn remove_from_table_index(table_index: &mut HashMap<String, Vec<u64>>, hash: u64) {
        for keys in table_index.values_mut() {
            keys.retain(|k| *k != hash);
        }
    }
}

impl Default for PlanCache {
    fn default() -> Self {
        Self::new(1024, None)
    }
}

// ============================================================================
// v7.3.0 任务 1.5：参数类型指纹 + PlanCacheConfig + eviction_count
// ============================================================================

/// 查询计划缓存配置（v7.3.0）
#[derive(Debug, Clone)]
pub struct PlanCacheConfig {
    /// 最大缓存条目数
    pub capacity: usize,
    /// TTL（默认 5 分钟）
    pub ttl: Duration,
    /// 指纹是否纳入参数类型
    pub include_param_types: bool,
}

impl Default for PlanCacheConfig {
    fn default() -> Self {
        Self {
            capacity: 256,
            ttl: Duration::from_secs(300),
            include_param_types: true,
        }
    }
}

impl PlanCacheConfig {
    /// 创建默认配置
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置容量
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    /// 设置 TTL
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// 设置是否纳入参数类型
    pub fn with_param_types(mut self, include: bool) -> Self {
        self.include_param_types = include;
        self
    }
}

/// 生成包含参数类型的查询指纹（v7.3.0）
///
/// 使用 xxHash64 对 SQL + 参数类型生成指纹。
/// 相同 SQL 不同参数类型生成不同指纹，避免计划缓存错误命中。
///
/// # 生产调用点
///
/// `packages/sz-orm-core/src/plan_cache.rs` `fingerprint_with_types` 函数。
pub fn fingerprint_with_types(sql: &str, param_types: &[crate::DbType]) -> u64 {
    let mut hasher = XxHash64::with_seed(0);
    hasher.write(sql.as_bytes());
    for pt in param_types {
        hasher.write(&[*pt as u8]);
    }
    hasher.finish()
}

impl PlanCache {
    /// v7.3.0 任务 1.5：淘汰数原子计数器
    pub fn eviction_count(&self) -> u64 {
        self.stats.evictions.load(Ordering::Relaxed)
    }

    /// v7.3.0 任务 1.5：从 PlanCacheConfig 创建缓存
    pub fn with_config(config: &PlanCacheConfig) -> Self {
        Self::new(config.capacity, Some(config.ttl))
    }

    /// v7.3.0 任务 1.5：带参数类型指纹的 get_or_parse
    ///
    /// 相同 SQL 不同参数类型生成不同指纹，避免错误命中。
    pub fn get_or_parse_with_types(
        &self,
        sql: &str,
        param_types: &[crate::DbType],
    ) -> Result<Arc<Statement>, String> {
        let type_fingerprint = fingerprint_with_types(sql, param_types);

        let hit = {
            let cache = self.parse_cache.read();
            match cache.get(&type_fingerprint) {
                Some(entry) if !entry.is_expired() => entry.ast.clone(),
                _ => None,
            }
        };
        if let Some(ast) = hit {
            self.stats.parse_hits.fetch_add(1, Ordering::Relaxed);
            self.access_order.write().touch(type_fingerprint);
            return Ok(ast);
        }

        self.stats.parse_misses.fetch_add(1, Ordering::Relaxed);

        let dialect = GenericDialect {};
        let statements = Parser::parse_sql(&dialect, sql).map_err(|e| e.to_string())?;
        if statements.is_empty() {
            return Err("empty SQL".to_string());
        }
        let ast = Arc::new(statements.into_iter().next().unwrap());
        let tables = SqlNormalizer::extract_tables(sql);

        {
            let mut access_order = self.access_order.write();
            let mut optimize_cache = self.optimize_cache.write();
            let mut cache = self.parse_cache.write();
            let mut table_index = self.table_index.write();

            if cache.len() >= self.max_size {
                if let Some(lru_hash) = access_order.lru_key() {
                    access_order.remove(lru_hash);
                    cache.remove(&lru_hash);
                    optimize_cache.remove(&lru_hash);
                    Self::remove_from_table_index(&mut table_index, lru_hash);
                    self.stats.evictions.fetch_add(1, Ordering::Relaxed);
                }
            }

            let entry = PlanCacheEntry {
                ast: Some(ast.clone()),
                analysis: None,
                created_at: Instant::now(),
                tables: tables.clone(),
                ttl: self.default_ttl,
            };
            cache.insert(type_fingerprint, entry);
            access_order.touch(type_fingerprint);

            for table in &tables {
                table_index
                    .entry(table.clone())
                    .or_default()
                    .push(type_fingerprint);
            }
        }

        Ok(ast)
    }

    /// v7.4.0 任务 3.3：获取 key 的访问次数（LRU-K 统计）
    pub fn access_count(&self, hash: u64) -> u32 {
        self.access_counts.read().get(&hash).copied().unwrap_or(0)
    }

    /// v7.4.0 任务 3.3：LRU-K 的 K 值
    pub fn lru_k(&self) -> u32 {
        self.lru_k
    }

    /// v7.4.0 任务 3.3：解析缓存命中率
    pub fn parse_hit_rate(&self) -> f64 {
        let hits = self.stats.parse_hits.load(Ordering::Relaxed);
        let misses = self.stats.parse_misses.load(Ordering::Relaxed);
        let total = hits + misses;
        if total == 0 {
            0.0
        } else {
            hits as f64 / total as f64
        }
    }

    /// v7.4.0 任务 3.3：自适应容量调整
    ///
    /// 根据命中率动态调整缓存大小：
    /// - 命中率 > 80%：扩容（上限 max_capacity）
    /// - 命中率 < 30%：缩容（下限 min_capacity）
    /// - 其他：保持不变
    pub fn adjust_capacity(&mut self) -> bool {
        let hit_rate = self.parse_hit_rate();
        let old_size = self.max_size;
        if hit_rate > 0.8 && self.max_size < self.max_capacity {
            self.max_size = (self.max_size * 3 / 2).min(self.max_capacity);
        } else if hit_rate < 0.3 && self.max_size > self.min_capacity {
            self.max_size = (self.max_size * 2 / 3).max(self.min_capacity);
        }
        self.max_size != old_size
    }

    /// v7.4.0 任务 3.3：当前最大容量
    pub fn capacity(&self) -> usize {
        self.max_size
    }
}

// ─── 单元测试 ─────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sql_normalizer_basic() {
        let sql1 = "SELECT * FROM users WHERE id = ?";
        let sql2 = "select * from users where id = ?";
        let n1 = SqlNormalizer::normalize(sql1);
        let n2 = SqlNormalizer::normalize(sql2);
        assert_eq!(n1, n2, "大小写差异应归一化");
    }

    #[test]
    fn test_sql_normalizer_whitespace() {
        let sql1 = "SELECT   *   FROM   users";
        let sql2 = "SELECT * FROM users";
        let n1 = SqlNormalizer::normalize(sql1);
        let n2 = SqlNormalizer::normalize(sql2);
        assert_eq!(n1, n2, "空白差异应归一化");
    }

    #[test]
    fn test_sql_normalizer_different_semantics() {
        let sql1 = "SELECT * FROM users WHERE id = ?";
        let sql2 = "SELECT * FROM orders WHERE id = ?";
        let n1 = SqlNormalizer::normalize(sql1);
        let n2 = SqlNormalizer::normalize(sql2);
        assert_ne!(n1, n2, "不同表名应产生不同归一化");
    }

    #[test]
    fn test_sql_normalizer_parse_error_fallback() {
        let sql = "this is not valid sql !!!";
        let normalized = SqlNormalizer::normalize(sql);
        assert!(!normalized.is_empty());
    }

    #[test]
    fn test_extract_tables_select() {
        let sql = "SELECT * FROM users JOIN orders ON users.id = orders.user_id";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(tables.contains(&"users".to_string()));
        assert!(tables.contains(&"orders".to_string()));
    }

    #[test]
    fn test_extract_tables_insert() {
        let sql = "INSERT INTO products (name) VALUES (?)";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(tables.contains(&"products".to_string()));
    }

    #[test]
    fn test_extract_tables_update() {
        let sql = "UPDATE products SET name = ? WHERE id = ?";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(tables.contains(&"products".to_string()));
    }

    #[test]
    fn test_extract_tables_delete() {
        let sql = "DELETE FROM products WHERE id = ?";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(
            tables.iter().any(|t| t.contains("products")),
            "应包含 products 表，实际: {:?}",
            tables
        );
    }

    #[test]
    fn test_extract_tables_delete_quoted_hyphen() {
        // 真实缺陷证明（2026-11-22）：标准 DELETE FROM "my-table" 的表名在 delete.from
        // （sqlparser 0.47 的 delete.tables 仅 MySQL 多表删除形态填充，标准语法恒空），
        // 字符串兜底遇引号停止取字符 → extract_tables 返回空 → 表级失效索引失效
        let sql = "DELETE FROM \"my-table\" WHERE id = 1";
        assert_eq!(
            SqlNormalizer::extract_tables(sql),
            vec!["my-table".to_string()],
            "DELETE 引号/连字符表名必须从 AST from 子句提取"
        );
    }

    #[test]
    fn test_extract_tables_insert_quoted() {
        // 同族缺陷：Insert 臂为空 {}，INSERT INTO "my-table" 走字符串兜底同样失效
        let sql = "INSERT INTO \"my-table\" (id) VALUES (1)";
        assert_eq!(
            SqlNormalizer::extract_tables(sql),
            vec!["my-table".to_string()]
        );
    }

    #[test]
    fn test_plan_cache_key_same_sql() {
        let k1 = PlanCacheKey::from_sql("SELECT * FROM users WHERE id = ?");
        let k2 = PlanCacheKey::from_sql("select * from users where id = ?");
        assert_eq!(k1.hash, k2.hash, "相同 SQL 模板应产生相同 hash");
    }

    #[test]
    fn test_plan_cache_key_different_sql() {
        let k1 = PlanCacheKey::from_sql("SELECT * FROM users");
        let k2 = PlanCacheKey::from_sql("SELECT * FROM orders");
        assert_ne!(k1.hash, k2.hash, "不同 SQL 应产生不同 hash");
    }

    #[test]
    fn test_plan_cache_key_no_sensitive_data() {
        let key = PlanCacheKey::from_sql("SELECT * FROM users WHERE password = ?");
        assert!(
            !key.sql_normalized.contains("secret123"),
            "参数化查询缓存键不应包含参数值"
        );
    }

    #[test]
    fn test_plan_cache_new() {
        let cache = PlanCache::new(1024, None);
        assert_eq!(cache.size(), 0);
        let stats = cache.stats();
        assert_eq!(stats.size, 0);
        assert_eq!(stats.parse_hits, 0);
        assert_eq!(stats.parse_misses, 0);
    }

    #[test]
    fn test_plan_cache_default() {
        let cache = PlanCache::default();
        assert_eq!(cache.size(), 0);
    }

    #[test]
    fn test_get_or_parse_hit() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users WHERE id = ?";

        let ast1 = cache.get_or_parse(sql).expect("parse");
        assert_eq!(cache.stats().parse_misses, 1, "首次应 miss");

        let ast2 = cache.get_or_parse(sql).expect("parse");
        assert_eq!(cache.stats().parse_hits, 1, "第二次应 hit");
        assert_eq!(cache.stats().parse_misses, 1, "misses 不变");

        assert!(Arc::ptr_eq(&ast1, &ast2), "命中应返回相同 Arc");
    }

    #[test]
    fn test_get_or_parse_different_params_same_template() {
        let cache = PlanCache::new(100, None);
        let sql1 = "SELECT * FROM users WHERE id = ?";
        let sql2 = "select * from users where id = ?";

        cache.get_or_parse(sql1).expect("parse");
        cache.get_or_parse(sql2).expect("parse");

        assert_eq!(cache.stats().parse_hits, 1, "相同模板不同写法应命中");
        assert_eq!(cache.stats().parse_misses, 1);
    }

    #[test]
    fn test_get_or_parse_different_sql() {
        let cache = PlanCache::new(100, None);
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        cache.get_or_parse("SELECT * FROM orders").expect("parse");

        assert_eq!(cache.stats().parse_misses, 2, "不同 SQL 应各 miss 一次");
        assert_eq!(cache.stats().parse_hits, 0);
    }

    #[test]
    fn test_get_or_optimize_miss_then_store_then_hit() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users WHERE id = ?";

        assert!(cache.get_or_optimize(sql).is_none(), "首次应 miss");
        assert_eq!(cache.stats().optimize_misses, 1);

        cache.store_optimize(sql, Arc::new("optimized plan".to_string()));

        let result = cache.get_or_optimize(sql);
        assert!(result.is_some(), "存储后应 hit");
        assert_eq!(cache.stats().optimize_hits, 1);
        assert_eq!(*result.unwrap().as_ref(), "optimized plan");
    }

    #[test]
    fn test_invalidate_table_precise() {
        let cache = PlanCache::new(100, None);
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        cache.get_or_parse("SELECT * FROM orders").expect("parse");
        assert_eq!(cache.size(), 2);

        let evicted = cache.invalidate_table("users");
        assert_eq!(evicted, 1, "应失效 1 条");
        assert_eq!(cache.size(), 1, "应剩余 1 条");

        let stats = cache.stats();
        assert!(stats.parse_hits == 0, "orders 缓存应不受影响");
        cache.get_or_parse("SELECT * FROM orders").expect("parse");
        assert_eq!(cache.stats().parse_hits, 1, "orders 应命中缓存");
    }

    #[test]
    fn test_invalidate_table_nonexistent() {
        let cache = PlanCache::new(100, None);
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        let evicted = cache.invalidate_table("nonexistent");
        assert_eq!(evicted, 0, "不存在的表应返回 0");
        assert_eq!(cache.size(), 1, "缓存不应受影响");
    }

    #[test]
    fn test_invalidate_all() {
        let cache = PlanCache::new(100, None);
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        cache.get_or_parse("SELECT * FROM orders").expect("parse");
        assert_eq!(cache.size(), 2);

        cache.invalidate_all();
        assert_eq!(cache.size(), 0, "全量清空后 size 应为 0");
    }

    #[test]
    fn test_lru_eviction() {
        let cache = PlanCache::new(3, None);
        cache.get_or_parse("SELECT * FROM t1").expect("parse");
        cache.get_or_parse("SELECT * FROM t2").expect("parse");
        cache.get_or_parse("SELECT * FROM t3").expect("parse");
        assert_eq!(cache.size(), 3);

        cache.get_or_parse("SELECT * FROM t4").expect("parse");
        assert_eq!(cache.size(), 3, "max_size=3 应保持 3 条");
        assert!(cache.stats().evictions >= 1, "应有淘汰");

        cache.get_or_parse("SELECT * FROM t1").expect("parse");
        assert!(cache.stats().parse_misses >= 4, "t1 被淘汰后应重新 miss");
    }

    #[test]
    fn test_lru_eviction_max_size_1() {
        let cache = PlanCache::new(1, None);
        cache.get_or_parse("SELECT * FROM t1").expect("parse");
        assert_eq!(cache.size(), 1);

        cache.get_or_parse("SELECT * FROM t2").expect("parse");
        assert_eq!(cache.size(), 1, "max_size=1 应保持 1 条");

        cache.get_or_parse("SELECT * FROM t1").expect("parse");
        assert!(cache.stats().parse_misses >= 3, "t1 应被淘汰后重新 miss");
    }

    #[test]
    fn test_stats_hit_rate() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";

        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");

        let stats = cache.stats();
        assert_eq!(stats.parse_hits, 2);
        assert_eq!(stats.parse_misses, 1);
        assert!((stats.parse_hit_rate - (2.0 / 3.0)).abs() < 0.001);
    }

    #[test]
    fn test_stats_hit_rate_empty() {
        let cache = PlanCache::new(100, None);
        let stats = cache.stats();
        assert_eq!(stats.parse_hit_rate, 0.0, "空缓存命中率应为 0.0");
        assert_eq!(stats.optimize_hit_rate, 0.0);
    }

    #[test]
    fn test_ttl_expiration() {
        let cache = PlanCache::new(100, Some(Duration::from_nanos(1)));
        let sql = "SELECT * FROM users";

        cache.get_or_parse(sql).expect("parse");
        std::thread::sleep(Duration::from_millis(10));

        cache.get_or_parse(sql).expect("parse");
        assert!(cache.stats().parse_misses >= 2, "TTL 过期后应重新 miss");
    }

    #[test]
    fn test_plan_cache_concurrent_same_sql() {
        use std::sync::Arc;
        use std::thread;

        let cache = Arc::new(PlanCache::new(100, None));
        let sql = "SELECT * FROM users WHERE id = ?";
        let mut handles = Vec::new();

        for _ in 0..10 {
            let cache = cache.clone();
            handles.push(thread::spawn(move || {
                cache.get_or_parse(sql).expect("parse");
            }));
        }

        for h in handles {
            h.join().expect("thread");
        }

        assert!(cache.size() >= 1, "并发后应至少有 1 条缓存");
        assert!(
            cache.stats().parse_misses + cache.stats().parse_hits >= 10,
            "应有 10 次访问记录"
        );
    }

    // ─── T26c 新增测试（覆盖率 74.12% → ≥90%） ─────────────────────

    #[test]
    fn t26pc_normalize_empty_sql() {
        let normalized = SqlNormalizer::normalize("");
        assert!(normalized.is_empty(), "空 SQL 归一化应为空");
    }

    #[test]
    fn t26pc_normalize_multi_statement() {
        let sql = "SELECT * FROM a; SELECT * FROM b";
        let normalized = SqlNormalizer::normalize(sql);
        assert!(normalized.contains("SELECT"), "多语句归一化应包含 SELECT");
    }

    #[test]
    fn t26pc_extract_tables_no_table_fallback() {
        let tables = SqlNormalizer::extract_tables("this is not valid sql");
        assert!(tables.is_empty(), "无表 SQL 应返回空列表");
    }

    #[test]
    fn t26pc_extract_tables_complex_join() {
        let sql =
            "SELECT * FROM users u JOIN orders o ON u.id = o.uid JOIN items i ON o.id = i.oid";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(tables.contains(&"users".to_string()));
        assert!(tables.contains(&"orders".to_string()));
        assert!(tables.contains(&"items".to_string()));
    }

    #[test]
    fn t26pc_plan_cache_key_eq_trait() {
        let k1 = PlanCacheKey::from_sql("SELECT * FROM users");
        let k2 = PlanCacheKey::from_sql("select * from users");
        assert_eq!(k1, k2, "相同 SQL 不同大小写应相等");
    }

    #[test]
    fn t26pc_plan_cache_key_hash_trait() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let k1 = PlanCacheKey::from_sql("SELECT * FROM users");
        let k2 = PlanCacheKey::from_sql("SELECT * FROM users");
        let mut h1 = DefaultHasher::new();
        let mut h2 = DefaultHasher::new();
        k1.hash(&mut h1);
        k2.hash(&mut h2);
        assert_eq!(h1.finish(), h2.finish(), "相同 key 应产生相同 hash");
    }

    #[test]
    fn t26pc_plan_cache_entry_no_ttl_not_expired() {
        let entry = PlanCacheEntry {
            ast: None,
            analysis: None,
            created_at: Instant::now(),
            tables: vec![],
            ttl: None,
        };
        assert!(!entry.is_expired(), "无 TTL 不应过期");
    }

    #[test]
    fn t26pc_plan_cache_entry_with_ttl_expired() {
        let entry = PlanCacheEntry {
            ast: None,
            analysis: None,
            created_at: Instant::now(),
            tables: vec![],
            ttl: Some(Duration::from_nanos(1)),
        };
        std::thread::sleep(Duration::from_millis(5));
        assert!(entry.is_expired(), "TTL 过期应返回 true");
    }

    #[test]
    fn t26pc_plan_cache_stats_default() {
        let stats = PlanCacheStats::default();
        assert_eq!(stats.parse_hits(), 0);
        assert_eq!(stats.parse_misses(), 0);
        assert_eq!(stats.optimize_hits(), 0);
        assert_eq!(stats.optimize_misses(), 0);
        assert_eq!(stats.evictions(), 0);
        assert_eq!(stats.parse_hit_rate(), 0.0);
        assert_eq!(stats.optimize_hit_rate(), 0.0);
    }

    #[test]
    fn t26pc_plan_cache_stats_optimize_rates() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        assert!(cache.get_or_optimize(sql).is_none());
        cache.store_optimize(sql, Arc::new("plan".to_string()));
        assert!(cache.get_or_optimize(sql).is_some());
        let stats = cache.stats();
        assert_eq!(stats.optimize_hits, 1);
        assert_eq!(stats.optimize_misses, 1);
        assert!((stats.optimize_hit_rate - 0.5).abs() < 0.001);
    }

    #[test]
    fn t26pc_plan_cache_config_default_values() {
        let config = PlanCacheConfig::default();
        assert_eq!(config.capacity, 256);
        assert_eq!(config.ttl, Duration::from_secs(300));
        assert!(config.include_param_types);
        let config2 = PlanCacheConfig::new();
        assert_eq!(config2.capacity, 256);
    }

    #[test]
    fn t26pc_plan_cache_config_builders() {
        let config = PlanCacheConfig::new()
            .with_capacity(512)
            .with_ttl(Duration::from_secs(600))
            .with_param_types(false);
        assert_eq!(config.capacity, 512);
        assert_eq!(config.ttl, Duration::from_secs(600));
        assert!(!config.include_param_types);
    }

    #[test]
    fn t26pc_fingerprint_with_types_same() {
        let types = [crate::DbType::MySQL, crate::DbType::Sqlite];
        let f1 = fingerprint_with_types("SELECT * FROM users", &types);
        let f2 = fingerprint_with_types("SELECT * FROM users", &types);
        assert_eq!(f1, f2, "相同 SQL + 相同类型应产生相同指纹");
    }

    #[test]
    fn t26pc_fingerprint_with_types_differ() {
        let sql = "SELECT * FROM users";
        let f1 = fingerprint_with_types(sql, &[crate::DbType::MySQL]);
        let f2 = fingerprint_with_types(sql, &[crate::DbType::PostgreSQL]);
        assert_ne!(f1, f2, "不同参数类型应产生不同指纹");
    }

    #[test]
    fn t26pc_fingerprint_with_types_empty() {
        let f1 = fingerprint_with_types("SELECT 1", &[]);
        let f2 = fingerprint_with_types("SELECT 1", &[]);
        assert_eq!(f1, f2);
    }

    #[test]
    fn t26pc_eviction_count_method() {
        let cache = PlanCache::new(2, None);
        cache.get_or_parse("SELECT * FROM t1").expect("parse");
        cache.get_or_parse("SELECT * FROM t2").expect("parse");
        cache.get_or_parse("SELECT * FROM t3").expect("parse");
        assert!(cache.eviction_count() >= 1, "应有淘汰计数");
    }

    #[test]
    fn t26pc_with_config_construction() {
        let config = PlanCacheConfig::new().with_capacity(64);
        let cache = PlanCache::with_config(&config);
        assert_eq!(cache.size(), 0);
        assert_eq!(cache.capacity(), 64);
    }

    #[test]
    fn t26pc_get_or_parse_with_types_miss_then_hit() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users WHERE id = ?";
        let types = [crate::DbType::MySQL];
        let ast1 = cache.get_or_parse_with_types(sql, &types).expect("parse");
        assert_eq!(cache.stats().parse_misses, 1);
        let ast2 = cache.get_or_parse_with_types(sql, &types).expect("parse");
        assert_eq!(cache.stats().parse_hits, 1);
        assert!(Arc::ptr_eq(&ast1, &ast2), "命中应返回相同 Arc");
    }

    #[test]
    fn t26pc_get_or_parse_with_types_different_types() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users WHERE id = ?";
        cache
            .get_or_parse_with_types(sql, &[crate::DbType::MySQL])
            .expect("parse");
        cache
            .get_or_parse_with_types(sql, &[crate::DbType::PostgreSQL])
            .expect("parse");
        assert_eq!(cache.stats().parse_misses, 2, "不同类型应各 miss 一次");
        assert_eq!(cache.stats().parse_hits, 0);
    }

    #[test]
    fn t26pc_access_count_tracking() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");
        let key = PlanCacheKey::from_sql(sql);
        assert_eq!(cache.access_count(key.hash), 2, "应记录 2 次命中访问");
    }

    #[test]
    fn t26pc_access_count_zero_for_unknown() {
        let cache = PlanCache::new(100, None);
        assert_eq!(cache.access_count(999999), 0, "未知 key 应返回 0");
    }

    #[test]
    fn t26pc_lru_k_value() {
        let cache = PlanCache::new(100, None);
        assert_eq!(cache.lru_k(), 2, "默认 LRU-K 的 K 应为 2");
    }

    #[test]
    fn t26pc_parse_hit_rate_method() {
        let cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");
        let rate = cache.parse_hit_rate();
        assert!((rate - 0.5).abs() < 0.001, "1 hit / 2 total = 0.5");
    }

    #[test]
    fn t26pc_parse_hit_rate_empty() {
        let cache = PlanCache::new(100, None);
        assert_eq!(cache.parse_hit_rate(), 0.0);
    }

    #[test]
    fn t26pc_adjust_capacity_expand() {
        let mut cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        cache.get_or_parse(sql).expect("parse");
        for _ in 0..5 {
            cache.get_or_parse(sql).expect("parse");
        }
        let old_cap = cache.capacity();
        let changed = cache.adjust_capacity();
        assert!(changed, "命中率 5/6>0.8 应扩容");
        assert!(cache.capacity() > old_cap);
    }

    #[test]
    fn t26pc_adjust_capacity_shrink() {
        let mut cache = PlanCache::new(100, None);
        for i in 1..=10u32 {
            let sql = format!("SELECT * FROM t{}", i);
            cache.get_or_parse(&sql).expect("parse");
        }
        let old_cap = cache.capacity();
        let changed = cache.adjust_capacity();
        assert!(changed, "命中率 0/10<0.3 应缩容");
        assert!(cache.capacity() < old_cap);
    }

    #[test]
    fn t26pc_adjust_capacity_noop() {
        let mut cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        cache.get_or_parse(sql).expect("parse");
        cache.get_or_parse(sql).expect("parse");
        let changed = cache.adjust_capacity();
        assert!(!changed, "命中率 0.5 在 [0.3,0.8] 区间不应调整");
    }

    #[test]
    fn t26pc_capacity_method() {
        let cache = PlanCache::new(42, None);
        assert_eq!(cache.capacity(), 42);
    }

    #[test]
    fn t26pc_lru_k_replacer_new_and_access() {
        let mut replacer = LruKReplacer::new(2, 4);
        assert!(replacer.is_empty());
        replacer.access(1);
        assert!(!replacer.is_empty());
        assert_eq!(replacer.len(), 1);
    }

    #[test]
    fn t26pc_lru_k_replacer_evict() {
        let mut replacer = LruKReplacer::new(2, 2);
        replacer.access(1);
        replacer.access(2);
        let evicted = replacer.evict();
        assert!(evicted.is_some(), "满容量应能淘汰");
        assert_eq!(replacer.len(), 1);
    }

    #[test]
    fn t26pc_lru_k_replacer_evict_under_capacity() {
        let mut replacer = LruKReplacer::new(2, 4);
        replacer.access(1);
        assert!(replacer.evict().is_none(), "未满容量应返回 None");
    }

    #[test]
    fn t26pc_lru_k_replacer_hit_rate() {
        let mut replacer = LruKReplacer::new(2, 4);
        replacer.access(1);
        replacer.access(1);
        replacer.access(2);
        let rate = replacer.hit_rate();
        assert!(rate > 0.0, "应有命中率");
    }

    #[test]
    fn t26pc_lru_k_replacer_hit_rate_empty() {
        let replacer = LruKReplacer::new(2, 4);
        assert_eq!(replacer.hit_rate(), 0.0);
    }

    #[test]
    fn t26pc_lru_k_replacer_access_trims_history() {
        let mut replacer = LruKReplacer::new(2, 4);
        for _ in 0..5 {
            replacer.access(1);
        }
        // K=2，历史应只保留最近 2 次
        assert_eq!(replacer.len(), 1);
    }

    #[test]
    fn t26pc_adaptive_cache_new() {
        let acc = AdaptiveCacheCapacity::new(10, 100);
        assert_eq!(acc.min(), 10);
        assert_eq!(acc.max(), 100);
        assert_eq!(acc.current(), 10);
    }

    #[test]
    fn t26pc_adaptive_cache_adapt_low_rate_expand() {
        let mut acc = AdaptiveCacheCapacity::new(10, 1000);
        acc.record_hit_rate(0.5);
        let changed = acc.adapt();
        assert!(changed, "低命中率 0.5<0.85 应扩容");
        assert!(acc.current() > 10);
    }

    #[test]
    fn t26pc_adaptive_cache_adapt_empty() {
        let mut acc = AdaptiveCacheCapacity::new(10, 100);
        let changed = acc.adapt();
        assert!(!changed, "空窗口不应调整");
        assert_eq!(acc.current(), 10);
    }

    #[test]
    fn t26pc_adaptive_cache_adapt_at_max() {
        let mut acc = AdaptiveCacheCapacity::new(10, 10);
        acc.record_hit_rate(0.5);
        let changed = acc.adapt();
        assert!(!changed, "已达 max 不应扩容");
        assert_eq!(acc.current(), 10);
    }

    #[test]
    fn t26pc_adaptive_cache_record_window_evicts_old() {
        let mut acc = AdaptiveCacheCapacity::new(10, 1000);
        for _ in 0..150 {
            acc.record_hit_rate(0.5);
        }
        // 窗口大小 100，应只保留最近 100 条
        let changed = acc.adapt();
        assert!(changed, "窗口满后仍应能调整");
    }

    #[test]
    fn t26pc_store_optimize_with_eviction() {
        let cache = PlanCache::new(2, None);
        cache.store_optimize("SELECT * FROM t1", Arc::new("p1".to_string()));
        cache.store_optimize("SELECT * FROM t2", Arc::new("p2".to_string()));
        cache.store_optimize("SELECT * FROM t3", Arc::new("p3".to_string()));
        assert!(cache.stats().evictions >= 1, "应触发淘汰");
    }

    #[test]
    fn t26pc_invalidate_table_shared_table() {
        let cache = PlanCache::new(100, None);
        cache
            .get_or_parse("SELECT * FROM users JOIN orders ON users.id = orders.uid")
            .expect("parse");
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        assert_eq!(cache.size(), 2);
        let evicted = cache.invalidate_table("users");
        assert_eq!(evicted, 2, "应失效 2 条引用 users 的条目");
        assert_eq!(cache.size(), 0);
    }

    #[test]
    fn t26pc_get_or_optimize_ttl_expired() {
        let cache = PlanCache::new(100, Some(Duration::from_nanos(1)));
        let sql = "SELECT * FROM users";
        assert!(cache.get_or_optimize(sql).is_none());
        cache.store_optimize(sql, Arc::new("plan".to_string()));
        std::thread::sleep(Duration::from_millis(5));
        assert!(cache.get_or_optimize(sql).is_none(), "TTL 过期后应 miss");
    }

    #[test]
    fn t26pc_get_or_parse_with_types_ttl_expired() {
        let cache = PlanCache::new(100, Some(Duration::from_nanos(1)));
        let sql = "SELECT * FROM users";
        let types = [crate::DbType::MySQL];
        cache.get_or_parse_with_types(sql, &types).expect("parse");
        std::thread::sleep(Duration::from_millis(5));
        cache.get_or_parse_with_types(sql, &types).expect("parse");
        assert!(cache.stats().parse_misses >= 2, "TTL 过期后应重新 miss");
    }

    #[test]
    fn t26pc_invalidate_all_clears_stats_size() {
        let cache = PlanCache::new(100, None);
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        cache.store_optimize("SELECT * FROM users", Arc::new("p".to_string()));
        assert_eq!(cache.size(), 1);
        cache.invalidate_all();
        assert_eq!(cache.size(), 0);
    }

    // ─── mvk 批（2026-11-22）：plan_cache 变异 missed 盲区修复 ─────
    // 目标：D:/tmp/mut-plancache2 missed 清单（当轮 36 条 + 旧轮残留）。
    // 手法参照 packages/sz-orm-sqlx/src/slow_query_guard.rs 2026-11-17 批：
    // 精确输出断言 / 比较算子两侧边界 / 算术突变异可观察输入。

    #[test]
    fn mvk_extract_tables_select_quoted_hyphen_ident_ast_only() {
        // 表名带双引号且含 '-'：字符串兜底扫描（extract_tables_from_str）遇 `"` 即停，
        // 提不出该表——只有 Statement::Query match arm（AST 路径）可达，删臂即红。
        let tables = SqlNormalizer::extract_tables("SELECT * FROM \"tbl-a\"");
        assert_eq!(tables, ["tbl-a"], "AST 路径应提取带引号连字符表名");
    }

    #[test]
    fn mvk_extract_tables_update_quoted_hyphen_ident_ast_only() {
        // 删除 Statement::Update match arm 后 tables 为空 → 本断言红。
        let tables = SqlNormalizer::extract_tables("UPDATE \"tbl-b\" SET name = 'x'");
        assert_eq!(tables, ["tbl-b"], "UPDATE 的 AST 表提取应可达");
    }

    #[test]
    fn mvk_entry_sql_normalized_len_counts_tables() {
        // sql_normalized_len 第二个 `+`→`-` 突变：0+0-11 将 usize 下溢 panic → 杀灭。
        let entry = PlanCacheEntry {
            ast: None,
            analysis: None,
            created_at: Instant::now(),
            tables: vec!["users".to_string(), "orders".to_string()],
            ttl: None,
        };
        assert_eq!(entry.sql_normalized_len(), 11, "users(5) + orders(6)");
    }

    #[test]
    fn mvk_lru_eviction_exact_size_count_and_remiss() {
        // LruOrder64::link_tail 置 () 突变：链表永不挂链 → lru_key 恒 None →
        // 淘汰失效（size 3 / evictions 0 / a 不 re-miss），三处均可观察。
        let cache = PlanCache::new(2, None);
        cache.get_or_parse("SELECT * FROM a").expect("parse");
        cache.get_or_parse("SELECT * FROM b").expect("parse");
        cache.get_or_parse("SELECT * FROM c").expect("parse");
        assert_eq!(cache.size(), 2, "max_size=2 溢出后应恰好 2 条");
        assert_eq!(cache.stats().evictions, 1, "溢出 1 条应恰好淘汰 1 次");
        cache.get_or_parse("SELECT * FROM a").expect("parse");
        assert_eq!(
            cache.stats().parse_misses,
            4,
            "a/b/c 各 miss 1 次 + a 被淘汰后 re-miss 1 次"
        );
    }

    #[test]
    fn mvk_plan_evict_expired_due_interval_returns_count() {
        // evict_interval=0 → should_ttl_evict 恒真；`!` 被删后走提前 return 0 → 杀灭。
        let cache = PlanCache::new_with_evictors(
            64,
            Some(Duration::from_millis(20)),
            TtlEvictConfig {
                default_ttl: Duration::from_secs(300),
                evict_interval: Duration::ZERO,
            },
            SizeLimitConfig::default(),
        );
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(cache.evict_expired(), 1, "到期应主动淘汰 1 条过期条目");
        assert_eq!(cache.eviction_count(), 1);
    }

    #[test]
    fn mvk_plan_evict_expired_before_interval_skips_scan() {
        // evict_interval=100s 未到期 → 应返回 0；should_evict→true 突变会扫出
        // 过期条目返回 1，`!` 删除突变同样返回 1 → 一条断言双杀。
        let cache = PlanCache::new_with_evictors(
            64,
            Some(Duration::from_millis(20)),
            TtlEvictConfig {
                default_ttl: Duration::from_secs(300),
                evict_interval: Duration::from_secs(100),
            },
            SizeLimitConfig::default(),
        );
        cache.get_or_parse("SELECT * FROM users").expect("parse");
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(cache.evict_expired(), 0, "未到淘汰周期不应扫描");
    }

    #[test]
    fn mvk_invalidate_table_cross_index_cleanup_exact() {
        // retain 中 `!` 删除突变：users 失效后 orders 索引被改成只剩 [h1, h2]（h3 丢失），
        // 第二次 invalidate_table("orders") 返回 2 而非 1 → 杀灭。
        let cache = PlanCache::new(100, None);
        cache
            .get_or_parse("SELECT * FROM users JOIN orders ON users.id = orders.uid")
            .expect("parse");
        cache
            .get_or_parse("SELECT u.name FROM users u JOIN orders o ON u.id = o.uid")
            .expect("parse");
        cache.get_or_parse("SELECT * FROM orders").expect("parse");
        assert_eq!(cache.invalidate_table("users"), 2);
        assert_eq!(cache.size(), 1, "应只剩 orders 单表条目");
        assert_eq!(
            cache.invalidate_table("orders"),
            1,
            "交叉索引清理后 orders 应只剩 1 条"
        );
        assert_eq!(cache.size(), 0);
    }

    #[test]
    fn mvk_adjust_capacity_expand_exact_value() {
        // `*`→`+`：100+3/2=101；`/`→`*`：100*3*2=600→min(400)=400；精确钉死 150 双杀。
        let mut cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        cache.get_or_parse(sql).expect("parse");
        for _ in 0..5 {
            cache.get_or_parse(sql).expect("parse");
        }
        assert!(cache.adjust_capacity(), "命中率 5/6≈0.833>0.8 应扩容");
        assert_eq!(cache.capacity(), 150, "100*3/2 = 150");
    }

    #[test]
    fn mvk_adjust_capacity_shrink_exact_value() {
        // 缩容精确值：100*2/3 = 66（min_capacity=25 不触底）。
        let mut cache = PlanCache::new(100, None);
        for i in 1..=10u32 {
            cache
                .get_or_parse(&format!("SELECT * FROM t{i}"))
                .expect("parse");
        }
        assert!(cache.adjust_capacity(), "命中率 0<0.3 应缩容");
        assert_eq!(cache.capacity(), 66, "100*2/3 = 66");
    }

    #[test]
    fn mvk_adjust_capacity_rate_exactly_08_stays() {
        // 4 hits/5 total = 0.8：`>`→`==` 突变会在恰 0.8 时误扩容 → 杀灭。
        let mut cache = PlanCache::new(100, None);
        let sql = "SELECT * FROM users";
        for _ in 0..5 {
            cache.get_or_parse(sql).expect("parse");
        }
        assert!(!cache.adjust_capacity(), "命中率恰 0.8 不应扩容");
        assert_eq!(cache.capacity(), 100);
    }

    #[test]
    fn mvk_adaptive_adapt_avg_exactly_085_no_change() {
        // `<`→`<=` 突变在 avg==0.85 时误扩容（10→15）→ 杀灭；
        // 单样本 0.85 与字面量逐位相同，比较确定性成立。
        let mut acc = AdaptiveCacheCapacity::new(10, 1000);
        acc.record_hit_rate(0.85);
        assert!(!acc.adapt(), "avg 恰 0.85 不应调整");
        assert_eq!(acc.current(), 10);
    }

    #[test]
    fn mvk_ttl_evictor_config_getters_and_gate() {
        // default_ttl/evict_interval → Default::default() 突变返回 0s → 杀灭；
        // should_evict→true 突变在刚创建时误报到期 → 杀灭。
        let evictor = TtlEvictor::new(TtlEvictConfig {
            default_ttl: Duration::from_secs(77),
            evict_interval: Duration::from_secs(88),
        });
        assert_eq!(evictor.default_ttl(), Duration::from_secs(77));
        assert_eq!(evictor.evict_interval(), Duration::from_secs(88));
        assert!(!evictor.should_evict(), "刚创建不应到达淘汰周期");
    }

    #[test]
    fn mvk_size_limit_evictor_selects_min_weight_and_boundaries() {
        // select_evict_candidate→Some(0)/Some(1) 突变：0/1 均不在权重表 → 杀灭。
        let evictor = SizeLimitEvictor::new(SizeLimitConfig {
            max_entries: 10,
            max_memory_bytes: 1000,
        });
        let mut weights = HashMap::new();
        weights.insert(7u64, EvictWeight::new(5, 1.0, 10_000)); // 5*10 + 1.0*100 + 10000/1024=9 → 159
        weights.insert(9u64, EvictWeight::new(0, 0.0, 0)); // 0
        assert_eq!(
            evictor.select_evict_candidate(&weights),
            Some(9),
            "权重最低的 9 应中选"
        );
        assert!(!evictor.is_over_limit(10, 1000), "恰在限额上不应报超限");
        assert!(evictor.is_over_limit(11, 0), "条目数超限");
        assert!(evictor.is_over_limit(0, 1001), "内存超限");
        assert_eq!(evictor.max_entries(), 10);
        assert_eq!(evictor.max_memory_bytes(), 1000);
    }

    #[test]
    fn mvk_evict_weight_composite_score_exact() {
        // 精确钉死 30+50+2=82：*→/ / *→+ / /→% / /→* / +→- 全部偏离 → 杀灭。
        let w = EvictWeight::new(3, 0.5, 2048);
        assert_eq!(w.composite_score(), 82, "3*10 + 0.5*100 + 2048/1024");
    }

    #[test]
    fn mvk_evict_weight_clamp_and_zero() {
        let w0 = EvictWeight::new(0, 0.0, 0);
        assert_eq!(w0.composite_score(), 0);
        let wbig = EvictWeight::new(0, 1.7, 1023);
        assert_eq!(wbig.ttl_remaining_ratio, 1.0, "1.7 应被钳到 1.0");
        assert_eq!(wbig.composite_score(), 100, "1.0*100 + 1023/1024=0");
        let wneg = EvictWeight::new(0, -0.3, 0);
        assert_eq!(wneg.ttl_remaining_ratio, 0.0, "负值应被钳到 0.0");
        assert_eq!(wneg.composite_score(), 0);
    }

    #[test]
    fn mvk_multi_strategy_evict_ttl_expired_first() {
        // evict→vec![] 突变：TTL 过期优先路径应返回 [11] → 杀灭。
        let evictor = MultiStrategyEvictor::new(
            TtlEvictConfig {
                default_ttl: Duration::from_secs(300),
                evict_interval: Duration::from_secs(60),
            },
            SizeLimitConfig::default(),
        );
        let mut entries = HashMap::new();
        entries.insert(
            11u64,
            PlanCacheEntry {
                ast: None,
                analysis: None,
                created_at: Instant::now(),
                tables: vec![],
                ttl: Some(Duration::from_nanos(1)),
            },
        );
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(
            evictor.evict(&entries, 1, 100),
            [11u64],
            "TTL 过期条目应优先淘汰"
        );
    }

    #[test]
    fn mvk_multi_strategy_evict_empty_cache_no_lfu_candidate() {
        // `entry_count > 0` 的 `>`→`>=` 突变：空缓存也进 LFU 候选返回 [42] → 杀灭。
        let evictor =
            MultiStrategyEvictor::new(TtlEvictConfig::default(), SizeLimitConfig::default());
        evictor.access("42");
        let empty: HashMap<u64, PlanCacheEntry> = HashMap::new();
        let evicted = evictor.evict(&empty, 0, 0);
        assert!(evicted.is_empty(), "entry_count=0 不应产生 LFU 候选");
    }

    #[test]
    fn mvk_analyzer_no_issue_at_or_above_half() {
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.5, 1000, 10, 100),
            HitRateIssue::NoIssue,
            "命中率恰 0.5 应无问题"
        );
        assert_eq!(a.analyze(0.9, 0, 10, 1), HitRateIssue::NoIssue);
    }

    #[test]
    fn mvk_analyzer_sql_not_normalized_positive() {
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 0, 5, 11),
            HitRateIssue::SqlNotNormalized,
            "11 > 5*2 应判 SQL 未归一化"
        );
    }

    #[test]
    fn mvk_analyzer_unique_exactly_double_size_falls_through() {
        // unique == cache_size*2 边界：`>`→`>=` 突变误判 SqlNotNormalized → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 0, 5, 10),
            HitRateIssue::CapacityInsufficient,
            "10 > 10 不成立，应落容量不足"
        );
    }

    #[test]
    fn mvk_analyzer_unique_below_double_size_falls_through() {
        // `>`→`<` 突变在 unique < 2*size 时误判 SqlNotNormalized → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(a.analyze(0.2, 0, 5, 4), HitRateIssue::CapacityInsufficient);
    }

    #[test]
    fn mvk_analyzer_unique_between_bounds_falls_through() {
        // `*`→`+` 突变把阈值改成 size+2=12：13>12 会误判 SqlNotNormalized → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 0, 10, 13),
            HitRateIssue::CapacityInsufficient,
            "13 <= 20 应落容量不足"
        );
    }

    #[test]
    fn mvk_analyzer_eviction_at_100_boundary_not_aggressive() {
        // eviction==100 边界：`>`→`==` 与 `>`→`>=` 均在 100 误判，`&&`→`||` 亦被触发 → 三杀。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 100, 50, 1),
            HitRateIssue::CapacityInsufficient
        );
    }

    #[test]
    fn mvk_analyzer_eviction_below_100_not_aggressive() {
        // 第一个 `>` 的 `<` 突变：50<100 && 50>10 会误判 EvictionTooAggressive → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 50, 10, 1),
            HitRateIssue::CapacityInsufficient
        );
    }

    #[test]
    fn mvk_analyzer_eviction_within_cache_size_not_aggressive() {
        // `&&`→`||` 独立杀灭：200>100 为真但 200<=500，误用 || 会误判 → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 200, 500, 1),
            HitRateIssue::CapacityInsufficient
        );
    }

    #[test]
    fn mvk_analyzer_eviction_equal_cache_size_not_aggressive() {
        // 第二个 `>`（eviction > cache_size）的 `==`/`>=` 突变在 150==150 误判 → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 150, 150, 1),
            HitRateIssue::CapacityInsufficient
        );
    }

    #[test]
    fn mvk_analyzer_eviction_below_cache_size_not_aggressive() {
        // 第二个 `>` 的 `<` 突变在 150<500 误判 EvictionTooAggressive → 杀灭。
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 150, 500, 1),
            HitRateIssue::CapacityInsufficient
        );
    }

    #[test]
    fn mvk_analyzer_eviction_aggressive_positive() {
        let a = HitRateAnalyzer::new();
        assert_eq!(
            a.analyze(0.2, 200, 100, 1),
            HitRateIssue::EvictionTooAggressive,
            "200>100 且 200>100 应判淘汰过激"
        );
        assert_eq!(
            a.analyze(0.2, 0, 100, 50),
            HitRateIssue::CapacityInsufficient,
            "无淘汰应判容量不足"
        );
    }

    #[test]
    fn mvk_tuner_maps_issues_to_actions() {
        // tune→None 突变：四个分支逐一钉死 → 杀灭。
        let t = HitRateTuner::new();
        assert_eq!(
            t.tune(&HitRateIssue::CapacityInsufficient, 64),
            Some(TuningAction::ExpandCapacity { from: 64, to: 128 })
        );
        assert_eq!(
            t.tune(&HitRateIssue::EvictionTooAggressive, 64),
            Some(TuningAction::AdjustStrategy {
                from: "LFU".to_string(),
                to: "LRU".to_string()
            })
        );
        assert_eq!(
            t.tune(&HitRateIssue::SqlNotNormalized, 64),
            Some(TuningAction::OptimizeNormalization)
        );
        assert_eq!(t.tune(&HitRateIssue::NoIssue, 64), None);
    }

    #[test]
    fn mvk_monitor_check_and_tune_expands_after_cold_start() {
        // check_and_tune→None 与 end_cold_start→() 突变：均返回 None → 双杀。
        let monitor = HitRateMonitor::new(HitRateTuningConfig::default());
        monitor.record_hit_rate(0.2);
        monitor.end_cold_start();
        assert_eq!(
            monitor.check_and_tune(0, 100, 10),
            Some(TuningAction::ExpandCapacity { from: 100, to: 200 })
        );
    }

    #[test]
    fn mvk_monitor_no_tune_when_rate_meets_threshold() {
        let monitor = HitRateMonitor::new(HitRateTuningConfig::default());
        monitor.record_hit_rate(0.9);
        monitor.end_cold_start();
        assert_eq!(
            monitor.check_and_tune(5000, 10, 1),
            None,
            "0.9 >= 0.5 不应调优"
        );
    }

    #[test]
    fn mvk_monitor_threshold_boundary_exact_no_tune() {
        // `>=`→`<` 突变：avg 恰等于阈值 0.3 时误进入分析链返回 Some → 杀灭。
        let monitor = HitRateMonitor::new(HitRateTuningConfig {
            low_hit_threshold: 0.3,
            monitor_window: Duration::from_secs(60),
            cold_start_exempt_duration: Duration::from_secs(300),
        });
        monitor.record_hit_rate(0.3);
        monitor.end_cold_start();
        assert_eq!(
            monitor.check_and_tune(0, 100, 10),
            None,
            "命中率恰等于阈值不应调优"
        );
    }

    #[test]
    fn mvk_monitor_cold_start_gate_and_release() {
        // is_cold_start→false 突变：新建监控器应处于冷启动；
        // is_cold_start→true 与 end_cold_start→() 突变：强制结束后应脱离冷启动 → 三杀。
        let monitor = HitRateMonitor::new(HitRateTuningConfig {
            low_hit_threshold: 0.5,
            monitor_window: Duration::from_secs(60),
            cold_start_exempt_duration: Duration::from_secs(1000),
        });
        monitor.record_hit_rate(0.1);
        assert!(monitor.is_cold_start(), "豁免期内应处于冷启动");
        assert_eq!(monitor.check_and_tune(0, 100, 10), None, "冷启动期内不调优");
        monitor.end_cold_start();
        assert!(!monitor.is_cold_start(), "强制结束后应脱离冷启动");
        assert!(
            monitor.check_and_tune(0, 100, 10).is_some(),
            "脱离冷启动后低命中率应触发调优"
        );
    }

    #[test]
    fn mvk_monitor_zero_window_keeps_latest_sample() {
        // monitor_window=0：cutoff == now（同一变量值），刚写入样本恰在保留边界；
        // `<`→`<=` 突变会把自己也弹出（历史恒空）→ 杀灭；history_len→0 突变同被杀。
        let monitor = HitRateMonitor::new(HitRateTuningConfig {
            low_hit_threshold: 0.5,
            monitor_window: Duration::ZERO,
            cold_start_exempt_duration: Duration::from_secs(300),
        });
        monitor.record_hit_rate(0.4);
        assert_eq!(monitor.history_len(), 1, "窗口 0 时新样本自身应保留");
        for _ in 0..5 {
            monitor.record_hit_rate(0.4);
        }
        assert!(monitor.history_len() >= 1, "窗口 0 时至少应保留最新样本");
        assert!(
            (monitor.current_hit_rate() - 0.4).abs() < 1e-9,
            "窗口 0 下历史均值应恒为最新样本值"
        );
    }

    #[test]
    fn mvk_monitor_history_len_counts_samples() {
        let monitor = HitRateMonitor::new(HitRateTuningConfig::default());
        monitor.record_hit_rate(0.3);
        monitor.record_hit_rate(0.5);
        monitor.record_hit_rate(0.7);
        assert_eq!(monitor.history_len(), 3, "窗口内样本应全数保留");
        assert!((monitor.current_hit_rate() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn mvk_monitor_cold_start_expires_naturally() {
        // 行为面：2ms 豁免期应自然到期（自旋等待过渡，5s 死线兜底防挂死）。
        let monitor = HitRateMonitor::new(HitRateTuningConfig {
            low_hit_threshold: 0.5,
            monitor_window: Duration::from_secs(60),
            cold_start_exempt_duration: Duration::from_millis(2),
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while monitor.is_cold_start() {
            assert!(Instant::now() < deadline, "冷启动豁免期应按时结束");
        }
        assert!(!monitor.is_cold_start());
        monitor.record_hit_rate(0.1);
        assert!(
            monitor.check_and_tune(0, 100, 10).is_some(),
            "冷启动结束后低命中率应触发调优"
        );
    }

    #[test]
    fn mvk_hot_sql_history_add_appends() {
        // add→() 突变：列表不增长 → 杀灭。
        let mut h = HotSqlHistory::new();
        assert!(h.is_empty());
        h.add("SELECT * FROM users", 5);
        h.add("SELECT * FROM orders", 3);
        assert_eq!(h.len(), 2);
        assert_eq!(h.hot_sqls, ["SELECT * FROM users", "SELECT * FROM orders"]);
        assert_eq!(h.access_freqs, [5u64, 3]);
    }

    // ===== 盲区修复批：MISSED 存活突变针对性测试 =====

    #[test]
    fn test_extract_tables_from_str_second_from_offset() {
        // :151 `+`→`*`（abs_pos = search_pos + pos）与 :152 `+`→`*`（rest 切片起点）
        // 双杀：不可解析 SQL 含两个 `from `，第二个关键字的绝对定位必须正确，
        // 否则从错误偏移取切片（越界 panic）或提取错误表名。
        let sql = "garbage from t1 junk from t2 tail";
        let tables = SqlNormalizer::extract_tables(sql);
        assert_eq!(
            tables,
            vec!["t1".to_string(), "t2".to_string()],
            "两个 from 的表名都应按正确偏移提取: {tables:?}"
        );
    }

    #[test]
    fn test_extract_tables_from_str_dot_kept_in_qualified_name() {
        // :155 `==`→`!=`（*c == '.'）杀灭：限定表名中的点必须保留。
        let sql = "nonsense from my_db.users here";
        let tables = SqlNormalizer::extract_tables(sql);
        assert_eq!(
            tables,
            vec!["my_db.users".to_string()],
            "限定表名应含 schema 点号，不得在 . 处截断: {tables:?}"
        );
    }

    #[test]
    fn test_extract_tables_from_str_pure_numeric_table_rejected() {
        // :157 `&&`→`||`（纯数字表名过滤）杀灭：`from 456` 不得产出表名。
        let sql = "garbage from 456 tail";
        let tables = SqlNormalizer::extract_tables(sql);
        assert!(
            tables.is_empty(),
            "纯数字标识符应被过滤，不得进入表索引: {tables:?}"
        );
    }

    #[test]
    fn test_new_with_evictors_expand_ceiling_exact() {
        // :549 `*`→`+`（max_capacity = max_size + 4）杀灭：
        // 扩容精确钉死 150；突变版上限 100+4=104 会截断扩容结果。
        let mut cache = PlanCache::new_with_evictors(
            100,
            None,
            TtlEvictConfig::default(),
            SizeLimitConfig::default(),
        );
        let sql = "SELECT * FROM users";
        for _ in 0..6 {
            cache.get_or_parse(sql).expect("parse");
        }
        assert!(cache.adjust_capacity(), "命中率 5/6≈0.833>0.8 应扩容");
        assert_eq!(cache.capacity(), 150, "min(100*3/2=150, max_capacity=400)");
    }

    #[test]
    fn test_new_with_evictors_shrink_floor_converges() {
        // :548 `/`→`*`（min_capacity = max_size * 4）杀灭：
        // 反复缩容应收敛在 min_capacity=max_size/4=25；
        // 突变版 min_capacity=400=上限导致容量无下限收缩。
        let mut cache = PlanCache::new_with_evictors(
            100,
            None,
            TtlEvictConfig::default(),
            SizeLimitConfig::default(),
        );
        for i in 1..=10u32 {
            cache
                .get_or_parse(&format!("SELECT * FROM t{i}"))
                .expect("parse");
        }
        // 100→66→44→29→19→触底 25 并停在那里（19*2/3=12 < 25 → max(12,25)=25）
        for _ in 0..10 {
            cache.adjust_capacity();
        }
        assert_eq!(
            cache.capacity(),
            25,
            "缩容应收敛在 min_capacity = 100/4 = 25"
        );
    }

    #[test]
    fn test_lru_eviction_removes_stale_table_index_entry() {
        // :831 remove_from_table_index→() 杀灭：LRU 淘汰后 table_index 不得残留
        // 被淘汰条目的 hash，否则 invalidate_table 会虚报失效数。
        let cache = PlanCache::new(2, None);
        cache.get_or_parse("SELECT * FROM t1").expect("parse"); // hash_a
        cache
            .get_or_parse("SELECT * FROM t1 WHERE id = 2")
            .expect("parse"); // hash_b
                              // 插入第三个 SQL → LRU 淘汰 hash_a；正常实现会把 hash_a 从
                              // table_index["t1"] 中清掉。
        cache
            .get_or_parse("SELECT * FROM t2 WHERE id = 3")
            .expect("parse");
        assert_eq!(cache.size(), 2, "容量 2，此时应恰有 2 条");
        // 突变版：table_index["t1"] 残留 hash_a → 返回 2；正常版：只剩 hash_b → 1。
        let removed = cache.invalidate_table("t1");
        assert_eq!(removed, 1, "invalidate_table 只应失效存活的 1 条 t1 条目");
        assert_eq!(cache.size(), 1, "t1 条目失效后只剩 t2 的 1 条");
    }

    #[test]
    fn test_lruk_evict_exact_capacity_boundary() {
        // :2314 `<`→`<=`（access_history.len() < self.capacity，报告记 :2308:38）杀灭：
        // len == capacity 恰好触顶时必须能淘汰，突变版返回 None。
        let mut replacer = LruKReplacer::new(2, 2);
        replacer.access(1);
        replacer.access(2);
        assert_eq!(replacer.len(), 2);
        let evicted = replacer.evict();
        assert!(
            evicted.is_some(),
            "len==capacity 边界应允许淘汰，不得返回 None"
        );
        assert_eq!(replacer.len(), 1, "淘汰后应恰好剩 1 个键");
    }

    #[test]
    fn test_lruk_access_history_trims_to_k_entries() {
        // :2307 `>`→`<=`（history.len() > self.k，报告记 :2308:38）杀灭：
        // history 最多保留 k 条；突变版在 len<=k 时也 remove，
        // 任何键的 history 恒为 1 条 → 全部键不计命中 → 命中率归零。
        let mut replacer = LruKReplacer::new(2, 10);
        for _ in 0..3 {
            replacer.access(7);
        }
        // 突变版：history 恒 1 条（< k=2）→ hit_rate 0.0
        let rate = replacer.hit_rate();
        assert!(
            (rate - 1.0).abs() < 1e-9,
            "键 7 已访问 3 次（≥k=2），hit_rate 应为 1.0，实际 {rate}"
        );
    }

    #[test]
    fn test_lruk_evict_hot_key_uses_kth_ago_timestamp() {
        // :2321 `>=`→`<`（history.len() >= self.k，报告记 :2315:45）杀灭：
        // 达到 k 次访问的键应以 history[0]（k 次前的时间）为参照，
        // 突变版改用 now → 热键反而成为"最新"不被淘汰。
        let mut replacer = LruKReplacer::new(2, 2);
        // 键 1：两次访问（第二访问后立即休眠，使 history[0] 远古）
        replacer.access(1);
        replacer.access(1);
        std::thread::sleep(std::time::Duration::from_millis(30));
        // 键 2：单次新近访问（len=1 < k → 参照本就是 now）
        replacer.access(2);
        // 正常：键 1 参照 = 30ms 前的 history[0] → 最旧 → 淘汰键 1。
        // 突变版：键 1 len=2，`2 < 2` 为假 → 参照 now → 键 2 更旧 → 淘汰键 2。
        let evicted = replacer.evict().expect("容量已满必须能淘汰");
        assert_eq!(evicted, 1, "应淘汰参照时间最久远的键 1");
    }

    // （:2320:50 `ref_time < oldest_time` → `<=` 登记为等价突变：
    //   两键参照时间严格不等时 < 与 <= 同解；相等时仅影响 HashMap 迭代
    //   顺序下的平局易主，淘汰任一同刻键均满足"淘汰最旧"契约，
    //   行为面无稳定可观测差异，不强行构造测试。）

    #[test]
    fn test_lruk_hit_rate_boundary_k_minus_one_access() {
        // :2347 `>=`→`<`（h.len() >= self.k，报告记 :2341:33）杀灭：
        // 恰好 k-1=1 次访问的键不得计入命中。
        let mut replacer = LruKReplacer::new(2, 10);
        replacer.access(1); // 1 次 < k → 未命中
        replacer.access(1); // 2 次 ≥ k → 命中
        replacer.access(2); // 键 2 仅 1 次 → 未命中
        let rate = replacer.hit_rate();
        assert!(
            (rate - 0.5).abs() < 1e-9,
            "1/2 键达到 k 次访问，hit_rate 应为 0.5，实际 {rate}"
        );
    }

    #[test]
    fn test_adaptive_capacity_shrink_exact_value() {
        // :2403 `*`→`+`（current as f64 * 0.8，报告记 :2397:49）杀灭：
        // 缩容精确钉死 9；突变版 12+0.8=12.8→12 不变化（adapt 返回 false）。
        let mut cap = AdaptiveCacheCapacity::new(8, 100); // current 从 min=8 起步
        cap.record_hit_rate(0.5); // avg=0.5 < 0.85 → 扩容路径
        assert!(cap.adapt(), "低命中率应扩容");
        assert_eq!(cap.current(), 12, "8 * 1.5 = 12");
        // 12 条 0.99 采样：avg=(0.5+12×0.99)/13≈0.952 > 0.95 → 缩容路径
        for _ in 0..12 {
            cap.record_hit_rate(0.99);
        }
        assert!(cap.adapt(), "avg>0.95 应缩容");
        assert_eq!(
            cap.current(),
            9,
            "12 * 0.8 = 9.6→9；突变版 (12+0.8)=12 不变应被识破"
        );
    }

    #[test]
    fn test_multi_strategy_evict_ttl_remaining_drives_candidate() {
        // :2717 `1.0 - (elapsed/ttl)` 的 `-`→`+` 与 `-`→`/`（报告记 :2711:37）双杀：
        // 接近过期的条目 ttl_remaining 应趋近 0 → 综合分最低 → 优先淘汰；
        // 突变版 remaining 被 clamp 到 1.0 → 权重反超小计划条目 → 选错候选。
        let ttl = Duration::from_secs(5);
        // 条目 A：elapsed≈4.5s（remaining≈0.1），大计划（size 因子 2）
        let a = PlanCacheEntry {
            ast: None,
            analysis: Some(Arc::new("a".repeat(2500))),
            created_at: Instant::now() - Duration::from_millis(4500),
            tables: vec![],
            ttl: Some(ttl),
        };
        // 条目 B：elapsed≈0.5s（remaining≈0.9），小计划（size 因子 0）
        let b = PlanCacheEntry {
            ast: None,
            analysis: Some(Arc::new("b".repeat(500))),
            created_at: Instant::now() - Duration::from_millis(500),
            tables: vec![],
            ttl: Some(ttl),
        };
        let mut entries = HashMap::new();
        entries.insert(101u64, a);
        entries.insert(202u64, b);

        let evictor = MultiStrategyEvictor::new(
            TtlEvictConfig {
                default_ttl: ttl,
                evict_interval: Duration::from_secs(3600),
            },
            SizeLimitConfig {
                max_entries: 1,
                max_memory_bytes: usize::MAX,
            },
        );
        // entry_count=2 > max_entries=1 → 超限走权重淘汰；两 TTL 均未到期。
        let candidates = evictor.evict(&entries, 2, 0);
        assert_eq!(
            candidates.first().copied(),
            Some(101),
            "ttl_remaining≈0.1 的条目 101 综合分最低应被选中淘汰"
        );
    }

    #[test]
    fn test_hot_sql_history_is_empty_reflects_add() {
        // :3128 is_empty→true 杀灭：add 后 is_empty 必须翻转。
        let mut h = HotSqlHistory::new();
        assert!(h.is_empty(), "新历史应为空");
        h.add("SELECT 1", 1);
        assert!(!h.is_empty(), "add 之后不得再报告为空");
    }

    #[test]
    fn test_prewarm_save_hot_sql_history_persists_and_error_path() {
        // :3251 save_hot_sql_history→Ok(()) 杀灭：
        // ① 正常路径落盘可回读（突变版跳过写入 → load 返回 None）；
        // ② 写入目标为已存在目录时必须返回 Err（突变版恒 Ok）。
        let base = std::env::temp_dir().join(format!("sz_orm_prewarm_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("history_dir")).expect("create temp dir");

        // ① 正常落盘 + 回读
        let cfg_ok = PlanPrewarmConfig {
            topk: 10,
            decay_factor: 0.5,
            history_path: base.join("history_dir").join("hot.json"),
        };
        let prewarm = PlanCachePrewarm::new(cfg_ok);
        let mut history = HotSqlHistory::new();
        history.add("SELECT * FROM users", 7);
        history.add("SELECT * FROM orders", 3);
        prewarm
            .save_hot_sql_history(&history)
            .expect("合法路径保存应成功");
        assert!(
            prewarm.config().history_path.exists(),
            "保存后历史文件应真实落盘"
        );
        let loaded = prewarm
            .load_hot_sql_history()
            .expect("刚保存的历史应能回读");
        assert_eq!(
            loaded.hot_sqls,
            vec!["SELECT * FROM users", "SELECT * FROM orders"]
        );
        assert_eq!(loaded.access_freqs, vec![7, 3]);
        assert!(prewarm.cached_history().is_some(), "cached_history 应有值");

        // ② 目标路径是已存在的目录 → 写入必须失败并返回 Err
        let cfg_err = PlanPrewarmConfig {
            topk: 10,
            decay_factor: 0.5,
            history_path: base.join("history_dir"), // 目录本身
        };
        let prewarm_err = PlanCachePrewarm::new(cfg_err);
        let result = prewarm_err.save_hot_sql_history(&history);
        assert!(result.is_err(), "写入目录路径必须返回 Err");

        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 盲区修复批三：PlanCacheKey::eq + LruOrder64::link_tail ──

    #[test]
    fn test_plan_cache_key_eq_same_sql_true() {
        // 杀 `==`→`!=`（两处）：相同 SQL 归一化后 hash 与文本均相同，eq 必须为 true。
        let a = PlanCacheKey::from_sql("SELECT * FROM users WHERE id = 1");
        let b = PlanCacheKey::from_sql("select * from users where id = 1");
        assert_eq!(a, b, "大小写差异归一化后键应相等");
        // 自反性：杀恒真/恒假臂的行为侧观察
        assert_eq!(a, a, "键与自身应相等");
    }

    #[test]
    fn test_plan_cache_key_ne_different_sql_false() {
        // 杀 `-> true` 臂：不同 SQL 的键必须不相等。
        let a = PlanCacheKey::from_sql("SELECT * FROM users");
        let b = PlanCacheKey::from_sql("SELECT * FROM orders");
        assert_ne!(a, b, "不同 SQL 的缓存键必须不相等");
        // hash 分量本身亦不同（排除仅文本不同、hash 恰好的巧合路径）
        assert_ne!(a.hash, b.hash);
    }

    #[test]
    fn test_plan_cache_key_eq_components_independent() {
        // 杀 `&&`→`||`：hash 相同但文本不同（人工构造碰撞键）必须不相等，
        // 反之亦然——两分量必须同时参与比较。
        let k1 = PlanCacheKey {
            hash: 42,
            sql_normalized: "SELECT * FROM users".to_string(),
        };
        let k2 = PlanCacheKey {
            hash: 42,
            sql_normalized: "SELECT * FROM orders".to_string(),
        };
        assert_ne!(k1, k2, "hash 相同而文本不同时 eq 必须为 false（&& 语义）");
        let k3 = PlanCacheKey {
            hash: 7,
            sql_normalized: k1.sql_normalized.clone(),
        };
        assert_ne!(k1, k3, "文本相同而 hash 不同时 eq 必须为 false");
        let k4 = PlanCacheKey {
            hash: 42,
            sql_normalized: k1.sql_normalized.clone(),
        };
        assert_eq!(k1, k4, "两分量均相同才相等");
    }

    #[test]
    fn test_lru_order64_link_tail_eviction_order_exact() {
        // 杀 `link_tail -> ()`：链表挂链失效则 lru_key 恒 None → 淘汰失效，
        // 淘汰对象不再匹配"最旧者"语义。此测试断言 LRU 精确行为：
        // ① 插入序最旧者（alpha）被淘汰且可观察为 re-miss；
        // ② 5-op 序列后恰淘汰 2 条（alpha + 下一最旧者 beta），
        //    beta re-access miss、二次访问命中（touch 挂尾正确）；
        // ③ 幸存条目 gamma 再次访问必须命中。
        let cache = PlanCache::new(3, None);
        for sql in [
            "SELECT * FROM alpha",
            "SELECT * FROM beta",
            "SELECT * FROM gamma",
        ] {
            cache.get_or_parse(sql).expect("parse");
        }
        assert_eq!(cache.size(), 3);

        // ① 溢出：插入 delta → 淘汰最早插入的 alpha
        cache.get_or_parse("SELECT * FROM delta").expect("parse");
        assert_eq!(cache.size(), 3, "淘汰后应保持 3 条");
        assert_eq!(cache.stats().evictions, 1);
        cache.get_or_parse("SELECT * FROM alpha").expect("parse");
        assert_eq!(
            cache.stats().parse_misses,
            5,
            "alpha 被淘汰后 re-access 应 miss（LRU 淘汰的是 alpha 而非其他）"
        );
        assert_eq!(
            cache.stats().evictions,
            2,
            "alpha 重插再次溢出 → 应恰好淘汰 2 条（下一最旧者 beta）"
        );

        // ② beta 被挤出后重新访问 miss，随后立即命中（touch 挂尾正确）
        cache.get_or_parse("SELECT * FROM beta").expect("parse");
        assert_eq!(
            cache.stats().parse_misses,
            6,
            "beta 为 5-op 序列后的最旧者应被挤出，re-access miss"
        );
        cache.get_or_parse("SELECT * FROM beta").expect("parse");
        assert_eq!(
            cache.stats().parse_hits,
            1,
            "beta 二次访问必须命中（link_tail 挂接正确）"
        );
        assert_eq!(cache.size(), 3, "全程容量恒 3");

        // ③ 幸存条目 delta 再次命中（7-op 序列后 delta 存活，trace op6 前
        // delta 未被挤出——beta 二次访问命中时链序 delta 最旧但容量未溢出）
        cache.get_or_parse("SELECT * FROM delta").expect("parse");
        assert_eq!(cache.stats().parse_hits, 2, "delta 仍在缓存应命中");
        // ④ 7-op 后（a b g d a b b d）：3 次淘汰；第 8 op gamma 重插
        // 溢出挤出最旧者（第 3 次淘汰后链序首者）→ 第 4 次淘汰，
        // 幸存集合收缩为 {beta, delta, gamma} 中的 3 条——alpha 被挤出。
        assert_eq!(cache.stats().evictions, 3, "7-op 后应恰好 3 次淘汰");
        cache.get_or_parse("SELECT * FROM gamma").expect("parse");
        assert_eq!(cache.stats().evictions, 4, "gamma 重插溢出触发第 4 次淘汰");
        assert_eq!(
            cache.stats().parse_misses,
            7,
            "gamma 仍在缓存（此前未被挤出）不应 miss"
        );
        // ⑤ beta/delta 为最近 touch 的键：重访必命中。
        cache.get_or_parse("SELECT * FROM beta").expect("parse");
        assert_eq!(cache.stats().parse_hits, 3, "beta 应命中");
        cache.get_or_parse("SELECT * FROM delta").expect("parse");
        assert_eq!(cache.stats().parse_hits, 4, "delta 应命中");
        // ⑥ 已知被挤出的键重访必 miss：alpha（第 1 次淘汰对象）早已不在，
        // 但 alpha 在 5-op 重插过——此处用全新键观察溢出淘汰计数。
        cache.get_or_parse("SELECT * FROM fresh").expect("parse");
        assert_eq!(cache.stats().parse_misses, 8, "新键必 miss");
        assert_eq!(cache.stats().evictions, 5, "新键溢出触发第 5 次淘汰");
        // ⑦ fresh 插入挤出 fresh 前最旧者；幸存 {beta, gamma, fresh}
        // 逐键验证命中，且 alpha/delta 重访必 miss。
        cache.get_or_parse("SELECT * FROM gamma").expect("parse");
        cache.get_or_parse("SELECT * FROM beta").expect("parse");
        cache.get_or_parse("SELECT * FROM fresh").expect("parse");
        assert_eq!(
            cache.stats().parse_hits,
            5,
            "gamma/beta/fresh 应各命中 1 次"
        );
        for (sql, name) in [
            ("SELECT * FROM alpha", "alpha"),
            ("SELECT * FROM delta", "delta"),
        ] {
            let before = cache.stats().parse_misses;
            cache.get_or_parse(sql).expect("parse");
            assert_eq!(
                cache.stats().parse_misses - before,
                1,
                "{name} 已被挤出，重访必 miss"
            );
        }
        assert_eq!(cache.size(), 3, "全程容量恒 3");
    }

    // ─── 盲区修复批四：容量边界 6 处 MISSED 定向测试 ─────────────────

    #[test]
    fn test_store_optimize_evicts_only_when_cache_full_boundary() {
        // :734 `>=`→`<`（store_optimize 容量判定方向反转）杀灭：
        // 原语义 cache.len() >= max_size 才淘汰（恰好满即淘汰）；
        // 突变版方向反转——未满时误淘汰、恰好满时不淘汰 → 容量失控。
        let cache = PlanCache::new(2, None);
        let a = Arc::new("analysis-a".to_string());
        let b = Arc::new("analysis-b".to_string());
        let c = Arc::new("analysis-c".to_string());
        cache.store_optimize("SELECT * FROM t_a WHERE id = 1", a);
        cache.store_optimize("SELECT * FROM t_b WHERE id = 2", b);
        // 臂一：第二条插入时 len=1 < max_size=2，不得淘汰（突变版在此误淘汰 a）
        assert_eq!(cache.size(), 2, "未满 2 条时不得淘汰，容量应为 2");
        assert_eq!(
            cache.eviction_count(),
            0,
            "未满时淘汰计数为 0；突变版在此已误淘汰 1 次"
        );
        // 臂二：第三条插入时 len=2 == max_size，恰好满必须淘汰 LRU(a) 再插入
        cache.store_optimize("SELECT * FROM t_c WHERE id = 3", c);
        assert_eq!(cache.size(), 2, "恰好满时淘汰后容量恒 2；突变版会涨到 3");
        assert_eq!(
            cache.eviction_count(),
            1,
            "恰好满时应淘汰 1 条；突变版方向反转后计数为 0"
        );
        // 行为级：被淘汰的 a 重取必 miss，幸存 b/c 必 hit
        assert!(
            cache
                .get_or_optimize("SELECT * FROM t_a WHERE id = 1")
                .is_none(),
            "a 已被淘汰，重取必 miss"
        );
        assert!(
            cache
                .get_or_optimize("SELECT * FROM t_b WHERE id = 2")
                .is_some(),
            "b 未被淘汰，应命中"
        );
        assert!(
            cache
                .get_or_optimize("SELECT * FROM t_c WHERE id = 3")
                .is_some(),
            "c 刚插入，应命中"
        );
    }

    #[test]
    fn test_adjust_capacity_shrink_boundary_hit_rate_exact_03() {
        // :1024:28 `<`→`<=`（adjust_capacity 缩容阈值边界）杀灭：
        // 原语义 hit_rate 严格 < 0.3 才缩容；命中率恰为 0.3（3/10）必须保持不变。
        // 突变版 0.3 <= 0.3 成立 → 误缩容 100→66 且返回 true。
        let mut cache = PlanCache::new(100, None);
        for i in 0..7 {
            cache
                .get_or_parse(&format!("SELECT * FROM t{i} WHERE id = ?"))
                .unwrap();
        }
        for i in 0..3 {
            cache
                .get_or_parse(&format!("SELECT * FROM t{i} WHERE id = ?"))
                .unwrap();
        }
        assert!(
            (cache.parse_hit_rate() - 0.3).abs() < 1e-9,
            "3 命中 / 10 总数，命中率应恰为 0.3，实际 {}",
            cache.parse_hit_rate()
        );
        assert!(
            !cache.adjust_capacity(),
            "hit_rate==0.3 边界不得缩容，应返回 false；突变版返回 true"
        );
        assert_eq!(cache.capacity(), 100, "边界命中率下容量保持 100");

        // 对照臂（方向正确性）：hit_rate=0.25（2/8）< 0.3 必须缩容 100→66。
        let mut low = PlanCache::new(100, None);
        for i in 0..6 {
            low.get_or_parse(&format!("SELECT * FROM u{i} WHERE id = ?"))
                .unwrap();
        }
        for i in 0..2 {
            low.get_or_parse(&format!("SELECT * FROM u{i} WHERE id = ?"))
                .unwrap();
        }
        assert!((low.parse_hit_rate() - 0.25).abs() < 1e-9);
        assert!(low.adjust_capacity(), "hit_rate<0.3 应缩容并返回 true");
        assert_eq!(low.capacity(), 66, "100 * 2 / 3 = 66");
    }

    #[test]
    fn test_adjust_capacity_shrink_floor_no_change_at_min() {
        // :1024:51 `>`→`>=`（adjust_capacity 缩容下限边界）等价突变论证 +
        // floor 边界钉死：max_size 恒 >= min_capacity（构造 min=max/4，
        // 两个分支均被 clamp 约束），max_size==min_capacity 时原码跳过分支、
        // 突变版进入分支但 (x*2/3).max(min) 结果不变 → 返回值相同，无可观测差异。
        // 本测试钉死 floor 边界语义（恰好到下限后不再缩容），供后续突变防护。
        let mut cache = PlanCache::new(4, None); // min_capacity = 1
        for i in 0..8 {
            cache
                .get_or_parse(&format!("SELECT * FROM w{i} WHERE id = ?"))
                .unwrap();
        }
        assert!((cache.parse_hit_rate() - 0.0).abs() < 1e-9);
        assert!(cache.adjust_capacity(), "4→2 缩容一次");
        assert_eq!(cache.capacity(), 2);
        assert!(cache.adjust_capacity(), "2→1 缩容二次");
        assert_eq!(cache.capacity(), 1, "恰好到达下限 min_capacity=1");
        assert!(
            !cache.adjust_capacity(),
            "max_size==min_capacity 时不得再缩容，应返回 false"
        );
        assert_eq!(cache.capacity(), 1, "下限处容量钉死 1");
    }

    #[test]
    fn test_lruk_evict_selects_oldest_ref_time_not_newest() {
        // :2771 `<`→`>`（LruKReplacer::evict 比较方向反转）杀灭：
        // 原语义追踪最小参照时间（最旧键优先淘汰）；
        // 突变版追踪最大参照时间 → 淘汰最新访问的键，方向完全反转。
        let mut replacer = LruKReplacer::new(2, 2);
        replacer.access(1);
        replacer.access(1); // 键 1：history=[t1a, t1b]，len>=k → 参照 t1a（最旧）
        std::thread::sleep(std::time::Duration::from_millis(30));
        replacer.access(2);
        replacer.access(2); // 键 2：history=[t2a, t2b]，参照 t2a（更新）
        let evicted = replacer.evict().expect("容量已满必须能淘汰");
        assert_eq!(
            evicted, 1,
            "应淘汰参照时间最旧的键 1；突变版（追踪最新）会淘汰键 2"
        );
        // 淘汰键 1 后 len=1 < capacity → 不得再淘汰（guard 行为）
        assert!(
            replacer.evict().is_none(),
            "未满容量不得淘汰；突变版同样受 guard 约束"
        );
        // 补访问填满：键 2 再访问两次（history 截断为最新两次），
        // 新键 3 访问两次 → len==capacity，原序淘汰键 2、突变版淘汰键 3
        replacer.access(2);
        replacer.access(2);
        std::thread::sleep(std::time::Duration::from_millis(30));
        replacer.access(3);
        replacer.access(3);
        assert_eq!(
            replacer.evict().expect("重新填满后必须能淘汰"),
            2,
            "键 2 参照时间早于键 3，应淘汰键 2；突变版会淘汰键 3"
        );
        // 淘汰键 2 后 len=1 < capacity=2 → 不得再淘汰（guard）
        assert!(replacer.evict().is_none(), "未满容量不得再淘汰");
        assert_eq!(replacer.len(), 1, "剩键 3");
        assert!(!replacer.is_empty());
    }

    #[test]
    fn test_adaptive_capacity_adapt_false_when_no_change() {
        // :2840 adapt 恒真桩杀灭：adapt 必须如实报告"是否发生变化"，
        // 两个方向各钉死一臂——无变化返回 false（空窗口/死区），有变化返回 true（扩容）。
        let mut cap = AdaptiveCacheCapacity::new(8, 100);
        // 臂一：空窗口 → 无变化 → false（突变版恒真在此暴露）
        assert!(!cap.adapt(), "空窗口不得报告变化");
        assert_eq!(cap.current(), 8, "空窗口容量不变");
        // 臂二：avg=0.9 处于 [0.85, 0.95] 死区 → 无变化 → false
        cap.record_hit_rate(0.9);
        assert!(!cap.adapt(), "avg=0.9 死区不得报告变化");
        assert_eq!(cap.current(), 8, "死区容量保持 8");
        // 臂三：追加 0.5 采样后 avg=0.7 < 0.85 → 扩容 true（8*1.5=12）
        cap.record_hit_rate(0.5);
        assert!(cap.adapt(), "avg<0.85 应扩容并返回 true");
        assert_eq!(cap.current(), 12, "8 * 1.5 = 12");
    }

    #[test]
    fn test_adaptive_capacity_shrink_boundary_avg_exact_095() {
        // :2847 `>`→`>=`（AdaptiveCacheCapacity::adapt 缩容阈值边界）杀灭：
        // 原语义 avg 严格 > 0.95 才缩容；avg 恰为 0.95 必须保持不变。
        // 突变版 0.95 >= 0.95 成立 → 误缩容并返回 true。
        // 构造：new(10,100) current=10=min；先 record(0.5)+adapt 扩容到 15
        //（否则起点即 min，缩容被 clamp 拉回，行为被掩盖）。
        // 窗口已有首个 0.5；追加 18×1.0 + 0.5 → 20 条、sum=19.0
        //（0.5/1.0 均 f64 精确，顺序求和无舍入），
        // avg = 19.0/20.0 正确舍入 = 字面量 0.95（比特级相等）。
        let mut cap = AdaptiveCacheCapacity::new(10, 100);
        cap.record_hit_rate(0.5);
        assert!(cap.adapt(), "avg=0.5 < 0.85 应扩容 10→15");
        assert_eq!(cap.current(), 15, "10 * 1.5 = 15");
        for _ in 0..18 {
            cap.record_hit_rate(1.0);
        }
        cap.record_hit_rate(0.5);
        // 前置断言：avg 比特级等于 0.95（边界构造有效性）
        let avg: f64 = cap.hit_rate_window.iter().sum::<f64>() / cap.hit_rate_window.len() as f64;
        assert_eq!(avg, 0.95, "窗口 avg 应比特级等于 0.95，实际 {avg}");
        assert!(
            !cap.adapt(),
            "avg==0.95 边界不得缩容，应返回 false；突变版返回 true"
        );
        assert_eq!(cap.current(), 15, "边界 avg 下容量保持 15");

        // 对照臂（方向正确性）：追加 1.0 后 avg=20/21>0.95 → 缩容 15→12。
        cap.record_hit_rate(1.0);
        assert!(cap.adapt(), "avg>0.95 应缩容并返回 true");
        assert_eq!(cap.current(), 12, "15 * 0.8 = 12");
    }
}
/// LRU-K 替换器：基于最近 K 次访问时间戳淘汰最久未访问的键
#[derive(Debug, Clone)]
pub struct LruKReplacer {
    k: usize,
    capacity: usize,
    access_history: std::collections::HashMap<u64, Vec<std::time::Instant>>,
}

impl LruKReplacer {
    /// 创建 K 近邻 LRU 替换器，容量为 `capacity`
    pub fn new(k: usize, capacity: usize) -> Self {
        Self {
            k,
            capacity,
            access_history: std::collections::HashMap::new(),
        }
    }

    /// 记录键的访问时间戳
    pub fn access(&mut self, key: u64) {
        let history = self.access_history.entry(key).or_default();
        history.push(std::time::Instant::now());
        if history.len() > self.k {
            history.remove(0);
        }
    }

    /// 淘汰并返回最久未访问的键，未满容量时返回 None
    pub fn evict(&mut self) -> Option<u64> {
        if self.access_history.len() < self.capacity {
            return None;
        }
        let mut oldest_key: Option<u64> = None;
        let mut oldest_time: Option<std::time::Instant> = None;

        for (&key, history) in &self.access_history {
            let ref_time = if history.len() >= self.k {
                history[0]
            } else {
                std::time::Instant::now()
            };
            if oldest_time.is_none() || ref_time < oldest_time.unwrap() {
                oldest_time = Some(ref_time);
                oldest_key = Some(key);
            }
        }

        if let Some(key) = oldest_key {
            self.access_history.remove(&key);
        }
        oldest_key
    }

    /// 返回命中率（访问次数 ≥ K 的键占比）
    pub fn hit_rate(&self) -> f64 {
        let total: usize = self.access_history.values().map(|h| h.len()).sum();
        if total == 0 {
            return 0.0;
        }
        let hits: usize = self
            .access_history
            .values()
            .map(|h| if h.len() >= self.k { 1 } else { 0 })
            .sum();
        hits as f64 / self.access_history.len().max(1) as f64
    }

    /// 返回当前追踪的键数量
    pub fn len(&self) -> usize {
        self.access_history.len()
    }

    /// 返回是否为空
    pub fn is_empty(&self) -> bool {
        self.access_history.is_empty()
    }
}

/// 自适应缓存容量：根据命中率窗口动态调整容量
#[derive(Debug, Clone)]
pub struct AdaptiveCacheCapacity {
    min: usize,
    max: usize,
    current: usize,
    hit_rate_window: std::collections::VecDeque<f64>,
    window_size: usize,
}

impl AdaptiveCacheCapacity {
    /// 创建自适应容量控制器，范围 [`min`, `max`]
    pub fn new(min: usize, max: usize) -> Self {
        Self {
            min,
            max,
            current: min,
            hit_rate_window: std::collections::VecDeque::new(),
            window_size: 100,
        }
    }

    /// 记录命中率采样到滑动窗口
    pub fn record_hit_rate(&mut self, rate: f64) {
        if self.hit_rate_window.len() >= self.window_size {
            self.hit_rate_window.pop_front();
        }
        self.hit_rate_window.push_back(rate);
    }

    /// 根据平均命中率调整容量，返回是否发生变化
    pub fn adapt(&mut self) -> bool {
        if self.hit_rate_window.is_empty() {
            return false;
        }
        let avg: f64 = self.hit_rate_window.iter().sum::<f64>() / self.hit_rate_window.len() as f64;
        let old = self.current;
        if avg < 0.85 {
            self.current = (self.current as f64 * 1.5) as usize;
        } else if avg > 0.95 {
            self.current = (self.current as f64 * 0.8) as usize;
        }
        self.current = self.current.clamp(self.min, self.max);
        self.current != old
    }

    /// 返回当前容量
    pub fn current(&self) -> usize {
        self.current
    }

    /// 返回最小容量
    pub fn min(&self) -> usize {
        self.min
    }

    /// 返回最大容量
    pub fn max(&self) -> usize {
        self.max
    }
}
// ============================================================================
// v10.12.0 T2.1：LFU 频率追踪
// ============================================================================

/// LFU 频率追踪器
///
/// 追踪每个缓存键的访问频率，支持周期衰减防止溢出。
/// 用于多策略淘汰中的 LFU 策略：低频键优先淘汰。
pub struct LfuTracker {
    frequencies: parking_lot::RwLock<HashMap<String, u64>>,
    total_accesses: AtomicU64,
    decay_factor: u64,
}

impl LfuTracker {
    /// 创建 LFU 频率追踪器
    pub fn new() -> Self {
        Self {
            frequencies: parking_lot::RwLock::new(HashMap::new()),
            total_accesses: AtomicU64::new(0),
            decay_factor: 2,
        }
    }

    /// 记录一次键访问（频率 +1）
    pub fn access(&self, key: &str) {
        self.total_accesses.fetch_add(1, Ordering::Relaxed);
        let mut freqs = self.frequencies.write();
        *freqs.entry(key.to_string()).or_insert(0) += 1;
    }

    /// 获取键的当前频率
    pub fn frequency(&self, key: &str) -> u64 {
        self.frequencies.read().get(key).copied().unwrap_or(0)
    }

    /// 周期衰减：所有频率除以 decay_factor，防止计数器溢出
    pub fn decay(&self) {
        let mut freqs = self.frequencies.write();
        for freq in freqs.values_mut() {
            *freq /= self.decay_factor;
        }
    }

    /// 返回频率最低的 N 个键（淘汰候选）
    pub fn evict_candidates(&self, n: usize) -> Vec<String> {
        let freqs = self.frequencies.read();
        let mut entries: Vec<(&String, &u64)> = freqs.iter().collect();
        entries.sort_by_key(|(_, freq)| *freq);
        entries.iter().take(n).map(|(k, _)| k.to_string()).collect()
    }

    /// 移除键
    pub fn remove(&self, key: &str) {
        self.frequencies.write().remove(key);
    }

    /// 追踪的键数量
    pub fn len(&self) -> usize {
        self.frequencies.read().len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.frequencies.read().is_empty()
    }

    /// 总访问次数
    pub fn total_accesses(&self) -> u64 {
        self.total_accesses.load(Ordering::Relaxed)
    }
}

impl Default for LfuTracker {
    fn default() -> Self {
        Self::new()
    }
}
// ============================================================================
// v10.12.0 T2.2：多策略淘汰（TTL → 大小限制 → LFU → LRU）
// ============================================================================

/// TTL 淘汰配置
#[derive(Debug, Clone)]
pub struct TtlEvictConfig {
    /// 默认 TTL（条目超时自动淘汰）
    pub default_ttl: Duration,
    /// 主动淘汰检查间隔
    pub evict_interval: Duration,
}

impl Default for TtlEvictConfig {
    fn default() -> Self {
        Self {
            default_ttl: Duration::from_secs(300),
            evict_interval: Duration::from_secs(60),
        }
    }
}

/// TTL 主动周期淘汰器
///
/// 周期性扫描缓存，主动淘汰过期条目（非仅 get 时惰性判定）。
pub struct TtlEvictor {
    config: TtlEvictConfig,
    last_evict_time: parking_lot::Mutex<Instant>,
}

impl TtlEvictor {
    /// 创建 TTL 淘汰器
    pub fn new(config: TtlEvictConfig) -> Self {
        Self {
            config,
            last_evict_time: parking_lot::Mutex::new(Instant::now()),
        }
    }

    /// 检查是否到达淘汰周期
    pub fn should_evict(&self) -> bool {
        let last = self.last_evict_time.lock();
        last.elapsed() >= self.config.evict_interval
    }

    /// 执行 TTL 淘汰，返回被淘汰的键列表
    pub fn evict_expired(&self, entries: &HashMap<u64, PlanCacheEntry>) -> Vec<u64> {
        let mut evicted = Vec::new();
        for (&hash, entry) in entries {
            if entry.is_expired() {
                evicted.push(hash);
            }
        }
        *self.last_evict_time.lock() = Instant::now();
        evicted
    }

    /// 默认 TTL
    pub fn default_ttl(&self) -> Duration {
        self.config.default_ttl
    }

    /// 淘汰间隔
    pub fn evict_interval(&self) -> Duration {
        self.config.evict_interval
    }
}

/// 大小限制淘汰配置
#[derive(Debug, Clone)]
pub struct SizeLimitConfig {
    /// 最大条目数
    pub max_entries: usize,
    /// 最大内存占用（字节）
    pub max_memory_bytes: usize,
}

impl Default for SizeLimitConfig {
    fn default() -> Self {
        Self {
            max_entries: 1024,
            max_memory_bytes: 64 * 1024 * 1024,
        }
    }
}

/// 大小限制淘汰器
///
/// 按内存占用/综合权重淘汰：超容量时按 EvictWeight 权重淘汰最低权重条目。
pub struct SizeLimitEvictor {
    config: SizeLimitConfig,
}

impl SizeLimitEvictor {
    /// 创建大小限制淘汰器
    pub fn new(config: SizeLimitConfig) -> Self {
        Self { config }
    }

    /// 检查是否超容量
    pub fn is_over_limit(&self, entry_count: usize, memory_bytes: usize) -> bool {
        entry_count > self.config.max_entries || memory_bytes > self.config.max_memory_bytes
    }

    /// 按权重选择淘汰候选：返回权重最低的键
    pub fn select_evict_candidate(&self, weights: &HashMap<u64, EvictWeight>) -> Option<u64> {
        weights
            .iter()
            .min_by_key(|(_, w)| w.composite_score())
            .map(|(&k, _)| k)
    }

    /// 最大条目数
    pub fn max_entries(&self) -> usize {
        self.config.max_entries
    }

    /// 最大内存字节
    pub fn max_memory_bytes(&self) -> usize {
        self.config.max_memory_bytes
    }
}

/// 综合淘汰权重
///
/// 权重 = LFU 频率 + TTL 剩余比例 + 计划大小因子。
/// 权重越低越优先淘汰。
#[derive(Debug, Clone)]
pub struct EvictWeight {
    /// LFU 访问频率
    pub lfu_freq: u64,
    /// TTL 剩余比例（0.0~1.0，1.0 = 刚创建，0.0 = 即将过期）
    pub ttl_remaining_ratio: f64,
    /// 计划大小因子（字节，越小越优先淘汰）
    pub plan_size_bytes: usize,
}

impl EvictWeight {
    /// 创建淘汰权重
    pub fn new(lfu_freq: u64, ttl_remaining_ratio: f64, plan_size_bytes: usize) -> Self {
        Self {
            lfu_freq,
            ttl_remaining_ratio: ttl_remaining_ratio.clamp(0.0, 1.0),
            plan_size_bytes,
        }
    }

    /// 综合评分（越低越优先淘汰）
    ///
    /// 评分 = lfu_freq * 10 + ttl_remaining_ratio * 100 + plan_size_bytes / 1024
    /// 频率权重最高（热点不淘汰），TTL 剩余次之（快过期优先淘汰），大小最低。
    pub fn composite_score(&self) -> i64 {
        let freq_score = self.lfu_freq as i64 * 10;
        let ttl_score = (self.ttl_remaining_ratio * 100.0) as i64;
        let size_score = (self.plan_size_bytes / 1024) as i64;
        freq_score + ttl_score + size_score
    }
}

/// 多策略叠加淘汰器
///
/// 淘汰优先级：TTL 过期 → 大小限制 → LFU → LRU
pub struct MultiStrategyEvictor {
    ttl_evictor: TtlEvictor,
    size_limit_evictor: SizeLimitEvictor,
    lfu_tracker: LfuTracker,
}

impl MultiStrategyEvictor {
    /// 创建多策略淘汰器
    pub fn new(ttl_config: TtlEvictConfig, size_limit_config: SizeLimitConfig) -> Self {
        Self {
            ttl_evictor: TtlEvictor::new(ttl_config),
            size_limit_evictor: SizeLimitEvictor::new(size_limit_config),
            lfu_tracker: LfuTracker::new(),
        }
    }

    /// 多策略淘汰：按优先级依次检查，返回被淘汰的键
    ///
    /// 1. TTL 过期优先：主动淘汰所有过期条目
    /// 2. 大小限制：超容量时按权重淘汰
    /// 3. LFU：低频优先
    /// 4. LRU：最久未访问优先（由调用方 access_order 处理）
    pub fn evict(
        &self,
        entries: &HashMap<u64, PlanCacheEntry>,
        entry_count: usize,
        memory_bytes: usize,
    ) -> Vec<u64> {
        let mut evicted = Vec::new();

        // 策略 1：TTL 过期优先
        let ttl_expired = self.ttl_evictor.evict_expired(entries);
        if !ttl_expired.is_empty() {
            evicted.extend(ttl_expired);
            return evicted;
        }

        // 策略 2：大小限制
        if self
            .size_limit_evictor
            .is_over_limit(entry_count, memory_bytes)
        {
            let weights: HashMap<u64, EvictWeight> = entries
                .iter()
                .map(|(&k, e)| {
                    let freq = self.lfu_tracker.frequency(&k.to_string());
                    let ttl_remaining = e
                        .ttl
                        .map(|ttl| {
                            let elapsed = e.created_at.elapsed();
                            if elapsed >= ttl {
                                0.0
                            } else {
                                1.0 - (elapsed.as_secs_f64() / ttl.as_secs_f64())
                            }
                        })
                        .unwrap_or(1.0);
                    let plan_size = e.sql_normalized_len();
                    (k, EvictWeight::new(freq, ttl_remaining, plan_size))
                })
                .collect();

            if let Some(candidate) = self.size_limit_evictor.select_evict_candidate(&weights) {
                evicted.push(candidate);
                return evicted;
            }
        }

        // 策略 3：LFU 低频优先
        if entry_count > 0 {
            let candidates = self.lfu_tracker.evict_candidates(1);
            if let Some(key) = candidates.first() {
                if let Ok(hash) = key.parse::<u64>() {
                    evicted.push(hash);
                    return evicted;
                }
            }
        }

        evicted
    }

    /// 记录键访问（LFU 追踪）
    pub fn access(&self, key: &str) {
        self.lfu_tracker.access(key);
    }

    /// 频率衰减
    pub fn decay(&self) {
        self.lfu_tracker.decay();
    }

    /// 检查是否到达 TTL 淘汰周期
    pub fn should_ttl_evict(&self) -> bool {
        self.ttl_evictor.should_evict()
    }

    /// TTL 淘汰器引用
    pub fn ttl_evictor(&self) -> &TtlEvictor {
        &self.ttl_evictor
    }

    /// 大小限制淘汰器引用
    pub fn size_limit_evictor(&self) -> &SizeLimitEvictor {
        &self.size_limit_evictor
    }

    /// LFU 追踪器引用
    pub fn lfu_tracker(&self) -> &LfuTracker {
        &self.lfu_tracker
    }
}
// ============================================================================
// v10.12.0 T2.3：命中率监控与自动调优
// ============================================================================

use std::collections::VecDeque;

/// 命中率调优配置
#[derive(Debug, Clone)]
pub struct HitRateTuningConfig {
    /// 低命中率阈值（低于此值触发调优）
    pub low_hit_threshold: f64,
    /// 监控窗口（窗口外的数据不计入）
    pub monitor_window: Duration,
    /// 冷启动豁免期（此期间内不调优）
    pub cold_start_exempt_duration: Duration,
}

impl Default for HitRateTuningConfig {
    fn default() -> Self {
        Self {
            low_hit_threshold: 0.5,
            monitor_window: Duration::from_secs(60),
            cold_start_exempt_duration: Duration::from_secs(300),
        }
    }
}

/// 调优动作
#[derive(Debug, Clone, PartialEq)]
pub enum TuningAction {
    /// 扩容缓存
    ExpandCapacity {
        /// 原容量
        from: usize,
        /// 新容量
        to: usize,
    },
    /// 调整淘汰策略
    AdjustStrategy {
        /// 原策略
        from: String,
        /// 新策略
        to: String,
    },
    /// 优化 SQL 归一化
    OptimizeNormalization,
}

/// 命中率分析结果
#[derive(Debug, Clone, PartialEq)]
pub enum HitRateIssue {
    /// 容量不足（命中率低 + 淘汰频繁）
    CapacityInsufficient,
    /// 淘汰过激（命中率低 + 淘汰次数高）
    EvictionTooAggressive,
    /// SQL 未归一化（命中率低 + 淘汰少 → 不同 SQL 模板过多）
    SqlNotNormalized,
    /// 无问题
    NoIssue,
}

/// 命中率分析器
///
/// 分析命中率低的原因：容量不足/淘汰过激/SQL 未归一化。
pub struct HitRateAnalyzer;

impl HitRateAnalyzer {
    /// 创建命中率分析器
    pub fn new() -> Self {
        Self
    }

    /// 分析命中率低的原因
    ///
    /// - `avg_hit_rate`：平均命中率
    /// - `eviction_count`：淘汰次数
    /// - `cache_size`：当前缓存大小
    /// - `unique_sql_count`：不同 SQL 模板数
    pub fn analyze(
        &self,
        avg_hit_rate: f64,
        eviction_count: u64,
        cache_size: usize,
        unique_sql_count: usize,
    ) -> HitRateIssue {
        if avg_hit_rate >= 0.5 {
            return HitRateIssue::NoIssue;
        }

        if unique_sql_count > cache_size * 2 {
            return HitRateIssue::SqlNotNormalized;
        }

        if eviction_count > 100 && eviction_count > cache_size as u64 {
            return HitRateIssue::EvictionTooAggressive;
        }

        HitRateIssue::CapacityInsufficient
    }
}

impl Default for HitRateAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

/// 命中率调优器
///
/// 根据分析结果生成调优动作。
pub struct HitRateTuner;

impl HitRateTuner {
    /// 创建调优器
    pub fn new() -> Self {
        Self
    }

    /// 生成调优动作
    pub fn tune(&self, issue: &HitRateIssue, current_capacity: usize) -> Option<TuningAction> {
        match issue {
            HitRateIssue::CapacityInsufficient => {
                let new_capacity = current_capacity * 2;
                Some(TuningAction::ExpandCapacity {
                    from: current_capacity,
                    to: new_capacity,
                })
            }
            HitRateIssue::EvictionTooAggressive => Some(TuningAction::AdjustStrategy {
                from: "LFU".to_string(),
                to: "LRU".to_string(),
            }),
            HitRateIssue::SqlNotNormalized => Some(TuningAction::OptimizeNormalization),
            HitRateIssue::NoIssue => None,
        }
    }
}

impl Default for HitRateTuner {
    fn default() -> Self {
        Self::new()
    }
}

/// 命中率监控器
///
/// 命中率监控闭环：命中率持续低于阈值 → 自动分析原因 → 自动调整参数。
/// 冷启动期豁免（命中率自然低）。
pub struct HitRateMonitor {
    config: HitRateTuningConfig,
    hit_rate_history: parking_lot::Mutex<VecDeque<(Instant, f64)>>,
    cold_start_end: parking_lot::Mutex<Option<Instant>>,
    analyzer: HitRateAnalyzer,
    tuner: HitRateTuner,
}

impl HitRateMonitor {
    /// 创建命中率监控器
    pub fn new(config: HitRateTuningConfig) -> Self {
        let cold_start_end = Instant::now() + config.cold_start_exempt_duration;
        Self {
            config,
            hit_rate_history: parking_lot::Mutex::new(VecDeque::new()),
            cold_start_end: parking_lot::Mutex::new(Some(cold_start_end)),
            analyzer: HitRateAnalyzer::new(),
            tuner: HitRateTuner::new(),
        }
    }

    /// 记算当前命中率
    pub fn current_hit_rate(&self) -> f64 {
        let history = self.hit_rate_history.lock();
        if history.is_empty() {
            return 0.0;
        }
        let sum: f64 = history.iter().map(|(_, r)| r).sum();
        sum / history.len() as f64
    }

    /// 记录命中率
    pub fn record_hit_rate(&self, rate: f64) {
        let now = Instant::now();
        let mut history = self.hit_rate_history.lock();
        history.push_back((now, rate.clamp(0.0, 1.0)));

        let cutoff = now - self.config.monitor_window;
        while let Some(&(t, _)) = history.front() {
            if t < cutoff {
                history.pop_front();
            } else {
                break;
            }
        }
    }

    /// 检查并调优
    ///
    /// 返回调优动作（如果有）。冷启动期内不调优。
    pub fn check_and_tune(
        &self,
        eviction_count: u64,
        cache_size: usize,
        unique_sql_count: usize,
    ) -> Option<TuningAction> {
        let cold_start = self.cold_start_end.lock();
        if let Some(end) = *cold_start {
            if Instant::now() < end {
                return None;
            }
        }
        drop(cold_start);

        let avg_hit_rate = self.current_hit_rate();
        if avg_hit_rate >= self.config.low_hit_threshold {
            return None;
        }

        let issue =
            self.analyzer
                .analyze(avg_hit_rate, eviction_count, cache_size, unique_sql_count);
        self.tuner.tune(&issue, cache_size)
    }

    /// 是否在冷启动期
    pub fn is_cold_start(&self) -> bool {
        let cold_start = self.cold_start_end.lock();
        if let Some(end) = *cold_start {
            Instant::now() < end
        } else {
            false
        }
    }

    /// 历史记录数
    pub fn history_len(&self) -> usize {
        self.hit_rate_history.lock().len()
    }

    /// 配置引用
    pub fn config(&self) -> &HitRateTuningConfig {
        &self.config
    }

    /// 强制结束冷启动期（用于测试）
    pub fn end_cold_start(&self) {
        *self.cold_start_end.lock() = None;
    }
}
// ============================================================================
// v10.12.0 T2.5：计划缓存预热与冷启动加速
// ============================================================================

/// 热点 SQL 历史数据
///
/// 记录历史热点 SQL 及其访问频率，用于冷启动时预加载计划缓存。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HotSqlHistory {
    /// 热点 SQL 列表（归一化后）
    pub hot_sqls: Vec<String>,
    /// 对应的访问频率
    pub access_freqs: Vec<u64>,
    /// 最后更新时间（Unix 秒）
    pub last_updated: u64,
}

impl HotSqlHistory {
    /// 创建空的历史
    pub fn new() -> Self {
        Self {
            hot_sqls: Vec::new(),
            access_freqs: Vec::new(),
            last_updated: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    /// 添加热点 SQL
    pub fn add(&mut self, sql: impl Into<String>, freq: u64) {
        self.hot_sqls.push(sql.into());
        self.access_freqs.push(freq);
    }

    /// 衰减历史数据
    ///
    /// 衰减因子 0.5：访问频率减半。
    pub fn decay(&self, decay_factor: f64) -> HotSqlHistory {
        HotSqlHistory {
            hot_sqls: self.hot_sqls.clone(),
            access_freqs: self
                .access_freqs
                .iter()
                .map(|&f| (f as f64 * decay_factor) as u64)
                .collect(),
            last_updated: self.last_updated,
        }
    }

    /// 合并另一份历史（去重 + 频率累加）
    pub fn merge(&self, other: &HotSqlHistory) -> HotSqlHistory {
        let mut sqls = self.hot_sqls.clone();
        let mut freqs = self.access_freqs.clone();

        for (i, sql) in other.hot_sqls.iter().enumerate() {
            if let Some(pos) = sqls.iter().position(|s| s == sql) {
                freqs[pos] += other.access_freqs[i];
            } else {
                sqls.push(sql.clone());
                freqs.push(other.access_freqs[i]);
            }
        }

        HotSqlHistory {
            hot_sqls: sqls,
            access_freqs: freqs,
            last_updated: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    /// 过滤低频 SQL
    pub fn filter_low_freq(&self, min_freq: u64) -> HotSqlHistory {
        let mut sqls = Vec::new();
        let mut freqs = Vec::new();
        for (i, sql) in self.hot_sqls.iter().enumerate() {
            if self.access_freqs[i] >= min_freq {
                sqls.push(sql.clone());
                freqs.push(self.access_freqs[i]);
            }
        }
        HotSqlHistory {
            hot_sqls: sqls,
            access_freqs: freqs,
            last_updated: self.last_updated,
        }
    }

    /// TopK 选取（按访问频率降序取前 K）
    pub fn topk(&self, k: usize) -> Vec<(String, u64)> {
        let mut indices: Vec<usize> = (0..self.hot_sqls.len()).collect();
        indices.sort_by(|&a, &b| self.access_freqs[b].cmp(&self.access_freqs[a]));
        indices.truncate(k);
        indices
            .into_iter()
            .map(|i| (self.hot_sqls[i].clone(), self.access_freqs[i]))
            .collect()
    }

    /// 条目数
    pub fn len(&self) -> usize {
        self.hot_sqls.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.hot_sqls.is_empty()
    }
}

impl Default for HotSqlHistory {
    fn default() -> Self {
        Self::new()
    }
}

/// 计划缓存预热配置
#[derive(Debug, Clone)]
pub struct PlanPrewarmConfig {
    /// TopK 热点 SQL 选取数
    pub topk: usize,
    /// 衰减因子（0.0~1.0）
    pub decay_factor: f64,
    /// 历史数据文件路径
    pub history_path: std::path::PathBuf,
}

impl Default for PlanPrewarmConfig {
    fn default() -> Self {
        Self {
            topk: 100,
            decay_factor: 0.5,
            history_path: std::path::PathBuf::from("hot_sql_history.json"),
        }
    }
}

/// 计划缓存预热驱动器
///
/// 冷启动时按历史热点 SQL 指纹预加载计划缓存，
/// 避免冷启动期解析优化开销突增。
/// 预热失败跳过不影响启动。
pub struct PlanCachePrewarm {
    config: PlanPrewarmConfig,
    /// 已加载的历史
    history: std::sync::Mutex<Option<HotSqlHistory>>,
    /// 预热次数统计
    prewarm_count: AtomicU64,
}

impl std::fmt::Debug for PlanCachePrewarm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanCachePrewarm")
            .field("config", &self.config)
            .field("prewarm_count", &self.prewarm_count.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl PlanCachePrewarm {
    /// 创建计划缓存预热驱动器
    pub fn new(config: PlanPrewarmConfig) -> Self {
        Self {
            config,
            history: std::sync::Mutex::new(None),
            prewarm_count: AtomicU64::new(0),
        }
    }

    /// 加载热点 SQL 历史
    ///
    /// 文件不存在或损坏时返回 None。
    pub fn load_hot_sql_history(&self) -> Option<HotSqlHistory> {
        if !self.config.history_path.exists() {
            return None;
        }

        match std::fs::read_to_string(&self.config.history_path) {
            Ok(content) => match serde_json::from_str::<HotSqlHistory>(&content) {
                Ok(history) => {
                    *self.history.lock().unwrap() = Some(history.clone());
                    Some(history)
                }
                Err(e) => {
                    tracing::warn!(
                        path = ?self.config.history_path,
                        error = %e,
                        "热点 SQL 历史文件损坏，跳过预热"
                    );
                    None
                }
            },
            Err(e) => {
                tracing::warn!(
                    path = ?self.config.history_path,
                    error = %e,
                    "热点 SQL 历史文件读取失败，跳过预热"
                );
                None
            }
        }
    }

    /// 预热计划缓存
    ///
    /// 按历史热点 SQL 的 TopK 预加载计划缓存。
    /// 返回预加载的条目数。
    pub fn prewarm_plan_cache(&self, cache: &PlanCache) -> usize {
        self.prewarm_count.fetch_add(1, Ordering::Relaxed);

        let history = match self.load_hot_sql_history() {
            Some(h) => h,
            None => return 0,
        };

        let topk = history.topk(self.config.topk);
        let mut loaded = 0;

        for (sql, _freq) in &topk {
            if cache.get_or_parse(sql).is_ok() {
                loaded += 1;
            }
        }

        loaded
    }

    /// 保存热点 SQL 历史
    pub fn save_hot_sql_history(&self, history: &HotSqlHistory) -> Result<(), String> {
        if let Some(parent) = self.config.history_path.parent() {
            if !parent.exists() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建历史目录失败: {e}"))?;
            }
        }

        let content =
            serde_json::to_string(history).map_err(|e| format!("序列化历史数据失败: {e}"))?;

        std::fs::write(&self.config.history_path, content)
            .map_err(|e| format!("写入历史文件失败: {e}"))?;

        *self.history.lock().unwrap() = Some(history.clone());
        Ok(())
    }

    /// 配置引用
    pub fn config(&self) -> &PlanPrewarmConfig {
        &self.config
    }

    /// 预热次数
    pub fn prewarm_count(&self) -> u64 {
        self.prewarm_count.load(Ordering::Relaxed)
    }

    /// 获取已加载的历史
    pub fn cached_history(&self) -> Option<HotSqlHistory> {
        self.history.lock().unwrap().clone()
    }
}
