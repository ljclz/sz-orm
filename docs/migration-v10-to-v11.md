# 迁移指南：sz-orm 10.x → 11.0.0

> 状态：11.0.0 大版本（B7 批次：API 收敛 + default 瘦身）
> 关联提交：B7-3 default 瘦身 `9b9e8272` · B7-1a 三包归档 `73b65373` · B7-1b Query 门面归档 `735883a2`
> 影响面：**破坏性变更 2 类**（default feature 缩减、deprecated API 移除）；无数据格式/存储格式变更。

## 一、default feature 瘦身（B7-3）

### 变更内容

`sz-orm-core` 的 `default` 由 **38 项**缩为 **4 项**核心缓存/流能力：

```toml
# 11.0.0
default = ["l1-cache", "plan-cache", "prepared-stmt-cache", "async-row-stream"]
```

被移出 default 的 34 项（**功能全部保留**，改为按需显式启用）：

| 分组 | feature |
|---|---|
| 缓存后端 | `redis`、`query-result-cache`、`cache-coherence` |
| 性能 | `simd`、`zero-copy`、`auto-prewarm`、`perf-zero-copy-l2`、`perf-enum-dispatch`、`perf-box-str`、`performance`、`perf-accel` |
| 方言 | `dialect-cockroachdb`、`dialect-yugabytedb`、`dialect-snowflake`、`dialect-redshift`、`dialect-informix`、`dialect-saphana`、`dialect-firebird` |
| 生产就绪 | `prod-redis-tls`、`prod-jwt-key-rotation`、`prod-metrics-acl`、`prod-shutdown-timeout`、`prod-leak-detection`、`prod-n1-tuning`、`prod-pool-tuning`、`prod-config-masking`、`prod-log-level`、`prod-health-endpoint`、`prod-probe-endpoint`、`prod-circuit-tuning`、`prod-rate-limit-tuning`、`prod-dialect-security` |
| 高级 | `saga-tx`、`multi-tenant-pool` |

### 迁移方式（三选一）

**A. 不想改动，保持 10.x 全量行为**（最快）：

```toml
sz-orm-core = { version = "11.0.0", features = ["full"] }
```

`full` 聚合 feature 内容与 10.13.5 `default` 完全等同。

**B. 精确启用需要的能力**（推荐，编译产物最小）：

```toml
sz-orm-core = { version = "11.0.0", default-features = false, features = [
    "l1-cache", "plan-cache", "prepared-stmt-cache", "async-row-stream",
    "redis", "simd", "zero-copy",           # 按需追加
] }
```

**C. 只补缺失项**（default 保持不变，发现编译错误时按错误提示逐项补）：

```toml
sz-orm-core = { version = "11.0.0", features = ["redis"] }
```

### 行为差异提示

- 10.x 默认携带 `redis`（L2Cache RedisBackend 开箱即用）；11.0.0 起未启用 `redis` 时 L2 缓存退化为内存后端/不可用（取决于调用点），需要分布式 L2 的必须显式启用。
- B5 方言矩阵使用 `dialect-*` 真连测试的（如 `integration_saphana`），跑测试时需 `--features dialect-saphana`（此前由 default 隐式满足）。

### 配套修复（对 full 用户透明）

`dist-cache`/`dist-cache-cluster` 模块使用 `redis` crate 但从未声明 `dep:redis`（10.x 靠 default 恒带掩盖）。11.0.0 已修复 feature 声明：启用 dist-cache 系列会自动带入 `redis`，无需手工补。

## 二、deprecated API 移除（B7-1）

### 2.1 sz-orm-query-builder：`Query` 门面移除

v3.5.0 弃用的门面结构体及其四个入口方法已删除：

| 已移除 | 替代 |
|---|---|
| `Query::select()` | `SelectQuery::new()` |
| `Query::insert()` | `InsertQuery::new()` |
| `Query::update()` | `UpdateQuery::new()` |
| `Query::delete()` | `DeleteQuery::new()` |

```rust
// 10.x
use sz_orm_query_builder::{Query, SelectQuery};
let sql = Query::select().column("id").from("users").build(DbType::MySQL);

// 11.0.0
use sz_orm_query_builder::SelectQuery;
let sql = SelectQuery::new().column("id").from("users").build(DbType::MySQL);
```

标准 CRUD 仍推荐迁移到 `sz_orm_core::QueryBuilder<M>`（编译期类型安全，见 `docs/query_builder_selection_guide.md`）。`qb_migration_lint`/`qb_migration_fix` 迁移工具继续可用（面向存量下游代码）。

### 2.2 sz-orm-model-ops：`Nl2SqlEvaluator::evaluate()` 移除

模拟执行版 `evaluate()`（无法验证真实数据库行为）已删除，统一走 `evaluate_with_executor`：

```rust
// 10.x（同步 + 内建模拟执行）
let result = evaluator.evaluate(&samples, generate_fn)?;

// 11.0.0（异步 + 注入执行器）
use std::sync::Arc;
let result = evaluator
    .evaluate_with_executor(&samples, generate_fn, Arc::new(MyExecutor))
    .await?;
```

等价复刻 10.x 模拟语义（恒回 `json!({"sql":..., "rows":[]})`）的 mock executor：

```rust
struct SimulatedExecutor;

#[async_trait::async_trait]
impl SqlExecutor for SimulatedExecutor {
    async fn execute(&self, sql: &str) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({"sql": sql, "rows": []}))
    }
}
```

### 2.3 sz-orm-tracing：`InMemoryAlertHook::url()` 移除

别名方法（since 1.2.0）删除，统一用 `identifier()`（签名与返回值完全一致，改方法名即可）。

### 2.4 sz-orm-fusion：`MemoryFusionCache` 收敛

- **生产路径**：使用 `TtlFusionCache`（`db-fusion-v2` feature），不变。
- **POC/测试路径**：`MemoryFusionCache` 保留实现，但公共 re-export 收敛为仅在 `db-fusion`（未启用 v2）时可见。同时启用 `db-fusion` + `db-fusion-v2` 的下游请改用 `TtlFusionCache`。

## 三、下游 Cargo.toml 迁移示例（sz-pay 实际场景）

sz-pay 当前声明（10.13.5）：

```toml
sz-orm-core = { version = "10.13.5", path = "../../../鲜视达/rust/sz-orm/packages/sz-orm-core" }
```

升 11.0.0 后（最小改动版——沿用 `full` 保持行为）：

```toml
sz-orm-core = { version = "11.0.0", path = "../../../鲜视达/rust/sz-orm/packages/sz-orm-core", features = ["full"] }
```

或精确版（sz-pay 已显式挂接 9 项 feature，均不受 default 瘦身影响；只需补齐原由 default 隐式携带、且代码实际用到的能力）：

```toml
sz-orm-core = { version = "11.0.0", path = "../../../鲜视达/rust/sz-orm/packages/sz-orm-core", features = [
    "redis", "simd", "zero-copy", "auto-prewarm",   # 按编译错误逐项补
] }
```

sz-pay 显式挂接的 9 项 core feature（`forward-compat-sandbox`、`tenant-quota-rls-enhanced`、`auto-prewarm`、`query-result-cache`、`saga-tx`、`multi-tenant-pool`、`cdc-realtime-sync`、`rbac-abac-enhanced`、`olap-vectorized`）在 11.0.0 全部保留、语义不变。

## 四、快速排查清单

1. `cargo check` 出现 `cannot find module or crate redis` → 补 `redis` feature（或改用 `full`）
2. `cannot find function Query in this scope` / `no function Query::select` → `SelectQuery::new()` 等直接构造器
3. `no method named evaluate`（model-ops）→ `evaluate_with_executor`（注意 async + executor 参数）
4. `no method named url`（tracing hook）→ `identifier()`
5. `MemoryFusionCache` 不可见 → 启用 `db-fusion`（不含 v2）或改用 `TtlFusionCache`
6. 方言测试 target 不再被默认编译 → 显式 `--features dialect-<name>`
