# SZ-ORM 使用指南

> 项目名称：SZ-ORM（鲜视达 ORM）
> 文档版本：随仓库更新（本文档主体编写于 v7.4.0~v7.7.0 演进期，示例 API 以当前源码为准；最新版本见 [CHANGELOG](../CHANGELOG.md)）
> 适用版本：SZ-ORM **v11.0.0+**（工作空间 72 个成员：70 个 sz-orm-* lib + cli + examples）
> 更新日期：2026-10-27
> 项目状态：生产可用（内部项目），sz-orm-core 已发布到 crates.io，当前工作空间版本 11.0.0
> 生产案例：sz-pay 支付中台后端依赖 sz-orm-core/sqlx/config/auth/macros/queue 6 个包；new-wxapp/rust 为第二个下游消费者
> 文档定位：面向使用者的完整上手指南，**所有 trait/结构体/函数签名详见 [API 参考手册](sz-ormAPI参考.md)**；本指南聚焦于"什么场景用什么包/模块、怎么用"

> **导读**：本文 §3 按包/模块逐一展开使用示例，所有"详见 [API 参考手册]"链接均指向 `sz-ormAPI参考.md` 对应章节。若只需查阅类型签名与参数说明，直接打开 API 参考手册；若需端到端场景串联（CRUD/事务/连接池/迁移/分布式事务/向量搜索），按本指南章节顺序阅读。

---

## 一、项目概述

SZ-ORM 是一套**生产可用（内部项目）的纯 Rust ORM 工作空间**，兼容 ThinkORM 风格的链式 API，由 72 个工作空间成员组成：1 个核心引擎（sz-orm-core）、2 个数据库适配/校验包（sz-orm-sqlx、sz-orm-sql-validator）、1 个编译时宏包（sz-orm-macros）、1 个查询构建器包（sz-orm-query-builder）、1 个可观测性包（sz-orm-observability）、1 个向量数据库包（sz-orm-vector）、3 个生态扩展包（sz-orm-postgis/sz-orm-timeseries/sz-orm-search）、59 个业务扩展生态包、1 个 CLI 工具（cli）、1 个示例集（examples）。v7.3.0 新增性能极致优化（SIMD 向量化 + 零拷贝 + 并行预热 + 计划缓存）、企业级高可用（自动故障转移 + 错误率熔断 + 限流排队 + 5 子项健康检查 + OTLP 追踪）、AI 深度集成（查询改写 + 索引推荐 + NL2SQL 多轮对话 + 向量 ANN 加速）、生态扩展（warp 适配 + 源 ORM 迁移 + schema diff），全部通过 feature gate 隔离。v7.4.0 新增真实 DB 基准对标深化（PostgreSQL 18 后端 + 回归基线持久化 + SIMD 真实对比 + 多框架对标编排）、AI 能力深化（3 条改写规则 + 等价性验证 + 索引推荐偏差回填 + NL2SQL 注入过滤）、性能优化深化（BorrowedValue 4 新变体 + 批量获取连接 + PlanCache LRU-K + SIMD chunks_exact(8) + PerfMetrics 全局单例）。

### 1.1 核心特性

| 特性 | 说明 |
|------|------|
| 多数据库方言 | MySQL / PostgreSQL / SQLite 3.35+ / Oracle 23ai / SQL Server / MariaDB / TiDB / OceanBase / Kingbase / PolarDB / GaussDB / Dameng / GBase / Db2 / ClickHouse，统一 `Dialect` 抽象 |
| 链式查询构建 | `QueryBuilder<M>` 支持 SELECT/INSERT/UPDATE/DELETE/聚合/分页/JOIN |
| 异步连接池 | 自研 `Pool`，可配置大小、超时、空闲回收、健康检查、最大生命周期 |
| ACID 事务 | 隔离级别、保存点（20 层嵌套验证）、`TransactionManager` 多事务管理 |
| 文件迁移系统 | up/down/rollback/reset/refresh，含 `SchemaBuilder` 程序化建表 |
| 编译时 SQL 检查 | `sql_string!` proc macro，编译期捕获语法错误与注入模式 |
| 运行时 SQL 校验 | `QueryBuilder::validate()` + sz-orm-sql-validator，12 种注入模式检测 |
| ActiveRecord 关系映射 | HasMany / HasOne / BelongsTo / BelongsToMany，支持 eager loading |
| 真实 DB 适配器 | sz-orm-sqlx 端到端连接 MySQL/PG/SQLite（sqlx 0.9.0） |
| 钩子系统 | 16 种 HookEvent + HookDispatcher + 软删除 + 多租户 + 全局作用域 |
| 分布式事务 | 2PC + TCC（Try-Confirm-Cancel）+ Saga + 跨分片 ACID 协调器 |
| 高级查询 | JSON 字段查询 + 动态 SQL（XML 模板）+ 强类型 AST + find_with_related |
| AI 向量 + pgvector | sz-orm-vector：pgvector 向量数据库（cosine/euclidean/dot 三种度量）+ NL→SQL + ANN 加速 |
| v7.3.0 性能加速 | SIMD 向量化 f32/f64/bool + 零拷贝序列化 + 并行预热 + 查询计划缓存（`perf-accel`，默认启用） |
| v7.3.0 高可用 | 自动故障转移 RTO≤5s + 错误率熔断 + 限流排队 + 5 子项健康检查 + OTLP db.* 追踪 |
| v7.3.0 AI 集成 | 查询改写规则集 + LLM 路径 + 索引推荐负载建模 + NL2SQL 多轮对话 + 向量 ANN 加速 |
| v7.3.0 生态扩展 | warp 中间件适配 + 源 ORM 解析迁移（Diesel/SeaORM/SQLx）+ schema diff 正/反向迁移 |
| v7.4.0 基准对标 | PostgreSQL 18 真实后端 + 回归基线持久化对比 + SIMD 真实 DB 对比 + 多框架对标编排 |
| v7.4.0 AI 深化 | 3 条改写规则（LimitPushdown/ConstantFolding/ColumnPruning）+ 等价性验证 + 索引推荐偏差回填 + NL2SQL 注入过滤 |
| v7.4.0 性能深化 | BorrowedValue 4 新变体 + 批量获取连接 `acquire_batch` + PlanCache LRU-K(K=2) + SIMD chunks_exact(8) + PerfMetrics 全局单例 |

### 1.2 质量基线（实测数据）

- 工作空间成员：**72（70 sz-orm-* lib + cli + examples）**
- 代码规模：**519,067 LOC（src/ 432,358 + tests/ 86,709，2026-09-20 实测）**
- feature gate：**420 个**（全工作区 70 包 `[features]` 段键实测，2026-09-20，其中 sz-orm-core 111 个；v7.3.0 新增 10 个扩展既有包，其中 3 个默认启用：perf-accel/ha-events/health-subitems）
- 生产代码 **0 处 panic!**、0 处 `unimplemented!`/`todo!`
- `cargo clippy --workspace --all-targets -- -D warnings` 全通过（0 warnings）
- v7.3.0 新增 187 个测试全部通过，v7.4.0 新增 100+ 个测试全部通过，4 个生产示例编译通过
- 批量插入吞吐：SQLite 72 万行/s、PG 26.8 万行/s、MySQL 14.5 万行/s

---

## 二、快速入门

### 2.1 环境要求

| 依赖 | 版本 |
|------|------|
| Rust toolchain | 1.94+（rust-version = "1.94"，与 sqlx 0.9 要求对齐） |
| 异步运行时 | tokio 1.40+ |
| 数据库（可选） | MySQL 8+/9.x、PostgreSQL 14+/18、SQLite 3.35+、Oracle 23ai |

### 2.2 安装

在 `Cargo.toml` 中按路径或版本引入所需包：

```toml
[dependencies]
sz-orm-core = { path = "packages/sz-orm-core" }
sz-orm-sqlx = { path = "packages/sz-orm-sqlx" }   # 需要连接真实数据库时
tokio = { version = "1.40", features = ["full"] }
```

### 2.3 最小示例：生成 SQL

```rust
use sz_orm_core::dialect::get_dialect;
use sz_orm_core::{DbType, Model, QueryBuilder, Value};

// 1. 定义模型
#[derive(Clone, Default)]
#[allow(dead_code)]
struct User {
    id: i64,
    name: String,
    email: String,
}

impl Model for User {
    type PrimaryKey = i64;
    fn table_name() -> &'static str { "users" }
    fn pk(&self) -> Self::PrimaryKey { self.id }
    fn set_pk(&mut self, pk: Self::PrimaryKey) { self.id = pk; }
}

fn main() {
    let dialect = get_dialect(DbType::MySQL).unwrap();
    let sql = QueryBuilder::<User>::new(dialect)
        .table("users")
        .select(vec!["id", "name", "email"])
        .expect("valid columns")     // select() 返回 Result，需处理
        .where_eq("status", Value::String("active".to_string()))
        .order_desc("id")
        .limit(10)
        .sql();                      // 返回 SQL 字符串（`?` 参数占位）
    // SELECT `id`, `name`, `email` FROM `users`
    // WHERE `status` = ? ORDER BY `id` DESC LIMIT 10
    println!("{sql}");
}
```

### 2.4 连接真实数据库（sz-orm-sqlx）

```rust,no_run
use sz_orm_core::{Pool, PoolConfigBuilder};
use sz_orm_sqlx::{SqlitePoolHandle, SqlxSqliteConnectionFactory};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let handle = SqlitePoolHandle::connect("sqlite::memory:").await?;
    let factory = Arc::new(SqlxSqliteConnectionFactory::new(Arc::new(handle)));
    let config = PoolConfigBuilder::new().max_size(10).build()?;
    let pool = Pool::new(config, factory)?;

    let mut conn = pool.acquire().await?;
    let rows = conn.query("SELECT 1 AS one").await?;
    println!("rows = {}", rows.len());
    Ok(())
}
```

MySQL / PostgreSQL 仅需替换为 `MySqlPoolHandle` / `PgPoolHandle` 及对应 `SqlxMySqlConnectionFactory` / `SqlxPgConnectionFactory`。

### 2.5 编译时 SQL 检查（sql_string!）

```rust
use sz_orm_core::sql_string;

let sql = sql_string!("SELECT * FROM users WHERE id = 1");        // ✅ 编译通过
let sql = sql_string!("SELECT * FROM users WHERE id = ?"; params: 1); // ✅ 参数个数校验
// sql_string!("SELECT * FORM users");   // ❌ 编译错误：缺少 FROM
// sql_string!("SELECT * FROM users WHERE name = 'x' OR '1'='1'"); // ❌ 编译错误：注入模式
```

---

## 三、各包使用说明（72 个工作空间成员）

### 3.1 核心引擎

#### sz-orm-core — 核心引擎

SQL 生成器 + 抽象连接池框架，src 中 0 处依赖 sqlx，保持纯粹抽象层。模块一览：

| 模块 | 关键类型 | 功能 |
|------|---------|------|
| `model` | `Model`、`ModelExt`、`Relation` | 表名/主键/时间戳/软删除/四种关联关系 |
| `query` | `QueryBuilder<M>` | 链式 SQL 构造 + `validate()` 校验 |
| `dialect` | `Dialect`、`get_dialect()` | 四种数据库方言 |
| `pool` | `Pool`、`PoolConfigBuilder`、`Connection` | 异步连接池 |
| `transaction` | `Transaction`、`TransactionManager` | ACID 事务与保存点 |
| `migration` | `Migration`、`Migrator`、`SchemaBuilder` | 文件迁移与程序化建表 |
| `cache` | `Cache`、`MemoryCache`、`MultiLevelCache` | 多级缓存（TTL） |
| `value` | `Value`（20 变体） | 统一值类型 |
| `db_type` | `DbType`（11 种） | 数据库类型枚举 |
| `error` | `DbError`/`PoolError`/`CacheError`/`TxError` | 错误码体系 |
| `hooks` | `HookContext`、`Hookable`、`HookEvent`、`HookDispatcher`、`SoftDelete`、`TenantModel`、`ScopeRegistry` | 钩子系统（16 种事件 + 软删除 + 多租户 + 全局作用域） |
| `json_query` | `JsonQuery`、`JsonUpdate` | JSON 字段查询与更新（三方言映射） |
| `dynamic_sql` | `DynamicSqlParser`、`SqlParams` | XML 模板动态 SQL（rbatis 风格） |
| `typed_ast` | `TypedExpression`、`TypedSelectQuery`、`Eq`/`Lt`/`Gt`/`And`/`Or` 等 | 编译期类型安全的查询构建 |
| `find_with_related` | `FindWithRelated`、`find_with_related_join/subquery/eager_sql` | SeaORM 风格的关联加载 |

#### 3.1.1 hooks 钩子模块详解

钩子系统为 Model 提供 16 种生命周期事件回调，配合软删除与多租户全局作用域，可实现统一的字段填充、审计日志、行级过滤等横切逻辑。

**HookContext**（执行上下文，builder 模式）：

```rust
use sz_orm_core::hooks::HookContext;

let mut ctx = HookContext::new()
    .with_tenant(42)              // 设置租户 ID（多租户场景自动追加 `tenant_id = ?`）
    .with_operator(1)             // 设置操作人 ID（用于审计日志）
    .with_timestamp(1700000000);  // 设置时间戳（Unix 微秒）

ctx.set_meta("source", "api");    // 插入元数据
ctx.set_meta("ip", "127.0.0.1");
assert_eq!(ctx.get_meta("source"), Some(&"api".to_string()));
```

**Hookable trait（16 个钩子方法，按需 override）**：

| 类别 | 方法 | 触发时机 |
|------|------|----------|
| 写入通用 | `before_write` / `after_write` | 任何 insert/update 前后 |
| 保存通用 | `before_save` / `after_save` | 与 write 等价（命名风格不同） |
| 验证 | `before_validate` / `after_validate` | 写入前的业务规则校验前后 |
| 插入 | `before_insert` / `after_insert` | INSERT 前后 |
| 更新 | `before_update` / `after_update` | UPDATE 前后 |
| 删除 | `before_delete` / `after_delete` | DELETE 前后 |
| 恢复 | `before_restore` / `after_restore` | 软删除恢复前后 |
| 查询 | `before_find` / `after_find` | 单行 SELECT 前后 |

所有方法默认 `no-op`，Model 按需 override。返回 `Err(DbError)` 会短路后续操作。

**HookDispatcher 触发顺序**（推荐使用，避免手动逐个调用）：

```rust
use sz_orm_core::hooks::{HookContext, HookDispatcher, Hookable};

struct Order;
impl sz_orm_core::Model for Order { /* ... */ type PrimaryKey = i64; /* ... */ }
impl Hookable for Order {
    fn before_validate(ctx: &mut HookContext) -> Result<(), sz_orm_core::DbError> {
        // 业务规则校验：金额必须 > 0
        Ok(())
    }
    fn after_insert(ctx: &HookContext, _id: &i64) -> Result<(), sz_orm_core::DbError> {
        // 写入审计日志、推送消息
        Ok(())
    }
}

let mut ctx = HookContext::new().with_operator(1);
// INSERT 序列：before_write → before_save → before_validate → after_validate
//           → before_insert → (执行 INSERT) → after_insert → after_save → after_write
let id = HookDispatcher::insert::<Order, _>(&mut ctx, |_ctx| Ok(42_i64))?;

// UPDATE 序列与 INSERT 相同，最后执行 after_update
HookDispatcher::update::<Order, _>(&mut ctx, &42_i64, |_ctx| Ok(()))?;

// DELETE 序列：before_delete → (执行 DELETE) → after_delete
HookDispatcher::delete::<Order, _>(&mut ctx, &42_i64, |_ctx| Ok(()))?;

// RESTORE 序列（软删除恢复）：before_restore → (执行 UPDATE) → after_restore
HookDispatcher::restore::<Order, _>(&mut ctx, &42_i64, |_ctx| Ok(()))?;

// FIND 序列：before_find → (执行 SELECT) → after_find
HookDispatcher::find::<Order, _>(&mut ctx, &42_i64, |_ctx| Ok(()))?;
```

**SoftDelete trait（软删除）**：

```rust
use sz_orm_core::hooks::SoftDelete;

impl SoftDelete for User {
    fn soft_delete_field() -> &'static str { "deleted_at" }
    fn is_deleted(&self) -> bool { /* 判断 self.deleted_at */ unimplemented!() }
}
// 调用 delete 时自动执行 UPDATE SET deleted_at = NOW()，而非 DELETE
```

**TenantModel trait（多租户）**：

```rust
use sz_orm_core::hooks::TenantModel;

impl TenantModel for Order {
    fn tenant_field() -> &'static str { "tenant_id" }  // 默认值
    fn tenant_id(&self) -> i64 { self.tenant_id }
    fn set_tenant_id(&mut self, tid: i64) { self.tenant_id = tid; }
}
// 当 ctx.tenant_id = Some(42) 时，所有查询自动追加 `AND tenant_id = ?` 绑定 42
```

**ScopeRegistry（临时禁用作用域）**：

```rust
use sz_orm_core::hooks::ScopeRegistry;

let registry = ScopeRegistry::new();
// 查询时自动过滤 deleted_at IS NULL AND tenant_id = ?

registry.without_scope("soft_delete", || {
    // 此闭包内的查询会包含已软删除的行（仍受 tenant_id 限制）
});

registry.disable("tenant");   // 跨租户查询（需调用方自行保证安全）
registry.enable("tenant");     // 恢复
```

详细用法见「四、常见场景示例」。

### 3.2 数据库适配与校验

#### sz-orm-sqlx — sqlx 适配器

为 sz-orm-core 的 `Connection`/`ConnectionFactory` 提供真实实现，支持 MySQL/PostgreSQL/SQLite。公开类型：`MySqlPoolHandle`、`PgPoolHandle`、`SqlitePoolHandle`、`SqlxMySqlConnectionFactory`、`SqlxPgConnectionFactory`、`SqlxSqliteConnectionFactory`、`map_sqlx_error()`。

- 类型解码基于 `column.type_info().name()` 分发（规避 MySQL bool 陷阱）
- DECIMAL/NUMERIC 通过 rust_decimal feature 处理
- 错误映射 `sqlx::Error → DbError`（AlreadyExists/ConstraintViolation/InvalidInput 等）

#### sz-orm-sql-validator — SQL 校验器

运行时 SQL 语法/注入校验。公开函数：`validate()`、`validate_select/insert/update/delete()`、`validate_sql()`、`detect_statement_type()`、`validate_parameter_count()`、`validate_table_name()`、`validate_column_name()`。检测 12 种注入模式（`OR '1'='1'`、`UNION SELECT`、`'; DROP TABLE`、`--`、`/*` 等）。

#### sz-orm-macros — 编译时宏

`sql_string!` proc macro，编译期验证 SQL 字面量。零外部依赖，通过 `sz_orm_core::sql_string` 重导出使用。

#### sz-orm-oracle — Oracle 数据库适配器

基于 `oracle` crate（ODPI-C 绑定）实现 sz-orm-core 的 `Connection` trait，支持 Oracle 12c/19c/21c/23ai。

- **阻塞池隔离**：`OracleBlockingPool` 专用阻塞线程池（默认 64 线程，可通过 `SZ_ORM_ORACLE_MAX_BLOCKING_THREADS` 环境变量配置），隔离 Oracle 阻塞操作与主 tokio runtime
- **占位符转换**：自动将 SQL 中的 `?` 转换为 Oracle 的 `:N` 格式
- **类型映射**：`OracleType` → `Value` 完整映射（NUMBER/FLOAT/BINARY_FLOAT/BINARY_DOUBLE/DATE/TIMESTAMP/CLOB/VARCHAR2 等）

公开类型：`OraclePoolHandle`、`OracleConnectionFactory`、`OracleBlockingPool`、`OracleBlockingPoolConfig`。

```rust
use sz_orm_core::{Pool, PoolConfigBuilder};
use sz_orm_oracle::{OraclePoolHandle, OracleConnectionFactory};
use std::sync::Arc;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let handle = Arc::new(OraclePoolHandle::connect("oracle://user:pass@localhost:1521/freepdb1").await?);
let factory = Arc::new(OracleConnectionFactory::new(handle));
let config = PoolConfigBuilder::new().max_size(10).build()?;
let pool = Pool::new(config, factory)?;
# Ok(())
# }
```

#### sz-orm-mssql — Microsoft SQL Server 数据库适配器

基于 `tiberius` crate（纯 Rust TDS 协议实现）实现 sz-orm-core 的 `Connection` trait，支持 SQL Server 2008+（TDS 7.3+）。

- **纯 Rust 实现**：无需原生客户端库（ODBC/OLEDB），基于 TDS 协议直接通信
- **占位符转换**：自动将 SQL 中的 `?` 转换为 SQL Server 的 `@PN` 格式
- **连接字符串**：支持 tiberius 标准连接字符串（`server=tcp:host,port;user=sa;password=xxx;database=xxx`）

公开类型：`MssqlPoolHandle`、`MssqlConnectionFactory`。

```rust
use sz_orm_core::{Pool, PoolConfigBuilder};
use sz_orm_mssql::{MssqlPoolHandle, MssqlConnectionFactory};
use std::sync::Arc;

# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let handle = Arc::new(MssqlPoolHandle::connect("server=tcp:localhost,1433;user=sa;password=P@ssw0rd;database=test").await?);
let factory = Arc::new(MssqlConnectionFactory::new(handle));
let config = PoolConfigBuilder::new().max_size(10).build()?;
let pool = Pool::new(config, factory)?;
# Ok(())
# }
```

### 3.3 扩展生态包

| 包 | 功能 | 关键类型 |
|----|------|---------|
| sz-orm-crypto | 加密原语（RustCrypto 审计栈） | `AesGcmCrypter`、`Pbkdf2Hasher`、`HmacSigner`、`sha256()`、`hmac_sha256()` |
| sz-orm-auth | JWT 鉴权（HS256） | `JwtAuthenticator`、`JwtEncoder`、`JwtClaims`、`RbacAuthorizer` |
| sz-orm-scheduler | Cron 定时任务（秒级） | `CronScheduler`、`ScheduledTask`、`CronExpr`、`JobHandler` |
| sz-orm-mqtt | MQTT 客户端 | `MqttPlugin`（内存）/ `RealMqttClient`（rumqttc 0.25，feature `real-broker`） |
| sz-orm-websocket | WebSocket 推送 | `RealtimePusher` / `WsServer`（tokio-tungstenite 0.30，feature `server`） |
| sz-orm-queue | 消息队列统一抽象 | `MessageQueue`、`QueueWrapper`、`LapinRabbitmqQueue`（feature `rabbitmq`） |
| sz-orm-storage | 对象存储（7 提供商） | `Storage`、`StorageBuilder`、`S3SdkStorage`（rust-s3 0.37，feature `s3-sdk`） |
| sz-orm-ai | AI 集成 | `EmbeddingModel`、`VectorStore`、`RagEngine` |
| sz-orm-grpc | gRPC 服务/客户端 | `GrpcServer`、`UserGrpcClient`、`GrpcChannel` |
| sz-orm-graphql | GraphQL 支持 | `GraphQLSchema`、`GraphQLSchemaGenerator`、`GraphQLServer` |
| sz-orm-es | Elasticsearch 集成 | `EsSyncManager`、`EsQuery`、`EsSearchRequest` |
| sz-orm-tracing | 分布式追踪 + SLA | `SzTracer`、`OtelTracer`、`SlaMonitor`、`LatencyHistogram` |
| sz-orm-logger | 结构化日志 + 指标 | `StructuredLogger`、`LoggerFactory`、`Metrics` |
| sz-orm-swagger | OpenAPI 文档生成 | `OpenAPIGenerator`、`OpenAPISpec`、`SwaggerUi` |
| sz-orm-masking | 数据脱敏 | `DataMasker`、`MaskingRule` |
| sz-orm-health | 健康检查 + 熔断 | `DefaultHealthChecker`、`CircuitBreaker`、`FailoverPolicy`、`AlertManager` |
| sz-orm-audit | SQL 审计 | `SqlAuditor`、`SqlAuditContext` |
| sz-orm-batch | 批量操作 | `BatchOperations`、`DefaultBatchOps`、`UpsertMode` |
| sz-orm-vector | pgvector 向量数据库 | `PgVectorStore`、`InMemoryVectorStore`、`RealPgVectorStore`（feature `real-pg`）、`StubVectorStore`、`VectorRecord`、`SearchResult`、`VectorMetric` |
| sz-orm-search | 全文搜索（多 provider） | `SearchExt`、`SearchQuery`、`SearchResult`、`SearchHit`、`SearchBuilder`、`ElasticsearchProvider`（feature `real-es`）、`OpensearchProvider`（feature `real-opensearch`）、`MeilisearchProvider`（feature `real-meilisearch`） |
| sz-orm-timeseries | TimescaleDB 时序扩展 | `TimeseriesExt`、`TimeseriesBuilder`、`Metric`、`Aggregation`、`TimeBucket`、`DownsampleConfig`、`RealTimescale`（feature `real-timescale`） |
| sz-orm-postgis | PostGIS 空间扩展 | `PostgisExt`、`PostgisBuilder`、`Geometry`、`Point`、`LineString`、`Polygon`、`RealPostgis`（feature `real-postgis`） |
| sz-orm-observability | 可观测性闭环 | `MetricsRegistry`、`Counter`、`Gauge`、`Histogram`、`SloMonitor`、`SloConfig` |
| sz-orm-axum | axum Web 框架集成 | `PoolState`、`JsonRows`、`JsonResp<T>`、`transaction_layer` |
| sz-orm-actix | actix-web Web 框架集成 | `PoolState`、`JsonRows`、`JsonResp<T>`、`TransactionMiddleware` |

#### 3.3.1 sz-orm-search — 全文搜索

多 provider 全文搜索，支持 ES/OpenSearch/Meilisearch + 内存实现。

```rust
use sz_orm_search::{SearchBuilder, SearchExt, SearchProvider, SearchQuery};

// 内存实现（无需外部服务）
let wrapper = SearchBuilder::new(SearchProvider::Memory).build()?;
wrapper.create_index("docs", &serde_json::json!({})).await?;
wrapper.index_doc("docs", "1", &serde_json::json!({"title": "hello"})).await?;

let result = wrapper.search("docs", &SearchQuery::new("hello")).await?;
println!("hits: {}", result.hits.len());
```

**Feature 开关**：

| Feature | Provider | 依赖 |
|---------|----------|------|
| `real-es` | Elasticsearch | elasticsearch crate |
| `real-opensearch` | OpenSearch | opensearch crate |
| `real-meilisearch` | Meilisearch | meilisearch-sdk crate |
| 默认 | Memory + Stub | 无 |

**支持的操作**：create_index / delete_index / index_doc / bulk_index / get_doc / delete_doc / search / count / refresh。详见 [API 参考手册](sz-ormAPI参考.md) §2.14。

#### 3.3.2 sz-orm-timeseries — TimescaleDB 时序扩展

时序数据存储、查询和聚合。

```rust
use sz_orm_timeseries::{TimeseriesBuilder, TimeseriesExt, TimeseriesProvider, Metric, Aggregation};
use chrono::Utc;

let wrapper = TimeseriesBuilder::new(TimeseriesProvider::Memory).build()?;
wrapper.create_hypertable("cpu_usage", "ts").await?;

let now = Utc::now();
wrapper.insert_metric(&Metric::new("cpu_usage", now, 0.75)).await?;

let buckets = wrapper.time_bucket_aggregate(
    "cpu_usage", "1m", Aggregation::Avg,
    now - chrono::Duration::minutes(5), now
).await?;
```

**Feature**：`real-timescale`（tokio-postgres 连接 TimescaleDB）。详见 [API 参考手册](sz-ormAPI参考.md) §2.14。

#### 3.3.3 sz-orm-postgis — PostGIS 空间扩展

PostgreSQL PostGIS 空间几何查询。

```rust
use sz_orm_postgis::{PostgisBuilder, PostgisExt, PostgisProvider, Geometry, Point};

let wrapper = PostgisBuilder::new(PostgisProvider::Memory).build()?;

let beijing = Geometry::Point(Point::new(116.404, 39.915));
let shanghai = Geometry::Point(Point::new(121.474, 31.230));

let distance = wrapper.st_distance(&beijing, &shanghai).await?;
println!("distance: {:.2} m", distance);
```

**几何类型**：Point / LineString / Polygon / MultiPoint / MultiLineString / MultiPolygon，携带 SRID（默认 WGS84=4326）。
**空间操作**：st_distance / st_contains / st_within / st_intersects / st_area / st_length / st_buffer / st_union。
**Feature**：`real-postgis`（tokio-postgres）。详见 [API 参考手册](sz-ormAPI参考.md) §2.14。

#### 3.3.4 sz-orm-observability — 可观测性闭环

MetricsRegistry + Prometheus exporter + SLO 燃烧率监控。

```rust
use sz_orm_observability::{MetricsRegistry, SloMonitor, SloConfig};

let registry = MetricsRegistry::new();

let counter = registry.register_counter("sz_orm_pool_acquires_total", "Total pool acquire calls");
let gauge = registry.register_gauge("sz_orm_pool_active_connections", "Current active connections");
let histogram = registry.register_histogram(
    "sz_orm_query_duration_seconds",
    "Query duration in seconds",
    vec![0.001, 0.01, 0.1, 1.0, 10.0],
);

counter.inc();
gauge.set(5.0);
histogram.observe(0.025);

// 输出 Prometheus 文本格式
let output = registry.render();
```

**Feature 开关**：

| Feature | 能力 |
|---------|------|
| `prometheus` | 在指定端口暴露 `/metrics` HTTP 端点 |
| `otlp` | 通过 OTLP 协议导出 traces 到 Collector |
| 默认 | MetricsRegistry + SLO 监控 |

**SLO 监控**：
```rust
use sz_orm_observability::{SloMonitor, SloConfig};

let config = SloConfig {
    slos: vec![/* SLO 定义 */],
    ..Default::default()
};
let monitor = SloMonitor::new(config);
// 计算 5m / 1h 燃烧率，多窗口告警
```

详见 [API 参考手册](sz-ormAPI参考.md) §2.14。

### 3.4 高级特性包

| 包 | 功能 | 关键类型 |
|----|------|---------|
| sz-orm-dtx | 分布式事务（2PC + TCC + Saga + 跨分片 ACID） | `DtxManager`、`DistributedTransaction`、`TransactionParticipant`、`TccCoordinator`、`Saga`、`CrossShardCoordinator` |
| sz-orm-rw | 读写分离 | `ReadWriteRouter`、`LoadBalanceStrategy` |
| sz-orm-sharding | 分库分表 | `ShardingRouter`、`ShardingStrategy`（路由返回 `Result`，生产代码 0 panic） |
| sz-orm-limit | 限流 | `TokenBucketRateLimiter`、`SlidingWindowRateLimiter` |
| sz-orm-config | 配置中心 | `ConfigCenter`、`ConsulConfigCenter`、`NacosConfigCenter` |
| sz-orm-mig | 数据迁移增强 | `DataMigrator`、`DataTransformer`、`TypeTransformer`、`ColumnMapper` |

#### 3.4.1 sz-orm-dtx 子模块使用示例

sz-orm-dtx 包含 4 个子模块：2PC（`DistributedTransaction`）、TCC（`tcc::TccCoordinator`）、Saga（`saga::Saga`）、跨分片 ACID（`cross_shard::CrossShardCoordinator`）。

**TCC 分布式事务（资金转账场景）**：

Try 阶段冻结金额 → Confirm 阶段实际扣款 → Cancel 阶段解冻。每个分支必须幂等。

```rust
use sz_orm_dtx::tcc::{TccCoordinator, TccParticipant, TccState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

let mut coord = TccCoordinator::new("tx-transfer-001");

// 分支 1：付款账户（冻结 → 扣款 → 解冻）
let frozen = Arc::new(AtomicU32::new(0));
let confirmed = Arc::new(AtomicU32::new(0));
let cancelled = Arc::new(AtomicU32::new(0));

let f1 = frozen.clone();
let c1 = confirmed.clone();
let ca1 = cancelled.clone();
coord.add_participant(
    TccParticipant::new("account-deduct")
        .with_try(move || { f1.fetch_add(1, Ordering::SeqCst); Ok(()) })       // 冻结 100 元
        .with_confirm(move || { c1.fetch_add(1, Ordering::SeqCst); Ok(()) })   // 实际扣款
        .with_cancel(move || { ca1.fetch_add(1, Ordering::SeqCst); Ok(()) }),  // 解冻
);

// 分支 2：收款账户（同上三阶段）
let f2 = frozen.clone();
let c2 = confirmed.clone();
let ca2 = cancelled.clone();
coord.add_participant(
    TccParticipant::new("account-credit")
        .with_try(move || { f2.fetch_add(1, Ordering::SeqCst); Ok(()) })
        .with_confirm(move || { c2.fetch_add(1, Ordering::SeqCst); Ok(()) })
        .with_cancel(move || { ca2.fetch_add(1, Ordering::SeqCst); Ok(()) }),
);

// 全部 try 成功 → 自动 confirm；任一 try 失败 → 自动 cancel 已 try 成功的分支
coord.execute()?;
assert_eq!(coord.state(), TccState::Confirmed);

// 异常恢复：confirm/cancel 失败后可重试（必须幂等）
// coord.retry_confirm()?;
// coord.retry_cancel()?;
```

**Saga 长流程事务（订单创建 + 扣库存 + 发货）**：

将长事务拆分为多个本地事务步骤，每个步骤提供补偿操作。任一步骤失败时按反向顺序执行已成功步骤的补偿。

```rust
use sz_orm_dtx::saga::{Saga, SagaStep, SagaState};

let mut saga = Saga::new("order-create-001");

// 步骤 1：创建订单
saga.add_step(
    SagaStep::new("create_order")
        .with_action(|| Ok(()))           // INSERT INTO orders ...
        .with_compensation(|| Ok(())),    // DELETE FROM orders WHERE id = ?
)?;

// 步骤 2：扣减库存
saga.add_step(
    SagaStep::new("deduct_inventory")
        .with_action(|| Ok(()))           // UPDATE stock SET qty = qty - 1
        .with_compensation(|| Ok(())),    // UPDATE stock SET qty = qty + 1
)?;

// 步骤 3：发货
saga.add_step(
    SagaStep::new("ship_order")
        .with_action(|| Ok(()))           // INSERT INTO shipments ...
        .with_compensation(|| Ok(())),    // UPDATE shipments SET status = 'cancelled'
)?;

// 顺序执行所有 action；任一失败 → 反向执行已成功步骤的 compensation
saga.execute()?;
assert_eq!(saga.state(), SagaState::Completed);

// 用 SagaManager 全局管理多个 Saga 实例
use sz_orm_dtx::saga::SagaManager;
let manager = SagaManager::new();
manager.register("order-create-001", saga)?;
```

**跨分片 ACID 事务（跨分片订单创建）**：

基于 2PC 协调器，按 `shard_id` 自动分组操作并合并为分支事务。适合分片集群中一笔业务需同时写入多个分片的场景。

```rust
use sz_orm_dtx::cross_shard::CrossShardCoordinator;
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};

let prepared = Arc::new(AtomicU32::new(0));
let committed = Arc::new(AtomicU32::new(0));

let mut coord = CrossShardCoordinator::new("tx-order-001");

// 分片 1：订单分片
let p1 = prepared.clone();
let c1 = committed.clone();
coord.add_operation(
    "shard-orders",
    move || { p1.fetch_add(1, Ordering::SeqCst); Ok(()) },  // prepare：写 undo log
    move || { c1.fetch_add(1, Ordering::SeqCst); Ok(()) },  // commit：实际写入
    || Ok(()),                                                // rollback：清理 undo log
)?;

// 分片 2：库存分片
let p2 = prepared.clone();
let c2 = committed.clone();
coord.add_operation(
    "shard-inventory",
    move || { p2.fetch_add(1, Ordering::SeqCst); Ok(()) },
    move || { c2.fetch_add(1, Ordering::SeqCst); Ok(()) },
    || Ok(()),
)?;

// 完整 2PC：prepare 全部分片 → 全部成功后 commit；任一失败则回滚已 prepare 的分片
coord.execute()?;
assert_eq!(prepared.load(Ordering::SeqCst), 2);
assert_eq!(committed.load(Ordering::SeqCst), 2);
```

### 3.5 平台支持包

| 包 | 功能 | 关键类型 |
|----|------|---------|
| sz-orm-back | 备份/恢复 + 灾备演练 | `BackupManager`、`RestoreManager`、`DisasterRecoveryDrill`、`DegradationPolicy` |
| sz-orm-wasm | WebAssembly 目标 | `WasmDatabase`、`WasmQuery` |
| sz-orm-lc | 低代码引擎 | `LowCodeEngine`、`ModelDefinition`、`FieldDef` |

#### 3.5.1 CLI 工具（cli 包）

sz-orm 提供 CLI 工具，支持迁移管理、代码生成等。

```bash
# 安装
cargo install --path packages/cli

# 查看帮助
sz-orm-cli --help

# 生成迁移
sz-orm-cli migrate generate create_users

# 执行迁移
sz-orm-cli migrate up

# 回滚迁移
sz-orm-cli migrate down

# 从数据库生成模型代码
sz-orm-cli generate model --table users --output src/models/
```

#### 3.5.2 示例集（examples 包）

examples 包含完整可运行示例。

```bash
# 运行 Hello World 示例
cargo run --package sz-orm-examples --bin hello_world

# 运行 CRUD 示例
cargo run --package sz-orm-examples --bin crud

# 运行事务示例
cargo run --package sz-orm-examples --bin transaction

# 运行连接池示例
cargo run --package sz-orm-examples --bin connection_pool
```

示例目录结构：`packages/examples/src/bin/`，每个 `.rs` 文件是一个独立示例。

### 3.6 高级查询与表达式

#### 3.6.1 JSON 字段查询（json_query 模块）

支持 MySQL `->` / PostgreSQL `->>` / SQLite `json_extract()` 三方言映射。

```rust
use sz_orm_core::json_query::{JsonQuery, JsonUpdate};
use sz_orm_core::DbType;

// 查询：MySQL `prefs`->'$.theme' = 'dark'
let cond = JsonQuery::new(DbType::MySQL, "prefs")
    .path("theme")
    .eq_string("dark");

// 嵌套路径查询：MySQL `meta`->'$.user.level' > 5
let cond = JsonQuery::new(DbType::MySQL, "meta")
    .path("user.level")
    .gt_i64(5);

// PostgreSQL 方言自动切换为 "meta"->>'user'->>'level'
let cond_pg = JsonQuery::new(DbType::PostgreSQL, "meta")
    .path("user.level")
    .gt_i64(5);

// SQLite 方言自动切换为 json_extract(`meta`, '$.user.level')
let cond_sqlite = JsonQuery::new(DbType::Sqlite, "meta")
    .path("user.level")
    .gt_i64(5);

// 更新 JSON 字段（SET prefs = JSON_SET(prefs, '$.theme', 'light')）
let update = JsonUpdate::new(DbType::MySQL, "prefs")
    .set("theme", "light")
    .set("lang", "zh-CN")
    .build();
```

#### 3.6.2 动态 SQL（dynamic_sql 模块）

rbatis 风格的 XML 模板 + 命名参数绑定，支持 `<if>`、`<where>`、`<set>`、`<foreach>`、`<choose>`、`<trim>` 等标签。

```rust
use sz_orm_core::dynamic_sql::{DynamicSqlParser, ParamValue, SqlParams};

let xml = r#"
<select id="find_users">
    SELECT * FROM users
    <where>
        <if test="name != null">AND name = #{name}</if>
        <if test="age != null">AND age &gt; #{age}</if>
        <if test="status != null">AND status = #{status}</if>
    </where>
    ORDER BY id DESC
</select>
"#;

let parser = DynamicSqlParser::from_xml(xml);
let mut params = SqlParams::new();
params.set("name", "Alice");
params.set("age", 18);
// params.set("status", "active");  // 不设置则对应 <if> 不生效

let sql = parser.build("find_users", &params)?;
// SELECT * FROM users WHERE name = ? AND age > ?  ORDER BY id DESC
// 参数按出现顺序绑定：["Alice", 18]

// <foreach> 展开 IN 子句
let xml_foreach = r#"
<select id="find_by_ids">
    SELECT * FROM users
    WHERE id IN
    <foreach collection="ids" item="id" separator="," open="(" close=")">
        #{id}
    </foreach>
</select>
"#;
let parser = DynamicSqlParser::from_xml(xml_foreach);
let mut params = SqlParams::new();
params.set_array("ids", vec![ParamValue::Int(1), ParamValue::Int(2), ParamValue::Int(3)]);
let sql = parser.build("find_by_ids", &params)?;
// SELECT * FROM users WHERE id IN (?, ?, ?)
```

#### 3.6.3 强类型 AST（typed_ast 模块）

借鉴 Diesel 思路，提供编译期类型安全的查询构建。列类型不匹配、跨表列引用等错误在编译期被捕获。

```rust
use sz_orm_core::typed::{TypedTable, TypedColumn};
use sz_orm_core::typed_ast::*;

// 1. 声明表 schema（通常由 typed_query! 宏生成）
struct users;
impl TypedTable for users { const NAME: &'static str = "users"; }

mod users {
    use super::*;
    pub struct id;
    impl TypedColumn for id {
        const NAME: &'static str = "id";
        type Table = super::users;
        type RustType = i64;
    }
    pub struct name;
    impl TypedColumn for name {
        const NAME: &'static str = "name";
        type Table = super::users;
        type RustType = String;
    }
    pub struct age;
    impl TypedColumn for age {
        const NAME: &'static str = "age";
        type Table = super::users;
        type RustType = i64;
    }
}

// 2. 类型安全查询
let q = TypedSelectQuery::<users>::new()
    .filter(users::id.eq(42))          // ✅ i64 列与 i64 值比较
    .filter(users::name.eq("Alice"))   // ✅ String 列与 &str 值比较
    .filter(users::age.gt(18).and(users::age.lt(60)));

// 3. 编译期拒绝的错误
// q.filter(users::id.eq("Alice"));   // ❌ i64 列与 &str 值类型不匹配
// q.filter(users::name.eq(42));      // ❌ String 列与 i64 值类型不匹配
```

支持的 11 种表达式类型：`ColumnExpr`、`Literal`、`Eq`、`Ne`、`Lt`、`Gt`、`Le`、`Ge`、`And`、`Or`、`TypedSelectQuery`。

#### 3.6.4 find_with_related（关联加载）

对应 SeaORM 的 `find_with_related` API，提供三种关联查询模式：

```rust
use sz_orm_core::find_with_related::find_with_related_join;
use sz_orm_core::{get_dialect, DbType};

let dialect = get_dialect(DbType::MySQL).unwrap();

// 模式 1：JOIN（适合 1:1 / N:1 关联，如 BelongsTo / HasOne）
let sql = find_with_related_join(
    &*dialect,           // 方言（Box<dyn Dialect> 解引用为 &dyn Dialect）
    "users",             // 主表
    "profiles",          // 关联表
    "user_id",           // 外键（在 profiles 中）
    "id",                // 主表主键
    true,                // LEFT JOIN
).expect("valid identifiers").order_by("users.id").build();
// SELECT * FROM users LEFT JOIN profiles ON users.id = profiles.user_id ORDER BY users.id
// 注：本构造器不承载 WHERE，过滤条件由下方 subquery/eager 的 *_where 参数传入

// 模式 2：Subquery（适合 1:N 关联，避免主表行膨胀）
use sz_orm_core::find_with_related::find_with_related_subquery;
let sql = find_with_related_subquery(
    &*dialect, "users", "orders", "user_id", "id", None,
).expect("valid identifiers");
// SELECT * FROM users WHERE id IN (SELECT user_id FROM orders)

// 模式 3：Eager Load（生成两条 SQL：先主表，后关联表 WHERE IN）
use sz_orm_core::find_with_related::find_with_related_eager_sql;
let (main_sql, related_sql) = find_with_related_eager_sql(
    &*dialect, "users", "orders", "user_id", None,
).expect("valid identifiers");
// main_sql:    SELECT * FROM users
// related_sql: SELECT * FROM orders WHERE user_id IN (?)
```

#### 3.6.5 pgvector 向量数据库（sz-orm-vector 包）

pgvector 是 PostgreSQL 的向量扩展，提供近似最近邻（ANN）搜索。sz-orm-vector 提供 `PgVectorStore` trait + `InMemoryVectorStore`（内存）+ `RealPgVectorStore`（真实 PG，feature `real-pg`）。

```rust
use sz_orm_vector::{PgVectorStore, InMemoryVectorStore, VectorRecord, VectorMetric};

let store = InMemoryVectorStore::new();
store.create_collection("products", 128, None).await?;

store.insert("products", vec![
    VectorRecord::new("p1", vec![0.1; 128]),
    VectorRecord::new("p2", vec![0.9; 128]),
]).await?;

// 余弦相似度搜索
let results = store.search("products", &vec![0.1; 128], 5).await?;
// 返回按相似度排序的 SearchResult { id, score, vector, text, metadata }
```

RealPgVectorStore 使用 tokio-postgres + pgvector 扩展：
- 表结构：`collections`（name TEXT PRIMARY KEY, dimension INT, metric TEXT）+ `vectors_{name}`（id TEXT PRIMARY KEY, embedding vector(dim), metadata JSONB, text TEXT）
- 所有 SQL 使用参数化查询（$1, $2），禁止字符串拼接
- 集合名严格校验（仅允许 ASCII 字母数字+下划线，最大 63 字符，防止 SQL 注入）
- 支持 UPSERT（ON CONFLICT DO UPDATE）

#### 3.6.6 NL→SQL 自然语言转 SQL（sz-orm-ai 包）

NL→SQL 将自然语言查询转换为参数化 SQL，防止 SQL 注入。

**SimpleNl2SqlEngine**（内存规则引擎，面向英文关键词查询）：

```rust
use sz_orm_ai::nl2sql::{SimpleNl2SqlEngine, Nl2SqlEngine, SchemaContext, TableInfo, ColumnInfo};

let engine = SimpleNl2SqlEngine::new();
let schema = SchemaContext {
    tables: vec![TableInfo {
        name: "users".into(),
        columns: vec![
            ColumnInfo { name: "id".into(), data_type: "INTEGER".into(), nullable: false, is_primary_key: true },
            ColumnInfo { name: "age".into(), data_type: "INTEGER".into(), nullable: true, is_primary_key: false },
        ],
    }],
};
let result = engine.generate("find users where age > 25", &schema).await?;
// → SqlQuery { sql: "SELECT * FROM users WHERE age > $1", .. }
// 所有值使用 $1, $2 参数化占位符，禁止字符串拼接
```

**OpenAINl2SqlEngine**（真实 LLM 实现，feature `real`）：
- 调用 OpenAI 兼容 API（GPT-4o-mini 默认）
- system prompt 包含完整 schema 上下文
- 自动清理 markdown 代码块标记
- **双重安全验证**：只允许 SELECT + 注入检测（禁止 UNION/布尔注入/注释逃逸）
- 禁止 DROP/ALTER/TRUNCATE/INSERT/UPDATE/DELETE

**安全验证（safety 模块，返回 bool）**：

```rust
use sz_orm_ai::safety::{validate_select_only, validate_no_injection};

// 只允许 SELECT
assert!(validate_select_only("SELECT * FROM users"));       // ✅ 只读查询
assert!(!validate_select_only("DROP TABLE users"));         // ❌ 写入操作被拒绝

// SQL 注入检测
assert!(!validate_no_injection("SELECT * FROM users WHERE name = 'x' OR '1'='1'")); // ❌ 布尔注入
```

详细用法见「四、常见场景示例」。

#### 3.6.7 sz-orm-ai 向量与 RAG（sz-orm-ai 包）

sz-orm-ai 提供完整的 AI 基础设施：Embedding 模型 + VectorStore + RAG 引擎。NL→SQL 见 [3.6.6](#366-nlsql-自然语言转-sqlsz-orm-ai-包)。

**Embedding 模型**：
```rust
use sz_orm_ai::{EmbeddingModel, SimpleEmbeddingModel};

let model = SimpleEmbeddingModel::new();
let embedding = model.embed("Hello, world!").await?;
// Vec<f32>，维度 64
```

**OpenAI Embedding**（feature `real`）：
```rust
use sz_orm_ai::OpenAIEmbeddingClient;

let client = OpenAIEmbeddingClient::new("sk-xxx", "text-embedding-3-small")?;
let embedding = client.embed("Hello, world!").await?;
// Vec<f32>，维度 1536
```

**VectorStore**（内存）：
```rust
use sz_orm_ai::{VectorStore, InMemoryVectorStore, VectorRecord, VectorMetric};

let store = InMemoryVectorStore::new();
store.create_collection("docs", 1536, None).await?;
store.insert("docs", vec![
    VectorRecord::new("d1", vec![0.1; 1536]),
    VectorRecord::new("d2", vec![0.9; 1536]),
]).await?;

let results = store.search("docs", &vec![0.1; 1536], 5, None).await?;
// 返回按相似度排序的 SearchResult
```

**RAG 引擎**：
```rust
use sz_orm_ai::{RagEngine, SimpleEmbeddingModel, InMemoryVectorStore};

let engine = RagEngine::new(
    Box::new(SimpleEmbeddingModel::new()),
    Box::new(InMemoryVectorStore::new()),
);

// 索引文档
engine.index_document("d1", "SZ-ORM 是生产级 Rust ORM").await?;

// 语义搜索
let results = engine.query("什么是 SZ-ORM", 3).await?;
for r in results {
    println!("score={:.3} text={}", r.score, r.text);
}
```

#### 3.6.8 独立查询构建器（sz-orm-query-builder 包）

sz-orm-query-builder 是不绑定 Model 的纯 SQL 构造器，可独立编译、独立发布到 crates.io。设计灵感来自 sea-query。

**与 sz-orm-core::QueryBuilder 的区别**：

| 特性 | `sz-orm-core::QueryBuilder<M>` | `sz-orm-query-builder::Query` |
|------|------------------------------|----------------------------|
| 绑定 Model | 是（`<M: Model>`） | 否 |
| 类型安全 | 编译期表/列校验 | 运行时字符串 |
| 适用场景 | ORM 完整流程 | 纯 SQL 构造、动态查询 |
| 依赖 | sz-orm-core 全部 | 仅 dialect 模块 |
| 独立发布 | 否 | 是 |

**快速入门**（11.0.0 起门面 `Query` 已移除，直接使用各语句构造器）：
```rust
use sz_orm_core::DbType;
use sz_orm_query_builder::{SelectQuery, InsertQuery, UpdateQuery, DeleteQuery};

// SELECT
let sql = SelectQuery::new()
    .column("id")
    .column("name")
    .from("users")
    .where_clause("age > 18")
    .order_by("id", true)
    .limit(10)
    .build(DbType::MySQL);
// → SELECT `id`, `name` FROM `users` WHERE age > 18 ORDER BY `id` ASC LIMIT 10

// INSERT
let sql = InsertQuery::new()
    .into_table("users")
    .value("name", "'Alice'")
    .value("age", "30")
    .build();
// → INSERT INTO `users` (`name`, `age`) VALUES ('Alice', 30)

// UPDATE
let sql = UpdateQuery::new()
    .table("users")
    .set("name", "'Bob'")
    .where_clause("id = 1")
    .build();
// → UPDATE `users` SET `name` = 'Bob' WHERE id = 1

// DELETE
let sql = DeleteQuery::new()
    .from_table("users")
    .where_clause("id = 1")
    .build();
// → DELETE FROM `users` WHERE id = 1
```

**安全性**（门禁 9 修复）：
- 表名、列名通过 `quote_ident()` 用反引号包裹，内部反引号加倍（MySQL 标准）
- WHERE 条件通过 `check_where_injection()` 检测高危模式（`; DROP`、`--`、`/* */`）
- JOIN 表名支持别名（`orders o` → `` `orders` o ``）
- GROUP BY / ORDER BY 列名也转义

**支持的 SQL 语句**：SELECT（含 JOIN/GROUP BY/HAVING/ORDER BY/LIMIT）、INSERT、UPDATE、DELETE。详见 [API 参考手册](sz-ormAPI参考.md) §2.14。

### 3.7 sz-orm-core 高级特性模块（21 个）

sz-orm-core 除 §3.1 列出的基础模块外，还提供 21 个高级特性模块，覆盖访问器、行为、权限、脏字段、动态过滤、实体图、SQL 守卫、Hydration、JOIN DSL、二级缓存、Lambda 查询、观察者、乐观锁、Phinx 迁移、Queryable、快速查询、仓储、ResultMap、Schema 生成、SQL 安全、TypeHandler。以下逐个介绍使用方式；类型签名详见 [API 参考手册](sz-ormAPI参考.md)。

#### 3.7.1 accessors — 字段访问器/修改器 + 类型转换

字段读取/写入的统一拦截点，支持自定义访问器、修改器和类型转换。对应 PHP ThinkORM 的 `getAttr/setAttr/getData/__isset`。

```rust
use sz_orm_core::accessors::{AccessorRegistry, CastType};
use sz_orm_core::Value;

let mut reg = AccessorRegistry::new();
// 注册类型转换：DB 字段 status 是字符串 "1"，读取时自动转 I64
reg.register_cast("status", CastType::Integer);

let v = reg.cast_read("status", Value::String("1".into()));
assert_eq!(v, Value::I64(1));

// 也可注册闭包风格的 accessor / mutator
use sz_orm_core::accessors::{ClosureAccessor, ClosureMutator};
reg.register_accessor(Box::new(ClosureAccessor::new("email", |v| {
    // 读取时统一小写
    if let Value::String(s) = v { Value::String(s.to_lowercase()) } else { v }
})));
reg.register_mutator(Box::new(ClosureMutator::new("email", |v| {
    // 写入时去空格
    if let Value::String(s) = v { Value::String(s.trim().to_string()) } else { v }
})));
```

#### 3.7.2 behaviors — 可插拔行为系统

Model 行为插件，类似 Yii Framework 的 Behavior。内置 `TimestampBehavior`（自动时间戳）和 `BlameableBehavior`（自动操作人）。

```rust
use sz_orm_core::behaviors::{BehaviorRegistry, TimestampBehavior, BlameableBehavior};

let mut reg = BehaviorRegistry::new();
// 自动填充 created_at / updated_at
reg.register(Box::new(TimestampBehavior::default_fields()));
// 自动填充 created_by / updated_by（需配合 PermissionContext）
reg.register(Box::new(BlameableBehavior::default_fields()));

// 在 INSERT 前自动设置时间字段
reg.before_insert(&mut entity);
// 在 UPDATE 前自动更新时间字段
reg.before_update(&mut entity);
// 在 FIND 后自动 hydration
reg.after_find(&mut entity);
```

#### 3.7.3 data_permission — 数据权限拦截器

行级数据权限控制，支持租户隔离、所有者隔离、部门范围、自定义条件。可拦截 SELECT/UPDATE/DELETE。

```rust
use sz_orm_core::data_permission::{
    DataPermissionInterceptor, PermissionContext, TenantIsolation, OwnerOnly, DepartmentScope,
};

let mut interceptor = DataPermissionInterceptor::new();
interceptor.register(Box::new(TenantIsolation::default_field()));   // tenant_id = ?
interceptor.register(Box::new(OwnerOnly::default_field()));          // user_id = ?
interceptor.register(Box::new(DepartmentScope::default_field()));    // dept_id IN (...)

let ctx = PermissionContext::new()
    .with_user_id(42)
    .with_tenant_id(1)
    .with_dept_id(10);

// 自动追加 WHERE 子句
let sql = interceptor.apply_to_select("SELECT * FROM orders", &ctx)?;
// → SELECT * FROM orders WHERE tenant_id = 1 AND user_id = 42 AND dept_id IN (10, ...)
```

#### 3.7.4 dirty_attributes — 脏字段追踪

追踪实体字段变更，仅 UPDATE 变更字段，避免整行写入。对应 PHP ThinkORM 的 `getDirty`。

```rust
use sz_orm_core::dirty_attributes::{DirtyTracker, build_dynamic_update};
use sz_orm_core::{Value, DbType, get_dialect};

let initial = std::collections::HashMap::from([
    ("name".to_string(), Value::String("Alice".into())),
    ("age".to_string(), Value::I64(25)),
]);
let mut tracker = DirtyTracker::new(initial);
tracker.set("name", Value::String("Bob".into()));

assert!(tracker.is_field_dirty("name"));
assert!(!tracker.is_field_dirty("age"));

// 仅 UPDATE 脏字段
let dialect = get_dialect(DbType::PostgreSQL).unwrap();
let sql = build_dynamic_update(&*dialect, "users", "id", Value::I64(1), &tracker).unwrap();
// → UPDATE "users" SET "name" = 'Bob' WHERE "id" = 1
```

#### 3.7.5 dynamic_filter — 运行时动态 Filter

运行时注册/启用/禁用全局 Filter（类似 MyBatis-Plus 的 TableLogic 全局过滤）。

```rust
use sz_orm_core::dynamic_filter::{FilterDef, FilterParam, FilterRegistry};
use std::collections::HashMap;

let mut reg = FilterRegistry::new();
reg.register(
    FilterDef::new("active")
        .with_condition("status = :status")
        .with_param(FilterParam::new("status"))
);
reg.register(
    FilterDef::new("soft_delete")
        .with_condition("deleted_at IS NULL")
);

// 启用 Filter 并传参
let mut params = HashMap::new();
params.insert("status".to_string(), Value::String("active".into()));
reg.enable("active", params)?;
reg.enable("soft_delete", HashMap::new())?;

// 自动追加到 SELECT
let sql = reg.apply("SELECT * FROM users")?;
// → SELECT * FROM users WHERE status = 'active' AND deleted_at IS NULL

// 临时禁用某个 Filter
reg.disable("active")?;
```

#### 3.7.6 entity_graph — 实体图与批量加载（解决 N+1）

定义实体关联图，通过 BatchLoader 批量加载关联数据，避免 N+1 查询。

```rust
use sz_orm_core::entity_graph::{BatchLoader, EntityGraph};

// 1. 定义实体关联图（描述 user → dept 的关联）
let mut graph = EntityGraph::new();
graph.add_edge("user", "dept");

// 2. 批量加载器：根据 user_id 列表一次性加载部门信息（batch_size=100）
let dept_loader: BatchLoader<i64, String> = BatchLoader::new(
    100,
    Box::new(|keys: &[i64]| -> std::collections::HashMap<i64, String> {
        // SELECT dept_id, dept_name FROM depts WHERE dept_id IN (?, ?, ?)
        keys.iter().map(|&k| (k, format!("dept_{}", k))).collect()
    }),
);

// 3. 一次性加载 100 个用户的部门，避免 100 次 SQL
let user_ids: Vec<i64> = vec![1, 2, 3, 4, 5];
let depts = dept_loader.load_many(&user_ids);
```

#### 3.7.7 guard — SQL 安全守卫

拦截危险 SQL（无 WHERE 的全表 UPDATE/DELETE），避免生产事故。

```rust
use sz_orm_core::guard::{SafeSqlGuard, GuardPolicy};

let guard = SafeSqlGuard::new(GuardPolicy::Strict);

// ✅ 安全：有 WHERE
guard.check("DELETE FROM users WHERE id = 1")?;
guard.check("UPDATE users SET name = 'Bob' WHERE id = 1")?;

// ❌ 危险：无 WHERE 的全表操作被拦截
guard.check("DELETE FROM users").unwrap_err();
guard.check("UPDATE users SET name = 'Bob'").unwrap_err();

// Permissive 策略下仅记录警告不阻断
let permissive = SafeSqlGuard::new(GuardPolicy::Permissive);
```

#### 3.7.8 hydration_plugin — Hydration 模式 + Plugin 拦截链

MyBatis 风格的插件链，可在 SQL 执行前后插入日志、慢查询、审计、重写、阻断等逻辑。

```rust
use sz_orm_core::hydration_plugin::{PluginChain, SqlLogPlugin, SlowQueryPlugin, AuditPlugin};
use std::time::Duration;

let mut chain = PluginChain::new();
chain.add(Box::new(SqlLogPlugin::default()));                       // SQL 日志
chain.add(Box::new(SlowQueryPlugin::new(Duration::from_millis(500)))); // 慢查询检测
chain.add(Box::new(AuditPlugin::default()));                         // 审计日志

// 查询前拦截
let mut sql = "SELECT * FROM users".to_string();
let mut params = vec![];
chain.before_query(&mut sql, &mut params)?;
// 查询后拦截
chain.after_query(&sql, &params, &rows)?;
```

#### 3.7.9 join_dsl — 类型安全 JOIN 语法

链式构造 JOIN 表达式，支持 INNER/LEFT/RIGHT/FULL/CROSS 五种 JOIN。

```rust
use sz_orm_core::join_dsl::{JoinBuilder, JoinKind};

let join = JoinBuilder::new(JoinKind::Left, "orders")
    .on("users.id", "=", "orders.user_id")
    .on("users.tenant_id", "=", "orders.tenant_id")  // 多个 ON 条件
    .build();

let sql = format!("SELECT * FROM users {}", join.to_sql());
// → SELECT * FROM users LEFT JOIN orders ON users.id = orders.user_id AND users.tenant_id = orders.tenant_id
```

#### 3.7.10 l2_cache — 二级缓存

跨 Session 共享的二级缓存，LRU 淘汰 + TTL 过期 + 表级失效。

```rust
use sz_orm_core::l2_cache::{L2Cache, CacheKey};
use sz_orm_core::Value;
use std::time::Duration;

let cache = L2Cache::new(1000, Duration::from_secs(300)); // 最多 1000 条目，TTL 5 分钟

let key = CacheKey::by_pk("users", Value::I64(42));
cache.put(&key, Value::String("Alice".into()));

if let Some(v) = cache.get(&key) {
    println!("cache hit: {:?}", v);
}

// 写入 users 表后失效该表所有缓存
cache.invalidate_table("users");
```

#### 3.7.11 lambda — Lambda 类型安全查询构造器

MyBatis-Plus 风格 Lambda 查询包装器，通过 `User::age` 形式引用列名，编译期检查列名错误。

```rust
use sz_orm_core::lambda::{define_columns, Column, LambdaWrapper};
use sz_orm_core::Value;

define_columns! {
    UserColumns for User table = "users" {
        Id => "id",
        Name => "name",
        Age => "age",
    }
}

let mut wrapper = LambdaWrapper::<User>::new("users")
    .eq(UserColumns::Age, Value::I64(18))
    .like(UserColumns::Name, "Ali%")
    .order_by_desc(UserColumns::Id)
    .page(1, 20);

let sql = wrapper.build_select();
// → WHERE age = ? AND name LIKE ? ORDER BY id DESC LIMIT 20 OFFSET 0
```

#### 3.7.12 observer — 模型生命周期观察者

观察者模式，监听 Model 9 种生命周期事件（BeforeInsert / AfterInsert / BeforeUpdate / AfterUpdate / BeforeDelete / AfterDelete / AfterFind / BeforeSave / AfterSave）。

```rust
use sz_orm_core::observer::{EventDispatcher, Event, AuditLogSubscriber, Observer};

struct CacheInvalidationObserver;
impl Observer for CacheInvalidationObserver {
    fn name(&self) -> &'static str { "cache_invalidation" }
    fn handle(&self, event: &Event, entity: &dyn std::any::Any) -> Result<(), Box<dyn std::error::Error>> {
        match event {
            Event::AfterUpdate | Event::AfterDelete => {
                // 清除该实体的缓存
            }
            _ => {}
        }
        Ok(())
    }
}

let mut dispatcher = EventDispatcher::new();
dispatcher.subscribe(Box::new(AuditLogSubscriber::new()));
dispatcher.subscribe(Box::new(CacheInvalidationObserver));

// Model 操作时自动分发事件
dispatcher.dispatch(&Event::AfterInsert, &user)?;
```

#### 3.7.13 optimistic_lock — 乐观锁

基于版本号的乐观锁，自动冲突重试。

```rust
use sz_orm_core::optimistic_lock::{OptimisticLock, retry};

impl OptimisticLock for User {
    fn version_field() -> &'static str { "version" }
    fn current_version(&self) -> i64 { self.version }
    fn bump_version(&mut self) { self.version += 1; }
}

// 自动重试 3 次：find → modify → save（含 version 检查）
let result = retry(|| {
    let mut user = repo.find_by_id(42)?;
    user.name = "new_name".into();
    repo.save(user)  // UPDATE users SET name = ?, version = version + 1 WHERE id = ? AND version = ?
}, 3)?;
```

#### 3.7.14 phinx_migration — Phinx 风格 migration API

Phinx 风格的链式建表 API，14 种列类型 + 索引 + 外键。

```rust
use sz_orm_core::DbType;
use sz_orm_core::phinx_migration::{ColumnOptions, ColumnType, ForeignKeyOptions, IndexOptions, PhinxTable};

let table = PhinxTable::new("users")
    .add_column("id", ColumnType::Bigint, ColumnOptions::new().primary().auto_increment())
    .add_column("name", ColumnType::String, ColumnOptions::new().length(255).not_null())
    .add_column("email", ColumnType::String, ColumnOptions::new().length(255).unique())
    .add_column("dept_id", ColumnType::Bigint, ColumnOptions::new().not_null())
    .add_column("created_at", ColumnType::DateTime, ColumnOptions::new().default_value("CURRENT_TIMESTAMP"))
    .add_index(IndexOptions::new().columns(&["email"]).unique())
    .add_foreign_key(
        ForeignKeyOptions::new("dept_id")
            .references("depts", "id")
            .on_delete_cascade()
    );

let sql = table.create(DbType::MySQL)?;
// → CREATE TABLE users (...) + CREATE INDEX + ALTER TABLE ADD CONSTRAINT
```

#### 3.7.15 queryable — Diesel 风格 Queryable trait

Diesel 风格的从数据库行构造实体的 trait，配合 `#[derive(Queryable)]` 使用。

```rust
use sz_orm_core::queryable::{Queryable, RowDesc, Row};

#[derive(Queryable, Debug)]
struct User {
    id: i64,
    name: String,
    email: String,
}

// 从查询结果行自动构造 User
let row = Row::new(vec![
    ("id".to_string(), Value::I64(42)),
    ("name".to_string(), Value::String("Alice".into())),
    ("email".to_string(), Value::String("a@b.com".into())),
]);
let user: User = User::from_row(&row)?;
```

#### 3.7.16 quick_query — 快捷查询 Db::name()

无需定义 Model 即可构造查询，类似 ThinkPHP 的 `Db::name('users')->where(...)->select()`。

```rust
use sz_orm_core::quick_query::Db;
use sz_orm_core::DbType;

let (sql, params) = Db::new(DbType::PostgreSQL)
    .name("users")
    .select(&["id", "name", "email"])
    .where_ge("age", 18)
    .where_in("status", &["active", "verified"])
    .order_desc("created_at")
    .page(1, 20)
    .build_select();
// → SELECT id, name, email FROM users WHERE age >= 18 AND status IN (?, ?) ORDER BY created_at DESC LIMIT 20 OFFSET 0
// params = [18, "active", "verified"]
```

#### 3.7.17 repository — DDD 仓储模式

领域驱动设计（DDD）仓储模式抽象，支持任意 Key 类型、分页、批量操作。

```rust
use sz_orm_core::repository::{Repository, InMemoryRepository, WhereCondition, WhereOp};

let repo = InMemoryRepository::<User>::new();
repo.save(User { id: 1, name: "Alice".into(), age: 25 })?;
repo.save(User { id: 2, name: "Bob".into(), age: 30 })?;

// 条件查询 + 分页
let page = repo.paginate_by(
    &[WhereCondition::new("age", WhereOp::Ge, 18)],
    1, 20,
)?;
// PageResult { items: [User { id: 1, ... }, User { id: 2, ... }], total: 2, page: 1, page_size: 20 }

// 单个查询
let user = repo.find_one_by(&[WhereCondition::new("name", WhereOp::Eq, "Alice")])?;
```

#### 3.7.18 result_map — MyBatis ResultMap + Hibernate Native Query

MyBatis 风格的 ResultMap，支持嵌套关联、嵌套集合、多态鉴别器；以及 Hibernate `@SqlResultSetMapping` 风格的原生 SQL 映射。

```rust
use sz_orm_core::result_map::{
    ResultMapRegistry, ResultMap, Mapping, NestedAssociation, apply_result_map,
};

let mut registry = ResultMapRegistry::new();

let mut user_map = ResultMap::new("userMap", "User");
user_map.add_id_mapping(Mapping::new("id", "user_id"));
user_map.add_result_mapping(Mapping::new("name", "user_name"));
user_map.add_association(
    NestedAssociation::new("dept", "deptMap")
        .with_prefix("dept_")
);
registry.register(user_map);

let mut dept_map = ResultMap::new("deptMap", "Dept");
dept_map.add_id_mapping(Mapping::new("id", "dept_id"));
dept_map.add_result_mapping(Mapping::new("name", "dept_name"));
registry.register(dept_map);

// 应用 ResultMap 到查询结果行
let result = apply_result_map(&registry, "userMap", &row)?;
// → 自动构造 User { id, name, dept: Dept { id, name } }
```

#### 3.7.19 schema_gen — Diesel 风格 schema.rs 自动生成

从数据库 schema 生成 Diesel 风格的 `schema.rs`（`typed_query!` 宏声明）。

```rust
use sz_orm_core::schema_gen::{SchemaGenerator, TableSchema, ColumnSchema};

let gen = SchemaGenerator::new().emit_use(true);
let tables = vec![
    TableSchema {
        name: "users".into(),
        columns: vec![
            ColumnSchema { name: "id".into(), rust_type: "i64".into() },
            ColumnSchema { name: "name".into(), rust_type: "String".into() },
            ColumnSchema { name: "age".into(), rust_type: "i32".into() },
        ],
    },
];

let schema_rs = gen.generate(&tables);
// 输出：
// use sz_orm_core::typed::{TypedTable, TypedColumn};
// typed_query! {
//     pub struct users { id: i64, name: String, age: i32 }
// }
```

#### 3.7.20 sql_safety — SQL 注入防护原语

提供标识符、外键动作、IN 子句 id 值的校验原语，被多个模块复用。

```rust
use sz_orm_core::sql_safety::{validate_identifier, validate_fk_action, validate_id_value};

// ✅ 合法标识符
validate_identifier("users", "table")?;
validate_identifier("user_name", "column")?;

// ❌ 拒绝包含 SQL 注入的标识符
validate_identifier("users; DROP TABLE users", "table").unwrap_err();
validate_identifier("1abc", "column").unwrap_err();  // 数字开头非法

// ✅ 合法外键动作
validate_fk_action("CASCADE")?;
validate_fk_action("SET NULL")?;

// ❌ IN 子句注入防护
validate_id_value("1").unwrap_err();      // 不允许 -- 注释
validate_id_value("1; DROP").unwrap_err();
```

#### 3.7.21 type_handler — MyBatis 风格 TypeHandler SPI

MyBatis 风格的 TypeHandler SPI，Rust 类型与 ORM `Value` 之间的双向转换注册中心。

```rust
use sz_orm_core::type_handler::{TypeHandlerRegistry, DateTimeHandler, UuidHandler};
use sz_orm_core::Value;

let mut registry = TypeHandlerRegistry::new();
registry.register("datetime", Box::new(DateTimeHandler));
registry.register("uuid", Box::new(UuidHandler));

// 将字段绑定到指定 TypeHandler
registry.bind("created_at", "datetime");
registry.bind("user_uuid", "uuid");

// 读取：Value → Rust 类型
let parsed: String = registry.handle("created_at", &Value::DateTime("2026-07-19T10:00:00Z".into()))?;
// 写入：Rust 类型 → Value
let value = registry.to_value("user_uuid", &String::from("550e8400-e29b-41d4-a716-446655440000"))?;
// → Value::Uuid("550e8400-e29b-41d4-a716-446655440000")
```

#### 3.7.22 模块间协作矩阵

各模块可组合使用，典型协作关系：

| 场景 | 涉及模块 | 说明 |
|------|---------|------|
| 写入路径 | hooks + behaviors + dirty_attributes + accessors | 钩子→行为→脏字段→访问器/修改器→SQL |
| 读取路径 | queryable + result_map + type_handler + l2_cache | 行构造→ResultMap→TypeHandler→缓存 |
| 权限控制 | data_permission + guard + sql_safety | 拦截器→守卫→原语校验 |
| 关联加载 | entity_graph + find_with_related + join_dsl | 批量加载→JOIN→eager load |
| 缓存层 | l2_cache + cache + dirty_attributes | L2→L1→脏字段失效 |
| 迁移建表 | phinx_migration + migration + schema_gen | Phinx API→文件迁移→schema 生成 |
| 观察者 | observer + hooks + behaviors | 多套生命周期钩子协同 |
| 乐观锁 | optimistic_lock + dirty_attributes | 版本检查→仅更新脏字段 |
| 动态过滤 | dynamic_filter + data_permission | 全局 Filter+权限规则 |
| Plugin 链 | hydration_plugin + audit + observer | MyBatis 风格拦截器链 |

### 3.8 v4.0-v7.3 新增包使用说明

以下 29 个包为 v4.0 至 v7.3.0 期间新增，按类别分组。所有 feature gate 默认关闭（除非另注），需在 `Cargo.toml` 显式启用。核心 API 签名详见 [API 参考手册](sz-ormAPI参考.md)。

#### 3.8.1 性能诊断与优化

| 包 | 功能 | 核心 API | 启用方式 |
|----|------|---------|---------|
| sz-orm-adaptive | 运行时自适应查询路由：统计采集 + 自动分页/热缓存/慢查询标记，零依赖 sz-orm-core | `AdaptiveExecutor`、`AdaptiveConfig`、`ExecutionPath`、`QueryStats`、`AdaptiveQueryPlanner`、`ExecutionPlanCache` | feature `adaptive-query`；`llm-tuning`/`trend-prediction` 可选 |
| sz-orm-advisor | 查询优化顾问：规则引擎生成 6 类建议（AddIndex/DropIndex/UsePagination/EnableCache/RewriteQuery/AdjustPoolSize）+ 智能闭环 | `OptimizationAdvisor`、`OptimizationSuggestion`、`SuggestionType`、`IntelligenceLoop`、`ReplayValidator` | feature `query-advisor`；`query-intelligence-loop`/`index-advisor-deep` 可选 |
| sz-orm-explain | 跨方言 EXPLAIN 执行计划解析：全表扫描/缺失索引检测 + 计划回归比对 | `ExplainDialect`、`ExplainPlan`、`ScanType`、`parser_for` | feature `explain-analyzer`；`perf-baseline` 可选 |
| sz-orm-flamegraph | 查询性能火焰图：分阶段计时 + Brendan Gregg 折叠格式 + 自渲染 SVG | `Phase`、`QueryTracer`、`QueryPhaseTiming`、`FlameGraphBuilder`、`FlameStats`、`HotspotDetector`、`FlameDiff` | feature `query-flamegraph`（tracing 集成） |
| sz-orm-diagnosis | 慢查询自动诊断：阶段耗时比定位根因（PoolExhaustion/SqlInefficiency/LargeResultSet/BuildOverhead/MixedCause）+ 死锁检测 + 池泄漏检测 | `SlowQueryDiagnoser`、`DiagnosisReport`、`RootCause`、`ConnectionPoolDiagnoser`、`PoolLeakDetector`、`DeadlockDetector`、`BottleneckLocator` | feature `slow-query-diagnosis`；`llm-diagnosis`/`failure-prediction` 可选 |
| sz-orm-anomaly | 异常检测：指标采集（慢查询/错误率/连接池）+ 滑动窗口 + Welford 基线 + 突增/耗尽检测 + 告警去重 | `AnomalyDetector`、`AnomalyConfig`、`MetricCollector`、`SlidingWindow`、`Alert`、`AlertDedup`、`Severity` | feature `anomaly-detection` |
| sz-orm-parallel | 并行查询执行器：并发调度 + 四种合并策略 + 超时降级 + OLAP 向量化 | `ParallelExecutor`、`ParallelQueryScheduler`、`ParallelQueryConfig`、`MergeStrategy`、`FailureStrategy`、`ResultMerger`、`VectorizedExecutor` | feature `parallel-query`；`olap-vectorized` 可选 |
| sz-orm-stream | 异步流式结果集：游标分页 + keyset pagination + 背压控制 + 实时流处理 + CDC 同步 | `StreamResultSet`、`KeysetPaginator`、`StreamPaginator`、`AsyncBackpressureController`、`StreamBatchProcessor`、`ViewRefreshEngine`、`FlinkClient` | feature `stream-resultset`；`stream-processing`/`cdc-realtime-sync` 可选 |
| sz-orm-fusion | 多数据库融合查询（实验性）：缓存下推 + 搜索下推 + 主库回退 + 降级 + 多区域多活 | `FusionQuery`、`FusionPlanner`、`FusionExecutor`、`FusionOutcome`、`MemoryFusionCache`、`ConflictResolver`、`CdcSyncCoordinator` | feature `db-fusion`；`db-fusion-v2`/`multi-region` 可选 |
| sz-orm-bench | 基准对标工具：sz-orm vs SeaORM vs Diesel vs SQLx，P50/P95/P99 延迟 + 吞吐 + 内存 | `WorkloadType`、`FrameworkType`、`RealDbExecutor`、`run_workload_real` | bin `sz-orm-bench`；feature `real-bench` 连真实 DB |

#### 3.8.2 AI 与智能集成

| 包 | 功能 | 核心 API | 启用方式 |
|----|------|---------|---------|
| sz-orm-agent | AI Agent 自主数据库操作：perceive-decide-act 循环 + 工具调用 + 危险操作审批 + 检查点恢复 | `AgentDriver`、`DatabaseAgent`、`ApprovalGate`、`CheckpointManager`、`ToolRegistry`、`PermissionBoundary`、`WorkflowOrchestrator` | feature `agent` |
| sz-orm-ai-designer | LLM 驱动 Schema 设计：生成表结构/字段/关系/索引 + 迁移影响分析 + 反范式化建议 | `AiSchemaDesigner`、`SchemaDesign`、`TableDefinition`、`ColumnDefinition`、`MigrationImpactReport`、`DenormalizationAdvice` | feature `ai-schema-design` |
| sz-orm-ai-migration | LLM 驱动迁移脚本生成 + 源 ORM（Diesel/SeaORM/SQLx）解析与迁移报告 | `AiMigrationGenerator`、`MigrationScript`、`SourceOrmParser`、`DieselParser`、`SeaOrmParser`、`SqlxParser`、`MigrationReport` | feature `ai-migration-gen`；`eco-config` 启用源 ORM 解析 |
| sz-orm-nl-query | 自然语言查询管线：NL2SQL → 执行 → 可视化 → 洞察 + 多轮对话 + 方言渲染 | 模块 `pipeline`、`llm_generator`、`insight`、`visualizer`、`sql_explainer`、`history_learner`、`dialect_renderer` | feature `nl-query`；`nl2sql-deep`/`nl-query-visualizer` 可选 |
| sz-orm-mcp | MCP（Model Context Protocol）服务器：将 NL 查询 + SQL 执行暴露为 AI 工具，供 Claude/Cursor 调用 | `McpServer`、`StdioTransport` | feature `mcp` |
| sz-orm-model-ops | AI 模型运维：本地推理 + 路由 + 微调 + 评估 + A/B 测试 + vLLM/llama.cpp 后端 | 模块 `ab_test`、`evaluator`、`inference_opt`、`router`、`vllm`、`llamacpp` | feature `model-ops`；`model-ops-router`/`model-ops-vllm`/`model-ops-llamacpp` 可选 |
| sz-orm-multimodal | 多模态数据库交互：语音 + 图表 + ER 图 + 截图 + 草图 | 模块 `voice`、`chart`、`er_diagram`、`screenshot`、`sketch`、`dialog`、`fallback` | feature `multimodal`；`multimodal-voice`/`multimodal-vision`/`multimodal-er` 可选 |
| sz-orm-governance | AI 驱动数据治理：血缘 + 质量 + 合规 + 脱敏 + 成本核算 + 敏感发现 + SLA 违规追踪 | 模块 `lineage`、`quality_rule`、`compliance`、`data_catalog`、`masking_recommend`、`cost_accountant`、`sensitive_discoverer`、`sla_violation_tracker` | feature `governance`；`governance-lineage`/`governance-compliance`/`compliance-report`/`sla-monitor`/`cost-governance`/`sensitive-discover` 可选 |

#### 3.8.3 静态分析与 IDE 工具

| 包 | 功能 | 核心 API | 启用方式 |
|----|------|---------|---------|
| sz-orm-n1-lint | N+1 查询静态检测：syn 解析函数体 AST，检测循环内查询调用（for/while 内 `find_by_*`/`where_eq`） | `analyze_fn`、`scan_dir`、`N1Finding`、`N1Pattern`（QueryInLoop/ConditionalQueryInLoop/MissingEagerLoadHint） | feature `n1-lint`（由 `#[detect_n_plus_one]` 宏与 CLI `n1-lint` 命令启用） |
| sz-orm-lsp | VS Code 扩展 LSP 服务端：补全 + 悬停 + 诊断 + 跳转定义 | `LspServer`、`CompletionList`、`Hover`、`Diagnostic`、`DefinitionProvider`、`IncrementalDiagnostics`、`CodedDiagnostic` | bin `sz-orm-lsp` |
| sz-orm-studio | Web GUI 数据浏览器：axum HTTP 服务，表数据浏览/筛选/编辑/关系导航 | `WebGuiServer`、`ServerConfig`、`DataStore`、`TableInfo`、`TableRow`、`RelationInfo`、`EditRequest` | bin `sz-orm-studio`（端点：`GET /tables`、`GET /tables/:name/data`、`PUT /tables/:name/data/:id`、`GET /tables/:name/relations`） |
| sz-orm-designer | 可视化 Schema 设计器：图形化建表/改表/ER 图编辑/双向代码生成/索引设计/版本管理 | `SchemaDesigner`、`SchemaDesign`、`DesignTable`、`ErDiagramEditor`、`IndexDesigner`、`MigrationGenerator`、`SchemaVersioning`、`SchemaDesignerWebUI` | feature `schema-designer` |

#### 3.8.4 跨语言绑定

| 包 | 功能 | 核心 API | 启用方式 |
|----|------|---------|---------|
| sz-orm-cabi | C ABI FFI 导出层：为 Go/Java/C++/Python 提供统一 C 接口，暴露 Pool/Query/Transaction | `sz_orm_pool_new`、`sz_orm_pool_free`、`sz_orm_ping`、`sz_orm_query`、`sz_orm_execute`、`sz_orm_version`、`SzOrmPoolHandle`、`SzOrmErrorCode` | cdylib，默认编译 |
| sz-orm-cpp | C++ 绑定：经 extern C + C ABI 转发，C++ 侧头文件 `cpp/szorm.h` | `sz_orm_cpp_pool_new`、`sz_orm_cpp_pool_free`、`sz_orm_cpp_ping`、`sz_orm_cpp_query` | cdylib，依赖 sz-orm-cabi |
| sz-orm-go | Go 绑定：经 cgo/syscall 加载 DLL 调用 C ABI | `sz_orm_go_pool_new`、`sz_orm_go_pool_free`、`sz_orm_go_ping`、`sz_orm_go_query` | cdylib，依赖 sz-orm-cabi |
| sz-orm-java | Java JNI 绑定：JNI 入口转发到 C ABI | `Java_sz_1orm_1java_SzOrmPool_poolNew`、`poolFree`、`ping`、`query` | cdylib，依赖 sz-orm-cabi + jni 0.22 |
| sz-orm-js | JavaScript/Node.js 绑定（napi-rs）：Model/QueryBuilder/Pool/Transaction/Batch/Migration | `QueryBuilderEnhanced`、`PoolConfigBuilder`、`BatchInsertBuilder`、`BatchUpdateBuilder`、`MigrationTool`、`ModelDefinition` | cdylib（napi-rs），独立 0.1.0 版本线 |
| sz-orm-python | Python 绑定（PyO3）：Model/ActiveModel/QueryBuilder/Pool/Transaction/Repository/Hooks/Observer/Paginator | `PyModel`、`PyActiveModel`、`PyQueryBuilder`、`PyPool`、`PyTransaction`、`PyRepository`、`PyHooks`、`PyObserver`、`PyPaginator` | cdylib（PyO3），独立 0.1.0 版本线 |

#### 3.8.5 图查询

| 包 | 功能 | 核心 API | 启用方式 |
|----|------|---------|---------|
| sz-orm-graph | Neo4j 图数据库支持：Bolt 连接池 + 参数化 Cypher + 类型化映射 + 声明式建模 + 社区检测 + 路径分析 | `GraphPool`、`GraphConnection`、`CypherQueryBuilder`、`CypherValidator`、`GraphResult`、`InMemoryGraphEngine`、`NodeMapper`、`LabelPropagation`、`PathAnalyzer`、`GraphStats` | 核心默认可用；`graph-query-deep`（联合投影）/`graph-traversal`（遍历 DSL）可选 |

---

## 三.5、Feature Gate 使用指南（v7.3.0 + v7.4.0）

v7.3.0 新增 10 个 feature gate，覆盖四大方向。其中 **3 个纯增益 feature gate 默认启用**，其余 7 个需在 `Cargo.toml` 中显式声明。v7.4.0 不新增 feature gate，在既有 feature gate 下扩展能力。

### feature gate 总览

| feature gate | 所属包 | 方向 | 默认 | 功能 |
|---|---|---|---|---|
| `perf-accel` | sz-orm-core | 性能极致优化 | ✅ 启用 | SIMD 向量化 + 零拷贝 + 并行预热 + 计划缓存 |
| `ha-events` | sz-orm-health | 企业级高可用 | ✅ 启用 | 高可用事件总线 |
| `health-subitems` | sz-orm-health | 企业级高可用 | ✅ 启用 | 5 子项健康检查 |
| `auto-failover` | sz-orm-core | 企业级高可用 | ❌ 关闭 | 探活驱动故障转移 + 错误率熔断 |
| `limit-queue-timeout` | sz-orm-limit | 企业级高可用 | ❌ 关闭 | 限流排队超时 |
| `tracing-db-attrs` | sz-orm-tracing | 企业级高可用 | ❌ 关闭 | OTLP db.* 属性追踪 |
| `ai-config` | sz-orm-ai | AI 深度集成 | ❌ 关闭 | AI 配置聚合 + 决策结果 |
| `ann-accel` | sz-orm-vector | AI 深度集成 | ❌ 关闭 | 向量 ANN 加速 |
| `eco-config` | sz-orm-core | 生态扩展 | ❌ 关闭 | 生态配置聚合 |
| `warp-adapt` | sz-orm-axum | 生态扩展 | ❌ 关闭 | warp 中间件适配层 |

### 启用方式

```toml
[dependencies]
# 默认已启用 perf-accel + ha-events + health-subitems，无需额外配置
sz-orm-core = "7.4"
sz-orm-health = "7.4"

# 按需启用其他 feature gate
sz-orm-core = { version = "7.4", features = ["auto-failover", "eco-config"] }
sz-orm-limit = { version = "7.4", features = ["limit-queue-timeout"] }
sz-orm-tracing = { version = "7.4", features = ["tracing-db-attrs"] }
sz-orm-ai = { version = "7.4", features = ["ai-config"] }
sz-orm-vector = { version = "7.4", features = ["ann-accel"] }
sz-orm-axum = { version = "7.4", features = ["warp-adapt"] }
```

### 核心 API 速查

| feature gate | 核心 API | 位置 | 功能 |
|---|---|---|---|
| `perf-accel` | `PerfConfig` / `batch_filter_f32` / `ZeroCopyTypeRegistry` / `prewarm_parallel` / `fingerprint_with_types` | `lib.rs:753` / `simd.rs:284` / `zero_copy_pipeline.rs:354` | SIMD 加速 + 零拷贝 + 预热 + 计划缓存 |
| `auto-failover` | `HaConfig` / `AutoFailoverCoordinator` / `ErrorRateCircuitBreaker` | `lib.rs:1048` / `rw_split_enhanced.rs:479` / `circuit_breaker.rs:347` | 故障转移 + 熔断 |
| `ha-events` | `HaEventBus` / `HaEvent` / `HaEventSubscriber` | `health/lib.rs:2014` | 事件发布/订阅 |
| `health-subitems` | `HealthSubItemChecker` / `HealthReportV2` | `health/advanced.rs:1305` | 5 子项健康检查 |
| `limit-queue-timeout` | `QueueTimeoutLimiter` / `QueueStrategy` | `limit/lib.rs:1659` | 排队超时限流 |
| `tracing-db-attrs` | `span_for_query` | `tracing/lib.rs:2165` | OTLP db.* 属性 |
| `ai-config` | `AiConfig` / `RewritePath` / `AnnIndexType` / `AiDecision` | `ai_config.rs:71` | AI 配置聚合 |
| `ann-accel` | `AnnAccelerated` / `AnnSearchResult` | `vector/lib.rs:252` | ANN 加速检索 |
| `eco-config` | `EcoConfig` / `WebFramework` / `SourceOrm` | `lib.rs:1239` | 生态配置聚合 |
| `warp-adapt` | `WarpAdapter` / `WarpMiddleware` | `warp.rs:66` | warp 中间件适配 |

### 使用示例

```rust
// perf-accel（默认启用）：SIMD 批量过滤
use sz_orm_core::batch_filter_f32;
let data = vec![1.0, 2.0, 3.0, 4.0, 5.0];
let mask = batch_filter_f32(&data, 3.0, sz_orm_core::SimdCmpOp::GreaterThan);
assert_eq!(mask, vec![false, false, false, true, true]);

// auto-failover（需启用）：故障转移配置
use sz_orm_core::{HaConfig, FailoverConfig, FailbackStrategy};
let ha_config = HaConfig::builder()
    .failover_enabled(true)
    .failover(FailoverConfig {
        primary_url: "postgres://primary:5432/db".into(),
        replica_url: "postgres://replica:5432/db".into(),
        probe_interval: std::time::Duration::from_secs(1),
        probe_failure_threshold: 3,
        failback_strategy: FailbackStrategy::Manual,
    })
    .build()?;

// ai-config（需启用）：AI 配置
use sz_orm_ai::{AiConfig, RewritePath, AnnIndexType};
let ai_config = AiConfig {
    rewrite_enabled: true,
    rewrite_path: RewritePath::Hybrid,
    index_advisor_enabled: true,
    nl2sql_enabled: true,
    nl2sql_multi_turn: true,
    vector_ann_index: AnnIndexType::Hnsw,
    vector_recall_threshold: 0.9,
};
```

### 生产调用点 + 端到端测试

| feature gate | 生产示例 | 端到端测试 |
|---|---|---|
| `perf-accel` | `examples/src/bin/perf_accel_demo.rs` | `tests/perf_e2e.rs` |
| `auto-failover` | `ha_failover_demo.rs` | `tests/failover_e2e.rs` |
| `ha-events` | `ha_failover_demo.rs` | `tests/ha_event_bus.rs` |
| `health-subitems` | `ha_failover_demo.rs` | `tests/health_subitems.rs` |
| `limit-queue-timeout` | `ha_failover_demo.rs` | `tests/limit_e2e.rs` |
| `tracing-db-attrs` | `ha_failover_demo.rs` | `tests/tracing_e2e.rs` |
| `ai-config` | `ai_integration_demo.rs` | `tests/ai_config.rs` |
| `ann-accel` | `ai_integration_demo.rs` | `tests/ann_e2e.rs` |
| `eco-config` | `eco_extension_demo.rs`, | `tests/eco_config.rs` |
| `warp-adapt` | `eco_extension_demo.rs` | `tests/warp_adapt.rs` |

---

## 三.6、v7.4.0 新增能力使用指南

v7.4.0 在既有 feature gate 下扩展三大方向能力。以下每项附生产调用点 `file:line` 证据，标注"需手动接入"的组件未自动注入主流程。

### 3.6.1 真实 DB 基准对标深化（sz-orm-bench）

#### PostgreSQL 18 真实后端

`DbBackend::Postgres` 变体支持连接 PostgreSQL 18 执行真实基准测试。

- 定义：[packages/sz-orm-bench/src/lib.rs:82](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/lib.rs#L82)
- CLI 入口：[packages/sz-orm-bench/src/main.rs:174](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/main.rs#L174)（`--db-backend postgres`）
- 连接验证：[packages/sz-orm-bench/src/lib.rs:571](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/lib.rs#L571)

```bash
# 运行 PostgreSQL 真实基准
cargo run -p sz-orm-bench -- --db-backend postgres --db-url "postgres://postgres:test123@127.0.0.1:5432/sz_orm_test"
```

#### 回归基线持久化对比

`RegressionBaseline` 支持将基准结果保存为 JSON 文件，后续运行时加载对比检测回归。

- 定义：[packages/sz-orm-bench/src/regression_baseline.rs:14](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/regression_baseline.rs#L14)
- `save_to_file()`：[regression_baseline.rs:71](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/regression_baseline.rs#L71)
- `load_from_file()`：[regression_baseline.rs:80](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/regression_baseline.rs#L80)
- **需手动接入**：CLI 未自动调用，用户在基准测试代码中按需调用

```rust
use sz_orm_bench::regression_baseline::RegressionBaseline;

// 保存基线
let baseline = RegressionBaseline::new();
baseline.save_to_file("baseline_v7.4.0.json")?;

// 加载并对比
let loaded = RegressionBaseline::load_from_file("baseline_v7.4.0.json")?;
```

##### 基线判读边界（防误用，引用 E3-TAIL 报告 4.4）

正式基线的采集与判读须遵守四条边界（源：[docs/assessment/e3-tail-release-baseline.md §4.4](docs/assessment/e3-tail-release-baseline.md)，2026-12-29 release 空载基线 `e3tail-release-20261229-idle`）：

1. **单机单后端口径**：基线 = SQLite 单机空载窗数据；MySQL/PG 联网后端绝对值受网络 RTT 与 server 状态主导，不适用本基线判退化。
2. **跨机器绝对值无效**：基线绑定采集机器（Xeon E5-2640 v4 共享虚拟化宿主，env cpu_cores=40 口径）；换机器引用绝对值前必须先重采。
3. **回归判定只认相对判据**：P95 退化 ≥10% 门禁（`--compare-baseline`），不认绝对值升降。
4. **采集窗背景绑定基线名**：基线名内含采集窗背景（如 `-idle`）；若在重负载窗口跑 compare，须先复跑 baseline 或如实登记背景差异。

#### SIMD 真实 DB 对比

`SimdComparisonResult::run_real()` 在真实 DB 上执行 SIMD 向量化对比基准。

- 定义：[packages/sz-orm-bench/src/real_db.rs:902](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/real_db.rs#L902)
- **需手动接入**：需真实 DB 连接，在测试中调用

#### 多框架对标编排

`run_workload_real_multi_framework()` 编排多框架（sz-orm / Diesel / SeaORM）真实 DB 对标。

- 定义：[packages/sz-orm-bench/src/real_db.rs:1001](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/real_db.rs#L1001)
- **需手动接入**：需真实 DB 连接 + Diesel feature gate

### 3.6.2 AI 能力深化（sz-orm-ai）

#### 3 条新改写规则

v7.4.0 新增 3 条查询改写规则，在 `RewriteEngine::new()` 中自动注册：

| 规则 | 变体 | 定义位置 | 说明 |
|------|------|----------|------|
| `LimitPushdownRule` | `LimitPushdown` | [rewrite_advisor.rs:600](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L600) | 将 LIMIT 下推到子查询 |
| `ConstantFoldingRule` | `ConstantFolding` | [rewrite_advisor.rs:645](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L645) | 编译期常量折叠 |
| `ColumnPruningRule` | `ColumnPruning` | [rewrite_advisor.rs:690](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L690) | 裁剪无用列投影 |

- TransformType 变体定义：[rewrite_advisor.rs:32-36](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L32)
- 注册入口：[rewrite_advisor.rs:779-781](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L779)

```rust
use sz_orm_ai::RewriteEngine;

let engine = RewriteEngine::new(); // 自动注册 7 条规则（含 3 条新规则）
let result = engine.rewrite(&sql, &dialect)?;
```

#### 等价性验证

`verify_equivalence_on_db()` 在真实 DB 上验证改写前后 SQL 结果等价性。

- 定义：[rewrite_advisor.rs:1037](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L1037)
- `DbExecutor` trait：[rewrite_advisor.rs:981](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L981)
- `EquivalenceVerificationResult`：[rewrite_advisor.rs:988](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L988)
- **需手动接入**：改写引擎主流程未自动调用，用户在改写后按需验证

```rust
use sz_orm_ai::verify_equivalence_on_db;

let result = verify_equivalence_on_db(&original_sql, &rewritten_sql, &db_executor).await?;
if result.is_equivalent {
    println!("改写验证通过");
}
```

#### 索引推荐偏差回填

`IndexRecommendation` 新增 `actual_benefit_deviation` 字段，`record_actual_benefit()` 方法回填实际收益偏差。

- 字段定义：[index_advisor.rs:355](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/index_advisor.rs#L355)
- `record_actual_benefit()`：[index_advisor.rs:362](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/index_advisor.rs#L362)
- **需手动接入**：DBA 在索引上线后手动回填实际收益

```rust
// 索引上线后回填实际收益
recommendation.record_actual_benefit(actual_benefit);
let deviation = recommendation.actual_benefit_deviation; // Option<f64>
```

#### NL2SQL 注入过滤

`Nl2sqlResult` 新增 `injection_filtered` 字段，`enforce_injection_filter()` 函数强制过滤注入风险。

- 字段定义：[nl2sql.rs:242](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/nl2sql.rs#L242)
- `enforce_injection_filter()`：[nl2sql.rs:250](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/nl2sql.rs#L250)
- **需手动接入**：NL→SQL 生成主流程未自动调用，用户在生成后按需过滤

```rust
use sz_orm_ai::enforce_injection_filter;

let mut result = nl2sql_engine.translate(&natural_language)?;
enforce_injection_filter(&mut result);
if result.injection_filtered {
    println!("检测到注入风险，已过滤");
}
```

### 3.6.3 性能优化深化（sz-orm-core）

#### BorrowedValue 4 新变体

零拷贝值枚举新增 4 个变体，扩展类型覆盖范围：

| 变体 | 定义位置 | L2 缓存处理 |
|------|----------|-------------|
| `DecimalBytes` | [value_borrowed.rs:60](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/value_borrowed.rs#L60) | [l2_cache.rs:2887](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/l2_cache.rs#L2887) |
| `JsonBytes` | [value_borrowed.rs:62](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/value_borrowed.rs#L62) | [l2_cache.rs:2888](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/l2_cache.rs#L2888) |
| `BytesRef` | [value_borrowed.rs:64](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/value_borrowed.rs#L64) | [l2_cache.rs:2889](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/l2_cache.rs#L2889) |
| `DateTimeInt` | [value_borrowed.rs:66](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/value_borrowed.rs#L66) | [l2_cache.rs:2890](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/l2_cache.rs#L2890) |

#### 批量获取连接 `acquire_batch`

`Pool::acquire_batch(n)` 一次性获取 n 个连接，减少反复 acquire 的开销。

- 定义：[pool.rs:1587](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/pool.rs#L1587)
- **需手动接入**：查询执行路径未自动调用，用户在批量操作时按需调用

```rust
let conns = pool.acquire_batch(10).await?; // 一次获取 10 个连接
for conn in conns {
    // 并行执行批量操作
}
```

#### PlanCache LRU-K(K=2)

查询计划缓存升级为 LRU-K(K=2) 算法，支持自适应容量调整。

| 能力 | 定义位置 | 说明 |
|------|----------|------|
| `access_counts` 字段 | [plan_cache.rs:462](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/plan_cache.rs#L462) | 记录第 K 次访问时间 |
| `adjust_capacity()` | [plan_cache.rs:871](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/plan_cache.rs#L871) | 根据命中率自适应调整容量 |
| `parse_hit_rate()` | [plan_cache.rs:854](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/plan_cache.rs#L854) | 获取解析计划命中率 |

- **需手动接入**：PlanCache 组件需用户手动创建并接入查询路径

```rust
use sz_orm_core::PlanCache;

let mut cache = PlanCache::new(1000); // 容量 1000
// ... 执行查询后缓存计划 ...
cache.adjust_capacity(); // 根据命中率自动调整
let hit_rate = cache.parse_hit_rate();
```

#### SIMD chunks_exact(8) 优化

`batch_compare_eq` 和 `batch_compare_in` 使用 chunks_exact(8) 分块处理 + 二分查找优化。

- `batch_compare_eq`：[simd.rs:130](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/simd.rs#L130)（chunks_exact(8) 在 simd.rs:132）
- `batch_compare_in`：[simd.rs:161](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/simd.rs#L161)（二分查找在 simd.rs:172）
- **需手动接入**：SIMD 批量比较函数未自动接入查询过滤路径，用户在批量过滤场景按需调用

#### PerfMetrics 全局单例

`PerfMetrics` 提供全局单例性能指标采集，支持 Prometheus 格式导出。

- 模块声明：[lib.rs:640](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/lib.rs#L640)
- `PerfMetrics` 结构体：[perf_metrics.rs:11](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/perf_metrics.rs#L11)
- `PerfMetrics::global()`：[perf_metrics.rs:27](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/perf_metrics.rs#L27)
- `PerfMetricsSnapshot`：[perf_metrics.rs:169](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/perf_metrics.rs#L169)
- **需手动接入**：全局单例未被业务路径自动采集，用户在关键路径按需调用

```rust
use sz_orm_core::perf_metrics::PerfMetrics;

let metrics = PerfMetrics::global();
metrics.record_pool_acquire();   // 记录一次连接池获取（真实 API 示例）
let snapshot = metrics.snapshot();
let prometheus_text = snapshot.to_prometheus();
```

### 3.6.4 QueryBuilder 选择指南（合并自 query-builder-guide.md）

SZ-ORM 提供两个查询构造器，适用于不同场景：

| 查询构造器 | 路径 | 风格 | 类型安全 |
|-----------|------|------|----------|
| `QueryBuilder<M>` | [packages/sz-orm-core/src/query.rs:36](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/query.rs#L36) | ActiveRecord 风格，绑定 Model | 编译期校验 |
| `Query` | [packages/sz-orm-query-builder/src/lib.rs:53](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-query-builder/src/lib.rs#L53) | sea-query 风格，独立 SQL 构造 | 运行时校验 |

**推荐方案**：保持两个 QueryBuilder 独立（方案 B），对 `sz-orm-query-builder` 添加 `#[deprecated]` 渐进标注。

**适用场景**：
- 标准 CRUD / 类型安全 / 软删除 / 多租户 / N+1 检测 → `QueryBuilder<M>`
- 复杂 SQL（UNION/CTE/窗口函数）/ 跨 ORM 使用 / 动态 SQL / 报表统计 → `Query`
- **最佳实践**：混合使用，各取所长

```rust
// 标准 CRUD 用 QueryBuilder<M> 构造参数化 SQL，再由连接执行
use sz_orm_core::{get_dialect, DbType, QueryBuilder, Value};
let (sql, params) = QueryBuilder::<User>::new(get_dialect(DbType::PostgreSQL)?)
    .table("users")
    .where_eq("id", Value::I64(1))
    .build_select_with_params();
// 执行：let rows = conn.query_with_params(&sql, &params).await?;

// 复杂报表用独立查询构建器（11.0.0 起门面 Query 已移除，直接用 SelectQuery::new()）
use sz_orm_query_builder::SelectQuery;
let report_sql = SelectQuery::new()
    .column("DATE(created_at)")
    .column("COUNT(*)")
    .from("orders")
    .group_by("DATE(created_at)")
    .to_sql(DbType::MySQL)?;
```

### 3.6.5 Typed Relation 编译期关联（合并自 typed-relation-guide.md）

`typed_relation` 模块提供编译期类型安全的关联查询，通过关联类型约束在编译期校验外键类型匹配。三种关联类型均为 ZST（零大小类型），零运行时开销。需启用 `typed-relation` feature gate。

```toml
[dependencies]
sz-orm-core = { version = "7.4", features = ["typed-relation"] }
```

```rust
use sz_orm_core::typed_relation::{TypedTable, BelongsTo, HasMany, RelationQuery};

struct UsersTable;
impl TypedTable for UsersTable {
    const NAME: &'static str = "users";
    type PrimaryKey = i64;
    type ForeignKey = ();
}

struct PostsTable;
impl TypedTable for PostsTable {
    const NAME: &'static str = "posts";
    type PrimaryKey = i64;
    type ForeignKey = i64; // user_id
}

// 编译期校验 PostsTable::ForeignKey == UsersTable::PrimaryKey
type PostsBelongToUsers = BelongsTo<PostsTable, UsersTable>;
let q = RelationQuery::<PostsBelongToUsers>::new();
let sql = q.join_sql(); // => "JOIN users ON posts.user_id = users.id"
```

**Escape Hatch**：复杂关联（多态 MorphMany/MorphTo、动态关联）回退到 `EagerLoader`。

## 四、常见场景示例

### 4.1 CRUD

```rust
use sz_orm_core::*;
use std::collections::HashMap;

let dialect = get_dialect(DbType::PostgreSQL).unwrap();

// Create
let mut data = HashMap::new();
data.insert("name".to_string(), Value::String("Alice".into()));
data.insert("age".to_string(), Value::I64(25));
let insert = QueryBuilder::<User>::new(get_dialect(DbType::PostgreSQL).unwrap())
    .table("users").build_insert(&data);

// Read
let select = QueryBuilder::<User>::new(get_dialect(DbType::PostgreSQL).unwrap())
    .table("users").select(vec!["id", "name"])
    .where_between("age", Value::I64(18), Value::I64(30))
    .where_in("status", vec![Value::String("active".into())])
    .page(2, 20)               // 第 2 页，每页 20 条
    .build_select();

// Update
let update = QueryBuilder::<User>::new(get_dialect(DbType::PostgreSQL).unwrap())
    .table("users").where_eq("id", Value::I64(1)).build_update(&data);

// Delete
let delete = QueryBuilder::<User>::new(dialect)
    .table("users").where_eq("id", Value::I64(1)).build_delete();

// 聚合
let count = QueryBuilder::<User>::new(get_dialect(DbType::PostgreSQL).unwrap())
    .table("users").where_eq("status", Value::String("active".to_string())).build_count();
```

### 4.2 事务

```rust,no_run
use sz_orm_core::*;
use std::time::Duration;

let opts = TransactOptions::default()
    .with_isolation(IsolationLevel::Serializable)
    .with_timeout(Duration::from_secs(30));

let mut tx = Transaction::new(conn, opts);
tx.execute("UPDATE account SET balance = balance - 100 WHERE id = 1").await?;
let sp = tx.savepoint().await?;                    // SAVEPOINT sp_N
match tx.execute("UPDATE account SET balance = balance + 100 WHERE id = 2").await {
    Ok(_) => tx.release_savepoint(&sp).await?,
    Err(e) => { tx.rollback_to_savepoint(&sp).await?; return Err(e); }
}
tx.commit().await?;

// 多事务管理
let mgr = TransactionManager::new();
mgr.begin("tx1", conn2, TransactOptions::default()).await?;
mgr.commit("tx1").await?;
```

### 4.3 连接池

```rust,no_run
use sz_orm_core::*;

let config = PoolConfigBuilder::new()
    .max_size(100)          // 最大连接数（默认 DEFAULT_MAX_SIZE = 100）
    .min_idle(10)           // 最小空闲连接（默认 5）
    .acquire_timeout(30)    // 获取超时秒（默认 30）
    .idle_timeout(600)      // 空闲超时秒（默认 600）
    .max_lifetime(1800)     // 最大生命周期秒（默认 1800）
    .build()?;              // 配置非法时返回 PoolError::InvalidConfig

let pool = Pool::new(config, factory)?;
let conn = pool.acquire().await?;    // 带超时获取
pool.release(conn).await;            // 归还
let status = pool.status().await;    // PoolStatus { idle, active, max, min }
pool.reap_idle().await;              // 主动回收空闲连接
pool.close_all().await;              // 关闭池，拒绝新 release
```

### 4.4 迁移

```rust,no_run
use sz_orm_core::*;
use std::path::PathBuf;

// 文件命名约定：<version>_<name>_up.sql / <version>_<name>_down.sql
let resolver = FileMigrationResolver::new(PathBuf::from("./migrations"));
let migrations = resolver.resolve(DbType::MySQL)?;

let mut migrator = Migrator::new(MigrationContext::default())
    .add_migrations(migrations);
migrator.migrate().await?;          // 执行所有待迁移
migrator.up(Some("003")).await?;    // 迁移到指定版本
migrator.down(Some("001")).await?;  // 回滚到指定版本
migrator.rollback("002").await?;    // 回滚单个迁移
migrator.reset().await?;            // 全部回滚并重新执行
let p = migrator.progress();        // MigrationProgress { total, applied, pending }

// SchemaBuilder 程序化建表
let ddl = SchemaBuilder::new("users")
    .add_column(ColumnDef::new("id", "INT").not_null().auto_increment())
    .add_column(ColumnDef::new("name", "VARCHAR").length(255).not_null())
    .add_index(IndexDef::new("idx_name", vec!["name"]).unique())
    .add_foreign_key(ForeignKeyDef::new("fk_role", "role_id", "roles", "id").on_delete("CASCADE"))
    .build(DbType::MySQL);
```

### 4.5 查询构建 + 校验

```rust
use sz_orm_core::*;

let builder = QueryBuilder::<User>::new(get_dialect(DbType::MySQL).unwrap())
    .table("users")
    .select(vec!["id", "name"])
    .join_left("profiles", "users.id", "profiles.user_id")
    .group_by("status")
    .having("COUNT(*) > 5");

builder.validate()?;                 // 校验 SELECT：语法/注入/括号平衡/标识符
let sql = builder.build_select();    // 校验通过后再生成
```

### 4.6 真实数据库端到端（MySQL 示例）

```rust,no_run
use sz_orm_core::{Pool, PoolConfigBuilder};
use sz_orm_sqlx::{MySqlPoolHandle, SqlxMySqlConnectionFactory};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let handle = MySqlPoolHandle::connect(
        "mysql://root:<your-password>@127.0.0.1:3306/sz_orm_test"
    ).await?;
    let factory = Arc::new(SqlxMySqlConnectionFactory::new(Arc::new(handle)));
    let pool = Pool::new(PoolConfigBuilder::new().max_size(20).build()?, factory)?;

    let mut conn = pool.acquire().await?;
    conn.execute("CREATE TABLE IF NOT EXISTS t (id INT PRIMARY KEY)").await?;
    conn.execute("INSERT INTO t VALUES (1)").await?;
    let rows = conn.query("SELECT id FROM t").await?;
    println!("{} rows", rows.len());
    Ok(())
}
```

---

## 五、数据库支持说明

| 数据库 | Dialect 实现 | 占位符 | 分页语法 | 标识符引用 | 真实连接 |
|--------|-------------|--------|----------|-----------|---------|
| MySQL 8+/9.x | `MySqlDialect` | `?` | `LIMIT n OFFSET m` | 反引号 `` ` `` | ✅ sz-orm-sqlx |
| PostgreSQL 14+/18 | `PostgresDialect` | `$1, $2, ...` | `LIMIT n OFFSET m` | 双引号 `"` | ✅ sz-orm-sqlx |
| SQLite 3.35+ | `SqliteDialect` | `?` | `LIMIT n OFFSET m` | 双引号 `"` | ✅ sz-orm-sqlx |
| Oracle 23ai | `OracleDialect` | `:1, :2, ...` | `OFFSET n ROWS FETCH NEXT m ROWS ONLY` | 双引号 `"` | ✅ sz-orm-oracle |
| SQL Server | `MssqlDialect` | `@p1, @p2, ...` | `OFFSET n ROWS FETCH NEXT m ROWS ONLY` | 方括号 `[]` | ✅ sz-orm-mssql |
| MariaDB | MySQL 兼容 | `?` | `LIMIT n OFFSET m` | 反引号 `` ` `` | ✅ dialect 级 |
| TiDB | MySQL 兼容 | `?` | `LIMIT n OFFSET m` | 反引号 `` ` `` | ✅ dialect 级 |
| OceanBase | MySQL 兼容 | `?` | `LIMIT n OFFSET m` | 反引号 `` ` `` | ✅ dialect 级 |
| Kingbase | PG 兼容 | `$1, $2, ...` | `LIMIT n OFFSET m` | 双引号 `"` | ✅ dialect 级 |
| PolarDB | PG 兼容（PolarDB for PostgreSQL）；PolarDB-X（MySQL 族）请选 `DbType::MySQL` | `$1` | `LIMIT n OFFSET m` | 双引号 `"` | ✅ dialect 级 |
| GaussDB | PG 兼容 | `$1, $2, ...` | `LIMIT n OFFSET m` | 双引号 `"` | ✅ dialect 级 |
| Dameng | Oracle 兼容 | `:1, :2, ...` | `OFFSET n ROWS FETCH NEXT m ROWS ONLY` | 双引号 `"` | ✅ dialect 级 |
| GBase | Informix 兼容 | `?` | `SKIP n FIRST m` | 双引号 `"` | ✅ dialect 级 |
| Db2 | `Db2Dialect` | `?` | `OFFSET n ROWS FETCH NEXT m ROWS ONLY` | 双引号 `"` | ✅ dialect 级 |
| ClickHouse | `ClickHouseDialect` | `?` | `LIMIT m OFFSET n` | 反引号 `` ` `` | ✅ dialect 级 |
| pgvector 扩展 | - | `vector(dim)` 类型 | `<->` / `<=>` / `<#>` 距离操作符 | - | ✅ sz-orm-vector（feature `real-pg`） |

每个方言负责：标识符引用风格、字符串转义、分页语法、JSON 提取、全文搜索、布尔转整数、自增关键字。

**pgvector 支持**：PostgreSQL 14+ 可通过 `CREATE EXTENSION vector` 启用 pgvector 扩展。sz-orm-vector 的 `RealPgVectorStore` 自动处理 `vector(dim)` 类型列的创建和查询，支持 cosine、euclidean（L2）、dot-product（IP）三种距离度量。v7.3.0 新增 `ann-accel` feature gate 提供 ANN 加速检索（HNSW/IVF/量化），召回率 ≥ 90%，租户隔离过滤。

通过 `get_dialect(DbType::MySQL)` 获取方言实例；`DbType` 共 20+ 种枚举，并提供 `as_str()`、`from_str()`、`supports_schema()`、`supports_transaction()`、`supports_foreign_key()`、`default_port()` 等能力查询方法。

---

## 六、性能优化建议

1. **连接池调参**：高并发场景将 `max_size` 设为 CPU 核数 × 2～4；`min_idle` 保持日常均值，避免冷启动建连开销；`max_lifetime` 小于数据库 `wait_timeout`，防止拿到已被服务端断开的连接。
2. **批量写入**：使用 `DEFAULT_BATCH_SIZE`（1000）分批 INSERT；10 万行批量插入实测 SQLite 72 万行/s、PG 26.8 万行/s、MySQL 14.5 万行/s。
3. **只选必要列**：`select(vec!["id", "name"])` 而非 `SELECT *`，减少网络与解码开销。
4. **分页深翻页**：大 offset 场景改用主键游标（`where_gt("id", last_id)` + `limit(n)`），避免 `OFFSET` 扫描放大。
5. **校验前置**：开发/测试环境开启 `validate()` 与 `sql_string!`；生产热路径可在构建期完成校验后直接使用生成的 SQL。
6. **事务最小化**：事务内只放必须原子执行的语句；长事务会占用池连接并阻塞空闲回收。
7. **缓存复用**：热点读使用 `MultiLevelCache`（内存 L1 + 外部 L2），设置合理 TTL。
8. **空闲回收**：低流量时段调用 `reap_idle()` 主动释放空闲连接，降低数据库句柄压力。
9. **JSON 字段查询**：使用 `JsonQuery` 链式构建跨方言 JSON 查询，避免手写方言特化 SQL；高频 JSON 字段考虑生成列 + 索引。
10. **关联加载**：1:1/N:1 用 `find_with_related_join`；1:N 用 `find_with_related_eager_sql` 避免行膨胀；大数据量用 `find_with_related_subquery`。
11. **分布式事务选型**：同构数据库用 2PC（`DtxManager`）；异构系统用 TCC（`TccCoordinator`）；长流程业务用 Saga（`Saga`）；跨分片原子写入用 `CrossShardCoordinator`。
12. **pgvector 向量搜索**：对 embedding 列创建 ivfflat 索引（`CREATE INDEX ON vectors_{name} USING ivfflat (embedding vector_cosine_ops)`），大规模向量搜索性能提升 10-100 倍。
13. **NL→SQL 使用建议**：SimpleNl2SqlEngine 适合固定模板场景（零延迟、零成本）；OpenAINl2SqlEngine 适合灵活查询，但需缓存常见查询模式以降低成本。
14. **AI 安全**：使用 NL→SQL 时必须启用 `validate()` 安全检查，禁止直接将 LLM 输出作为 SQL 执行。
15. **v7.4.0 批量获取连接**：高并发批量操作场景使用 `Pool::acquire_batch(n)` 一次性获取 n 个连接（[pool.rs:1587](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/pool.rs#L1587)），减少反复 acquire 的锁竞争开销。
16. **v7.4.0 PlanCache LRU-K**：查询计划缓存使用 LRU-K(K=2) 算法（[plan_cache.rs:462](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/plan_cache.rs#L462)），比 LRU-1 更精准识别热查询；定期调用 `adjust_capacity()` 自适应调整容量。
17. **v7.4.0 SIMD 批量比较**：大批量等值/IN 过滤场景使用 `batch_compare_eq` / `batch_compare_in`（[simd.rs:130](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/simd.rs#L130)），chunks_exact(8) 分块 + 二分查找优化。
18. **v7.4.0 PerfMetrics 指标采集**：关键路径接入 `PerfMetrics::global()` 全局单例（[perf_metrics.rs:27](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/perf_metrics.rs#L27)），支持 Prometheus 格式导出，配合 Grafana 监控。
19. **v7.4.0 回归基线对比**：CI 中使用 `RegressionBaseline` 保存/加载基准基线（[regression_baseline.rs:14](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-bench/src/regression_baseline.rs#L14)），自动检测性能回归。

---

## 七、故障排除

| 症状 | 可能原因 | 处理 |
|------|---------|------|
| `PoolError::Exhausted` (PL001) | 池满且均有活跃连接 | 增大 `max_size`；检查连接是否泄漏（未 `release`） |
| `PoolError::Timeout` (PL002) | `acquire_timeout` 过短或慢查询堆积 | 增大超时；排查慢 SQL；确认事务及时提交 |
| `PoolError::InvalidConfig` (PL005) | `min_idle > max_size` 等非法配置 | `PoolConfigBuilder::build()` 会校验，按错误信息调整 |
| `DbError::ConnectionRefused` (DB003) | 数据库未启动/端口错误 | 核对 URL 与端口（MySQL 3306 / PG 5432 / Oracle 1521） |
| `DbError::ConstraintViolation` (DB014) | 违反唯一/外键约束 | 检查插入数据；该错误 `is_retryable() = false`，不要重试 |
| `sql_string!` 编译失败 | SQL 语法错误、注入模式、参数个数不符 | 按编译错误提示修正 SQL 字面量或 `params:` 数量 |
| `validate()` 返回 `InjectionDetected` | 命中 12 种注入模式 | 改用参数绑定，不要拼接用户输入 |
| 真实 DB 测试被跳过 | 测试标记 `#[ignore]`，默认不运行 | `cargo test -- --ignored`，并确认本机 DB 已启动 |
| 云服务测试失败 | 未启用 feature 或未启动服务 | 例：`cargo test -p sz-orm-mqtt --features real-broker -- --ignored` |
| MySQL bool 解码异常 | 直接按列 Rust 类型解码踩坑 | sz-orm-sqlx 已按 `type_info().name()` 分发，升级到最新版本 |
| TCC `confirm` 失败 | 网络/数据库抖动导致 confirm 中断 | 调用 `retry_confirm()` 重试（confirm 必须幂等） |
| Saga 补偿失败 | 补偿操作自身失败 | 状态进入 `CompensationFailed`，需人工介入或修复补偿逻辑后重试 |
| 跨分片协调 prepare 失败 | 某分片不可达或 prepare 阶段写 undo log 失败 | 自动回滚已 prepare 的分片；排查分片连通性后重试整个事务 |

---

## 八、工程化门禁与质量保障

SZ-ORM 实施严格的工程化门禁体系，确保代码质量。

### 8.1 标准门禁（门禁 1-7）

| 门禁 | 检查项 | 说明 |
|------|--------|------|
| 1 | `cargo fmt --all --check` | 代码格式 |
| 2 | `cargo check --workspace` | 编译检查 |
| 3 | `cargo clippy --workspace -- -D warnings` | lint 0 警告 |
| 4 | `cargo test --workspace` | 全部测试通过 |
| 5 | `cargo doc --workspace` | 文档生成 |
| 6 | API 扫描 | 公开 API 变更检测 |
| 7 | 契约测试 | 向后兼容性验证 |

### 8.2 强化门禁（门禁 8-10）

| 门禁 | 检查项 | 结果 | 说明 |
|------|--------|------|------|
| 8 | 占位实现扫描 | ✅ 0 处 | 禁止 `todo!()`/`unimplemented!()`/`unreachable!()` |
| 9 | SQL 注入扫描 | ✅ 8 处已修复 | 检测 `format!` 拼接、字符串插值、`to_string()+SQL` |
| 10 | `--all-features` 编译 | ✅ 零错误 | 全 feature 组合编译 |

门禁 9 修复的 8 处 SQL 注入：query-builder 5 处（Insert/Update/Delete/JOIN/GROUP BY/ORDER BY 表名列名未转义）+ sz-orm-back 1 处（backup.rs）+ sz-orm-lc 2 处（generate_crud）。全部修复为 `quote_ident()` 标识符转义或参数化查询。

### 8.3 测试金字塔

| 层级 | 类型 | 说明 |
|------|------|------|
| T1 | 单元测试 | 每个模块独立测试 |
| T2 | 契约测试 | API 向后兼容 |
| T3 | 集成测试 | 真实 DB 端到端 |
| T4 | 属性测试 | Property-Based + Fuzz |
| T5 | 压力测试 | 高并发场景 |
| T6 | Soak 测试 | 长时间稳定性 |

### 8.4 Soak Test 体系

Soak 测试验证长时间运行稳定性。

**运行方式**：
```bash
# 10 秒冒烟测试
SOAK_DURATION=10s cargo test -p sz-orm-core --test soak -- --ignored

# 1 小时测试
SOAK_DURATION=1h cargo test -p sz-orm-core --test soak -- --ignored

# 6 小时测试（CI 自动触发）
SOAK_DURATION=6h cargo test -p sz-orm-core --test soak -- --ignored
```

**1h Soak 实测结果**：
- 总操作数：13.8 亿次
- 吞吐衰减：1.16%（382 万 → 378 万 ops/s）
- P99 延迟：43μs → 41μs（稳定无漂移）
- 错误数：0
- 连接池：终态 idle=active=max=8（无泄漏）

**退化检测（6 类）**：
- 吞吐衰减 >10%
- P99 延迟增长 >2x
- RSS 内存增长 >50MB
- fd_count 增长 >10
- 连接池泄漏（active != 0 且 idle != max）
- 错误率 >0.1%

**CI 自动触发**：每周日 UTC 00:00 自动运行 6h Soak，支持 `workflow_dispatch` 手动触发。

### 8.5 工程化规范文档

详细的工程化规范见 [sz-orm-engineering-practices.md](sz-orm-engineering-practices.md)。

---

## 九、相关文档

| 文档 | 说明 | 何时查阅 |
|------|------|---------|
| **[API 参考手册](sz-ormAPI参考.md)** | **核心 trait/结构体与各包公开 API 手册** | 需查阅类型签名、参数说明、错误码时 |

| 《sz-orm-engineering-practices.md》 | 工程化规范（23 道门禁 + 测试金字塔 + Soak Test） | 贡献代码前需了解工程规范 |
| 《架构设计.md》 | 整体架构、依赖关系、设计决策、扩展开发指南 | 需理解整体架构与设计决策时 |
| 《性能基准.md》 | 性能数据与基准测试运行方式 | 需了解吞吐/延迟/对比数据时 |
| 《Security.md》 | 安全设计文档 | 安全评估 |

> **注**：`query-builder-guide.md` 和 `typed-relation-guide.md` 的内容已合并到本指南 §3.6.4 和 §3.6.5，原文件已删除。

### 9.1 文档分工

| 文档类型 | 本指南（使用指南） | API 参考手册 |
|---------|------------------|-------------|
| 定位 | 场景驱动：什么场景用什么模块、怎么用 | 类型驱动：每个 trait/结构体/函数的签名 |
| 内容 | 端到端示例 + 模块间协作矩阵 | 速查表 + 错误码 + 类型签名 |
| 适用 | 初学者入门、快速上手、最佳实践 | API 速查、IDE 配合查阅、深度集成 |
| 阅读方式 | 顺序阅读 | 按需查阅 |

### 9.2 文档与代码的对应关系

| sz-orm-core 模块 | 本指南章节 | API 手册章节 |
|----------------|----------|------------|
| model / query / dialect / pool / transaction / migration / cache / value / db_type / error / hooks / json_query / dynamic_sql / typed_ast / find_with_related | §3.1 / §3.6 | §1 / §2.16-§2.19 |
| accessors / behaviors / data_permission / dirty_attributes / dynamic_filter / entity_graph / guard / hydration_plugin / join_dsl / l2_cache / lambda / observer / optimistic_lock / phinx_migration / queryable / quick_query / repository / result_map / schema_gen / sql_safety / type_handler | §3.7 | §2.22 |
| sqlx / sql-validator / macros | §3.2 | §2.1-§2.3 |
| 27 个扩展包 | §3.3-§3.5 | §2.4-§2.15 / §2.20-§2.21 |
| 错误码体系 | §7 故障排除 | §3 错误处理指南 |
| 钩子系统 | §3.1.1 | §4 钩子系统 |
| 工程化门禁 | §8 | 《sz-orm-engineering-practices.md》 |
---

## 10. v7.5.0 新增能力

> 版本：v7.5.0 ｜ 基线：v7.4.0 ｜ 7 大方向 55 子任务

### 10.1 生产稳定性加固（方向 1）

#### 10.1.1 ChaosInjector 故障注入框架

提供 ChaosInjector 故障注入框架（需手动接入 `chaos` feature gate）。

```rust
use sz_orm_fusion::chaos_injector::{ChaosConfig, ChaosInjector, FaultType};

let config = ChaosConfig::default();
let mut injector = ChaosInjector::new(config)?;
injector.inject_fault(FaultType::ConnectionExhaust);
let recovery_time = injector.recover_fault();
```

- 生产调用点：`packages/sz-orm-fusion/src/chaos_injector.rs:220`
- feature gate：`chaos`（默认关闭）

#### 10.1.2 DegradationHandler 降级路径

提供 DegradationHandler 降级路径执行（需手动接入 `circuit-breaker` feature gate）。

- 生产调用点：`packages/sz-orm-core/src/degradation.rs`
- feature gate：`circuit-breaker`（默认关闭）

#### 10.1.3 StabilityMatrixRunner 压测矩阵

提供 StabilityMatrixRunner 压测矩阵（需手动接入 `stability-matrix` feature gate）。

- 生产调用点：`packages/sz-orm-bench/src/stability_matrix.rs`
- feature gate：`stability-matrix`（默认关闭）

### 10.2 性能极致优化 2.0（方向 2）

#### 10.2.1 LruKReplacer LRU-K 替换

提供 LRU-K 替换算法用于查询计划缓存。

- 生产调用点：`packages/sz-orm-core/src/plan_cache.rs:1189`

#### 10.2.2 AdaptiveCacheCapacity 自适应容量

提供自适应缓存容量调整。

- 生产调用点：`packages/sz-orm-core/src/plan_cache.rs`

#### 10.2.3 PoolParamRecommender 连接池参数推荐

提供基于工作负载的连接池参数推荐。

- 生产调用点：`packages/sz-orm-adaptive/src/param_tuner.rs`

#### 10.2.4 BottleneckAnalyzer 瓶颈分析

提供性能瓶颈分析报告。

- 生产调用点：`packages/sz-orm-bench/src/lib.rs`

### 10.3 AI 自动调优深化（方向 3）

#### 10.3.1 IndexApplyExecutor 索引应用执行器

提供 AI 推荐索引的应用执行器（需手动接入 `ai-index-apply` feature gate）。

- 生产调用点：`packages/sz-orm-ai/src/index_advisor.rs`
- feature gate：`ai-index-apply`（默认关闭）

#### 10.3.2 PlanPredictor 查询计划预测

提供查询计划预测器（需手动接入 `ai-plan-predict` feature gate）。

- 生产调用点：`packages/sz-orm-ai/src/query_plan_optimizer.rs`
- feature gate：`ai-plan-predict`（默认关闭）

#### 10.3.3 AlertChannel 告警通道

提供 Webhook/Slack/Email 告警通道实现。

- 生产调用点：`packages/sz-orm-anomaly/src/alert.rs`

#### 10.3.4 AccuracyEvaluator 精度评估

提供异常检测精度评估器。

- 生产调用点：`packages/sz-orm-anomaly/src/detector.rs`

### 10.4 可观测性增强（方向 4）

#### 10.4.1 OtlpExporter OTLP span 导出

提供 OTLP span 导出器（需手动接入 `otlp-export` feature gate）。

- 生产调用点：`packages/sz-orm-tracing/src/otlp_exporter.rs:114`
- feature gate：`otlp-export`（默认关闭）

#### 10.4.2 register_sz_orm_metrics Prometheus 指标注册

提供 Prometheus 指标注册函数。

- 生产调用点：`packages/sz-orm-observability/src/prometheus_exporter.rs`

#### 10.4.3 QueryLogEntry trace 关联

查询日志新增 trace_id/span_id 字段关联分布式追踪。

- 生产调用点：`packages/sz-orm-observability/src/query_logger.rs`

### 10.5 安全合规增强（方向 5）

#### 10.5.1 MaskingRuleConfig 字段级脱敏

提供字段级脱敏规则配置（需手动接入 `dynamic-masking` feature gate）。

- 生产调用点：`packages/sz-orm-masking/src/dynamic_masking.rs`
- feature gate：`dynamic-masking`（默认关闭）

#### 10.5.2 AuditOpType 操作类型扩展

审计操作类型新增 DDL/PermissionChange/MaskingConfigChange。

- 生产调用点：`packages/sz-orm-audit/src/hash_chain_enhanced.rs`

#### 10.5.3 ComplianceReportGenerator 合规报告

提供 GDPR/SOX 合规报告生成器（需手动接入 `compliance-report` feature gate）。

- 生产调用点：`packages/sz-orm-audit/src/compliance_report.rs:185`
- feature gate：`compliance-report`（默认关闭）

#### 10.5.4 字段级血缘追踪

提供 DataLineage 字段级血缘追踪。

- 生产调用点：`packages/sz-orm-audit/src/lineage/tracker.rs`

### 10.6 生态扩展（方向 6）

#### 10.6.1 CockroachDB 验证测试

提供 CockroachDB 真实 DB 验证测试（需手动接入 `cockroachdb` feature gate）。

- 测试文件：`packages/sz-orm-sqlx/tests/cockroachdb_test.rs`
- feature gate：`cockroachdb`（默认关闭）
- 运行方式：`cargo test -p sz-orm-sqlx --features cockroachdb --test cockroachdb_test -- --ignored`

#### 10.6.2 YugabyteDB 验证测试

提供 YugabyteDB 真实 DB 验证测试（需手动接入 `yugabytedb` feature gate）。

- 测试文件：`packages/sz-orm-sqlx/tests/yugabytedb_test.rs`
- feature gate：`yugabytedb`（默认关闭）
- 运行方式：`cargo test -p sz-orm-sqlx --features yugabytedb --test yugabytedb_test -- --ignored`

#### 10.6.3 DistributedDbCompatReport 兼容性报告

提供分布式 DB 兼容性报告生成。

- 生产调用点：`packages/sz-orm-sqlx/src/lib.rs`

#### 10.6.4 BindingCoverageReport 绑定覆盖率

提供多语言绑定 API 覆盖率报告。

- 生产调用点：`packages/sz-orm-core/src/binding_coverage.rs`

### 10.7 工程化收尾（方向 7）

#### 10.7.1 边界与极端场景测试

为 v7.5.0 新增的所有关键结构补齐边界测试（45 个测试通过）。

#### 10.7.2 技术债报告脚本

提供 `scripts/check-tech-debt.py` 技术债报告生成脚本。

- 运行方式：`python scripts/check-tech-debt.py`

### 10.8 v7.5.0 feature gate 汇总

| feature gate | 包 | 默认 | 说明 |
|-------------|---|------|------|
| `chaos` | sz-orm-fusion | 关闭 | ChaosInjector 故障注入 |
| `stability-matrix` | sz-orm-bench | 关闭 | StabilityMatrixRunner 压测矩阵 |
| `ai-index-apply` | sz-orm-ai | 关闭 | IndexApplyExecutor 索引应用 |
| `ai-plan-predict` | sz-orm-ai | 关闭 | PlanPredictor 计划预测 |
| `otlp-export` | sz-orm-tracing | 关闭 | OtlpExporter OTLP 导出 |
| `compliance-report` | sz-orm-audit | 关闭 | ComplianceReportGenerator 合规报告 |
| `cockroachdb` | sz-orm-sqlx | 关闭 | CockroachDB 验证测试 |
| `yugabytedb` | sz-orm-sqlx | 关闭 | YugabyteDB 验证测试 |
## 11. v7.6.0 新增能力

> 版本：v7.6.0 ｜ 基线：v7.5.0 ｜ 5 大方向 54 子任务

### 11.1 性能继续优化

#### SIMD 批量聚合深化

SoA（Structure of Arrays）布局 + 分块对齐，目标聚合加速比 ≥ 2.5x。

```rust
use sz_orm_core::simd::SimdAggregator;

let aggregator = SimdAggregator::new();
let data: &[f32] = &[1.0, 2.0, 3.0, 4.0];
let result = aggregator.batch_sum_f32(data);
```

生产调用点：`packages/sz-orm-core/src/simd.rs:130`

#### IO_uring 异步 IO

Linux IO_uring 异步 IO 集成（需手动接入，启用 `io-uring` feature）。

```rust
use sz_orm_core::io_uring_io::IoUringIo;

let io = IoUringIo::new()?;
```

生产调用点：`packages/sz-orm-core/src/io_uring_io.rs:1`

#### AdaptivePoolTuner 自适应连接池调优

根据负载动态调整连接池大小（需手动接入，启用 `adaptive-pool-tuning` feature）。

生产调用点：`packages/sz-orm-adaptive/src/lib.rs:1`

### 11.2 AI 能力深化

#### HistoryBasedPredictor 基于历史的查询计划预测

复用历史执行统计预测最优计划。

生产调用点：`packages/sz-orm-ai/src/query_plan_optimizer.rs:1809`

#### ComplexSqlGenerator 复杂 SQL 生成

支持多表 JOIN/子查询/CTE 生成（需手动接入，启用 `ai-nl2sql-complex` feature）。

生产调用点：`packages/sz-orm-ai/src/nl2sql.rs:3070`

#### MultiDimDetector 多维度联合异常检测

多维度联合检测 + 阈值自动调优。

生产调用点：`packages/sz-orm-anomaly/src/detector.rs:892`

### 11.3 分布式增强

#### AutoCompensationGenerator Saga 自动补偿

自动生成 Saga 事务补偿逻辑（需手动接入，启用 `saga-enhanced` feature）。

生产调用点：`packages/sz-orm-dtx/src/saga.rs:2088`

#### ThreePcCoordinator 3PC 三阶段提交

3PC 协议实现，减少 2PC 阻塞问题（需手动接入，启用 `three-pc` feature）。

生产调用点：`packages/sz-orm-dtx/src/three_pc.rs:1`

#### MultiRegionReplicator 多区域复制

跨区域数据复制 + 冲突解决（需手动接入，启用 `multi-region-active` feature）。

生产调用点：`packages/sz-orm-fusion/src/sync.rs:649`

#### DynamicShardAdjuster 动态分片调整

热点迁移 + 动态分片调整（需手动接入，启用 `dynamic-sharding` feature）。

生产调用点：`packages/sz-orm-sharding/src/enhanced.rs:1097`

### 11.4 安全合规深化

#### ContextAwareMasker 上下文感知脱敏

根据用户角色/操作类型/数据流向决定脱敏策略（需手动接入，启用 `context-aware-masking` feature）。

```rust
use sz_orm_masking::dynamic_masking::{ContextAwareMasker, MaskingContext, DataFlow};

let masker = ContextAwareMasker::new(rules);
let ctx = MaskingContext::new("user", "select", DataFlow::Outbound);
let masked = masker.mask_with_context("13800138000", "phone", &ctx);
```

生产调用点：`packages/sz-orm-masking/src/dynamic_masking.rs:804`

#### HotUpdateCoordinator 脱敏策略原子热更新

无重启热更新脱敏策略，新策略对后续查询生效。

生产调用点：`packages/sz-orm-masking/src/dynamic_masking.rs:834`

#### CrossNodeHashChain 跨节点审计哈希链

跨节点审计日志哈希链，全局完整性验证（需手动接入，启用 `cross-node-audit` feature）。

```rust
use sz_orm_audit::hash_chain_enhanced::{CrossNodeHashChain, CrossNodeAuditEntry};

let chain = CrossNodeHashChain::new();
chain.log(CrossNodeAuditEntry { node_id: "node-A".into(), epoch: 1, entry })?;
let result = chain.verify_all_chains();
assert!(result.is_valid());
```

生产调用点：`packages/sz-orm-audit/src/hash_chain_enhanced.rs:430`

#### PCI-DSS / ISO27001 合规报告

扩展合规框架支持 PCI-DSS 和 ISO/IEC 27001。

```rust
use sz_orm_audit::compliance_report::{ComplianceFramework, ComplianceReportGenerator};

let gen = ComplianceReportGenerator::new();
let report = gen.generate(ComplianceFramework::PciDss);
println!("{}", report.to_markdown());
```

生产调用点：`packages/sz-orm-audit/src/compliance_report.rs:9`

#### EndToEndLineageTracker 端到端血缘追踪

从数据输入到最终消费的完整链路追踪（需手动接入，启用 `end-to-end-lineage` feature）。

生产调用点：`packages/sz-orm-audit/src/lineage/end_to_end.rs:1`

#### ImpactAnalyzer Schema 变更影响分析

评估 DDL 变更对下游的影响范围和严重等级。

生产调用点：`packages/sz-orm-audit/src/lineage/end_to_end.rs:180`

### 11.5 生态扩展

#### WasiSupport WASI 支持验证

验证 WASI 接口可用性，检测不支持 WASM 的依赖（需手动接入，启用 `wasi-support` feature）。

```rust
use sz_orm_wasm::WasiSupport;

let support = WasiSupport::new();
let result = support.verify_wasi();
```

生产调用点：`packages/sz-orm-wasm/src/lib.rs:884`

#### WasmPerfOptimizer WASM 性能优化

编译目标优化 + 内存管理优化 + 原生性能对比。

生产调用点：`packages/sz-orm-wasm/src/lib.rs:960`

#### K8sOperatorSpec K8s Operator 定义

产出 K8s Operator CRD 定义（需手动接入，启用 `k8s-operator` feature）。

```rust
use sz_orm_config::k8s_operator::K8sOperatorSpec;

let spec = K8sOperatorSpec::generate_sz_orm_operator();
println!("{}", spec.spec_yaml);
```

生产调用点：`packages/sz-orm-config/src/k8s_operator.rs:1`

#### HelmChartTemplate Helm Chart 模板

产出 Helm Chart 模板，一键部署。

生产调用点：`packages/sz-orm-config/src/k8s_operator.rs:90`

#### DbBackendCompatReport 数据库后端兼容性验证

Oracle/MSSQL/PostGIS 兼容性验证（需手动接入，启用 `db-backend-compat` feature）。

```rust
use sz_orm_sqlx::generate_oracle_compat_report;

let report = generate_oracle_compat_report();
println!("兼容率: {:.1}%", report.compat_rate() * 100);
```

生产调用点：`packages/sz-orm-sqlx/src/lib.rs:170`

### 11.6 v7.6.0 feature gate 汇总

| feature gate | 包 | 默认 | 说明 |
|-------------|---|------|------|
| `io-uring` | sz-orm-core | 关闭 | IO_uring 异步 IO |
| `adaptive-pool-tuning` | sz-orm-adaptive | 关闭 | AdaptivePoolTuner 自适应调优 |
| `dist-cache-enhanced` | sz-orm-core | 关闭 | 分布式缓存集群增强 |
| `ai-nl2sql-complex` | sz-orm-ai | 关闭 | ComplexSqlGenerator 复杂 SQL 生成 |
| `saga-enhanced` | sz-orm-dtx | 关闭 | Saga 自动补偿增强 |
| `three-pc` | sz-orm-dtx | 关闭 | 3PC 三阶段提交 |
| `two-pc-enhanced` | sz-orm-dtx | 关闭 | 2PC 原子性增强 |
| `multi-region-active` | sz-orm-fusion | 关闭 | 多区域主动复制 |
| `dynamic-sharding` | sz-orm-sharding | 关闭 | 动态分片调整 |
| `context-aware-masking` | sz-orm-masking | 关闭 | 上下文感知脱敏 |
| `cross-node-audit` | sz-orm-audit | 关闭 | 跨节点审计哈希链 |
| `end-to-end-lineage` | sz-orm-audit | 关闭 | 端到端血缘追踪 |
| `wasi-support` | sz-orm-wasm | 关闭 | WASI 支持验证 |
| `k8s-operator` | sz-orm-config | 关闭 | K8s Operator 定义 |
| `db-backend-compat` | sz-orm-sqlx | 关闭 | 数据库后端兼容性验证 |

### 11.7 v7.6.0 测试汇总

- 组 1 性能继续优化：23 个端到端测试通过
- 组 2 AI 能力深化：30 单元测试 + 15 端到端测试通过
- 组 3 分布式增强：40 单元测试 + 16 端到端测试通过
- 组 4 安全合规深化：8+7+7+13 单元测试 + 15 端到端测试通过
- 组 5 生态扩展：7+8+8 单元测试通过
## 12. v7.7.0 新增能力

> 版本：v7.7.0 ｜ 基线：v7.0.0 ｜ 4 大方向 48 主任务 ｜ 17 个新增 feature gate（全部默认关闭）

### 12.1 稳定性加固与性能瓶颈消除

#### 12.1.1 自愈协调器（self-heal）

**feature gate**：`self-heal`（sz-orm-health，默认关闭）

提供 `SelfHealCoordinator` 组件（需手动接入），协调自动恢复决策。

```rust
use sz_orm_health::self_heal::FaultType;
use sz_orm_health::SelfHealCoordinator;

let coordinator = SelfHealCoordinator::new();
let result = coordinator.heal(&FaultType::ConnectionLeak).await?;
```

生产调用点：[self_heal.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-health/src/self_heal.rs#L1)

#### 12.1.2 慢查询治理（slow-query-governance）

**feature gate**：`slow-query-governance`（sz-orm-explain，默认关闭）

提供 `SlowQueryGovernor` 组件（需手动接入），识别全表扫描、缺失索引、N+1 模式。

生产调用点：[slow_query_governance.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-explain/src/slow_query_governance.rs#L1)

#### 12.1.3 动态连接池调优（dynamic-pool-tuning）

**feature gate**：`dynamic-pool-tuning`（sz-orm-adaptive，默认关闭）

提供 `DynamicPoolTuner` 组件（需手动接入），基于负载自动推荐连接池参数。

生产调用点：[param_tuner.rs:1526](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-adaptive/src/param_tuner.rs#L1526)

#### 12.1.4 缓存命中率优化（cache-hit-optimize）

**feature gate**：`cache-hit-optimize`（sz-orm-core，默认关闭）

提供 `CacheHitRateOptimizer` 组件（需手动接入），智能预加载 + 热点识别 + 失效策略优化。

生产调用点：[query_result_cache.rs:745](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/query_result_cache.rs#L745)

#### 12.1.5 查询计划自动优化（plan-auto-optimize）

**feature gate**：`plan-auto-optimize`（sz-orm-ai，默认关闭，依赖 `ai-config` + `llm-optimizer`）

提供 `QueryPlanAutoOptimizer` 组件（需手动接入），基于 LLM 优化查询计划。

生产调用点：[query_plan_optimizer.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/query_plan_optimizer.rs#L1)

### 12.2 AI 深度集成

#### 12.2.1 AI 查询优化器（ai-query-optimize）

**feature gate**：`ai-query-optimize`（sz-orm-ai，默认关闭，依赖 `ai-config` + `ai-rewrite-advisor`）

提供 `AiQueryOptimizer` 组件（需手动接入），AI 驱动的查询重写优化。

生产调用点：[rewrite_advisor.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/rewrite_advisor.rs#L1)

#### 12.2.2 索引生命周期管理（ai-index-lifecycle）

**feature gate**：`ai-index-lifecycle`（sz-orm-ai，默认关闭，依赖 `ai-config` + `ai-index-advisor`）

提供 `IndexLifecycleManager` 组件（需手动接入），索引创建/维护/淘汰全生命周期管理。

生产调用点：[index_advisor.rs:580](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/index_advisor.rs#L580)

#### 12.2.3 异常预测（anomaly-predict）

**feature gate**：`anomaly-predict`（sz-orm-anomaly，默认关闭）

提供 `AnomalyPredictor` 组件（需手动接入），基于时间序列线性回归预测异常。

```rust
use sz_orm_anomaly::AnomalyPredictor;
let predictor = AnomalyPredictor::new(PredictionConfig::default());
let result = predictor.predict(&time_series_data)?;
```

生产调用点：[predictor.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-anomaly/src/predictor.rs#L1)

#### 12.2.4 NL2SQL 深化（ai-nl2sql-deepen）

**feature gate**：`ai-nl2sql-deepen`（sz-orm-ai，默认关闭，依赖 `ai-config` + `ai-nl2sql-complex`）

提供 `IntentUnderstander` + `ComplexQueryDecomposer` 组件（需手动接入），意图理解 + 复杂查询分解。

生产调用点：[nl2sql.rs:3550](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/nl2sql.rs#L3550)、[multi_turn.rs:500](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-ai/src/multi_turn.rs#L500)

### 12.3 分布式高可用增强

#### 12.3.1 跨事务一致性验证（cross-tx-consistency）

**feature gate**：`cross-tx-consistency`（sz-orm-dtx，默认关闭）

提供 `CrossTxConsistencyVerifier` 组件（需手动接入），验证跨事务一致性（2PC/3PC/Saga/TCC）。

生产调用点：[consistency_verifier.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-dtx/src/consistency_verifier.rs#L1)

#### 12.3.2 多区域增强（multi-region-enhanced）

**feature gate**：`multi-region-enhanced`（sz-orm-fusion，默认关闭，依赖 `multi-region`）

提供 `ConflictAutoResolver` + `GeoRouter` 组件（需手动接入），冲突自动解决 + 地理路由。

生产调用点：[conflict.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-fusion/src/conflict.rs#L1)、[global_router.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-fusion/src/global_router.rs#L1)

#### 12.3.3 CDC 增强（cdc-enhanced）

**feature gate**：`cdc-enhanced`（sz-orm-fusion，默认关闭，依赖 `db-fusion-v2`）

提供 `CdcIncrementalSyncer` + `CdcResumeCoordinator` + `CdcSchemaSyncer` 组件（需手动接入），增量同步 + 断点恢复 + Schema 变更同步。

生产调用点：[cdc_sync.rs:300](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-fusion/src/cdc_sync.rs#L300)

#### 12.3.4 故障转移增强（failover-enhanced）

**feature gate**：`failover-enhanced`（sz-orm-fusion，默认关闭，依赖 `multi-region`）

提供 `FailoverEnhancer` + `AutoRecoverCoordinator` 组件（需手动接入），多维度故障检测 + 自动恢复协调。

生产调用点：[region_failover.rs:400](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-fusion/src/region_failover.rs#L400)

### 12.4 安全合规深化与生态扩展

#### 12.4.1 脱敏审计联动（masking-audit-link）

**feature gate**：`masking-audit-link`（sz-orm-masking，默认关闭，依赖 `context-aware-masking`）

提供 `MaskingAuditLinker` 组件（需手动接入），脱敏操作与审计日志原子联动。

```rust
use sz_orm_masking::MaskingAuditLinker;
let linker = MaskingAuditLinker::new();
let entry = linker.link_audit(&masking_operation).await?;
```

生产调用点：[audit.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-masking/src/audit.rs#L1)

#### 12.4.2 合规自动检查（compliance-auto-check）

**feature gate**：`compliance-auto-check`（sz-orm-audit，默认关闭，依赖 `compliance-report`）

提供 `ComplianceAutoChecker` + `ComplianceViolationAlerter` + `CompliancePostureTracker` 组件（需手动接入），四框架（GDPR/SOX/HIPAA/PCI-DSS）自动检查 + 违规告警 + 合规态势追踪。

生产调用点：[compliance_report.rs:750](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-audit/src/compliance_report.rs#L750)

#### 12.4.3 绑定层性能对齐（binding-perf-align）

**feature gate**：`binding-perf-align`（sz-orm-core，默认关闭）

提供 `BindingPerfAligner` 组件（需手动接入），验证 CABI/Python/Java/Go/C++ 绑定层 API 覆盖率 100% + 性能对齐。

生产调用点：[binding_coverage.rs:91](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-core/src/binding_coverage.rs#L91)

#### 12.4.4 云原生部署增强（cloud-native-enhanced）

**feature gate**：`cloud-native-enhanced`（sz-orm-observability，默认关闭，依赖 `service-mesh` + `prometheus-exporter`）

提供 `MeshTrafficGovernor` + `CloudNativeObservabilityExporter` + `OperatorEnhancer` 组件（需手动接入），服务网格流量治理 + 可观测性导出 + Operator 增强。

生产调用点：[service_mesh/mod.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-observability/src/service_mesh/mod.rs#L1)、[prometheus_exporter.rs:1](file:///E:/vue/test/鲜视达/rust/sz-orm/packages/sz-orm-observability/src/prometheus_exporter.rs#L1)

### 12.5 v7.7.0 feature gate 汇总

| feature gate | 包 | 默认 | 说明 |
|-------------|---|------|------|
| `self-heal` | sz-orm-health | 关闭 | SelfHealCoordinator 自愈协调 |
| `slow-query-governance` | sz-orm-explain | 关闭 | SlowQueryGovernor 慢查询治理 |
| `dynamic-pool-tuning` | sz-orm-adaptive | 关闭 | DynamicPoolTuner 动态连接池调优 |
| `cache-hit-optimize` | sz-orm-core | 关闭 | CacheHitRateOptimizer 缓存命中率优化 |
| `plan-auto-optimize` | sz-orm-ai | 关闭 | QueryPlanAutoOptimizer 查询计划自动优化 |
| `ai-query-optimize` | sz-orm-ai | 关闭 | AiQueryOptimizer AI 查询优化 |
| `ai-index-lifecycle` | sz-orm-ai | 关闭 | IndexLifecycleManager 索引生命周期管理 |
| `anomaly-predict` | sz-orm-anomaly | 关闭 | AnomalyPredictor 异常预测 |
| `ai-nl2sql-deepen` | sz-orm-ai | 关闭 | IntentUnderstander + ComplexQueryDecomposer |
| `cross-tx-consistency` | sz-orm-dtx | 关闭 | CrossTxConsistencyVerifier 跨事务一致性验证 |
| `multi-region-enhanced` | sz-orm-fusion | 关闭 | ConflictAutoResolver + GeoRouter |
| `cdc-enhanced` | sz-orm-fusion | 关闭 | CDC 增量同步 + 断点恢复 + Schema 同步 |
| `failover-enhanced` | sz-orm-fusion | 关闭 | FailoverEnhancer + AutoRecoverCoordinator |
| `masking-audit-link` | sz-orm-masking | 关闭 | MaskingAuditLinker 脱敏审计联动 |
| `compliance-auto-check` | sz-orm-audit | 关闭 | ComplianceAutoChecker 合规自动检查 |
| `binding-perf-align` | sz-orm-core | 关闭 | BindingPerfAligner 绑定层性能对齐 |
| `cloud-native-enhanced` | sz-orm-observability | 关闭 | 云原生部署增强 |

### 12.6 v7.7.0 测试汇总

- 组 1 稳定性加固：9 任务，全部单元 + 端到端测试通过
- 组 2 AI 深度集成：67 单元测试 + 23 端到端测试通过
- 组 3 分布式高可用增强：35 单元测试 + 10 端到端测试通过
- 组 4 安全合规深化与生态扩展：26 单元测试 + 11 端到端测试通过
- 组 5 版本整合：72 包不变，无新增依赖，17 feature gate 默认关闭，API 兼容
- 组 6 工程化收尾：fmt + clippy + test 全绿，无占位实现，无 unsafe，无新技术债
---

## 13. v7.8.0 AI 自治治理与量子安全

v7.8.0 新增 6 大方向、15 个 feature gate、286 个测试（含 18 个跨模块联动 e2e 测试），不新增 crate，所有 feature gate 默认关闭。

### 13.1 AI 自治闭环（sz-orm-ai/autonomous/）

自治策略引擎接收异常事件，在策略边界内自动完成"检测→决策→执行→验证"全链路，支持自动修复/扩缩容/调参执行，含熔断和幂等保护。

**Feature gate**：`ai-autonomous-loop` / `ai-auto-remediation` / `ai-auto-scaling` / `ai-auto-tuning-exec`

**核心组件**：

| 组件 | 说明 |
|------|------|
| AutonomousPolicyEngine | 自治策略引擎，支持热更新和 dry_run 模式 |
| AutonomousCircuitBreaker | 熔断器，失败次数超阈值自动断开 |
| IdempotencyDeduplicator | 幂等去重，基于事件 hash 去重 |
| BoundaryValidator | 边界验证器，确保动作值在策略边界内 |
| LlmAdvisor | LLM 建议器，支持降级到规则模式 |
| AutonomousActionExecutor | 动作执行器 |
| AutonomousVerificationLoop | 验证循环 |
| AutonomousDecisionAuditor | 自治决策审计器（sz-orm-audit） |

**使用示例**：

```rust
use sz_orm_ai::autonomous::*;

let engine = AutonomousPolicyEngine::new();
engine.load_from_config(vec![AutonomousPolicy {
    name: "latency_remediation".to_string(),
    version: "1.0".to_string(),
    trigger: TriggerCondition {
        event_type: "high_latency".to_string(),
        severity_threshold: Severity::Warning,
        context_match: HashMap::new(),
    },
    action: AutonomousAction::AutoRemediation,
    boundary: ActionBoundary { min: 0.0, max: 100.0 },
    circuit_breaker: CircuitBreakerConfig::default(),
    enabled: true,
}]);

let event = AnomalyEvent {
    event_type: "high_latency".to_string(),
    timestamp: SystemTime::now(),
    severity: Severity::Critical,
    context: HashMap::new(),
    event_hash: 12345,
};
let decision = engine.handle_event(&event, false).await.unwrap();
```

### 13.2 数据生命周期管理（sz-orm-governance/lifecycle/）

提供规则引擎 + 冷热分离 + 归档 + TTL 清理全链路。规则引擎支持热更新，冷热分类基于访问频率和时间维度，归档执行器复用 CDC 增量同步通道，TTL 清理先写日志后物理删除。

**Feature gate**：`data-lifecycle-mgmt` / `data-cold-hot-split` / `data-auto-archive`

**核心组件**：

| 组件 | 说明 |
|------|------|
| LifecycleRuleEngine | 生命周期规则引擎，支持热更新 |
| ColdHotClassifier | 冷热分类器，基于访问频率和时间 |
| ColdHotMigrationScheduler | 冷热迁移调度器 |
| ArchiveExecutor | 归档执行器，归档前验证数据完整性 |
| ArchiveQueryProxy | 归档查询代理，透明查询归档数据 |
| TtlCleanupExecutor | TTL 清理执行器，先写日志后删除 |
| AccessPatternCollector | 访问模式采集器 |

### 13.3 零停机演进增强（sz-orm-mig/）

灰度发布编排 + 金丝雀发布 + 自动回滚 + 流量切换 + 数据隔离 + 进度追踪。

**Feature gate**：`zero-downtime-evolve` / `gray-release` / `canary-release` / `auto-rollback`

**核心组件**：

| 组件 | 说明 |
|------|------|
| GrayReleaseOrchestrator | 灰度发布编排器，支持百分比/Header/Cookie 流量切换 |
| GrayTrafficRouter | 灰度流量路由器 |
| CanaryReleaseManager | 金丝雀发布管理器 |
| GrayHealthJudge | 灰度健康判定器 |
| AutoRollbackTrigger | 自动回滚触发器，指标驱动 |
| GrayDataIsolation | 灰度数据隔离守卫 |
| GrayProgressTracker | 灰度进度追踪器 |

**使用示例**：

```rust
use sz_orm_mig::gray_release::*;
use sz_orm_mig::auto_rollback::AutoRollbackTrigger;

let mut orch = GrayReleaseOrchestrator::new(GrayReleaseConfig::default());
orch.start_release("rel-1");
let trigger = AutoRollbackTrigger::new(0.05);
// 错误率 8% 超过阈值 5%，自动回滚
let rollback = trigger.check_and_trigger(0.08, "rel-1");
assert!(rollback.is_some());
```

### 13.4 量子安全准备（sz-orm-crypto/pqc/）

NIST 标准化后量子密码学算法白名单 + 混合密钥协商 + 降级管理 + 迁移评估。

**Feature gate**：`pqc-ready` / `pqc-hybrid-kex`

**核心组件**：

| 组件 | 说明 |
|------|------|
| PqcAlgorithmWhitelist | PQC 算法白名单（ML-KEM-768/1024、ML-DSA-65/87、SLH-DSA-128s/128f） |
| HybridKeyExchange | 混合密钥协商（经典 + PQC 双通道） |
| PqcDegradationManager | 降级管理器，记录降级审计日志 |
| PqcMigrationAssessor | 迁移评估器，扫描经典密码学使用情况 |

### 13.5 绿色计算（sz-orm-observability/green/）

能耗采集 + 碳足迹核算 + 绿色调度 + ESG 报告 + 能耗脱敏 + 断点恢复。

**Feature gate**：`green-computing`

**核心组件**：

| 组件 | 说明 |
|------|------|
| EnergyMetricsCollector | 能耗指标采集器（CPU/内存/IO/网络） |
| CarbonFootprintCalculator | 碳足迹计算器（Scope2 Market/Location） |
| GreenScheduler | 绿色调度器，优先低碳排放实例 |
| EsgReportGenerator | ESG 报告生成器 |
| EnergyDataMasker | 能耗数据脱敏器 |
| EnergyBreakpointResumer | 断点恢复器 |

### 13.6 SLI/SLO 自动化（sz-orm-observability/slo_automation/）

SLI 采集 + SLO 达成率 + 错误预算 + 仪表盘 + 保留期清理。

**Feature gate**：`slo-automation`

**核心组件**：

| 组件 | 说明 |
|------|------|
| SliCollector | SLI 采集器（可用率/延迟/吞吐/正确性） |
| SloAchievementCalculator | SLO 达成率计算器 |
| ErrorBudgetTracker | 错误预算追踪器 |
| SloDashboardExporter | SLO 仪表盘导出器（Grafana JSON） |
| SliRetentionCleaner | SLI 保留期清理器 |

### 13.7 v7.8.0 Feature Gate 列表

| Feature Gate | 包 | 默认 | 说明 |
|--------------|---|------|------|
| `ai-autonomous-loop` | sz-orm-ai | 关闭 | AI 自治闭环全链路 |
| `ai-auto-remediation` | sz-orm-ai | 关闭 | 自动修复执行 |
| `ai-auto-scaling` | sz-orm-ai | 关闭 | 自动扩缩容执行 |
| `ai-auto-tuning-exec` | sz-orm-ai | 关闭 | 自动调参执行 |
| `data-lifecycle-mgmt` | sz-orm-governance | 关闭 | 数据生命周期管理全链路 |
| `data-cold-hot-split` | sz-orm-governance | 关闭 | 冷热分离 |
| `data-auto-archive` | sz-orm-governance | 关闭 | 自动归档 |
| `zero-downtime-evolve` | sz-orm-mig | 关闭 | 零停机演进增强 |
| `gray-release` | sz-orm-mig | 关闭 | 灰度发布 |
| `canary-release` | sz-orm-mig | 关闭 | 金丝雀发布 |
| `auto-rollback` | sz-orm-mig | 关闭 | 自动回滚 |
| `pqc-ready` | sz-orm-crypto | 关闭 | PQC 算法白名单 + 迁移评估 |
| `pqc-hybrid-kex` | sz-orm-crypto | 关闭 | 混合密钥协商 + 降级管理 |
| `green-computing` | sz-orm-observability | 关闭 | 绿色计算 |
| `slo-automation` | sz-orm-observability | 关闭 | SLI/SLO 自动化 |

### 13.8 v7.8.0 测试汇总

- 方向 1 AI 自治闭环：81 个测试通过（50 单元 + 7 审计 + 24 e2e）
- 方向 2 数据生命周期管理：71 个测试通过（49 单元 + 22 e2e）
- 方向 3 零停机演进增强：57 个测试通过（39 单元 + 18 e2e）
- 方向 4 量子安全准备：35 个测试通过（23 单元 + 12 e2e）
- 方向 5 绿色计算：25 个测试通过（20 单元 + 5 e2e）
- 方向 6 SLI/SLO 自动化：17 个测试通过（13 单元 + 4 e2e）
- 跨模块联动 e2e 测试：18 个测试通过
- 工程化收尾：fmt + clippy + check 全绿，默认编译零影响，15 feature gate 默认关闭
