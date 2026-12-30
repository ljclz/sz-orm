# SZ-ORM API 参考手册

> 项目名称：SZ-ORM（鲜视达 ORM）
> 文档版本：随仓库更新（本文档主体编写于 v7.3.0~v7.7.0 演进期，类型签名以当前源码为准）
> 适用版本：SZ-ORM **v11.0.0+**（工作空间 72 个成员：70 个 sz-orm-* lib + cli + examples）
> 代码规模：~639,200 LOC（以根 [README](../README.md) 质量基线为准，随版本更新）
> 成熟度：生产可用（内部项目），sz-orm-core 已发布到 crates.io
> 生产案例：sz-pay 支付中台后端依赖 sz-orm-core/sqlx/config/auth/macros/queue 6 个包；new-wxapp/rust 为第二个下游消费者
> 更新日期：2026-10-27
> 文档定位：核心 trait/结构体说明 + 各包公开 API 速查 + 错误处理指南
> **配套使用文档**：场景示例与端到端串联请查阅 [SZ-ORM 使用指南](sz-orm使用指南.md)；本文聚焦于类型签名与参数说明
> **v7.3.0 新增 API**：PerfConfig/HaConfig/AiConfig/EcoConfig 配置聚合 + SIMD 向量化 + AutoFailoverCoordinator + AnnAccelerated + WarpAdapter + SourceOrmParser
> **v7.4~v7.7 新增 API**：见文末「六、v7.4~v7.7 新增 API 速览」

---

## 一、核心 trait 与结构体（sz-orm-core）

`use sz_orm_core::*;` 导入全部公共符号。重导出：`async_trait`、`bytes::Bytes`、`chrono::{DateTime, Utc}`、`serde::{Deserialize, Serialize}`、`sz_orm_macros::sql_string`。

### 1.1 Model / ModelExt（model.rs）

```rust
pub trait Model: Send + Sync + Sized + 'static {
    type PrimaryKey: Send + Sync + Debug + Display + Clone + Default;
    fn table_name() -> &'static str;              // 表名（必需）
    fn pk_name() -> &'static str { "id" }         // 主键列名
    fn pk(&self) -> Self::PrimaryKey;             // 获取主键值
    fn set_pk(&mut self, pk: Self::PrimaryKey);   // 设置主键值
    fn foreign_key(relation: &str) -> String;     // 外键命名，如 "user_id"
    fn timestamp_fields() -> Option<TimestampFields>; // 自动时间戳
    fn soft_delete_field() -> Option<&'static str>;   // 软删除字段
}

pub trait ModelExt: Model {
    fn columns() -> Vec<&'static str>;            // 所有列
    fn fillable() -> Vec<&'static str>;           // 可填充列
    fn guarded() -> Vec<&'static str>;            // 保护列（默认含主键）
    fn hidden() -> Vec<&'static str>;             // 隐藏列（不序列化）
    fn relations() -> HashMap<&str, Relation>;    // 关联关系
    fn fill(&mut self, data: HashMap<String, Value>); // 批量赋值
    fn to_json(&self) -> serde_json::Value;       // 序列化
}
```

关联关系枚举 `Relation`：`BelongsTo`（多对一）、`HasOne`（一对一）、`HasMany`（一对多）、`BelongsToMany`（多对多，经中间表），支持 eager loading。

### 1.2 QueryBuilder\<M\>（query.rs）

所有链式方法返回 `Self`，构建方法返回 `String`（SQL）。

| 类别 | 方法签名 | 说明 |
|------|---------|------|
| 构造 | `new(dialect: Box<dyn Dialect>) -> Self` | 创建构建器 |
| 表/列 | `table(impl Into<String>)` / `select(Vec<&str>) -> Result<Self, DbError>` | 指定表与查询列（`select` 校验列名后返回 `Result`，需 `.expect()` / `?` 解包） |
| 条件 | `where_eq(field, Value)` / `where_ne(field, Value)` / `where_gt`/`where_ge`/`where_lt`/`where_le(field, Value)` | AND 条件（参数化绑定） |
| | `or_where_eq(field, Value)` 等 | OR 条件（参数化绑定；v5.0.0 起 `where_cond` / `or_where` 字符串拼接 API 已移除） |
| | `where_in(field, Vec<Value>)` / `where_not_in(field, Vec<Value>)` | IN / NOT IN |
| | `where_between(field, Value, Value)` / `where_not_between(...)` | BETWEEN |
| | `where_null(field)` / `where_not_null(field)` | NULL 判断 |
| 排序分组 | `order_by(field)` / `order_desc(field)` | ASC / DESC |
| | `group_by(field)` / `having(cond)` | GROUP BY / HAVING |
| 分页 | `limit(usize)` / `offset(usize)` / `page(page, page_size)` | 分页 |
| JOIN | `join_inner(table, left_col, right_col)` | INNER JOIN |
| | `join_left(table, left_col, right_col)` | LEFT JOIN |
| | `join_right(table, left_col, right_col)` | RIGHT JOIN |
| 构建 | `build_select() -> (String, Vec<Value>)` | SELECT + 参数 |
| | `build_insert(&HashMap<String, Value>) -> (String, Vec<Value>)` | INSERT + 参数 |
| | `build_update(&HashMap<String, Value>) -> (String, Vec<Value>)` | UPDATE + 参数 |
| | `build_delete() -> (String, Vec<Value>)` | DELETE + 参数 |
| 聚合 | `build_count()` / `build_exists()` | COUNT(*) / EXISTS |
| | `build_max(field)` / `build_min(field)` / `build_sum(field)` / `build_avg(field)` | 聚合函数 |
| 校验 | `validate() -> Result<(), Vec<SqlValidationError>>` | 校验 SELECT |
| | `validate_insert(&data)` / `validate_update(&data)` / `validate_delete()` | 校验 DML（含空数据检测） |

### 1.3 Dialect（dialect.rs）

```rust
pub fn get_dialect(db_type: DbType) -> Result<Box<dyn Dialect>, DbError>
```

实现：`MySqlDialect`、`PostgresDialect`、`SqliteDialect`、`OracleDialect`。方言职责：标识符引用、字符串转义（`escape_string`）、占位符、分页（`build_pagination`）、DDL 生成（`build_create_table`/`build_alter_table`）、JSON 提取、全文搜索、布尔转整数、自增关键字。

### 1.4 Pool / Connection（pool.rs）

```rust
pub trait Connection: Send + Sync {
    fn execute<'a>(&'a mut self, sql: &'a str)
        -> Pin<Box<dyn Future<Output = Result<u64, DbError>> + Send + 'a>>;
    fn query<'a>(&'a mut self, sql: &'a str)
        -> Pin<Box<dyn Future<Output = Result<QueryRows, DbError>> + Send + 'a>>;
    fn begin_transaction<'a>(&'a mut self) -> ...;
    fn commit<'a>(&'a mut self) -> ...;
    fn rollback<'a>(&'a mut self) -> ...;
}

pub trait ConnectionFactory: Send + Sync {
    async fn create(&self) -> Result<Box<dyn Connection>, DbError>;
}
```

| 类型 | 关键方法 | 说明 |
|------|---------|------|
| `PoolConfig` | `validate() -> Result<(), PoolError>` | 配置校验 |
| `PoolConfigBuilder` | `new()` → `max_size(u32)` → `min_idle(u32)` → `acquire_timeout(u64)` → `idle_timeout(u64)` → `max_lifetime(u64)` → `build() -> Result<PoolConfig, PoolError>` | 构建器 |
| `Pool` | `new(config, Arc<dyn ConnectionFactory>) -> Result<Self, PoolError>` | 创建池 |
| | `acquire().await -> Result<Connection, PoolError>` | 带超时获取 |
| | `release(conn).await` | 归还 |
| | `status().await -> PoolStatus` | `{ idle, active, max, min }` |
| | `reap_idle().await` / `close_all().await` | 回收/关闭 |

### 1.5 Transaction（transaction.rs）

| 类型 | 关键方法 |
|------|---------|
| `TransactOptions` | `with_isolation(IsolationLevel)` / `read_only()` / `with_timeout(Duration)` |
| `Transaction` | `new(conn, options)` / `execute(sql)` / `query(sql)` / `commit()` / `rollback()` / `savepoint()` / `rollback_to_savepoint(&sp)` / `release_savepoint(&sp)` / `state()` / `is_active()` / `options()` |
| `TransactionManager` | `new()` / `begin(name, conn, opts)` / `commit(name)` / `rollback(name)` / `list()` / `state(name)` |
| `IsolationLevel` | `ReadUncommitted` / `ReadCommitted` / `RepeatableRead` / `Serializable` |

### 1.6 Migration（migration.rs）

| 类型 | 关键方法 |
|------|---------|
| `Migration` | `new(version, name, sql_up, sql_down)` / `with_batch(i32)` / `with_executed_at(DateTime<Utc>)` |
| `FileMigrationResolver` | `new(PathBuf)` / `resolve(DbType) -> Result<Vec<Migration>>` |
| `Migrator` | `new(MigrationContext)` / `add_migration(m)` / `add_migrations(vec)` / `migrate()` / `up(Option<ver>)` / `down(Option<ver>)` / `rollback(ver)` / `reset()` / `refresh()` / `progress() -> MigrationProgress` |
| `MigrationProgress` | `new(total, applied)` / `percent_complete() -> f64` |
| `SchemaBuilder` | `new(table)` / `add_column(ColumnDef)` / `add_index(IndexDef)` / `add_foreign_key(ForeignKeyDef)` / `if_not_exists(bool)` / `build(DbType) -> String` |
| `ColumnDef` | `new(name, type)` / `not_null()` / `default(v)` / `auto_increment()` / `unique()` / `comment(c)` / `length(n)` |
| `IndexDef` | `new(name, Vec<&str>)` / `unique()` |
| `ForeignKeyDef` | `new(name, col, ref_table, ref_col)` / `on_delete(action)` / `on_update(action)` |

### 1.7 Value（value.rs）

20 种变体：`Null | Bool | I8..I64 | U8..U64 | F32 | F64 | String | Bytes | Uuid | Date | DateTime | Time | Json | Array`。

| 方法 | 签名 | 说明 |
|------|------|------|
| 类型判断 | `is_null()` / `is_bool()` / `is_i64()` / `is_f64()` / `is_string()` / `is_bytes()` / `is_object()` | — |
| 取值 | `as_str() -> Option<&str>` | — |
| | `as_i64() -> Option<i64>` | 支持 F32/F64/Bool/String 转换 |
| | `as_f64() -> Option<f64>` | — |
| | `as_bool() -> Option<bool>` | 支持 "true"/"1"/"yes"/"on" |
| | `as_bytes() -> Option<&[u8]>` | — |
| 参数化 | `to_param() -> Cow<str>` | SQL 参数格式 |
| 构造 | `from_map(HashMap<String, Value>)` / `From<T>`（i64/&str/Vec\<u8\> 等） | — |

### 1.8 Cache（cache.rs）

| 类型 | 关键方法 |
|------|---------|
| `Cache`（trait） | get/set/delete/clear 等异步缓存接口 |
| `MemoryCache` | `new()` / `with_ttl(Duration)` |
| `MultiLevelCache` | `new()` / `add_cache(Box<dyn Cache>)` |
| `CacheStats` | 命中/未命中统计 |

### 1.9 类型别名与常量

```rust
pub type Shared<T> = Arc<T>;
pub type Boxed<T> = Box<T>;
pub type DbResult<T>    = Result<T, DbError>;
pub type PoolResult<T>  = Result<T, PoolError>;
pub type CacheResult<T> = Result<T, CacheError>;
pub type TxResult<T>    = Result<T, TxError>;

pub const DEFAULT_BATCH_SIZE: usize = 1000;
pub const DEFAULT_ACQUIRE_TIMEOUT: u64 = 30;
pub const DEFAULT_IDLE_TIMEOUT: u64 = 600;
pub const DEFAULT_MAX_LIFETIME: u64 = 1800;
pub const DEFAULT_MIN_IDLE: u32 = 5;
pub const DEFAULT_MAX_SIZE: u32 = 100;
```

---

## 二、各包公开 API 列表

### 2.1 sz-orm-sqlx（sqlx 适配器）

| 导出 | 说明 |
|------|------|
| `MySqlPoolHandle` / `PgPoolHandle` / `SqlitePoolHandle` | `connect(url).await` 建立底层 sqlx 池 |
| `SqlxMySqlConnection` / `SqlxPgConnection` / `SqlxSqliteConnection` | `Connection` trait 实现 |
| `SqlxMySqlConnectionFactory` / `SqlxPgConnectionFactory` / `SqlxSqliteConnectionFactory` | `ConnectionFactory` 实现，`new(Arc<Handle>)` |
| `map_sqlx_error(sqlx::Error) -> DbError` | 错误映射 |
| `pub use sz_orm_core;` | 重导出核心包 |

### 2.2 sz-orm-sql-validator（SQL 校验）

| 函数 | 签名 | 说明 |
|------|------|------|
| `validate` | `(sql: &str) -> ValidationResult` | 自动识别语句类型并校验 |
| `validate_select` / `validate_insert` / `validate_update` / `validate_delete` | `(sql: &str) -> ValidationResult` | 分类校验（DELETE 要求 WHERE） |
| `validate_sql` | `(sql: &str) -> ValidationResult` | 通用结构校验 |
| `detect_statement_type` | `(sql: &str) -> SqlStatementType` | Select/Insert/Update/Delete/Create/Drop/Alter |
| `validate_parameter_count` | `(sql: &str, expected: usize) -> ValidationResult` | 占位符个数 |
| `validate_table_name` / `validate_column_name` | `(name: &str) -> ValidationResult` | 标识符合法性 |
| 类型 | `SqlValidationError`（12 变体）、`ValidationResult = Result<(), SqlValidationError>` | — |

### 2.3 sz-orm-macros（编译时宏）

| 宏 | 语法 | 说明 |
|----|------|------|
| `sql_string!` | `sql_string!("SQL")` / `sql_string!("SQL"; params: N)` | 编译期校验 SQL：SELECT 必含 FROM、INSERT 必含 INTO/VALUES、UPDATE 必含 SET、DELETE 必含 FROM、括号平衡、字符串闭合、注入模式、参数个数 |

### 2.4 sz-orm-crypto（加密原语，RustCrypto 审计栈）

| 导出 | 说明 |
|------|------|
| `sha256(&[u8]) -> [u8; 32]` / `sha256_hex(&[u8]) -> String` | SHA-256 |
| `hmac_sha256(key, msg) -> [u8; 32]` / `hmac_sha256_hex(key, msg) -> String` | HMAC-SHA256 |
| `Crypter`（trait）→ `AesGcmCrypter` | AES-256-GCM 加解密 |
| `PasswordHasher`（trait）→ `Pbkdf2Hasher` | PBKDF2 口令散列 |
| `ApiSigner`（trait）→ `HmacSigner` | API 签名 |
| `CryptoError` | 错误类型 |

### 2.5 sz-orm-auth（JWT 鉴权）

| 导出 | 说明 |
|------|------|
| `JwtAuthenticator` | 登录认证、令牌签发/校验 |
| `JwtEncoder` / `JwtHeader` / `JwtClaims` | JWT 编解码（HS256，sha2+hmac+base64） |
| `Credentials` / `Token` / `User` / `Claims` | 认证数据模型 |
| `Authorizer`（trait）→ `RbacAuthorizer` | RBAC 授权 |
| `AuthError` | 错误类型；签名比较使用 `constant_time_eq` 防时序攻击 |

### 2.6 sz-orm-scheduler（定时任务）

| 导出 | 说明 |
|------|------|
| `Scheduler`（trait）→ `CronScheduler` | 秒级 Cron 调度 |
| `ScheduledTask` / `CronExpr` | 任务与表达式 |
| `JobHandler`（trait）→ `CounterJobHandler` / `RecordingJobHandler` | 任务处理器 |
| `SchedulerError` | 错误类型 |

### 2.7 sz-orm-mqtt

| 导出 | 说明 |
|------|------|
| `MqttPlugin` / `MqttConfig` / `MqttMessage` / `MqttTopic` | 内存实现与配置 |
| `QoS` | `AtMostOnce(0)` / `AtLeastOnce(1)` / `ExactlyOnce(2)` |
| `TopicFilter` / `topic_matches(topic, filter)` | 主题匹配 |
| `RealMqttClient`（feature `real-broker`） | rumqttc 0.25 真实 broker 客户端 |
| `MqttError` | 错误类型 |

### 2.8 sz-orm-websocket

| 导出 | 说明 |
|------|------|
| `RealtimePusher` / `InMemorySender` / `PushResult` | 消息推送（内存） |
| `WsServer`（feature `server`） | tokio-tungstenite 0.30 真实服务端 |
| `WebSocketHandler`（trait）→ `DefaultWebSocketHandler` | 连接/消息回调 |
| `WebSocketMessage` / `MessageType` / `WebSocketConnection` / `WsContext` / `WsMessageBuilder` | 消息模型 |
| `UserId = i64` / `WsError` | 类型别名与错误 |

### 2.9 sz-orm-queue（消息队列）

```rust
pub trait MessageQueue: Send + Sync {
    async fn publish(&self, topic: &str, message: &[u8]) -> Result<(), MqError>;
    async fn consume(&self, topic: &str) -> Result<Option<Message>, MqError>;
    async fn ack(&self, message_id: &str) -> Result<(), MqError>;
    async fn subscribe(&self, topic: &str) -> Result<(), MqError>;
}
```

| 导出 | 说明 |
|------|------|
| `Message` | `new(topic, payload)` / `with_key(k)` / `text_message()` / `json_message()` / `text()` / `json()` |
| `QueueConfig` / `MqProvider` / `QueueWrapper` | 配置与统一封装 |
| `KafkaConfig` / `RabbitConfig` / `NatsConfig` / `ActiveConfig` / `RocketConfig` / `PulsarConfig` | 6 种提供商配置 |
| `InMemoryKafkaQueue` / `InMemoryRabbitmqQueue` / `InMemoryNatsQueue` / `InMemoryActivemqQueue` / `InMemoryRocketmqQueue` / `InMemoryPulsarQueue` | 内存实现 |
| `LapinRabbitmqQueue`（feature `rabbitmq`） | lapin 4.10 真实 RabbitMQ（AMQP 0.9.1） |
| `MqError` | 错误类型 |

### 2.10 sz-orm-storage（对象存储）

```rust
pub trait Storage: Send + Sync {
    async fn put(&self, key: &str, data: &[u8], content_type: &str) -> Result<String, StorageError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, StorageError>;
    async fn delete(&self, key: &str) -> Result<(), StorageError>;
    async fn exists(&self, key: &str) -> Result<bool, StorageError>;
}
```

| 导出 | 说明 |
|------|------|
| `StorageBuilder` / `StorageConfig` / `StorageProvider` / `StorageWrapper` | 构建器与统一封装 |
| `S3Config` / `AliyunConfig` / `TencentConfig` / `QiniuConfig` / `HuaweiConfig` / `UpYunConfig` | 各云配置 |
| `S3Storage` / `AliyunOssStorage` / `TencentCosStorage` / `QiniuKodoStorage` / `HuaweiObsStorage` / `UpYunStorage` / `LocalStorage` | 7 种实现 |
| `S3SdkStorage`（feature `s3-sdk`） | rust-s3 0.37 真实 S3（MinIO/AWS） |
| `StorageError` | 错误类型 |

### 2.11 sz-orm-ai

| 模块 | 导出 |
|------|------|
| `embedding` | `EmbeddingModel`（trait）、`SimpleEmbeddingModel`、`EmbeddingRecord`、`EmbeddingBatch`、`EmbeddingError` |
| `vector` | `VectorStore`（trait）、`InMemoryVectorStore`、`VectorRecord`、`SearchResult`、`VectorFilter`、`VectorMetric`、`CollectionMeta`、`VectorError` |
| `rag` | `RagEngine<E, V>`、`RagConfig`、`Document`、`Chunk`、`RagSearchResult` |
| 错误 | `AiError` |

### 2.12 sz-orm-back（备份与灾备）

| 导出 | 说明 |
|------|------|
| `BackupManager` / `BackupConfig` / `BackupResult` / `BackupManifest` / `BackupTable` / `BackupCatalog` / `ExportResult` | 备份（flate2 压缩 + sha2 校验） |
| `RestoreManager` / `RestoreResult` / `ImportResult` | 恢复 |
| `DisasterRecoveryDrill` / `DrillScenario` / `DrillReport` | 灾备演练 |
| `DegradationPolicy` / `DegradationAction` / `HealthStatus` | 降级预案 |
| `BkError` | 错误类型 |

### 2.13 sz-orm-mig（数据迁移增强）

| 导出 | 说明 |
|------|------|
| `DataMigrator<R, W>` / `MigConfig` / `DatabaseConfig` / `MigReport` | 迁移执行器 |
| `TableReader` / `TableWriter`（trait）→ `InMemoryTableStore` | 读写抽象 |
| `RowData` / `ColumnInfo` | 数据模型 |
| `DataTransformer`（trait）→ `TypeTransformer` / `ColumnMapper` / `ChainTransformer` / `FilterTransformer` | 转换管线 |
| `MigError` | 错误类型 |

### 2.14 其余扩展包速查

| 包 | 公开 API |
|----|---------|
| sz-orm-rw | `ReadWriteRouter`、`LoadBalanceStrategy` |
| sz-orm-sharding | `ShardingRouter`、`ShardingStrategy`、`ShardingError` |
| sz-orm-limit | `RateLimiter`（trait）、`TokenBucketRateLimiter`、`SlidingWindowRateLimiter`、`RateLimitResult`、`RateLimitError` |
| sz-orm-config | `ConfigCenter`（trait）、`ConsulConfigCenter`、`NacosConfigCenter`、`ConfigChangeEvent`、`ConfigChangeCallback` |
| sz-orm-es | `EsSyncManager`、`EsSync`（trait）、`InMemoryEsSync`、`EsDocument`、`EsSearchRequest`、`EsQuery`、`EsBoolQuery`、`EsRangeQuery`、`EsSort`、`EsSearchResult`、`EsHit`、`EsFieldType`、`EsError` |
| sz-orm-tracing | `Tracer`（trait）、`SzTracer`、`OtelTracer`、`Span`、`SpanLog`、`LatencyHistogram`、`ErrorRateCounter`、`ErrorBudget`、`SlaMonitor`、`SlaReport`、`AlertHook`、`LogAlertHook`、`InMemoryAlertHook`、`Alert`、`AlertLevel`、`SaturationGauge`、`TracingError` |
| sz-orm-logger | `Logger`（trait）、`StructuredLogger`、`LoggerFactory`、`LogEntry`、`LogLevel`、`Metrics`、`MetricsSnapshot` |
| sz-orm-health | `HealthReport`、`HealthSnapshot`、`HealthStatus`、`DbHealthChecker`、`DefaultHealthChecker`、`HealthStatusProvider`、`StaticStatusProvider`、`ThresholdProvider`、`AlertManager`、`AlertChannel`、`LogAlertChannel`、`WebhookAlertChannel`、`ImAlertChannel`、`HealthAlert`、`AlertLevel`、`FailoverPolicy`、`FailoverAction`、`MultiRegionHealthView`、`CircuitBreaker`、`CircuitState`、`BackupHealthProvider` |
| sz-orm-grpc | `GrpcServer`、`GrpcServerHandle`、`GrpcServiceDef`、`GrpcMethod`、`UserGrpcService`（trait）、`InMemoryUserService`、`UserGrpcClient`、`GrpcChannel`、`UserRequest`、`UserResponse`、`GrpcError` |
| sz-orm-graphql | `GraphQLSchema`、`GraphQLType`、`GraphQLField`、`GraphQLSchemaGenerator`、`GraphQLServer` |
| sz-orm-swagger | `OpenAPIGenerator`、`OpenAPISpec`、`PathInfo`、`SwaggerUi` |
| sz-orm-masking | `DataMasker`、`MaskingRule` |
| sz-orm-audit | `SqlAuditor`、`SqlAuditContext` |
| sz-orm-batch | `BatchOperations`（trait）、`DefaultBatchOps`、`BatchResult`、`UpsertMode` |
| sz-orm-wasm | `WasmDatabase`、`WasmQuery` |
| sz-orm-lc | `LowCodeEngine`、`ModelDefinition`、`FieldDef`、`RelationDefinition` |
| sz-orm-vector | `PgVectorStore`（trait）、`InMemoryVectorStore`、`RealPgVectorStore`（feature `real-pg`）、`StubVectorStore`、`VectorRecord`、`SearchResult`、`VectorMetric`、`VectorError` |
| sz-orm-search | `SearchExt`（trait）、`SearchBuilder`、`SearchWrapper`、`SearchProvider`、`SearchQuery`、`SearchHit`、`SearchResult`、`MemorySearch`、`StubSearch`、`ElasticsearchProvider`（feature `real-es`）、`OpensearchProvider`（feature `real-opensearch`）、`MeilisearchProvider`（feature `real-meilisearch`）、`SearchError` |
| sz-orm-timeseries | `TimeseriesExt`（trait）、`TimeseriesBuilder`、`TimeseriesWrapper`、`TimeseriesProvider`、`Metric`、`TimeBucket`、`Aggregation`、`DownsampleConfig`、`MemoryTimeseries`、`StubTimeseries`、`RealTimescale`（feature `real-timescale`）、`TimescaleError` |
| sz-orm-postgis | `PostgisExt`（trait）、`PostgisBuilder`、`PostgisWrapper`、`PostgisProvider`、`Geometry`、`Point`、`LineString`、`Polygon`、`DEFAULT_SRID`、`MemoryPostgis`、`StubPostgis`、`RealPostgis`（feature `real-postgis`）、`PostgisError` |
| sz-orm-observability | `MetricsRegistry`、`MetricKind`、`MetricMeta`、`Counter`、`Gauge`、`Histogram`、`SloMonitor`、`SloConfig`、`SloBurnRate`（另有 feature `prometheus` / `otlp` 可选 exporter） |
| sz-orm-query-builder | `Query`、`SelectQuery`、`InsertQuery`、`UpdateQuery`、`DeleteQuery`、`SetQuery`、`BuiltQuery`、`SetOperator`、`UpsertStrategy` |
| sz-orm-oracle | `OraclePoolHandle`、`OracleConnectionFactory`、`OracleBlockingPool`、`OracleBlockingPoolConfig` |
| sz-orm-mssql | `MssqlPoolHandle`、`MssqlConnectionFactory` |
| sz-orm-axum | `PoolState`、`JsonRows`、`JsonResp<T>`、`transaction_layer`、`pool_into_state` |
| sz-orm-actix | `PoolState`、`JsonRows`、`JsonResp<T>`、`TransactionMiddleware` |

> sz-orm-dtx 包包含 TCC / Saga / CrossShard 三个分布式事务子模块，详见 §2.15。

#### 2.14.1 sz-orm-oracle — Oracle 数据库适配器

基于 `oracle` crate（ODPI-C 绑定）实现 `Connection` trait，支持 Oracle 12c/19c/21c/23ai。

| 类型 | 说明 |
|------|------|
| `OraclePoolHandle` | 连接池句柄，管理底层 `oracle::Connection` 池 |
| `OracleConnectionFactory` | `ConnectionFactory` 实现，创建新连接 |
| `OracleBlockingPool` | 专用阻塞线程池，隔离 Oracle 同步调用与主 runtime |
| `OracleBlockingPoolConfig` | 阻塞池配置（`max_blocking_threads`，默认 64） |

**占位符转换**：SQL 中的 `?` 自动转为 `:N`（N 从 1 递增）。

**环境变量**：`SZ_ORM_ORACLE_MAX_BLOCKING_THREADS` 覆盖默认阻塞线程数。

#### 2.14.2 sz-orm-mssql — SQL Server 数据库适配器

基于 `tiberius` crate（纯 Rust TDS 协议）实现 `Connection` trait，支持 SQL Server 2008+。

| 类型 | 说明 |
|------|------|
| `MssqlPoolHandle` | 连接池句柄，管理底层 `tiberius::Client<CompatTcpStream>` 池 |
| `MssqlConnectionFactory` | `ConnectionFactory` 实现，创建新连接 |

**占位符转换**：SQL 中的 `?` 自动转为 `@PN`（N 从 1 递增）。

**连接字符串格式**：`server=tcp:host,port;user=sa;password=xxx;database=xxx`。

#### 2.14.3 sz-orm-axum — axum Web 框架集成

为 axum 提供 SZ-ORM 集成组件。

| 类型/函数 | 说明 |
|-----------|------|
| `PoolState` | 连接池的 axum State 包装（实现 `Clone`） |
| `JsonRows` | 包装 `QueryRows` 实现 `IntoResponse` |
| `JsonResp<T>` | 通用 JSON 响应包装（`code/data/message` 三字段） |
| `transaction_layer` | 事务中间件（请求成功提交，失败回滚） |
| `pool_into_state` | 将 `Pool` 转为 `Arc<Pool>`（便于直接用作 State） |

#### 2.14.4 sz-orm-actix — actix-web Web 框架集成

为 actix-web 提供 SZ-ORM 集成组件。

| 类型 | 说明 |
|------|------|
| `PoolState` | 连接池的 actix-web 应用数据包装（实现 `FromRequest`） |
| `JsonRows` | 包装 `QueryRows` 实现 `Responder` |
| `JsonResp<T>` | 通用 JSON 响应包装（实现 `Responder`） |
| `TransactionMiddleware` | 事务中间件：请求前从池中 acquire 连接并 `begin_transaction`，将 `TransactionConn` 注入 request extensions 供 handler 复用；响应 2xx 提交、非 2xx 回滚。降级策略：未注册 `PoolState`/acquire/begin 失败时退化为透传 |

#### 2.14.5 sz-orm-query-builder — 独立查询构建器

提供与 sz-orm-core `QueryBuilder` 不同的独立 fluent API，支持 SELECT/INSERT/UPDATE/DELETE 四种语句及集合操作。

| 类型 | 说明 |
|------|------|
| `SelectQuery` | SELECT 查询入口（`SelectQuery::new()`；11.0.0 起门面 `Query` 已移除） |
| `SelectQuery` | SELECT 查询构建器（`columns` / `from` / `where_clause` / `order_by` / `limit` / `offset`） |
| `InsertQuery` | INSERT 查询构建器（支持 `UpsertStrategy`：`DoNothing` / `DoUpdate`） |
| `UpdateQuery` | UPDATE 查询构建器 |
| `DeleteQuery` | DELETE 查询构建器 |
| `SetQuery` | 集合操作查询（UNION / UNION ALL / INTERSECT / EXCEPT） |
| `BuiltQuery` | 已构建的查询（`sql()` 返回 SQL 字符串，`params()` 返回参数列表） |

### 2.15 sz-orm-dtx（分布式事务扩展）

`sz_orm_dtx` 包在原有 2PC（`DistributedTransaction` / `TransactionParticipant` / `TransactionState` / `ParticipantState` / `DtxManager`）基础上扩展了三个子模块：`tcc`、`cross_shard`、`saga`。

#### 2.15.1 基础 2PC（sz_orm_dtx 顶层）

| 类型 | 关键方法 |
|------|---------|
| `TransactionState` | `Active` / `Preparing` / `Prepared` / `Committing` / `Committed` / `RollingBack` / `RolledBack` / `Failed` |
| `ParticipantState` | `Active` / `Prepared` / `Committed` / `RolledBack` / `Failed` |
| `TransactionParticipant` | `new(id)` / `with_prepare(f)` / `with_commit(f)` / `with_rollback(f)` / `prepare()` / `commit()` / `rollback()` / `fail()`；`pub resource_id`、`pub state` |
| `DistributedTransaction` | `new(id)` / `state()` / `participants()` / `add_participant(p)` / `prepare()` / `commit()` / `rollback()`；`pub id` |
| `DtxManager` | `new()` / `begin(id)` / `add_participant(id, p)` / `prepare(id)` / `commit(id)` / `rollback(id)` / `get(id)` / `list()` / `participant_states(id)` |
| `ParticipantCallback` | `Arc<dyn Fn() -> Result<(), String> + Send + Sync>` |

#### 2.15.2 tcc 子模块（`sz_orm_dtx::tcc`）

TCC（Try-Confirm-Cancel）补偿型分布式事务，每个分支需实现 try / confirm / cancel 三个回调，且 confirm/cancel 必须幂等。

**类型与状态枚举**

```rust
pub enum TccState {
    Init, Trying, Tried, Confirming, Confirmed,
    Cancelling, Cancelled, Failed,
}

impl TccState {
    pub fn is_terminal(&self) -> bool;            // Confirmed | Cancelled | Failed
    pub fn can_retry_confirm(&self) -> bool;      // Confirming | Failed
    pub fn can_retry_cancel(&self) -> bool;       // Cancelling | Failed
}

pub enum TccParticipantState {
    Init, Tried, Confirmed, Cancelled, Failed,
}

pub type TccCallback = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
```

**TccParticipant（分支事务）**

| 字段/方法 | 签名 | 说明 |
|----------|------|------|
| pub 字段 | `resource_id: String` / `state: TccParticipantState` / `try_attempts: u32` / `confirm_attempts: u32` / `cancel_attempts: u32` | 公开状态 |
| `new` | `(resource_id: impl Into<String>) -> Self` | 创建分支 |
| `with_try` | `<F: Fn() -> Result<(), String> + Send + Sync + 'static>(self, f: F) -> Self` | 设置 try 回调（builder） |
| `with_confirm` | 同上 | 设置 confirm 回调（必须幂等） |
| `with_cancel` | 同上 | 设置 cancel 回调（必须幂等） |
| `try_phase` | `(&mut self) -> Result<(), String>` | 执行 try，成功 → `Tried`，失败 → `Failed` |
| `confirm_phase` | `(&mut self) -> Result<(), String>` | 执行 confirm，成功 → `Confirmed` |
| `cancel_phase` | `(&mut self) -> Result<(), String>` | 执行 cancel，成功 → `Cancelled` |
| `fail` | `(&mut self)` | 标记分支失败 |
| `is_tried` | `(&self) -> bool` | Try 曾成功（含已 confirm/cancel） |

**TccCoordinator（协调器）**

| 字段/方法 | 签名 | 说明 |
|----------|------|------|
| pub 字段 | `tx_id: String` | 事务 ID |
| `new` | `(tx_id: impl Into<String>) -> Self` | 创建协调器 |
| `state` | `(&self) -> TccState` | 当前事务状态 |
| `participants` | `(&self) -> &[TccParticipant]` | 所有分支 |
| `add_participant` | `(&mut self, p: TccParticipant)` | 注册分支 |
| `execute` | `(&mut self) -> Result<(), TccError>` | 完整 TCC 流程：try 全成功 → confirm；任一失败 → 自动 cancel |
| `try_phase` | `(&mut self) -> Result<(), TccError>` | 仅执行 Try 阶段 |
| `confirm_phase` | `(&mut self) -> Result<(), TccError>` | 执行 Confirm（须 Tried/Confirming/Failed） |
| `cancel_phase` | `(&mut self) -> Result<(), TccError>` | 执行 Cancel（须 Tried/Cancelling/Failed/Trying） |
| `retry_confirm` | `(&mut self) -> Result<(), TccError>` | 重试 Confirm（跳过已 Confirmed 分支） |
| `retry_cancel` | `(&mut self) -> Result<(), TccError>` | 重试 Cancel（跳过已 Cancelled/Confirmed/Init 分支） |

**TccError**

```rust
pub enum TccError {
    TryFailed { resource_id: String, reason: String, cancelled_count: usize },
    ConfirmFailed { resource_id: String, reason: String },
    CancelFailed { reason: String },
    InvalidState { current: TccState, expected: &'static str },
    ParticipantNotFound { resource_id: String },
}
```

**TccManager（全局管理器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `() -> Self` | 创建管理器（`Default` 已实现） |
| `register` | `(&self, tx_id: impl Into<String>) -> Result<(), TccError>` | 注册新事务 |
| `add_participant` | `(&self, tx_id: &str, p: TccParticipant) -> Result<(), TccError>` | 添加分支 |
| `execute` | `(&self, tx_id: &str) -> Result<(), TccError>` | 执行完整 TCC |
| `get_state` | `(&self, tx_id: &str) -> Option<TccState>` | 查询状态 |
| `retry_confirm` | `(&self, tx_id: &str) -> Result<(), TccError>` | 重试 Confirm |
| `retry_cancel` | `(&self, tx_id: &str) -> Result<(), TccError>` | 重试 Cancel |
| `list_failed` | `(&self) -> Vec<String>` | 列出 Failed 事务（按 ID 排序） |
| `list_all` | `(&self) -> Vec<String>` | 列出所有事务 ID（按 ID 排序） |

**用法示例**

```rust
use sz_orm_dtx::tcc::{TccCoordinator, TccParticipant, TccState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

let mut coord = TccCoordinator::new("tx-transfer-001");

let frozen = Arc::new(AtomicU32::new(0));
let confirmed = Arc::new(AtomicU32::new(0));
let cancelled = Arc::new(AtomicU32::new(0));

let f1 = frozen.clone();
let c1 = confirmed.clone();
let ca1 = cancelled.clone();
coord.add_participant(
    TccParticipant::new("account-deduct")
        .with_try(move || { f1.fetch_add(1, Ordering::SeqCst); Ok(()) })
        .with_confirm(move || { c1.fetch_add(1, Ordering::SeqCst); Ok(()) })
        .with_cancel(move || { ca1.fetch_add(1, Ordering::SeqCst); Ok(()) }),
);

// 全部 try 成功 → 自动 confirm
coord.execute().unwrap();
assert_eq!(frozen.load(Ordering::SeqCst), 1);
assert_eq!(confirmed.load(Ordering::SeqCst), 1);
assert_eq!(cancelled.load(Ordering::SeqCst), 0);
assert_eq!(coord.state(), TccState::Confirmed);
```

#### 2.15.3 cross_shard 子模块（`sz_orm_dtx::cross_shard`）

跨分片 ACID 协调器，基于 2PC 实现。按 `shard_id` 自动分组操作，每个分片合并为一个 `TransactionParticipant`。流程：`prepare 全部分片` → 全部成功 → `commit`；任一失败 → `rollback` 已 prepare 的分片。

**类型与枚举**

```rust
pub type OperationCallback = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

pub enum CrossShardError {
    NoOperations,
    NotPrepared,
    PrepareFailed(String),
    CommitFailed(String),
    RollbackFailed(String),
}
```

**ShardOperation（单分片操作）**

| 字段/方法 | 签名 | 说明 |
|----------|------|------|
| pub 字段 | `shard_id: String` / `name: String` | 分片与操作名 |
| `new` | `(shard_id: impl Into<String>, name: impl Into<String>) -> Self` | 创建操作 |
| `with_prepare` | `<F: Fn() -> Result<(), String> + Send + Sync + 'static>(self, f: F) -> Self` | 设置 prepare 回调 |
| `with_commit` | 同上 | 设置 commit 回调 |
| `with_rollback` | 同上 | 设置 rollback 回调 |

**CrossShardCoordinator（协调器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `(tx_id: impl Into<String>) -> Self` | 创建协调器 |
| `tx_id` | `(&self) -> &str` | 事务 ID |
| `add_shard_operation` | `(&mut self, op: ShardOperation) -> &mut Self` | 注册操作（builder 风格） |
| `add_operation` | `(&mut self, shard_id, prepare, commit, rollback) -> &mut Self` | 注册操作（闭包风格） |
| `operations_by_shard` | `(&self) -> HashMap<String, Vec<&ShardOperation>>` | 按分片分组 |
| `operation_count` | `(&self) -> usize` | 已注册操作数（未去重） |
| `shard_count` | `(&self) -> usize` | 涉及分片数（去重） |
| `execute` | `(&mut self) -> Result<(), CrossShardError>` | 完整 2PC：prepare → commit |
| `prepare_only` | `(&mut self) -> Result<(), CrossShardError>` | 仅 prepare（手动两阶段） |
| `commit` | `(&mut self) -> Result<(), CrossShardError>` | prepare 后手动 commit |
| `rollback` | `(&mut self) -> Result<(), CrossShardError>` | prepare 后手动 rollback |
| `state` | `(&self) -> Option<TransactionState>` | 底层 2PC 事务状态 |
| `participant_states` | `(&self) -> Option<Vec<ParticipantState>>` | 各分片状态 |
| `participant_ids` | `(&self) -> Option<Vec<String>>` | 各分片资源 ID |

**用法示例**

```rust
use sz_orm_dtx::cross_shard::CrossShardCoordinator;
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};

let prepared = Arc::new(AtomicU32::new(0));
let committed = Arc::new(AtomicU32::new(0));

let mut coord = CrossShardCoordinator::new("tx-order-001");

let p1 = prepared.clone();
let c1 = committed.clone();
coord.add_operation("shard-orders", move || { p1.fetch_add(1, Ordering::SeqCst); Ok(()) },
    move || { c1.fetch_add(1, Ordering::SeqCst); Ok(()) },
    || Ok(()));

let p2 = prepared.clone();
let c2 = committed.clone();
coord.add_operation("shard-inventory", move || { p2.fetch_add(1, Ordering::SeqCst); Ok(()) },
    move || { c2.fetch_add(1, Ordering::SeqCst); Ok(()) },
    || Ok(()));

coord.execute().unwrap();
assert_eq!(prepared.load(Ordering::SeqCst), 2);
assert_eq!(committed.load(Ordering::SeqCst), 2);
```

#### 2.15.4 saga 子模块（`sz_orm_dtx::saga`）

协调式（Orchestration）Saga，将长事务拆分为有序步骤，每步包含 action 与 compensation；任一步骤失败时，按反向顺序对已成功步骤执行补偿。

**类型与枚举**

```rust
pub type SagaAction       = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
pub type SagaCompensation = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

pub enum SagaState {
    New, Running, Completed,
    Compensating, Compensated,
    CompensationFailed, Failed,
}

pub enum StepState {
    Pending, Completed, Compensated, Failed, CompensationFailed,
}

pub enum SagaResult {
    Success,
    Compensated { failed_step: String, reason: String },
    CompensationFailed {
        failed_step: String,
        failure_reason: String,
        compensation_failed_step: String,
        compensation_reason: String,
    },
}
```

**SagaStep（步骤）**

| 字段/方法 | 签名 | 说明 |
|----------|------|------|
| pub 字段 | `name: String` / `state: StepState` | 步骤名与状态 |
| `new` | `(name: &str) -> Self` | 创建步骤 |
| `with_action` | `<F: Fn() -> Result<(), String> + Send + Sync + 'static>(self, f: F) -> Self` | 设置动作回调 |
| `with_compensation` | 同上 | 设置补偿回调 |
| `execute_action` | `(&mut self) -> Result<(), String>` | 执行动作（成功 → `Completed`，失败 → `Failed`） |
| `execute_compensation` | `(&mut self) -> Result<(), String>` | 执行补偿（成功 → `Compensated`，失败 → `CompensationFailed`） |
| `is_completed` | `(&self) -> bool` | 是否已成功 |
| `needs_compensation` | `(&self) -> bool` | 是否需要补偿（`Completed` 状态） |

**Saga（协调器）**

| 字段/方法 | 签名 | 说明 |
|----------|------|------|
| pub 字段 | `id: String` | Saga 标识 |
| `new` | `(id: &str) -> Self` | 创建 Saga |
| `state` | `(&self) -> SagaState` | 当前状态 |
| `steps` | `(&self) -> &[SagaStep]` | 所有步骤 |
| `last_result` | `(&self) -> Option<&SagaResult>` | 最近执行结果 |
| `completed_count` | `(&self) -> usize` | 已成功步骤数 |
| `add_step` | `(&mut self, step: SagaStep) -> Result<(), String>` | 添加步骤（仅 New 状态） |
| `with_step` | `(self, step: SagaStep) -> Self` | 链式添加步骤（非 New 状态静默忽略） |
| `execute` | `(&mut self) -> Result<SagaResult, String>` | 执行 Saga；任一步骤失败按反向顺序补偿 |
| `reset` | `(&mut self)` | 重置为 New 状态（清除步骤状态与结果） |

**SagaManager（管理器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `() -> Self` | 创建管理器（`Default` 已实现） |
| `register` | `(&self, saga: Saga) -> Result<(), String>` | 注册 Saga |
| `execute` | `(&self, id: &str) -> Result<SagaResult, String>` | 执行指定 Saga |
| `state` | `(&self, id: &str) -> Option<SagaState>` | 查询状态 |
| `step_states` | `(&self, id: &str) -> Option<Vec<StepState>>` | 查询步骤状态 |
| `list` | `(&self) -> Vec<String>` | 列出所有 Saga ID（排序） |
| `remove` | `(&self, id: &str) -> Option<SagaState>` | 删除 Saga |
| `reset` | `(&self, id: &str) -> Result<(), String>` | 重置 Saga |

**用法示例**

```rust
use sz_orm_dtx::saga::{Saga, SagaStep, SagaState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

let counter = Arc::new(AtomicU32::new(0));
let c1 = counter.clone();
let c2 = counter.clone();
let c1r = counter.clone();
let c2r = counter.clone();

let mut saga = Saga::new("order-create");
saga.add_step(SagaStep::new("step1")
    .with_action(move || { c1.fetch_add(1, Ordering::SeqCst); Ok(()) })
    .with_compensation(move || { c1r.fetch_sub(1, Ordering::SeqCst); Ok(()) })).unwrap();
saga.add_step(SagaStep::new("step2")
    .with_action(move || { c2.fetch_add(1, Ordering::SeqCst); Ok(()) })
    .with_compensation(move || { c2r.fetch_sub(1, Ordering::SeqCst); Ok(()) })).unwrap();

saga.execute().unwrap();
assert_eq!(counter.load(Ordering::SeqCst), 2);
assert_eq!(saga.state(), SagaState::Completed);
```

### 2.20 sz-orm-vector（pgvector 向量数据库）

提供 pgvector 向量数据库集成，支持 PostgreSQL 向量扩展。

**核心 trait**：

```rust
pub trait PgVectorStore: Send + Sync {
    async fn create_collection(&self, name: &str, dimension: usize, metric: Option<VectorMetric>) -> Result<(), VectorError>;
    async fn delete_collection(&self, name: &str) -> Result<(), VectorError>;
    async fn insert(&self, collection: &str, records: Vec<VectorRecord>) -> Result<(), VectorError>;
    async fn search(&self, collection: &str, query: &[f32], top_k: usize) -> Result<Vec<SearchResult>, VectorError>;
    async fn get(&self, collection: &str, id: &str) -> Result<Option<VectorRecord>, VectorError>;
    async fn delete(&self, collection: &str, ids: Vec<String>) -> Result<u64, VectorError>;
    async fn count(&self, collection: &str) -> Result<usize, VectorError>;
}
```

**数据结构**：

| 类型 | 说明 |
|------|------|
| `VectorRecord` | 向量记录：id（String）、vector（Vec\<f32\>）、score（Option\<f32\>）、metadata（Option\<HashMap\<String, serde_json::Value\>\>）；插入为 upsert 语义（相同 id 覆盖） |
| `SearchResult` | 搜索结果：id（String）、score（f32，相似度，越大越相似）、vector（Vec\<f32\>）、text（Option\<String\>）、metadata |
| `VectorMetric` | 相似度度量：Cosine（余弦，默认，操作符 `<=>`）、Euclidean（欧几里得，`<->`）、DotProduct（点积，`<#>`） |

**实现**：

| 实现 | 说明 |
|------|------|
| `InMemoryVectorStore` | 内存实现，支持 cosine/euclidean/dot 三种度量，无需外部依赖 |
| `RealPgVectorStore` | 真实 PG + pgvector（feature `real-pg`），tokio-postgres 延迟连接（`OnceCell`，首次查询时建立），参数化 SQL；配套配置 `RealPgConfig` |
| `StubVectorStore` | Stub 实现，所有方法返回 `VectorError::Unsupported` |

**安全性**：
- 所有数据查询使用参数化查询（$1, $2），表名/集合名禁止字符串拼接
- 集合名严格校验（仅 ASCII 字母数字+下划线，须以字母或下划线开头，最大 63 字符）
- 维度校验（1-16000）

**pgvector 表结构**：
```sql
-- 集合元信息表
CREATE TABLE IF NOT EXISTS collections (
    name TEXT PRIMARY KEY,
    dimension INT NOT NULL,
    metric TEXT NOT NULL
);

-- 向量表（每个集合独立一张）
CREATE TABLE IF NOT EXISTS vectors_{name} (
    id TEXT NOT NULL,
    embedding vector({dimension}),
    metadata JSONB DEFAULT '{}'::jsonb,
    text TEXT DEFAULT '',
    PRIMARY KEY (id)
);

-- 相似度搜索（按集合度量自动选择 <=> / <-> / <#> 操作符）
SELECT id, embedding, metadata, text, (embedding <=> $1::vector) AS distance
FROM vectors_{name}
ORDER BY distance
LIMIT $2;
```

`VectorError` 变体：`CollectionNotFound` / `DimensionMismatch` / `Unsupported` / `Query` / `Connection` / `InvalidConfig` / `InvalidIdentifier`。

### 2.21 NL→SQL 自然语言转 SQL（sz-orm-ai 包）

提供自然语言到 SQL 的转换，所有输出经过安全验证。

**核心 trait**：

```rust
pub trait Nl2SqlEngine: Send + Sync {
    async fn generate(&self, nl_query: &str, schema: &SchemaContext) -> Result<SqlQuery, Nl2SqlError>;
    async fn validate(&self, query: &SqlQuery) -> Result<bool, Nl2SqlError>;
}
```

**数据结构**：

| 类型 | 说明 |
|------|------|
| `SqlQuery` | 生成的 SQL：sql（String）、explanation（String）、confidence（f32，0.0-1.0） |
| `SchemaContext` | 数据库 schema 上下文：tables（Vec\<TableInfo\>） |
| `TableInfo` | 表信息：name（String）、columns（Vec\<ColumnInfo\>） |
| `ColumnInfo` | 列信息：name（String）、data_type（String）、nullable（bool）、is_primary_key（bool） |

**实现**：

| 实现 | 说明 |
|------|------|
| `SimpleNl2SqlEngine` | 规则引擎（内存），关键词匹配，支持 SELECT/COUNT/聚合/WHERE/ORDER BY/GROUP BY/JOIN/LIMIT，参数化 SQL；支持 `with_alias` 表别名 |
| `OpenAINl2SqlEngine` | OpenAI 兼容 API（feature `real`），GPT-4o-mini 默认，system prompt 含 schema，双重安全验证 |

**安全验证（safety 模块）**：

| 函数 | 说明 |
|------|------|
| `validate_select_only(sql)` | 只允许 SELECT（trim 后以 SELECT 开头，不区分大小写） |
| `validate_no_injection(sql)` | 检测注释、UNION、布尔注入、写入关键字、引号逃逸等 |
| `sanitize_sql(sql)` | 清理行注释/块注释/控制字符 |

**生成的 SQL 规则**：
- 只允许 SELECT（禁止 DROP/ALTER/TRUNCATE/INSERT/UPDATE/DELETE）
- 所有值使用 $1, $2 参数化占位符，禁止字符串拼接
- 自动检测 SQL 注入模式

### 2.16 sz-orm-core：JSON 查询（`sz_orm_core::json_query`）

提供 think-orm 风格的链式 JSON 字段查询与更新构造器，支持 MySQL / PostgreSQL / SQLite 三种方言。

**三方言映射表**

| 操作 | MySQL | PostgreSQL | SQLite |
|------|-------|-----------|--------|
| 取字段 | `` `col`->'$.field' `` | `"col"->>'field'` | `json_extract(col, '$.field')` |
| 取路径 | `` `col`->'$.a.b' `` | `"col"->>'a'->>'b'` | `json_extract(col, '$.a.b')` |
| 键存在 | `JSON_CONTAINS_PATH(col, 'one', '$.k')` | `"col" ? 'k'` / `#>` 路径 | `json_type(col, '$.k') IS NOT NULL` |
| 数组长度 | `JSON_LENGTH(col->'$.p')` | `jsonb_array_length(col#>>'{p}')` | `json_array_length(json_extract(col,'$.p'))` |
| 数组包含 | `JSON_CONTAINS(col, '"v"', '$.p')` | `col @> '{"p":"v"}'` | `EXISTS (SELECT 1 FROM json_each(...))` |
| SET 字段 | `JSON_SET(col, '$.k', v)` | `jsonb_set(col, '{k}', v)` | `json_set(col, '$.k', v)` |
| REMOVE 字段 | `JSON_REMOVE(col, '$.k')` | `col - 'k'` | `json_remove(col, '$.k')` |
| 数组追加 | `JSON_ARRAY_APPEND(col, '$.k', v)` | `jsonb_set(col, '{k}', (col#>'{k}') \|\| to_jsonb(v))` | `json_set(col, '$.k', json_insert(...))` |

**JsonQuery（查询构造器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `(db_type: DbType, column: impl Into<String>) -> Self` | 创建构造器 |
| `path` | `(self, path: impl Into<String>) -> Self` | 指定 JSON 路径（如 `theme` 或 `a.b.c`） |
| `build_extract` | `(&self) -> String` | 构建取字段表达式（左侧值） |
| `eq_string` / `eq_i64` / `eq_f64` | `(self, v) -> String` | `=` 比较 |
| `ne_string` | `(self, v: &str) -> String` | `!=` 比较 |
| `gt_string` / `lt_string` / `ge_string` / `le_string` | `(self, v: &str) -> String` | 字符串 `>` / `<` / `>=` / `<=` |
| `gt_i64` / `lt_i64` / `ge_i64` / `le_i64` | `(self, v: i64) -> String` | 整数 `>` / `<` / `>=` / `<=` |
| `between_i64` | `(self, low: i64, high: i64) -> String` | `BETWEEN` |
| `in_strs` | `(self, &[&str]) -> String` | `IN (字符串列表)` |
| `in_i64s` | `(self, &[i64]) -> String` | `IN (整数列表)` |
| `like` | `(self, v: &str) -> String` | `LIKE '%v%'` |
| `is_null` / `is_not_null` | `(self) -> String` | NULL 判断 |
| `has_key` | `(self) -> String` | 键存在性检查 |
| `json_type_eq` | `(self, expected: &str) -> String` | JSON 类型检查（`'integer'`/`'string'`/`'array'` 等） |
| `contains` | `(self, v: &str) -> String` | 数组包含某元素 |
| `array_length_eq` | `(self, length: i64) -> String` | 数组长度比较 |
| `column` | `(&self) -> &str` | 返回列名 |
| `db_type` | `(&self) -> DbType` | 返回数据库类型 |

**JsonUpdate（更新构造器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `(db_type: DbType, column: impl Into<String>) -> Self` | 创建更新构造器 |
| `set_str` | `(self, key: impl Into<String>, value: &str) -> Self` | SET 字符串字段 |
| `set_i64` | `(self, key: impl Into<String>, value: i64) -> Self` | SET 整数字段 |
| `set_bool` | `(self, key: impl Into<String>, value: bool) -> Self` | SET 布尔字段 |
| `array_append_str` | `(self, key: impl Into<String>, value: &str) -> Self` | 数组追加字符串元素 |
| `array_append_i64` | `(self, key: impl Into<String>, value: i64) -> Self` | 数组追加整数元素 |
| `remove_key` | `(self, key: impl Into<String>) -> Self` | 删除指定 JSON 路径字段 |
| `build_set` | `(&self) -> String` | 构建 SET 子句片段（不含 `SET` 关键字） |

**用法示例**

```rust
use sz_orm_core::json_query::JsonQuery;
use sz_orm_core::DbType;

// MySQL: WHERE `prefs`->'$.theme' = 'dark'
let cond = JsonQuery::new(DbType::MySQL, "prefs")
    .path("theme")
    .eq_string("dark");

// MySQL: UPDATE ... SET `prefs` = JSON_SET(`prefs`, '$.theme', 'dark')
use sz_orm_core::json_query::JsonUpdate;
let set_clause = JsonUpdate::new(DbType::MySQL, "prefs")
    .set_str("theme", "dark")
    .set_bool("dark_mode", true)
    .build_set();
```

### 2.17 sz-orm-core：find_with_related（`sz_orm_core::find_with_related`）

SeaORM 风格的关联查询 API。由于 QueryBuilder 主要生成 SQL（不直接执行），本模块提供"生成关联查询 SQL"的辅助 API。

**FindWithRelated\<\'a\>（JOIN 模式构造器，适合 1:1 / N:1）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `(dialect: &'a dyn Dialect, main_table, related_table, foreign_key, primary_key, left_join: bool) -> Result<Self, DbError>` | 创建构造器（标识符合法性校验，失败返回 `DbError`） |
| — | 无 `where_cond` / `where_eq` 方法 | 本构造器不承载 WHERE；过滤条件经自由函数 `main_where` / `related_where` 参数传入 |
| `order_by` | `(self, field: impl Into<String>) -> Self` | ORDER BY ASC |
| `order_desc` | `(self, field: impl Into<String>) -> Self` | ORDER BY DESC |
| `limit` | `(self, n: usize) -> Self` | LIMIT |
| `offset` | `(self, n: usize) -> Self` | OFFSET |
| `build` | `(&self) -> String` | 构建 JOIN SELECT SQL |

**自由函数**

| 函数 | 签名 | 说明 |
|------|------|------|
| `inspect_relation` | `(relations: &'a HashMap<&'a str, Relation>, name: &'a str) -> Option<(&'a str, &'a str, &'a str, bool)>` | 从 relations map 提取 `(related_table, foreign_key, primary_key, is_many)` |
| `find_with_related_join` | `(dialect, main_table, related_table, foreign_key, primary_key, left_join) -> FindWithRelated<'a>` | 便捷创建 JOIN 构造器（等价 `FindWithRelated::new(...)`） |
| `find_with_related_eager_sql` | `(dialect, main_table, related_table, foreign_key, main_where: Option<&str>) -> (String, String)` | 生成 eager load 两条 SQL（主表 SQL + 关联表 IN(?) 模板） |
| `find_with_related_subquery` | `(dialect, main_table, related_table, foreign_key, primary_key, related_where: Option<&str>) -> String` | 生成子查询 SQL（适合 1:N，避免行膨胀） |

**WithRelation\<\'a\>（SeaORM find_with_related 风格）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `(dialect: &'a dyn Dialect, main_table: impl Into<String>) -> Self` | 创建加载器 |
| `with_has_many` | `(self, related: &'a str, foreign_key, primary_key) -> Self` | 添加 HasMany 关联 |
| `with_has_one` | 同上 | 添加 HasOne 关联 |
| `with_belongs_to` | 同上 | 添加 BelongsTo 关联 |
| `load_eager` | `(self, main_where: Option<&str>) -> Self` | 标记 eager load 模式 |
| `load_join` | `(&self, main_where: Option<&str>) -> String` | 生成 JOIN 模式 SQL（HasMany/HasOne → LEFT JOIN；BelongsTo → INNER JOIN） |
| `main_sql` | `(&self) -> String` | 主表 SQL |
| `related_sql` | `(&self, name: &str) -> Option<String>` | 关联表 SQL（默认占位符 `?`） |
| `related_sql_with_ids` | `(&self, name: &str, ids: impl IntoIterator<Item = impl ToString>) -> Option<String>` | 关联表 SQL（用具体 ID 列表填充） |
| `relation_names` | `(&self) -> Vec<&str>` | 所有已注册关联名 |

**用法示例**

```rust
use sz_orm_core::find_with_related::find_with_related_join;
use sz_orm_core::{get_dialect, DbType};

let dialect = get_dialect(DbType::MySQL).unwrap();
let sql = find_with_related_join(
    &*dialect, "users", "orders", "user_id", "id", true,
)
    .expect("join 构建失败")
    .order_desc("created_at")
    .limit(10)
    .build();
```

### 2.18 sz-orm-core：强类型 AST（`sz_orm_core::typed_ast`）

Diesel 风格的强类型 SQL 表达式 AST，让列类型不匹配、跨表列引用等错误在编译期被捕获。所有表达式为零成本抽象（ZST），仅在编译期携带类型信息。

**类型标记与 trait**

```rust
pub trait SqlType: 'static {}
pub struct Bool;    impl SqlType for Bool {}
pub struct Integer; impl SqlType for Integer {}
pub struct Text;    impl SqlType for Text {}

pub trait TypedExpression {
    type SqlType: SqlType;
    fn to_sql(&self, dialect: &dyn Dialect) -> (String, Vec<String>);
}
```

**表达式类型**

| 类型 | 签名 | 说明 |
|------|------|------|
| `ColumnExpr<C: TypedColumn>` | `new() -> Self` | 列引用表达式 |
| `Literal<T: ToString + Clone>` | `new(value: T) -> Self` | 字面量表达式（参数化） |
| `Eq<C, V>` / `Ne<C, V>` | `new(col: C, value: V) -> Self` | `=` / `!=` 比较，`SqlType = Bool` |
| `Lt<C, V>` / `Gt<C, V>` | 同上 | `<` / `>` 比较 |
| `Le<C, V>` / `Ge<C, V>` | 同上 | `<=` / `>=` 比较 |
| `And<L, R>` / `Or<L, R>` | `new(left: L, right: R) -> Self` | 逻辑 AND / OR；子表达式均要求 `SqlType = Bool` |

**TypedSelectQuery\<T\>（类型安全 SELECT 构造器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `() -> Self`（`Default` 已实现） | 创建查询，泛型 `T: TypedTable` 锁定主表 |
| `filter` | `<E: TypedExpression<SqlType = Bool> + 'static>(self, expr: E) -> Self` | 添加 WHERE（AND 连接） |
| `limit` | `(self, n: usize) -> Self` | LIMIT |
| `offset` | `(self, n: usize) -> Self` | OFFSET |
| `build` | `(&self, dialect: &dyn Dialect) -> (String, Vec<String>)` | 构建 SQL 与参数 |

**TypedColumnExt trait（列扩展便捷方法）**

```rust
pub trait TypedColumnExt: TypedColumn + Sized {
    fn eq<V: Clone + ToString>(self, value: V) -> Eq<Self, V>;
    fn ne<V: Clone + ToString>(self, value: V) -> Ne<Self, V>;
    fn lt<V: Clone + ToString>(self, value: V) -> Lt<Self, V>;
    fn gt<V: Clone + ToString>(self, value: V) -> Gt<Self, V>;
    fn le<V: Clone + ToString>(self, value: V) -> Le<Self, V>;
    fn ge<V: Clone + ToString>(self, value: V) -> Ge<Self, V>;
}
```

**类型安全保证**

- `Eq<C, T>` 要求 `C: TypedColumn<RustType = T>`，列类型必须与值类型匹配
- `And<L, R>` 要求 `L: TypedExpression<SqlType = Bool>`，`R: TypedExpression<SqlType = Bool>`
- `TypedSelectQuery::filter<E>` 要求 `E: TypedExpression<SqlType = Bool>`
- 跨表列引用：通过 `TypedColumn::Table` 关联类型 + `TypedSelectQuery<T>::filter` 的 `T` 约束

**用法示例**

```ignore
use sz_orm_core::typed::{TypedTable, TypedColumn};
use sz_orm_core::typed_ast::*;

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
}

let q = TypedSelectQuery::<users>::new()
    .filter(users::id.eq(42))         // ✅ i64 列与 i64 值
    .filter(users::name.eq("Alice")); // ✅ String 列与 &str 值

// 编译期拒绝：
// q.filter(users::id.eq("Alice"));  // ❌ 类型不匹配
```

### 2.19 sz-orm-core：动态 SQL（`sz_orm_core::dynamic_sql`）

rbatis 风格的 XML 动态 SQL 模板构造器。支持 `<select>` / `<insert>` / `<update>` / `<delete>` 顶层语句，以及 `<if>` / `<where>` / `<set>` / `<foreach>` / `<choose><when><otherwise>` / `<trim>` 等动态标签。

**模板语法表**

| 语法 | 含义 | 安全性 |
|------|------|--------|
| `#{name}` | 命名参数绑定（生成占位符 `?` 并收集绑定值） | ✅ 安全，自动参数化 |
| `${name}` | 字符串插值（直接拼入 SQL） | ⚠️ 注入风险，仅在受控场景使用 |

**XML 标签**

| 标签 | 作用 |
|------|------|
| `<select id>` / `<insert id>` / `<update id>` / `<delete id>` | 语句容器 |
| `<if test="expr">` | 条件包含 |
| `<where>` | WHERE 子句（自动剥离首个 AND/OR） |
| `<set>` | SET 子句（自动剥离末尾逗号） |
| `<foreach collection="x" item="i" separator=",">` | 循环展开（用于 IN 子句） |
| `<choose>` / `<when test="expr">` / `<otherwise>` | 多分支选择 |
| `<trim prefix="..." suffix="..." prefixOverrides="AND">` | 通用前后缀修剪 |

**if test 表达式语法**：`name != null`、`name == 'Alice'`、`age > 18`、`status != null && status != ''` 等。

**类型与枚举**

```rust
pub enum DynamicSqlError {
    ParseError(String),
    StatementNotFound(String),
    EvalError(String),
    MissingParam(String),
}

pub enum ParamValue {
    Null, String(String), Int(i64), Float(f64), Bool(bool), Array(Vec<ParamValue>),
}
```

**SqlParams（命名参数容器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `() -> Self`（`Default` 已实现） | 创建空参数集 |
| `set` | `(&mut self, name: &str, value: &str)` | 设置字符串参数 |
| `set_int` | `(&mut self, name: &str, value: i64)` | 设置整数 |
| `set_float` | `(&mut self, name: &str, value: f64)` | 设置浮点 |
| `set_bool` | `(&mut self, name: &str, value: bool)` | 设置布尔 |
| `set_null` | `(&mut self, name: &str)` | 设置 null |
| `set_array` | `(&mut self, name: &str, values: Vec<ParamValue>)` | 设置数组（foreach 用） |
| `get` | `(&self, name: &str) -> Option<&ParamValue>` | 获取参数值 |
| `contains` | `(&self, name: &str) -> bool` | 是否存在 |
| `is_null` | `(&self, name: &str) -> bool` | 为 null 或不存在 |
| `is_not_null` | `(&self, name: &str) -> bool` | 不为 null |
| `names` | `(&self) -> Vec<String>` | 所有参数名 |

**DynamicSqlParser（解析器）**

| 方法 | 签名 | 说明 |
|------|------|------|
| `new` | `() -> Self` | 创建空解析器 |
| `from_xml` | `(xml: &str) -> Result<Self, DynamicSqlError>` | 从 XML 字符串解析 |
| `build` | `(&self, id: &str, params: &SqlParams) -> Result<String, DynamicSqlError>` | 构建 SQL（仅 SQL 文本） |
| `build_with_binds` | `(&self, id: &str, params: &SqlParams) -> Result<(String, Vec<ParamValue>), DynamicSqlError>` | 构建 SQL + 绑定参数（按出现顺序） |
| `statement_ids` | `(&self) -> Vec<String>` | 列出所有已注册语句 ID（排序） |

**用法示例**

```ignore
use sz_orm_core::dynamic_sql::{DynamicSqlParser, SqlParams};

let xml = r#"
<select id="find_users">
    SELECT * FROM users
    <where>
        <if test="name != null">AND name = #{name}</if>
        <if test="age != null">AND age &gt; #{age}</if>
    </where>
</select>
"#;

let parser = DynamicSqlParser::from_xml(xml).unwrap();
let mut params = SqlParams::new();
params.set("name", "Alice");
// params.set_int("age", 18);  // 不设置则 if 不生效

let sql = parser.build("find_users", &params).unwrap();
// SELECT * FROM users WHERE name = ?

let (sql, binds) = parser.build_with_binds("find_users", &params).unwrap();
// binds == vec![ParamValue::String("Alice".into())]
```

### 2.22 sz-orm-core 高级特性模块（21 个）

以下 21 个模块位于 `sz_orm_core::` 命名空间下，提供访问器、行为、权限、脏字段、动态过滤、实体图、SQL 守卫、Hydration、JOIN DSL、二级缓存、Lambda 查询、观察者、乐观锁、Phinx 迁移、Queryable、快速查询、仓储、ResultMap、Schema 生成、SQL 安全、TypeHandler 等高级能力。**使用示例见 [使用指南 §3.7](sz-orm使用指南.md#37-sz-orm-core-高级特性模块21-个)**。

#### 2.22.1 `sz_orm_core::accessors` — 字段访问器/修改器 + 类型转换

| 类型 | 签名 | 说明 |
|------|------|------|
| `CastType` | `enum { Integer, Float, Boolean, String, Json, DateTime, Date, Time, Bytes, Array }` | 支持的字段类型转换种类 |
| `Accessor` | `trait { fn field(&self) -> &str; fn read(&self, value: Value) -> Value; }` | 字段读取器接口 |
| `Mutator` | `trait { fn field(&self) -> &str; fn write(&self, value: Value) -> Value; }` | 字段修改器接口 |
| `ClosureAccessor` / `ClosureMutator` | `new(field, FnMut(Value) -> Value) -> Self` | 闭包风格实现 |
| `AttributeCaster` | `cast_read(value, target) -> Value` / `cast_write(value, target) -> Value` | 双向类型转换 |
| `AccessorRegistry` | `new()` / `register_accessor()` / `register_mutator()` / `register_cast()` / `read(field, value)` / `write(field, value)` / `cast_read()` / `cast_write()` | 统一注册中心 |

#### 2.22.2 `sz_orm_core::behaviors` — 可插拔行为系统

| 类型 | 签名 | 说明 |
|------|------|------|
| `Behavior` | `trait { fn name(&self) -> &'static str; fn before_insert/.../after_find(&self, entity: &mut T) -> BehaviorResult<()>; }` | 行为生命周期钩子（默认空实现） |
| `TimestampBehavior` | `new(created_field, updated_field) -> Self` / `default_fields() -> Self` | 自动填充 created_at/updated_at |
| `BlameableBehavior` | `new(created_field, updated_field) -> Self` / `default_fields() -> Self` | 自动填充 created_by/updated_by |
| `AttributeBehavior` | `new(name, event, target_field, generator) -> Self` | 通用属性自动设置 |
| `BehaviorRegistry` | `register()` / `unregister()` / `count()` / `names()` / `before_insert()` / `before_update()` / `before_delete()` / `after_find()` / `clear()` | 线程安全（RwLock） |
| `BehaviorResult<T>` | `type = Result<T, DbError>` | — |

#### 2.22.3 `sz_orm_core::data_permission` — 数据权限拦截器

| 类型 | 签名 | 说明 |
|------|------|------|
| `PermissionContext` | `new() / with_user_id() / with_tenant_id() / with_dept_id() / with_roles() / with_permissions() / has_role() / has_permission() / is_admin()` | 权限上下文 |
| `PermissionRule` | `trait { fn name(&self) -> &'static str; fn apply(&self, ctx: &PermissionContext) -> Result<Option<String>, PermissionError>; }` | 权限规则接口 |
| `PermissionError` | `enum { MissingContext { field }, ConfigError(String), Forbidden(String) }` | 错误类型 |
| `TenantIsolation` | `new(field) -> Self` / `default_field() -> Self` | 租户隔离 `tenant_id = ?` |
| `OwnerOnly` | `new(field) -> Self` / `default_field() -> Self` | 仅所有者 `user_id = ?` |
| `DepartmentScope` | `new(field) -> Self` / `default_field() -> Self` / `with_sub_depts()` | 部门范围 `dept_id IN (...)` |
| `CustomCondition` | `new(name, generator) -> Self` | 自定义闭包条件 |
| `DataPermissionInterceptor` | `new() / register() / count() / names() / collect_clauses() / apply_to_select() / apply_to_update() / apply_to_delete()` | 拦截器主体 |
| `append_where_clauses` | `fn(sql, clauses) -> String` | 括号深度跟踪防子查询误匹配 |

#### 2.22.4 `sz_orm_core::dirty_attributes` — 脏字段追踪

| 类型 | 签名 | 说明 |
|------|------|------|
| `DirtyTracker` | `new(initial) / empty() / set(field, value) / set_many() / get() / get_original() / current() / original() / is_dirty() / is_field_dirty() / get_dirty_fields() / get_dirty_attributes() / mark_clean() / rollback() / clear()` | 脏字段追踪器 |
| `build_dynamic_update` | `fn(dialect, table, pk_column, pk_value, tracker) -> Option<String>` | 仅脏字段 UPDATE |
| `build_dynamic_insert` | `fn(dialect, table, data) -> Option<String>` | 仅非 null 字段 INSERT |

#### 2.22.5 `sz_orm_core::dynamic_filter` — 运行时动态 Filter

| 类型 | 签名 | 说明 |
|------|------|------|
| `FilterParam` | `new() / required() / with_description()` | Filter 参数定义 |
| `FilterDef` | `new() / with_condition() / with_param() / with_description() / with_table() / find_param()` | Filter 定义 |
| `FilterError` | `enum { NotRegistered, MissingParam, ParamTypeMismatch, AlreadyEnabled, NotEnabled, TemplateError }` | 错误类型 |
| `EnabledFilter` | `pub name / pub params: HashMap<String, Value>` | 已启用的 Filter |
| `FilterRegistry` | `new() / register() / unregister() / enable() / disable() / is_enabled() / enabled_count() / registered_count() / registered_names() / enabled_names() / clear_enabled() / apply(sql) / apply_with_dialect(sql, dialect)` | 线程安全注册中心 |
| `render_condition` | `fn(template, params) -> Option<String>` | PostgreSQL 方言转义 |
| `render_condition_with_dialect` | `fn(template, params, dialect) -> Option<String>` | 方言感知渲染 |

#### 2.22.6 `sz_orm_core::entity_graph` — 实体图与批量加载（解决 N+1）

| 类型 | 签名 | 说明 |
|------|------|------|
| `EntityGraph` | `new() / edge(from, to, loader) / load_batch(from, to, keys)` | 实体图定义（节点+边） |
| `GraphEdge` | `pub from / pub to / pub loader` | 图边定义 |
| `BatchStrategy` | `enum` | 批量加载策略 |
| `BatchSizeConfig` | `struct` | 批量大小配置 |
| `BatchLoader<K, V>` | `trait { fn load(&self, keys: &[K]) -> HashMap<K, V>; }` | 批量加载器接口 |
| `BatchLoaderFn<K, V>` | `new(Fn(&[K]) -> HashMap<K, V>) -> Self` | 闭包风格批量加载器 |

#### 2.22.7 `sz_orm_core::guard` — SQL 安全守卫

| 类型 | 签名 | 说明 |
|------|------|------|
| `GuardError` | `enum` | 守卫错误类型 |
| `GuardPolicy` | `enum { Strict, Permissive, Disabled }` | 守卫策略 |
| `SafeSqlGuard` | `new(policy) -> Self / check(sql) -> GuardResult<()>` | 全表 UPDATE/DELETE 拦截器主体 |
| `GuardResult<T>` | `type = Result<T, GuardError>` | 守卫操作结果 |

#### 2.22.8 `sz_orm_core::hydration_plugin` — Hydration 模式 + Plugin 拦截链

| 类型 | 签名 | 说明 |
|------|------|------|
| `HydrationMode` | `enum { Object, Array, Scalar, SingleScalar, Column }` | 结果 hydration 模式 |
| `Plugin` | `trait { fn before_query(&self, sql, params) / fn after_query(&self, sql, params, rows); }` | MyBatis 风格插件接口 |
| `PluginChain` | `new() / add(plugin) / before_query() / after_query()` | 插件链（按序调用） |
| `SqlLogPlugin` | `default() -> Self` | SQL 日志插件 |
| `SlowQueryPlugin` | `new(threshold: Duration) -> Self` | 慢查询检测插件 |
| `AuditPlugin` | `default() -> Self` | 审计日志插件 |
| `SqlRewritePlugin` | `new(rewriter) -> Self` | SQL 重写插件 |
| `BlockPlugin` | `new(pattern) -> Self` | 阻断插件 |

#### 2.22.9 `sz_orm_core::join_dsl` — 类型安全 JOIN 语法

| 类型 | 签名 | 说明 |
|------|------|------|
| `JoinKind` | `enum { Inner, Left, Right, Full, Cross }` | JOIN 类型 |
| `JoinBuilder` | `new(kind, table) -> Self / on(left, op, right) -> Self / build() -> JoinBuilt` | JOIN 构造器 |
| `JoinOn` | `pub left / pub op / pub right` | JOIN ON 条件 |
| `JoinBuilt` | `to_sql() -> String` | 已构建的 JOIN 表达式 |

#### 2.22.10 `sz_orm_core::l2_cache` — 二级缓存

| 类型 | 签名 | 说明 |
|------|------|------|
| `CacheKey` | `pub struct { kind, table, value }` | 缓存键 |
| `CacheKeyKind` | `enum { ByPk, ByQuery, ByRelation }` | 缓存键种类 |
| `L2CacheStats` | `pub hits / pub misses / pub evictions / ...` | 缓存统计 |
| `CacheEntry` | `pub value / pub created_at / pub ttl` | 缓存条目 |
| `L2Cache` | `new(max_size, ttl) / put(key, value) / get(key) / invalidate_table(table) / stats() / clear()` | 跨 Session 共享的 L2 缓存（LRU + TTL + 表级失效） |

#### 2.22.11 `sz_orm_core::lambda` — Lambda 类型安全查询构造器

| 类型 | 签名 | 说明 |
|------|------|------|
| `Column<M>` | `trait { fn name() -> &'static str; }` | 模型列定义 trait |
| `WhereClause` | `pub field / pub op / pub value` | WHERE 子句 |
| `OrderBy` | `pub field / pub desc` | ORDER BY 子句 |
| `LambdaWrapper<M>` | `new() / eq(col, v) / ne / gt / ge / lt / le / like / in_ / not_in / is_null / is_not_null / between / order_by / order_desc / page / build_where() -> String` | MyBatis-Plus 风格 Lambda 查询包装器 |
| `define_columns!` | `macro { Model { col1, col2, ... } }` | 声明模型列 |

#### 2.22.12 `sz_orm_core::observer` — 模型生命周期观察者

| 类型 | 签名 | 说明 |
|------|------|------|
| `Event` | `enum { BeforeInsert, AfterInsert, BeforeUpdate, AfterUpdate, BeforeDelete, AfterDelete, AfterFind, BeforeSave, AfterSave }` | 9 个生命周期事件 |
| `Observer` | `trait { fn name(&self) -> &'static str; fn handle(&self, event: &Event, entity: &dyn Any) -> Result<(), Box<dyn Error>>; }` | 观察者接口 |
| `EventSubscriber` | `trait` | 事件订阅者接口 |
| `EventDispatcher` | `new() / subscribe(observer) / dispatch(event, entity)` | 事件分发器 |
| `AuditLogSubscriber` | `new() -> Self` | 审计日志订阅者 |

#### 2.22.13 `sz_orm_core::optimistic_lock` — 乐观锁

| 类型 | 签名 | 说明 |
|------|------|------|
| `OptimisticLock` | `trait { fn version_field() -> &'static str; fn current_version(&self) -> i64; fn bump_version(&mut self); }` | 乐观锁接口 |
| `LockError` | `enum { ConcurrentModification, VersionMismatch, StaleData, ... }` | 锁错误 |
| `LockResult<T>` | `type = Result<T, LockError>` | 锁操作结果 |
| `retry` | `fn<F: FnMut() -> LockResult<T>>(op: F, max_attempts: usize) -> LockResult<T>` | 自动冲突重试 |

#### 2.22.14 `sz_orm_core::phinx_migration` — Phinx 风格 migration API

| 类型 | 签名 | 说明 |
|------|------|------|
| `ColumnType` | `enum { Integer, Bigint, String, Text, Boolean, DateTime, Date, Time, Float, Decimal, Binary, Json, Uuid, Enum }` | 14 种列类型 |
| `ColumnOptions` | `new() / primary() / auto_increment() / length(n) / not_null() / default(v) / unique() / comment(s)` | 列选项 |
| `IndexOptions` | `new() / columns(cols) / unique() / name(n)` | 索引选项 |
| `ForeignKeyOptions` | `new(column) / references(table, column) / on_delete_cascade() / on_delete_set_null() / on_update_cascade()` | 外键选项 |
| `PhinxTable` | `new(name) / add_column(name, type, opts) / add_index(opts) / add_foreign_key(opts) / create_sql(dialect) -> String` | Phinx 风格表定义（链式 API） |

#### 2.22.15 `sz_orm_core::queryable` — Diesel 风格 Queryable trait

| 类型 | 签名 | 说明 |
|------|------|------|
| `QueryError` | `enum { ColumnNotFound, TypeMismatch, ... }` | 查询错误 |
| `RowDesc` | `pub columns: Vec<(String, String)>` | 行描述（列名 + 类型） |
| `Queryable` | `trait { fn row_desc() -> RowDesc; fn from_row(row: &Row) -> Result<Self, QueryError>; }` | Diesel 风格 derive(Queryable) trait |
| `FromRow` | `trait { fn from_row(row: &Row) -> Result<Self, QueryError>; }` | 从行构造实体的辅助 trait |

#### 2.22.16 `sz_orm_core::quick_query` — 快捷查询 Db::name()

| 类型 | 签名 | 说明 |
|------|------|------|
| `Db` | `new(db_type) / name(table) / select(cols) / where_eq(col, Value) / or_where_eq(col, Value) / where_in / where_not_in / where_between / where_null / where_not_null / order_by / order_desc / group_by / having / limit / offset / page(page, size) / join_inner / join_left / join_right / build_select() -> (String, Vec<Value>) / build_insert() / build_update() / build_delete() / build_count() / build_exists() / build_max(f) / build_min(f) / build_sum(f) / build_avg(f)` | 无需 Model 的快捷查询构造器（v5.0.0 起无 `where_cond` / `or_where`，一律参数化） |

#### 2.22.17 `sz_orm_core::repository` — DDD 仓储模式

| 类型 | 签名 | 说明 |
|------|------|------|
| `WhereOp` | `enum { Eq, Ne, Gt, Ge, Lt, Le, Like, In, NotIn, IsNull, IsNotNull, Between }` + `name()` | 操作符 |
| `WhereCondition` | `new(field, op, value) / null_check() / in_op() / between()` | 查询条件 |
| `PageResult<T>` | `pub items / pub total / pub page / pub page_size / new() / total_pages() / has_next() / has_prev() / is_empty() / len() / map()` | 分页结果 |
| `RepositoryError` | `enum { NotFound, DatabaseError, InvalidEntity, Other }` | 仓储错误 |
| `Repository<E>` | `trait { type Key; fn key_of() / find_by_id() / find_all() / find_by() / find_one_by() / save() / save_many() / delete() / delete_by() / count() / count_by() / exists() / paginate() / paginate_by() }` | 仓储接口 |
| `InMemoryRepository<E>` | `new() / from_vec() / len() / is_empty() / clear()` | 线程安全（RwLock）内存仓储实现 |
| `EntityAttributes` | `trait { fn get_attribute(field) -> Option<Value> }` | 实体属性 trait |
| `EntityKey<K>` | `trait { fn key() -> K }` | 实体键 trait |
| `GenericKeyRepository<E, K>` | — | 支持任意 Key 类型的内存仓储 |

#### 2.22.18 `sz_orm_core::result_map` — MyBatis ResultMap + Hibernate Native Query

| 类型 | 签名 | 说明 |
|------|------|------|
| `Mapping` | `new(property, column) / with_handler()` | 单字段映射规则 |
| `NestedAssociation` | `new(property, result_map) / with_prefix() / with_not_null_column()` | 一对一嵌套关联 |
| `NestedCollection` | 同 NestedAssociation | 一对多嵌套集合 |
| `DiscriminatorCase` | `new(value, result_map)` | 多态鉴别器 case |
| `Discriminator` | `new(column, cases) / add_case() / resolve()` | 多态鉴别器 |
| `ResultMap` | `new(id, type_name) / add_id_mapping() / add_result_mapping() / add_association() / add_collection() / set_discriminator() / sub_map_ids()` | ResultMap 主体 |
| `ResultMapRegistry` | `new() / register() / get() / contains() / len() / is_empty() / list_ids() / clear()` | 线程安全注册中心 |
| `RowData` | `new() / empty() / set() / get() / get_with_prefix() / is_not_null() / len() / is_empty() / column_names() / sorted_columns() / iter()` | 行数据 |
| `ResultMapError` | `enum { MapNotFound, RequiredColumnMissing, NestedMappingFailed }` | 错误类型 |
| `apply_result_map` | `fn(registry, map_id, row) -> Result<Value, ResultMapError>` | 单行映射 |
| `apply_result_map_many` | `fn(registry, map_id, rows) -> Result<Vec<Value>, ResultMapError>` | 多行映射 + collection 聚合 |
| `ScalarResult` / `FieldResult` / `EntityResult` / `ResultSetMapping` / `ResultSetMappingRegistry` | — | Hibernate `@SqlResultSetMapping` 风格 |
| `NativeQuery` | `new(sql, result_set_mapping) / bind(v) / bind_many(vs)` | 原生 SQL 查询 |
| `apply_result_set_mapping` / `apply_result_set_mapping_many` | `fn` | ResultSetMapping 应用 |

#### 2.22.19 `sz_orm_core::schema_gen` — Diesel 风格 schema.rs 自动生成

| 类型 | 签名 | 说明 |
|------|------|------|
| `ColumnSchema` | `pub name / pub rust_type` | 单列元数据 |
| `TableSchema` | `pub name / pub columns: Vec<ColumnSchema>` | 单表元数据 |
| `SchemaGenerator` | `new() / with_header(s) / emit_use(b) / generate(tables) -> String / render_table(t) -> String` | schema.rs 生成器 |
| `sql_type_to_rust` | `fn(sql_type, nullable) -> String` | SQL 类型到 Rust 类型映射 |

#### 2.22.20 `sz_orm_core::sql_safety` — SQL 注入防护原语

| 函数 | 签名 | 说明 |
|------|------|------|
| `validate_identifier` | `fn(name: &str, kind: &str) -> Result<(), DbError>` | 校验 SQL 标识符（字母数字+下划线，不以数字开头，1-63 字符） |
| `validate_fk_action` | `fn(action: &str) -> Result<(), DbError>` | 校验外键动作（CASCADE / SET NULL / SET DEFAULT / RESTRICT / NO ACTION） |
| `validate_id_value` | `fn(id: &str) -> Result<(), DbError>` | 校验 IN 子句 id 值（拒绝 `--` 注释序列） |

#### 2.22.21 `sz_orm_core::type_handler` — MyBatis 风格 TypeHandler SPI

| 类型 | 签名 | 说明 |
|------|------|------|
| `TypeHandlerError` | `enum { HandlerNotFound { name }, FieldNotBound { field }, TypeMismatch { expected, actual, actual_type_name }, ConversionFailed { reason } }` | 错误类型 |
| `TypeHandlerResult<T>` | `type = Result<T, TypeHandlerError>` | — |
| `ErasedTypeHandler` | `trait { fn erased_type_id() / fn erased_type_name() / fn as_any() }` | 类型擦除用于注册中心存储 |
| `TypeHandler<T>` | `trait { fn to_value(&self, value: &T) -> Value; fn from_value(&self, value: &Value) -> TypeHandlerResult<T>; fn type_id() / fn type_name() }` | Rust 类型 T 与 ORM Value 双向转换接口 |
| `TypeHandlerRegistry` | `new() / register(name, handler) / bind(field, name) / unbind(field) / unregister(name) / has_handler(name) / is_bound(field) / handler_name_of(field) / handle<T>(field, value) / to_value<T>(field, value) / list_handlers() / list_bound_fields() / clear()` | 线程安全（RwLock）注册中心 |
| `DateTimeHandler` / `UuidHandler` / `JsonHandler` / `DecimalHandler` / `BoolHandler` | — | 内置处理器 |

### 2.23 v4.0-v7.3 新增包 API 速查

> 本节补充 v4.0.0 之后新增的 28 个工作空间成员的公开 API。所有符号均来自各包 `src/lib.rs` 的 `pub use` 导出或子模块 `pub struct/trait/enum/fn`，未编造。

#### 2.23.1 sz-orm-adaptive — 自适应查询路由

运行期统计采集（原子计数/无锁）+ 阈值驱动的执行路径切换（自动游标分页/热缓存/慢查询标记），零依赖 `sz-orm-core`，决策与执行分离避免循环依赖。

| 类型 | 说明 |
|------|------|
| `AdaptiveExecutor` / `AdaptiveConfig` / `ExecutionPath` / `QueryOutcome` | 决策器：`decide(query_name) -> ExecutionPath`、`record(query_name, rows, elapsed_ms)` |
| `QueryStats` / `SlidingWindowStats` | 滑动窗口统计 |
| `AdaptiveQueryPlanner` / `QueryPlan` / `CachedPlan` / `ExecutionPlanCache` / `PlannerConfig` / `TableMetadata` | 自适应计划缓存 |
| `AdaptiveParameterTuner` / `TuningAdvisor` / `TuningSuggestion` / `TuningPlan` / `TuningSignal` / `TuningStats` / `PerformanceMetrics` / `SuggestionSeverity` / `TunableParam` | 参数调优建议 |
| `QueryComplexityEvaluator` / `QueryFeatures` / `ComplexityLevel` / `AdaptiveIndexSelector` / `IndexInfo` | 复杂度评估 + 索引选择 |
| `BatchSizeTuner` / `MemoryTtlCache` / `ResultCache` / `JoinOrderStrategy` / `IndexSelectionStrategy` | 批量/缓存/JOIN 顺序策略 |

**Feature gate**：`llm-tuning`（LLM 驱动调优，导出 `LlmParameterTuner` / `LlmTuningProvider` / `LlmParameterAdvice` / `TuningResult` / `AppliedFrom` / `LlmTuningError`）、`trend-prediction`（趋势预测，导出 `TrendPredictor` / `TrendPrediction` / `TrendDataPoint` / `TrendMethod` / `TrendPredictorConfig`）。

#### 2.23.2 sz-orm-advisor — 查询自动优化建议引擎

规则引擎分析 EXPLAIN 计划 + 自适应统计，生成六类可执行优化建议（AddIndex/DropIndex/UsePagination/EnableCache/RewriteQuery/AdjustPoolSize），并可串联 EXPLAIN → adaptive → diagnosis → advice 四步闭环。

| 类型 | 说明 |
|------|------|
| `OptimizationAdvisor` / `AdvisorConfig` | 建议引擎入口 |
| `OptimizationSuggestion` / `SuggestionType` / `RiskLevel` / `TuningSuggestion` / `TuningSuggestionType` | 建议项 + 风险等级 |
| `IndexUsageStats` / `IndexStats` / `IndexUsageReport` / `RedundantIndexPair` | 索引使用统计 + 冗余索引检测 |
| `QueryHeatTracker` / `HeatReport` / `HeatQuerySummary` / `HeatSample` / `QueryHeatHistory` / `TimeWindow` / `ErrorTrend` | 查询热度追踪 |
| `QueryPatternAnalyzer` / `QueryPatternKind` / `QueryRecord` / `QueryTemplate` | 查询模式归纳 |
| `QueryPerformanceRanker` / `PerformanceReport` / `QueryMetrics` / `QuerySeverity` / `RankBy` / `RankEntry` | 性能排名 |
| `SlowQueryAnalyzer` / `SlowQueryEntry` / `SlowQueryStats` | 慢查询分析 |

**Feature gate**：`query-advisor`（上述全部）、`query-intelligence-loop`（`IntelligenceLoop` / `LoopReport` / `ExplainPlanSummary`）、`index-advisor-deep`（`ReplayValidator` / `IndexCandidate` / `ReplayResult` / `WorkloadQuery` / `WorkloadSummary`）、`ai-nl-query`（`NlQueryGateway` / `NlQueryResult` / `NlQuerySafetyGate` / `SafetyVerdict` / `LlmAdapterSlot` / `LlmHotSwapper` / `IntentCache` / `MultiTurnContext` / `TurnSummary` / `FormattedResult` / `NlResultFormatter`）、`query-auto-tuning`（`AutoTuningGateway` / `AutoTuningConfig` / `ApprovalGate` / `ApprovalGateConfig` / `ApprovalState` / `FeedbackLoop` / `JoinReorderAdvisor` / `JoinReorderResult` / `JoinTable` / `PerformanceSample` / `PerformanceTrend` / `PlanSnapshot` / `TableStats` / `TuningAction` / `TuningChangeAuditor` / `TuningChangeRecord` / `TuningCooldown` / `CooldownConfig` / `ChangeKind` / `TuningLoopReport`）。

#### 2.23.3 sz-orm-agent — AI Agent 自主数据库操作

perceive-decide-act 循环驱动器，集成诊断/异常检测/优化建议能力，支持工具调用协议、危险操作审批、权限边界拦截、状态持久化与检查点恢复。

| 类型 | 说明 |
|------|------|
| `AgentDriver` / `DatabaseAgent` | Agent 主驱动 |
| `ApprovalGate` / `ApprovalRequest` / `ApprovalDecision` | 危险操作审批 |
| `CheckpointManager` / `Checkpoint` / `CheckpointStore` | 检查点持久化与恢复 |
| `LlmFallbackManager` / `RuleBasedFallbackPlanner` | LLM 失败降级 |
| `PerceptionCollector` | 状态感知采集 |
| `PermissionBoundary` / `ToolPermissionGuard` | 权限边界拦截 |
| `AgentTool` / `ToolRegistry` / `AuditLog` / `RiskLevel` | 工具注册与审计 |
| `DecisionTracer` / `DecisionTrace` | 决策链路追踪 |
| `WorkflowOrchestrator` / `WorkflowResult` / `WorkflowTask` | 工作流编排 |

**Feature gate**：`agent`（启用全部模块，并拉起 `sz-orm-ai/multi-llm` + `ai-security-audit`）、`agent-react` / `agent-plan-execute` / `agent-workflow`（三种规划策略，均依赖 `agent`）。

#### 2.23.4 sz-orm-ai-designer — LLM 驱动 Schema 设计器

输入业务需求描述，生成建议表结构/字段/关系/索引；分析 Schema 变更影响；给出反范式化建议。

| 类型 | 说明 |
|------|------|
| `AiSchemaDesigner` / `LlmSchemaProvider` | 设计器入口 + LLM 抽象 |
| `SchemaDesign` / `TableDefinition` / `ColumnDefinition` | 设计产物 |
| `DesignResult` / `DesignError` | 结果与错误 |
| `MigrationImpactReport` / `MigrationRisk` / `RedundantColumn` | 变更影响分析 |
| `DenormalizationAdvice` / `JoinPattern` | 反范式化建议 |

**Feature gate**：`ai-schema-design`（启用 `sqlparser` 依赖）。

#### 2.23.5 sz-orm-ai-migration — LLM 驱动迁移脚本生成

输入 Schema 变更描述，生成 up/down 迁移脚本；v7.3.0 新增源 ORM 解析与迁移报告生成。

| 类型 | 说明 |
|------|------|
| `AiMigrationGenerator` / `LlmMigrationProvider` | 生成器入口 + LLM 抽象 |
| `MigrationScript` / `MigrationResult` / `MigrationError` / `DataImpactReport` | 迁移脚本与数据影响 |
| `SourceOrmParser` / `SourceSchema` / `SourceOrm` / `MigrationReport` / `MigrationMapping` / `OrmMigrator` / `UnmappableItem` | 源 ORM 解析（v7.3.0） |
| `TableDef` / `ColumnDef` / `RelationDef` / `DieselParser` / `SeaOrmParser` / `SqlxParser` | 三种 ORM 解析器 |

**Feature gate**：`ai-migration-gen`、`eco-config`（复用 `sz-orm-core::SourceOrm` 枚举，提供 `core_source_orm_to_local` 转换桥梁）。

#### 2.23.6 sz-orm-anomaly — 异常检测

滑动窗口 + Welford 在线基线 + 统计规则 + 阈值，检测突增/耗尽/基线偏离，输出结构化告警事件，支持告警去重冷却、订阅回调、Prometheus 指标导出、健康集成。SQL 脱敏复用 `sz-orm-masking::DataMasker`。

| 类型 | 说明 |
|------|------|
| `AnomalyDetector` / `AnomalyConfig` / `BaselineCalculator` / `SpikeDetector` | 检测器入口 + Welford 基线 |
| `Alert` / `AlertDedup` / `AlertEmitter` / `AnomalyType` / `Baseline` / `Severity` / `SubscriptionId` | 告警 + 去重冷却 + 订阅 |
| `MetricCollector` / `MetricType` / `SlowQueryMetric` / `ErrorMetric` / `ErrorType` / `PoolMetric` | 指标采集 |
| `SlidingWindow` | 滑动窗口（时间淘汰 + 10 MB 内存上限） |
| `ConfigStore` | 阈值热重载 |
| `PrometheusExporter` / `HealthImpact` | Prometheus + 健康集成 |
| `ReportExporter` / `TimeRange` | JSON / Markdown 报告 |
| `AnomalyError` / `AnomalyErrorKind` | 错误类型 |

**Feature gate**：`anomaly-detection`（启用全部模块）。

#### 2.23.7 sz-orm-bench — 基准对标

sz-orm vs SeaORM vs Diesel vs SQLx 四框架基准对比，包含 P50/P95/P99 延迟、吞吐量、内存指标、可复现保证（确定性伪随机 + git commit 采集）。

| 类型 / 函数 | 说明 |
|-------------|------|
| `WorkloadType` | `SingleRowQuery` / `BatchQuery` / `ComplexJoin` / `Transaction` / `PoolConcurrency` |
| `FrameworkType` | `SzOrm` / `SeaOrm` / `Diesel` / `Sqlx` |
| `DbBackend` | `Sqlite` / `Mysql` |
| `BenchConfig` / `BenchResult` / `BenchReport` / `EnvMetadata` | 配置 / 单次结果 / 报告 / 环境元数据 |
| `SeededRng` / `MemoryMetrics` / `SimdComparisonResult` | 确定性 RNG / 内存采集 / SIMD 对比 |
| `BenchError` | `DbConnectFailed` / `QueryFailed` / `InvalidConnectionString` / `ProductionDatabaseRejected` / `IncomparableWorkload` |
| `run_workload` / `run_full_benchmark` / `validate_db_connection` / `report_filename` | 工作负载运行 / 全量基准 / 连接串校验（拒绝 prod） / 报告文件名 |

**Feature gate**：`real-bench`（启用真实 DB 查询，导出 `run_workload_real` / `RealDbExecutor` / `DatasetInitializer` / `SzOrmWorkload` / `SqlxWorkload` / `SeaOrmWorkload`）、`real-bench-diesel`（追加 `DieselWorkload`）。

#### 2.23.8 sz-orm-cabi — C ABI 跨语言 FFI 导出层

为 Go/Java/C++/Python 提供统一 C ABI，暴露 `sz-orm-core` 的 Pool/Query/Transaction/Model/QueryBuilder API。FFI 内存由 Rust 侧分配/释放，panic 捕获为错误码，所有 `unsafe` 带 `// SAFETY:` 注释。

| 类型 / 函数 | 说明 |
|-------------|------|
| `SzOrmPoolHandle` / `SzOrmQueryBuilderHandle` / `SzOrmTransactionHandle` / `SzOrmModelHandle` | 句柄类型别名（`*mut c_void`） |
| `SzOrmErrorCode` | `Ok` / `NotFound` / `ConnectionFailed` / `QueryFailed` / `PoolExhausted` / `TransactionAborted` / `Panic` / `InvalidArgument` / `RuntimeNotInitialized` / `MemoryLeak` |
| `PoolConfigC` / `QueryResultC` / `QueryJsonResult` / `PoolStatsC` / `PoolMetricsC` | `#[repr(C)]` 配置/结果结构 |
| `sz_orm_pool_new` / `sz_orm_pool_free` / `sz_orm_ping` / `sz_orm_query` / `sz_orm_execute` / `sz_orm_version` | 核心 FFI（SQLite 真实后端） |
| `sz_orm_pool_stats` / `sz_orm_pool_metrics` / `sz_orm_execute_batch` / `sz_orm_query_result_free` | 池状态/批量执行/结果释放 |

`crate-type = ["cdylib", "rlib"]`。

#### 2.23.9 sz-orm-cpp — C++ 绑定

通过 `extern "C"` + C ABI 转发到 `sz-orm-cabi`，提供 Pool/Query/Transaction/Model/QueryBuilder/ActiveModel 全套 API。C++ 侧头文件 `cpp/szorm.h`（`szorm::Pool`）。

| FFI 函数族 | 说明 |
|------------|------|
| `sz_orm_cpp_pool_new/free/ping/query/execute/version` | 池与查询 |
| `sz_orm_cpp_transaction_begin/execute/commit/rollback/free` | 事务 |
| `sz_orm_cpp_model_insert/update/delete/find` + `_tx` 后缀 | 模型级 CRUD（含事务版本） |
| `sz_orm_cpp_qb_new/table/where_eq/order_by/limit/build/free` + `sz_orm_cpp_qb_result_free` | QueryBuilder |
| `sz_orm_cpp_active_model_create/set/save/delete/find` | ActiveModel |
| `sz_orm_cpp_string_free` / `sz_orm_cpp_result_free` | 字符串/结果释放 |

`crate-type = ["cdylib", "rlib"]`。

#### 2.23.10 sz-orm-designer — 可视化 Schema 设计器

图形化建表/改表/ER 图编辑/双向代码生成，含数据类型选择器、反范式化顾问、索引设计器、迁移生成器、Schema 版本管理、表关系图、Web UI、脱敏联动。

| 类型 | 说明 |
|------|------|
| `SchemaDesigner` / `DesignerError` | 设计器入口 |
| `SchemaDesign` / `DesignTable` / `DesignColumn` / `DesignIndex` / `DesignRelation` / `Cardinality` / `ColumnType` | 设计 IR |
| `ErDiagramEditor` / `LayoutAlgorithm` | ER 图编辑 |
| `IndexDesigner` / `IndexDesignSuggestion` / `IndexSuggestionKind` / `QueryPattern` | 索引设计 |
| `DenormalizationAdvisor` / `DenormalizationSuggestion` / `DenormalizationKind` / `JoinPattern` | 反范式化 |
| `DataTypeSelector` / `TypeRecommendation` / `DataCharacteristics` / `DataPurpose` | 数据类型选择 |
| `MigrationGenerator` / `MigrationScript` / `MigrationOp` / `ColumnDef` / `ForeignKeyDef` / `IndexDef` / `ReferenceAction` | 迁移生成 |
| `SchemaVersioning` / `SchemaVersion` / `VersionStatus` | Schema 版本管理 |
| `TableRelationshipGraph` / `RelationshipEdge` / `RelationKind` | 表关系图 |
| `DesignerExporter` / `ExportFormat` / `SchemaDesignerWebUI` / `DesignerMasking` | 导出/Web UI/脱敏 |

**Feature gate**：`schema-designer`（启用 `axum` + `syn` + `quote` + `sz-orm-core/prod-dialect-security` + `sz-orm-masking`）。

#### 2.23.11 sz-orm-diagnosis — 慢查询自动诊断报告

基于阶段耗时比例判定根因（PoolExhaustion/SqlInefficiency/LargeResultSet/BuildOverhead/MixedCause），仅 slow==true 时触发，联动优化建议。

| 类型 | 说明 |
|------|------|
| `SlowQueryDiagnoser` | 诊断器入口 |
| `RootCause` / `Severity` / `PhaseBreakdown` / `DiagnosisConfig` / `DiagnosisPhase` / `analyze_root_cause` / `build_phase_breakdown` | 根因分析 |
| `DiagnosisReport` / `SuggestionHint` | 诊断报告（JSON + 人类可读双格式） |
| `DiagnosisAdvisor` / `DiagnosisAdvice` / `AdviceType` / `ReportSummary` / `SlowQueryReportGenerator` | 建议引擎 + 慢查询报告生成 |
| `ConnectionPoolDiagnoser` / `PoolDiagnosisResult` / `PoolHealthStatus` / `PoolSuggestion` / `PoolDiagnoserConfig` / `ConnectionPoolMetrics` / `PoolLeakDetector` / `PoolMetricsSampler` | 连接池诊断 + 泄漏检测 |
| `DeadlockDetector` / `DeadlockPreventionStrategy` / `DeadlockResolution` / `LockWaitAnalyzer` / `LockWaitAnalysis` / `LockWaitEvent` | 死锁检测 + 锁等待分析 |
| `BottleneckLocator` / `Bottleneck` / `BottleneckSeverity` / `BottleneckSample` / `BottleneckLocatorConfig` / `BottleneckTrendAnalyzer` | 瓶颈定位 |
| `DiagnosisMetrics` / `DiagnosisSummary` / `BottleneckRanker` / `FixAction` | 度量聚合 |

**Feature gate**：`slow-query-diagnosis`（上述全部）、`llm-diagnosis`（`LlmDiagnoser` / `DiagnosisResult` / `DiagnosisSource` / `FixSuggestion` / `LlmDiagnosisError`）、`failure-prediction`（`FailurePredictor` / `FailurePrediction` / `FailureAlert` / `AlertSeverity` / `FailurePredictorConfig` / `MetricSample`）、`auto-diagnose`（`AutoDiagnoseHook` / `DiagnoseResult` / `DiagnoseSeverity` / `IndexSuggestion`）。

#### 2.23.12 sz-orm-explain — 跨方言 EXPLAIN 解析

解析 MySQL/PostgreSQL/SQLite/Oracle/MSSQL 的 `EXPLAIN` 输出为统一 `ExplainPlan`，用于全表扫描检测、缺失索引检测、执行计划回归检测。零依赖 `sz-orm-core`（避免 core → macros → explain → core 依赖循环）。

| 类型 / 函数 | 说明 |
|-------------|------|
| `ExplainDialect` | `MySql` / `Postgres` / `Sqlite` / `Oracle` / `Mssql`（含 `as_str` / `all` / `parse_name`） |
| `ScanType` | `FullTable` / `IndexRange` / `IndexLookup` / `UniqueLookup` / `Other`（含 `is_full_table_scan` / `is_index_scan` / `is_index_lookup`） |
| `ExplainPlan` | `scan_type` / `table` / `index` / `rows` / `extra`（含 `is_full_table_scan` / `has_index` / `is_large_result` / `missing_index` / `summary`） |
| `ExplainError` | `Unparseable { reason }` / `UnsupportedDialect` |
| `ExplainParser` | `trait { fn parse(&self, raw: &str) -> Result<ExplainPlan, ExplainError>; fn parse_or_default(...) }` |
| `parser_for(dialect) -> Result<Box<dyn ExplainParser>, ExplainError>` | 方言分派 |
| `parse_explain(dialect, raw) -> Result<ExplainPlan, ExplainError>` | 便捷解析 |

**Feature gate**：`explain-analyzer`（启用 `analyzer` / `regression` 模块 + serde 序列化）、`perf-baseline`（启用 `perf_baseline` 模块，依赖 `sz-orm-flamegraph`）。

#### 2.23.13 sz-orm-flamegraph — 查询性能火焰图

采集各阶段耗时（查询构造/参数绑定/连接池 acquire/SQL 执行/结果映射），输出 Brendan Gregg folded 格式（`flamegraph.pl` 兼容）和内联 SVG。

| 类型 | 说明 |
|------|------|
| `Phase` / `QueryPhaseTiming` / `QueryTracer` | 阶段枚举 + 计时 + 追踪器（`trace_execute` / `with_tracer`） |
| `FlameGraphBuilder` / `FlameNode` / `FlameGraphData` / `FlameGraphFilter` / `FlameGraphMerger` | 火焰图构建/过滤/合并 |
| `FlameStats` / `FrameStats` / `Hotspot` / `HotspotDetector` / `HotspotStrategy` / `DepthDistribution` | 统计 + 热点检测 |
| `FlameDiff` / `DiffResult` / `DiffEntry` / `DiffType` / `DiffMode` | 火焰图 diff |
| `RenderConfig` / `RenderOptions` / `OutputFormat` / `LayoutConfig` / `ColorScheme` / `ColorPalette` | 渲染配置 |
| `render::to_brendan_gregg` / `render::to_svg` | folded / SVG 输出 |

**Feature gate**：`query-flamegraph`（启用 `sz-orm-tracing` 集成，将阶段计时写入既有 `Tracer` span）。

#### 2.23.14 sz-orm-fusion — 多数据库融合查询（实验性 POC）

透明多数据库操作：查询拆分、聚合、降级，适用于"主库 + 缓存 + 搜索"场景。后端通过 trait 注入，不绑定具体实现。**实验性，不建议生产使用**。

| 类型 | 说明 |
|------|------|
| `FusionQuery` / `FusionPlanner` / `FusionPlan` / `PlanStep` | 查询描述 + 静态计划 |
| `FusionExecutor` / `FusionOutcome` / `FusionCache` / `MemoryFusionCache` | 执行器（缓存命中跳过主库，主库失败降级缓存） |
| `QueryRouter` / `RoutingStrategy` / `RoutingDecision` / `QueryType` / `DataSource` / `SourceRole` / `AffinityRoutingStrategy` / `WeightedRoundRobinStrategy` | 路由策略 |
| `ConflictResolver` / `Conflict` / `ConflictType` / `Resolution` / `ResolutionStrategy` / `VectorClock` / `DataVersion` / `ConflictLog` / `CustomResolveFn` | 冲突解决 + 向量时钟 |
| `HealthCheckScheduler` / `HealthChecker` / `HealthCheckResult` / `HealthRecord` / `HealthStatus` | 健康检查 |
| `DataSynchronizer` / `SyncScheduler` / `SyncTask` / `SyncResult` / `SyncState` / `SyncStats` / `SyncDirection` | 数据同步 |
| `FusionStatsCollector` / `FusionStats` / `FusionReport` / `SourceStats` / `TableStats` | 统计 |

**Feature gate**：`db-fusion`（上述全部）、`db-fusion-v2`（`TtlFusionCache` / `VectorPushdownExecutor` / `VectorPushdownOutcome` / `CdcSyncCoordinator` / `SyncOutcome` / `migration_steps` / `migration_guide` / `MigrationStep`）、`multi-region`（`GlobalRouter` / `RouteDecision` / `RouteRequest` / `RouteError` / `ConsistencyLevel` / `LatencyStats` / `RegionFailoverCoordinator` / `FailoverDecision` / `FailoverAuditLog` / `FailoverError` / `RTO_TARGET` / `RegionTopology` / `RegionNode` / `RegionRole` / `RegionHealth` / `MultiRegionHealthView` / `DataAffinityPolicy` / `ReplicationMode` / `TopologyError` / `ReplicationLagTracker` / `LinkType` / `SAME_CITY_THRESHOLD` / `CROSS_CONTINENT_THRESHOLD` / `EdgeNode` / `EdgeNodeRouter` / `EdgeRoutingPolicy` / `EdgeCacheStatus` / `GeoLocation`）。

#### 2.23.15 sz-orm-go — Go 绑定

通过 cgo / syscall 调用 C ABI，转发到 `sz-orm-cabi`。Go 侧 wrapper `go/szorm/` 在 Windows 用 `syscall.NewLazyDLL` 加载 `sz_orm_go.dll`，非 Windows 用 cgo。

| FFI 函数族 | 说明 |
|------------|------|
| `sz_orm_go_pool_new/free/ping/query/execute/version` | 池与查询 |
| `sz_orm_go_transaction_begin/execute/commit/rollback/free` | 事务 |
| `sz_orm_go_model_insert/update/delete/find` + `_tx` 后缀 | 模型级 CRUD（含事务版本） |
| `sz_orm_go_qb_new/table/where_eq/order_by/limit/build/free` + `sz_orm_go_qb_result_free` | QueryBuilder |
| `sz_orm_go_string_free` / `sz_orm_go_result_free` | 字符串/结果释放 |

`crate-type = ["cdylib", "rlib"]`。

#### 2.23.16 sz-orm-governance — AI 驱动数据治理

数据血缘、质量、合规、脱敏、SLA 监控、成本治理、敏感数据自动发现。

| 模块 / 类型 | 说明 |
|-------------|------|
| `lineage` | `LineageBuilder` / `LineageGraph` / `LineageNode` / `LineageEdge` / `LineageEdgeType` / `LineagePath` / `LineageDiff` / `LineageCheckpoint` / `LineageRule` / `CdcEventRef` / `LineageAutoCollector` |
| `data_catalog` | `DataCatalogBuilder` / `CatalogEntry` / `ColumnCatalog` |
| `quality_rule` | `QualityRuleGenerator` / `QualityRule` / `QualityRuleType` / `QualityRuleSet` / `RuleConflict` / `ConflictType` |
| `compliance` | `ComplianceAuditor` / `ComplianceReport` / `ComplianceFinding` |
| `compliance_report` | `ComplianceReportGenerator` / `ComplianceReport` / `AuditSummary` / `PermissionChange` / `EncryptedFieldEntry` / `MaskingPolicyEntry` / `ReportFormat` / `ReportError` |
| `masking_recommend` | `MaskingRecommender` / `MaskingRecommendation` / `MaskingStrategy` / `MaskingRecommendLink` |
| `sla_violation_tracker` | `SlaViolationTracker` / `SlaTarget` / `SlaSample` / `SlaWindowReport` / `SlaAlert` |
| `cost_accountant` | `CostAccountant` / `CostReport` / `CostEntry` / `CostDimension` / `ResourceUsage` / `BudgetConfig` / `PricingConfig` / `AlertBridge` (trait) / `MetricsSource` (trait) |
| `sensitive_discoverer` | `SensitiveDiscoverer` / `ScanReport` / `Finding` / `SensitiveType` / `SensitiveRule` / `SampleStrategy` / `TableDataSource` (trait) / `SensitiveDiscoverError` |
| `types` | `Regulation` / `RiskLevel` / `GovernanceError` |

**Feature gate**：`governance`（核心：lineage/quality/compliance/masking/data_catalog/types）、`governance-lineage`（追加 `sz-orm-graph` + `sz-orm-core` 依赖）、`governance-compliance`、`compliance-report`、`sla-monitor`、`cost-governance`、`sensitive-discover`（追加 `regex` + `rand`）。

#### 2.23.17 sz-orm-graph — Neo4j 图数据库支持

图数据库连接、参数化 Cypher 查询、类型化结果映射、声明式建模，含图算法、社区检测、路径分析、子图匹配、图遍历 API。

| 类型 | 说明 |
|------|------|
| `GraphConnection` / `GraphPool` / `GraphConfig` / `GraphPoolStatus` | Bolt 协议连接 + 连接池 |
| `CypherQuery` / `CypherQueryBuilder` / `GraphResult` / `GraphNode` / `GraphRelationship` / `GraphPath` / `execute_query` | Cypher 查询构建与执行 |
| `CypherValidator` / `CypherSubsetParser` / `ParsedQuery` / `NodePattern` / `RelPattern` / `ReturnItem` | 参数化校验 + 子集解析（拒绝 SQL passthrough） |
| `GraphNodeModel` / `GraphRelationModel` / `GraphPropertyDef` / `GraphValueType` / `RelationDirection` | 声明式建模 |
| `NodeMapper` / `RelationMapper` / `ResultMapper` | 类型化结果映射 |
| `DirectedGraph` / `UndirectedGraph` / `NodeId` / `Weight` / `InMemoryGraphEngine` | 图数据结构 + 内存引擎 |
| `LabelPropagation` / `Community` / `CommunityDetectionResult` / `ConnectedComponentDetector` | 社区检测 |
| `GraphStats` / `GraphStatsCalculator` / `DegreeDistribution` | 图统计 |
| `PathAnalyzer` / `ReachabilityMatrix` | 路径分析 |
| `SubgraphMatcher` / `CommonSubgraphFinder` / `IsomorphismChecker` | 子图匹配 |
| `GraphError` | 错误类型 |

**Feature gate**：`graph-query-deep`（`joint_projection` 模块）、`graph-traversal`（`GraphTraversalDsl` / `GraphTraversalCompiler` / `GraphTraversalExecutor` / `CompiledQuery` / `GraphResultHydrator` / `NestedNode` / `PathSegment` / `RelationEdge` / `RelationGraph` / `TraversalPath` / `TraversalPathCache`，点分路径 → JOIN SQL）。

#### 2.23.18 sz-orm-java — Java JNI 绑定

通过 JNI 调用 `sz-orm-cabi` 的 C ABI，提供 Java 侧 Pool/Query/Transaction/Model API（SQLite 真实后端）。JNI 符号名遵循 `javac -h` 生成的 `sz_orm_java_SzOrmPool.h`，包名下划线转义为 `_1`。

| JNI 入口 | 说明 |
|----------|------|
| `Java_sz_1orm_1java_SzOrmPool_poolNew/poolFree/ping/query/execute/version` | 池与查询 |
| `Java_sz_1orm_1java_SzOrmPool_beginTransaction/commitTransaction/rollbackTransaction/freeTransaction` | 事务 |
| `Java_sz_1orm_1java_SzOrmPool_modelInsert/modelUpdate/modelDelete/modelFind` | 模型级 CRUD |

`crate-type = ["cdylib", "rlib"]`，依赖 `jni = "0.22"`。

#### 2.23.19 sz-orm-js — JavaScript/Node.js 绑定（napi-rs）

暴露 `sz-orm-core` 的 Model/QueryBuilder/Pool/Transaction 四类核心 API，含批量操作、增强查询、迁移工具、模型定义。

| 类型 | 说明 |
|------|------|
| `BatchInsertBuilder` / `BatchInsertResult` / `BatchUpdateBuilder` / `BatchUpdateResult` / `BatchDeleteBuilder` / `BatchDeleteResult` / `BatchStats` | 批量操作 |
| `QueryBuilderEnhanced` / `EnhancedQueryResult` / `JoinClause` / `JoinType` / `ErrorHandler` / `ErrorCategory` / `RetryPolicy` | 增强查询 |
| `PoolConfig` / `PoolConfigBuilder` | 连接池配置 |
| `MigrationTool` / `MigrationStep` / `MigrationAction` / `SchemaDiff` / `SchemaDiffResult` | 迁移工具 |
| `ModelDefinition` / `FieldDefinition` / `FieldType` / `IndexDefinition` / `RelationDefinition` / `RelationType` | 模型定义 |

`crate-type = ["cdylib", "rlib"]`，依赖 `napi = "2"` + `napi-derive = "2"`。独立版本线 `0.1.0`。

#### 2.23.20 sz-orm-lsp — VS Code 扩展 LSP 服务端

LSP 协议处理：textDocument/completion + hover + definition + diagnostics，复用 `sz-orm-cli` 的 AI 建议能力。

| 类型 / 函数 | 说明 |
|-------------|------|
| `LspServer` / `LspTextDocument` | LSP 服务端 + 文档模型 |
| `CompletionItem` / `CompletionList` / `Hover` / `LspPosition` / `LspRange` / `Diagnostic` / `DiagnosticSeverity` | LSP 协议类型 |
| `CompletionContext` / `analyze_context` / `context_aware_completion` | 上下文感知补全 |
| `DefinitionProvider` / `ModelDefinition` / `ModelField` / `Location` | 跳转定义 |
| `CodedDiagnostic` / `DiagnosticCode` / `IncrementalDiagnostics` | 增量诊断 + 错误码 |

二进制 `sz-orm-lsp`（`src/main.rs`）。

#### 2.23.21 sz-orm-mcp — MCP 服务器

实现 Model Context Protocol (MCP) 服务器，将 sz-orm 的 NL 查询和 SQL 执行暴露为 AI 工具，可被 Claude/Cursor 等 AI 客户端调用。

| 类型 | 说明 |
|------|------|
| `McpServer` | MCP 服务器入口 |
| `StdioTransport` | stdio 传输 |

**Feature gate**：`mcp`（启用 `sz-orm-nl-query/nl-query` + tokio + async-trait）。

#### 2.23.22 sz-orm-model-ops — AI 模型操作

本地推理、路由、微调、评估，含 llama.cpp / vLLM 后端、A/B 测试、推理优化。

| 模块 / 类型 | 说明 |
|-------------|------|
| `types` | `Quantization` / `ModelRouterConfig` / `ModelOpsError` |
| `router` | `ModelRouter` |
| `llamacpp` | `LlamaCppProvider` |
| `vllm` | `VllmProvider` |
| `inference_opt` | `InferenceOptimizer` / `InferenceOptConfig` / `InferenceOptResult` / `ConfigComparison` / `ConfigChoice` |
| `evaluator` | `Nl2SqlEvaluator` / `EvalSample` / `EvalResult` / `EvalFailure` / `FailureType` / `SqlExecutor` (trait) |
| `ab_test` | `AbTestFramework` / `AbTestConfig` / `AbTestSample` / `Variant` / `VariantStats` / `AbTestResult` |

**Feature gate**：`model-ops`（核心）、`model-ops-llamacpp`（追加 `reqwest`）、`model-ops-vllm`（追加 `reqwest`）、`model-ops-router`。

#### 2.23.23 sz-orm-multimodal — 多模态数据库交互

语音、图表、ER 图、截图、手绘草图多模态交互。

| 模块 / 类型 | 说明 |
|-------------|------|
| `types` | `Modality` / `ChartSpec` / `MultimodalError` |
| `voice` | `VoiceInputHandler` |
| `chart` | `ChartGenerator` |
| `er_diagram` | `ErDiagram` / `ErDiagramInteractor` / `Entity` / `Field` / `Relationship` / `Cardinality` |
| `dialog` | `MultimodalDialog` / `DialogMessage` / `MessageRole` / `ContextWindow` |
| `fallback` | `ModalFallback` / `FallbackStrategy` / `FallbackResult` |
| `screenshot` | `ScreenshotAnalyzer` / `ScreenshotAnalysis` / `DetectedColumn` / `OcrClient` |
| `sketch` | `SketchToSql` / `SketchSchema` / `SketchTable` / `SketchRelation` / `SketchRecognition` / `Shape` / `ShapeType` / `CvClient` |

**Feature gate**：`multimodal`（核心）、`multimodal-voice`（追加 `sz-orm-nl-query` + `reqwest`）、`multimodal-er`、`multimodal-vision`（追加 `reqwest`，启用 `screenshot` + `sketch`）。

#### 2.23.24 sz-orm-n1-lint — N+1 查询静态检测

开发期检测 N+1 查询模式：用 `syn` 解析函数体 AST，检测循环内查询调用（`find_by_*` / `where_eq` 链 / 关联查询方法），输出 `N1Finding`。两种用法：`#[detect_n_plus_one]` 标注宏（编译期单函数）+ `scan_dir` 批量扫描（CLI）。

| 类型 / 函数 | 说明 |
|-------------|------|
| `N1Pattern` | `QueryInLoop` / `ConditionalQueryInLoop` / `MissingEagerLoadHint` |
| `N1Finding` | `pattern` / `file` / `line` / `message` |
| `N1Severity` | `Info` / `Warning` / `Error`（`from_pattern` 推断） |
| `N1Report` | 聚合报告（`add_finding` / `count` / `count_by_pattern` / `is_clean` / `patterns_found` / `to_summary_string`） |
| `N1Config` | 检测配置（`with_ignore_pattern` / `is_ignored`） |
| `QueryMethod` | `FindById` / `FindAll` / `Query` / `WhereEq` / `OrWhereEq` / `FindWithRelated` / `EagerLoad` / `Custom(String)`（`is_batchable`） |
| `analyze_fn(item_fn: &syn::ItemFn) -> Vec<N1Finding>` | 单函数分析 |
| `analyze_str(code: &str, file: &str) -> Vec<N1Finding>` | 源码字符串分析 |
| `scan_dir(path: &Path) -> Vec<(String, Vec<N1Finding>)>` | 递归目录扫描（跳过 target） |

**Feature gate**：`n1-lint`（由 `sz-orm-macros/n1-lint` 标注宏与 CLI `sz-orm n1-lint` 命令启用）。

#### 2.23.25 sz-orm-nl-query — 自然语言查询流水线

NL2SQL → execute → visualize → insight，含历史学习、SQL 解释、可视化、安全扫描、方言渲染、结果缓存。

| 模块 / 类型 | 说明 |
|-------------|------|
| `pipeline` | `NlQueryPipeline` / `Nl2SqlGenerator` (trait) / `SqlExecutor` (trait) / `ConversationContext` / `ConversationTurn` |
| `llm_generator` | `LlmNl2SqlGenerator` |
| `history_learner` | `HistoryLearner` / `QueryHistoryEntry` / `LearnedPattern` |
| `insight` | `InsightExtractor` / `Insight` / `InsightType` |
| `sql_explainer` | `SqlExplainer` / `SqlExplanation` / `ClauseExplanation` |
| `visualizer` | `Visualizer` (trait) / `VisualizerSelector` / `VisualizationIntent` / `ChartType` / `BarVisualizer` / `LineVisualizer` / `PieVisualizer` / `ScatterVisualizer` / `TableVisualizer` |
| `types` | `NlQueryResponse` / `VisualizationSpec` / `NlQueryError` |
| `sec_scanner` | `NL2SQLSecScanner` / `ScanReport` / `SecViolation` |
| `cached_pipeline` | `CachedNl2SqlPipeline<E>` / `Nl2SqlResult` / `Nl2SqlWarning` |
| `dialect_renderer` | `DialectAwareNl2SqlRenderer<E>` |

**Feature gate**：`nl-query`（核心，拉起 `sz-orm-ai/multi-llm` + `ai-security-audit`）、`nl-query-sandbox`、`nl-query-visualizer`、`nl2sql-deep`（方言渲染 + 结果缓存 + 安全扫描，依赖 `parking_lot`）。

#### 2.23.26 sz-orm-parallel — 并行查询执行器

并行执行多个独立查询以降低复杂场景整体延迟，含并发度控制、四种合并策略、超时降级、任务分片、优先级调度、OLAP 向量化执行。

| 类型 | 说明 |
|------|------|
| `ParallelExecutor` / `BatchExecutor` / `ParallelTask` / `ParallelResult` / `ParallelismMonitor` | 并行执行器 |
| `ParallelQueryScheduler` / `DefaultLike` | 调度器（`parallel-query` feature） |
| `ParallelQueryConfig` / `MergeStrategy` / `FailureStrategy` | 配置 + 合并/失败策略 |
| `ParallelQuery` / `ParallelQueryOutcome` / `QueryOutcome` / `QueryFailure` | 查询与结果 |
| `ResultMerger` | 结果合并 |
| `ParallelismControl` / `ParallelismStrategy` / `ParallelismStats` | 并发度控制 |
| `TaskSharder` / `ShardStrategy` / `DynamicSharder` / `Shard` | 任务分片 |
| `TaskScheduler` / `ScheduledTask` / `Priority` / `ScheduleState` | 优先级调度 |
| `ParallelStatsCollector` / `ParallelStats` / `ParallelReport` / `QueryKeyStats` | 统计 |
| `parallel_queries` | 便捷宏/函数（`parallel-query` feature） |

**Feature gate**：`parallel-query`（启用 `tokio` + `futures` + `scheduler` + `parallel_queries`）、`olap-vectorized`（`VectorizedExecutor` / `VectorizedOp` / `VectorizedResult` / `ColumnarBatch`，依赖 `sz-orm-core/olap-vectorized`）。

#### 2.23.27 sz-orm-python — Python 绑定（PyO3）

暴露 `sz-orm-core` 的 Model/ActiveModel/QueryBuilder/Pool/Transaction/Repository/Hooks/Observer/Paginator 全部核心 API，async 方法通过 `pyo3-asyncio` 桥接到 asyncio。

| PyClass | 说明 |
|---------|------|
| `PyModel` / `PyActiveModel` | 模型 + ActiveModel |
| `PyQueryBuilder` | 查询构建器 |
| `PyPool` / `PyTransaction` | 连接池 + 事务 |
| `PyRepository` / `PyPageResult` | 仓储 + 分页结果 |
| `PyHooks` / `PyObserver` / `PyHookEvent` | 钩子 + 观察者 |
| `PyPaginator` | 分页器 |
| `DbType` / `DbError` | 枚举/错误 |

`crate-type = ["cdylib", "rlib"]`，依赖 `pyo3 = "0.20"` + `pyo3-asyncio = "0.20"`。独立版本线 `0.1.0`。

#### 2.23.28 sz-orm-stream — 异步流式结果集

游标分页流式返回大结果集，避免一次性全量加载，含 keyset pagination、背压控制、批处理、流式算子、物化视图、流批一体、窗口、Flink 集成、CDC 实时同步。

| 类型 | 说明 |
|------|------|
| `StreamResultSet` | 流式结果集（`stream-resultset`） |
| `StreamResultSetConfig` / `PaginationStrategy` / `OrderDirection` | 配置 |
| `KeysetPaginator` / `StreamPaginator` / `StreamPaginatorConfig` / `PaginationState` / `PaginationStats` | keyset / 游标分页 |
| `AsyncBackpressureController` / `BackpressureStrategy` | 背压控制 |
| `StreamBatchProcessor` / `BatchProcessorConfig` / `BatchResult` / `BatchProcessingStats` | 批处理 |
| `StreamAggregator` / `MultiAggregator` / `StreamFilter` / `StreamMapper` / `AggregateFunction` / `AggregateResult` / `FilterCondition` | 流式算子 |

**Feature gate**：`stream-resultset`（上述全部，依赖 `tokio` + `futures` + `sz-orm-core/async-row-stream`）、`stream-processing`（`MaterializedViewDef` / `ViewRefreshEngine` / `ViewId` / `RefreshStrategy` / `StreamError` / `StreamBatchJob` / `JobDag` / `JobHandle` / `JobMode` / `TimeRange` / `JobWatermark` / `Window` / `WindowAssigner` / `WindowConfig` / `WindowType` / `Watermark` / `Event` / `FlinkClient` / `JobArgs` / `JobStatus` / `FlinkError`）、`cdc-realtime-sync`（`CdcSyncCoordinator` / `CdcSyncConfig` / `create_memory_checkpoint` / `create_file_checkpoint`，依赖 `sz-orm-core/cdc-realtime-sync`）。

---

## 三、错误处理指南

### 3.1 错误码总表

**DbError（DB001–DB018）**

| 错误码 | 变体 | 说明 | 可重试 |
|--------|------|------|--------|
| DB001 | `QueryError(String)` | 查询执行失败 | 视情况 |
| DB002 | `ConnectionError(String)` | 连接错误 | ✅ |
| DB003 | `ConnectionRefused(String)` | 连接被拒绝 | ✅ |
| DB004 | `ConnectionTimeout(String)` | 连接超时 | ✅ |
| DB007 | `TxError(TxError)` | 事务错误（包装） | ❌ |
| DB008 | `MigrationError(String)` | 迁移失败 | ❌ |
| DB009 | `Unsupported(String)` | 不支持的操作 | ❌ |
| DB010 | `ConfigError(String)` | 配置错误 | ❌ |
| DB011 | `SerdeError(String)` | 序列化错误 | ❌ |
| DB012 | `NotFound(String)` | 记录不存在 | ❌ |
| DB013 | `AlreadyExists(String)` | 记录已存在 | ❌ |
| DB014 | `ConstraintViolation(String)` | 约束冲突 | ❌ |
| DB015 | `NullValue(String)` | 非空约束 | ❌ |
| DB016 | `InvalidInput(String)` | 非法输入 | ❌ |
| DB017 | `Internal(String)` | 内部错误 | ❌ |
| DB018 | `IoError(String)` | IO 错误 | ✅ |

**PoolError（PL001–PL006）**：`Exhausted`(PL001)、`Timeout`(PL002)、`AlreadyAcquired`(PL003)、`NotAcquired`(PL004)、`InvalidConfig(String)`(PL005)、`Internal(String)`(PL006)

**CacheError（CH001–CH006）**：`NotFound`(CH001)、`SerializationError`(CH002)、`DeserializationError`(CH003)、`ConnectionError`(CH004)、`Timeout`(CH005)、`Internal`(CH006)

**TxError**：`NotStarted`、`CommitFailed`、`RollbackFailed`、`SavepointError` 等 6 变体。

### 3.2 便捷构造与判定

```rust
DbError::query("test failed");      // 构造查询错误
DbError::connection("timeout");     // 构造连接错误
DbError::not_found("user #42");     // 构造未找到错误

err.is_retryable();                 // 是否可重试（连接/超时/IO 类为 true）
err.error_code();                   // "DB001" / "PL002" / "CH001"
```

### 3.3 推荐处理模式

```rust
use sz_orm_core::*;

async fn run(pool: &Pool) -> DbResult<()> {
    let mut conn = match pool.acquire().await {
        Ok(c) => c,
        Err(PoolError::Timeout) => return Err(DbError::connection("pool acquire timeout")),
        Err(e) => return Err(DbError::PoolError(e)),
    };
    match conn.query("SELECT id FROM users").await {
        Ok(rows) => { /* ... */ Ok(()) }
        Err(e) if e.is_retryable() => {
            // 指数退避后重试，最多 3 次
            Err(e)
        }
        Err(e) => Err(e), // 约束/输入类错误直接上抛，不重试
    }
}
```

### 3.4 各扩展包错误类型

| 包 | 错误类型 |
|----|---------|
| sz-orm-sql-validator | `SqlValidationError`（12 变体：SyntaxError/UnbalancedParentheses/UnclosedString/MissingKeyword/ParameterCountMismatch/InvalidTableName/EmptySelectColumns/EmptyInsertData/EmptyUpdateData/DeleteWithoutWhere/InvalidIdentifier/InjectionDetected） |
| sz-orm-auth | `AuthError` |
| sz-orm-crypto | `CryptoError` |
| sz-orm-mqtt | `MqttError` |
| sz-orm-websocket | `WsError` |
| sz-orm-queue | `MqError` |
| sz-orm-storage | `StorageError` |
| sz-orm-back | `BkError` |
| sz-orm-mig | `MigError` |
| sz-orm-ai | `AiError` |
| sz-orm-es | `EsError` |
| sz-orm-grpc | `GrpcError` |
| sz-orm-tracing | `TracingError` |
| sz-orm-limit | `RateLimitError` |
| sz-orm-scheduler | `SchedulerError` |
| sz-orm-sharding | `ShardingError` |
| sz-orm-dtx::tcc | `TccError`（TryFailed / ConfirmFailed / CancelFailed / InvalidState / ParticipantNotFound） |
| sz-orm-dtx::cross_shard | `CrossShardError`（NoOperations / NotPrepared / PrepareFailed / CommitFailed / RollbackFailed） |
| sz-orm-core::dynamic_sql | `DynamicSqlError`（ParseError / StatementNotFound / EvalError / MissingParam） |

所有错误类型均基于 `thiserror` 派生 `std::error::Error`，可用 `?` 向上传播或用 `Box<dyn Error>` 统一兜底。

---

## 四、钩子系统（v3.0）

### 4.1 hooks 模块概述

`use sz_orm_core::hooks::*;` 导入钩子系统全部公共符号。

- **HookContext**（builder 模式：`with_tenant` / `with_operator` / `with_timestamp` / `set_meta` / `get_meta`）
- **HookEvent** 16 种事件枚举（详见 §4.2）
- **Hookable** trait（16 个生命周期钩子，默认 no-op，详见 §4.3）
- **HookDispatcher** 静态辅助（封装常见触发顺序，详见 §4.4）
- **SoftDelete** trait + **SoftDeleteScope**
- **GlobalScope** trait + **TenantModel** + **TenantScope**
- **HookRegistry**（运行时钩子注册表，lock poisoned 降级 no-op）
- **ScopeRegistry**（disable/enable/without_scope 临时禁用）

### 4.2 HookEvent 16 种事件枚举

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookEvent {
    // 细粒度写入事件（6 个，原始 v2.0）
    BeforeInsert, AfterInsert,
    BeforeUpdate, AfterUpdate,
    BeforeDelete, AfterDelete,
    // 通用写入事件（4 个，v3.0 新增）
    BeforeWrite, AfterWrite,       // insert 或 update 前后均触发
    BeforeSave, AfterSave,         // 与 write 等价，命名借用 Rails/ActiveRecord
    // 软删除恢复事件（2 个，v3.0 新增）
    BeforeRestore, AfterRestore,
    // 查询事件（2 个，v3.0 新增）
    BeforeFind, AfterFind,
    // 数据验证事件（2 个，v3.0 新增）
    BeforeValidate, AfterValidate,
}
```

**HookEvent 方法**

| 方法 | 签名 | 说明 |
|------|------|------|
| `is_before` | `(&self) -> bool` | 是否为 before 事件 |
| `is_after` | `(&self) -> bool` | 是否为 after 事件 |
| `is_write_level` | `(&self) -> bool` | 是否为通用写入事件（write/save） |
| `is_find_level` | `(&self) -> bool` | 是否为查询事件（find） |
| `is_validate_level` | `(&self) -> bool` | 是否为验证事件（validate） |
| `is_fine_grained` | `(&self) -> bool` | 是否为 v3.0 新增的细粒度事件（write/save/restore/find/validate） |

### 4.3 Hookable trait（16 个生命周期钩子）

```rust
pub trait Hookable: crate::model::Model {
    fn before_insert(_ctx: &mut HookContext) -> HookResult<()> { Ok(()) }
    fn after_insert(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_update(_ctx: &mut HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn after_update(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_delete(_ctx: &mut HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn after_delete(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_write(_ctx: &mut HookContext) -> HookResult<()> { Ok(()) }
    fn after_write(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_save(_ctx: &mut HookContext) -> HookResult<()> { Ok(()) }
    fn after_save(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_restore(_ctx: &mut HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn after_restore(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_find(_ctx: &mut HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn after_find(_ctx: &HookContext, _id: &Self::PrimaryKey) -> HookResult<()> { Ok(()) }
    fn before_validate(_ctx: &mut HookContext) -> HookResult<()> { Ok(()) }
    fn after_validate(_ctx: &mut HookContext) -> HookResult<()> { Ok(()) }
}
```

### 4.4 HookDispatcher 静态辅助

封装常见钩子触发顺序，避免业务代码手动逐个调用。所有方法均为泛型静态方法，泛型 `M: Hookable`。

| 方法 | 签名 | 触发顺序 |
|------|------|---------|
| `insert<M, F>` | `(ctx: &mut HookContext, f: F) -> HookResult<M::PrimaryKey>` | `before_write` → `before_save` → `before_validate` → `after_validate` → `before_insert` → (执行 f) → `after_insert` → `after_save` → `after_write` |
| `update<M, F>` | `(ctx: &mut HookContext, id: &M::PrimaryKey, f: F) -> HookResult<()>` | `before_write` → `before_save` → `before_validate` → `after_validate` → `before_update` → (执行 f) → `after_update` → `after_save` → `after_write` |
| `delete<M, F>` | `(ctx: &mut HookContext, id: &M::PrimaryKey, f: F) -> HookResult<()>` | `before_delete` → (执行 f) → `after_delete` |
| `restore<M, F>` | `(ctx: &mut HookContext, id: &M::PrimaryKey, f: F) -> HookResult<()>` | `before_restore` → (执行 f) → `after_restore` |
| `find<M, F>` | `(ctx: &mut HookContext, id: &M::PrimaryKey, f: F) -> HookResult<()>` | `before_find` → (执行 SELECT) → `after_find` |
| `validate<M>` | `(ctx: &mut HookContext) -> HookResult<()>` | `before_validate` → `after_validate`（独立校验，不写入） |

**用法示例**

```rust
use sz_orm_core::hooks::{HookContext, HookDispatcher, Hookable};

// 自定义 Model 实现 Hookable 后，调用 HookDispatcher::insert 完成完整钩子序列
let mut ctx = HookContext::new().with_tenant(100).with_operator(1001);
let id = HookDispatcher::insert::<MyModel, _>(&mut ctx, |_ctx| {
    // 实际 INSERT 逻辑，返回插入后的主键
    Ok(42_i64)
})?;
```

### 4.5 软删除与多租户作用域

| 类型 | 关键方法/说明 |
|------|--------------|
| `SoftDelete`（trait） | `soft_delete_field() -> &'static str` / `is_deleted(&self) -> bool` |
| `SoftDeleteScope` | 自动追加 `AND {soft_delete_field} IS NULL` |
| `GlobalScope`（trait） | `scope_name() -> &'static str` / `apply_scope(ctx) -> Option<(String, Vec<Value>)>` |
| `TenantModel`（trait） | `tenant_field() -> &'static str`（默认 `tenant_id`）/ `tenant_id(&self) -> i64` / `set_tenant_id(&mut self, i64)` |
| `TenantScope` | 自动追加 `AND tenant_id = ?`，绑定 `ctx.tenant_id`（None 时不追加） |

---

## 五、CLI 工具与示例集

- **cli/**：SZ-ORM 命令行工具，提供迁移、Schema 导出、SQL 校验等子命令，便于在工程化流程中集成。
- **examples/**：覆盖核心引擎、sqlx 适配器与扩展生态包的端到端示例集，可作为集成参考。

---

## 六、v7.4~v7.7 新增 API 速览（2026-09-20 增补）

> 完整演进说明见 [SZ-ORM 使用指南](sz-orm使用指南.md) §10/11/12；此处仅列标识性新增，签名以源码为准。

**v7.4.0（性能优化深化）**

- `Pool::acquire_batch` — 批量获取连接（`sz-orm-core/src/pool.rs:1817`）
- `BorrowedValue` 零拷贝值类型 4 个新变体（`sz-orm-core/src/value.rs`）
- `PlanCache` LRU-K(K=2) 查询计划缓存（`sz-orm-core/src/plan_cache.rs`）
- `PerfMetrics` 全局单例 + SIMD `chunks_exact(8)`

**v7.5.0（生产稳定性加固，7 大方向 55 子任务）**

- `ChaosInjector` 故障注入框架等稳定性组件

**v7.6.0（性能继续优化，5 大方向 54 子任务）**

- SIMD 批量聚合深化等

**v7.7.0（稳定性加固与性能瓶颈消除，4 大方向 48 主任务）**

- 自愈协调器（self-heal）等；17 个新增 feature gate（全部默认关闭）

**v7.4~v7.7 新增 feature gate（定义于所属包 `Cargo.toml`）**

- `limit-queue-timeout`（sz-orm-limit）/ `tracing-db-attrs`（sz-orm-tracing）/ `ai-config`（sz-orm-ai）/ `ann-accel`（sz-orm-vector）/ `warp-adapt`（sz-orm-axum）等
