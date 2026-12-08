# sz-orm Production Readiness Remediation Implementation Plan

> **⚠️ 状态：已完成并合入 main（2026-12-08 收口标记，Legion 反哺批孤儿工件核验时补记）**
> - 执行：worktree `sz-orm-remediation`（分支 `fix/production-readiness-remediation`），29+1 提交，按本计划 Task 1~20 逐项实施；
> - 复测：v11.0.0 生产就绪整改复测（2026-12-01）——12773 passed / 0 failed（451 套件），详见 AGENTS「v11.0.0 生产就绪整改复测」表；
> - 合入：LEGION-1-C 收口批 merge `2c9408cd`（fix/production-readiness-remediation@b16f0c01 并入主树，main 领先 0 提交=全量合入）；
> - 抽验：Task 1 CTE 修复 20 提交在 main / Task 15 MSRV=1.94 已生效 / 评估报告在位；
> - 本文件自此为**历史底册**——后续生产就绪项以任务账本新条目为准，勿在本文件续写。

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 将 sz-orm 从“功能广度领先但生产正确性不足”的状态推进到可承载关键企业业务的就绪状态。

**Architecture:** 先修复数据正确性与安全边界，再修复连接池/缓存/超时等生产接线，随后修正 CI、MSRV、发布和文档治理。每个任务独立红绿验证、独立提交；P0 未清零前不进入企业级推广。

**Tech Stack:** Rust 2021、Tokio、SQLx 0.9、PyO3、serde/serde_json、GitHub Actions、Python 门禁脚本。

**Spec:** [生产就绪度评估报告](../assessment/2026-11-30-production-readiness-assessment.md)

## Global Constraints

- workspace 版本保持 `11.0.0`，除非发布负责人明确启动新版本。
- 采用“提升 MSRV 到 Rust 1.94”的方案，与默认 `sqlx 0.9` 依赖对齐；禁止继续声明无法编译的 1.81。
- 所有 WHERE 值必须参数化；标识符必须校验或按方言 quote。
- 默认禁止 `SELECT *`；新增 API 不得引入新的裸拼 SQL。
- 禁止 `todo!`、`unimplemented!`、`unreachable!` 作为占位实现。
- unsafe 必须满足块级 `// SAFETY:` 或函数级 `/// # Safety` 双口径。
- 凭据只经环境变量注入，禁止写入源码、文档、测试快照或提交。
- 每个任务必须包含失败测试、最小修复、通过测试和独立 commit。
- P0 任务合入前必须独立红队复核；复核者不得为实施者。
- 不修改下游 `sz-pay` 或其他外部项目；需要上游能力时通过本仓库 PR 贡献。

## 责任分工

| 责任角色 | 负责 Tasks | 必须交付的证据 |
|---|---|---|
| ORM 核心维护者 | 1-3、6-7、9-13、16、19 | 失败/通过测试、commit、行为级复现 |
| 绑定维护者 | 4-5 | Python 包构建、pytest、迁移示例 |
| CI/发布负责人 | 14-15、17-18 | workflow 运行记录、包拓扑 dry-run、注册表记录 |
| 安全/质量负责人 | 8 的复核、16 的风险复核、20 | 独立红队回执、漏洞处置和准入结论 |
| 数据库/基础设施负责人 | 7 的 TLS 真连、10 的池容量、14/16 的数据库供给 | 测试实例与证书、数据库版本、资源规格 |
| 业务接入方 | 不在本计划内修改上游；负责迁移评估 | 影响面清单、回滚方案、业务验收 |

每项整改由实施者自测后，由非实施者复核；P0/P1 的复核记录必须包含环境、命令、退出码和测试名称。

---

## 文件结构与职责

| 文件 | 职责 |
|---|---|
| `packages/sz-orm-core/src/query.rs` | CTE 参数顺序、RLS 错误语义、查询超时入口 |
| `packages/sz-orm-core/src/schema_sync.rs` | 数据库结构内省与同步计划 |
| `packages/sz-orm-core/src/l1_cache.rs` | L1/L2 实体序列化与回填 |
| `packages/sz-orm-core/src/l2_cache.rs` | SingleFlight 取消清理 |
| `packages/sz-orm-core/src/pool.rs` | prepared cache 写入、查询超时、事务回滚语义 |
| `packages/sz-orm-core/src/transaction.rs` | Drop 回滚完成语义 |
| `packages/sz-orm-sqlx/src/any.rs` | SQLite 解码错误、内层池容量 |
| `packages/sz-orm-sqlx/src/unified_pool.rs` | TLS 配置消费、池容量对齐 |
| `packages/sz-orm-auth/src/auth.rs` | JWT access token 校验 |
| `packages/sz-orm-python/src/pool.rs` | Python CRUD 参数绑定、事务连接固定 |
| `packages/sz-orm-observability/src/query_logger.rs` | 参数脱敏失败语义 |
| `packages/sz-orm-crypto/src/key_management.rs` | 撤销密钥读取拒绝 |
| `.github/workflows/ci.yml` | 真实数据库环境变量、门禁阻断 |
| `.github/workflows/msrv.yml` 或现有 CI job | Rust 1.94 MSRV 编译 |
| `.github/workflows/publish.yml` | 发布拓扑和包覆盖 |
| `Cargo.toml` | MSRV 声明 |
| `STABILITY.md`、`README.md`、包级 README | 版本和行为一致性 |

---

## Phase P0：数据正确性与安全边界

### Task 1: 修复 CTE 慢路径参数覆盖

**Files:**
- Modify: `packages/sz-orm-core/src/query.rs:2912-2917,3057-3068`
- Test: `packages/sz-orm-core/src/query.rs` 内 `#[cfg(test)]` 模块

**Interfaces:**
- Consumes: `QueryBuilder::with_cte`、`with_recursive_cte`、`or_where_eq`、软删除/租户/RLS/keyset 现有 API。
- Produces: `build_select_with_params() -> (String, Vec<Value>)` 保持签名不变；CTE 参数始终位于主查询参数之前。

- [ ] **Step 1: 增加失败测试**

```rust
#[test]
fn cte_params_survive_or_where_slow_path() {
    struct M;
    impl crate::Model for M {
        type PrimaryKey = i64;
        fn table_name() -> &'static str { "users" }
        fn pk(&self) -> Self::PrimaryKey { 0 }
        fn set_pk(&mut self, _: Self::PrimaryKey) {}
    }

    let qb = QueryBuilder::<M>::new(crate::dialect::get_dialect(crate::DbType::Postgres).unwrap())
        .table("users")
        .select(vec!["id", "name"])
        .expect("valid columns")
        .with_cte("active_users", "SELECT id FROM users WHERE status = ?", vec![Value::String("active".into())])
        .where_eq("tenant_id", Value::I64(7))
        .or_where_eq("role", Value::String("admin".into()));

    let (sql, params) = qb.build_select_with_params();
    assert!(sql.contains("active_users"));
    assert_eq!(params, vec![
        Value::String("active".into()),
        Value::I64(7),
        Value::String("admin".into()),
    ]);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core cte_params_survive_or_where_slow_path -- --nocapture`
Expected: FAIL，CTE 参数被 `where_params` 覆盖。

- [ ] **Step 3: 最小修复**

将所有慢路径中的赋值改为追加：

```rust
let (where_clause, where_params) = self.build_where_clause_with_params();
if !where_clause.is_empty() {
    sql.push_str(&where_clause);
    params.extend(where_params);
}
```

同样修正软删除、租户、RLS、keyset 分支。

- [ ] **Step 4: 增加矩阵回归**

为 OR、软删除、租户、RLS、keyset 五个慢路径各增加一个参数顺序断言；测试名称统一为 `cte_params_survive_*_slow_path`。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-core cte_params_survive -- --nocapture`
Expected: 5 个测试全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-core/src/query.rs
git commit -m "fix(core): preserve CTE params across slow query paths"
```

### Task 2: SQLite 解码错误不得静默转换为 NULL

**Files:**
- Modify: `packages/sz-orm-sqlx/src/any.rs:58-150`
- Test: `packages/sz-orm-sqlx/tests/sqlx_adapter_tests.rs`

**Interfaces:**
- Consumes: `sqlx::sqlite::SqliteRow`、`ColType`。
- Produces: `fn row_to_value_with_coltype_sqlite(row: &SqliteRow, ordinal: usize, col_type: ColType) -> Result<Value, DbError>`；所有调用点使用 `?` 或 `map_sqlx_error` 向上返回。

- [ ] **Step 1: 增加失败测试**

```rust
#[tokio::test]
async fn sqlite_type_decode_error_is_not_null() {
    use sz_orm_core::Connection;

    let mut conn = sz_orm_sqlx::SqlxSqliteConnection::connect("sqlite::memory:")
        .await
        .unwrap();
    conn.execute("CREATE TABLE t (v INTEGER NOT NULL)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t (v) VALUES ('not-an-integer')")
        .await
        .unwrap();

    let decoded = conn.query("SELECT v FROM t").await;
    assert!(decoded.is_err());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-sqlx sqlite_type_decode_error_is_not_null -- --nocapture`
Expected: FAIL，当前返回 `Ok(Value::Null)`。

- [ ] **Step 3: 最小修复**

将每个 `Err(_) => Value::Null` 改为 `Err(e) => return Err(map_sqlx_error(e))`；仅 `Ok(None)` 映射为 `Value::Null`。

- [ ] **Step 4: 更新调用点**

所有 `row_to_value_with_coltype_sqlite(...)` 调用点改为 `?` 传播；保持真实 SQL NULL 行为不变。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-sqlx sqlx_adapter_tests -- --nocapture`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-sqlx/src/any.rs packages/sz-orm-sqlx/tests/sqlx_adapter_tests.rs
git commit -m "fix(sqlx): propagate SQLite decode errors instead of null"
```

### Task 3: SchemaSync 实现真实内省或显式禁用破坏性同步

**Files:**
- Modify: `packages/sz-orm-core/src/schema_sync.rs:708-830,920-928,1568-1573`
- Modify: `packages/sz-orm-core/Cargo.toml`（dev-dependencies 增加 `sz-orm-sqlx` 路径依赖，仅为集成测试）
- Test: `packages/sz-orm-core/tests/schema_sync_introspection.rs`

**Interfaces:**
- Consumes: `Connection`、`DbType`、`TableDef`、`ColumnDef`。
- Produces: `pub async fn introspect(conn: &mut dyn Connection) -> Result<Vec<TableDef>, DbError>` 保持签名；支持 SQLite/MySQL/PostgreSQL，未知后端返回 `DbError::Unsupported`。

- [ ] **Step 1: 增加失败测试**

```rust
#[tokio::test]
async fn introspect_sqlite_existing_table_is_not_empty() {
    let mut conn = sz_orm_sqlx::SqlxSqliteConnection::connect("sqlite::memory:").await.unwrap();
    conn.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .await.unwrap();

    let tables = sz_orm_core::schema_sync::introspect(&mut conn).await.unwrap();
    assert!(tables.iter().any(|t| t.name == "users"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core --test schema_sync_introspection introspect_sqlite_existing_table_is_not_empty`
Expected: FAIL，当前返回空列表。

- [ ] **Step 3: 实现 SQLite 内省**

通过 `sqlite_master` 与 `PRAGMA table_info` 构建 `TableDef/ColumnDef`；MySQL 使用 `information_schema`，PostgreSQL 使用 `information_schema.columns`。

- [ ] **Step 4: 失败关闭**

未支持的后端返回 `DbError::Unsupported(format!("schema introspection not supported for {dialect:?}"))`，禁止返回空列表。

- [ ] **Step 5: 更新旧测试**

删除“introspect 返回空列表”的固化断言，改为真实建表后断言表/列存在。

- [ ] **Step 6: 运行验证**

Run: `cargo test -p sz-orm-core --test schema_sync_introspection`
Expected: 全部 PASS。

- [ ] **Step 7: 提交**

```bash
git add packages/sz-orm-core/src/schema_sync.rs packages/sz-orm-core/Cargo.toml packages/sz-orm-core/tests/schema_sync_introspection.rs
git commit -m "fix(core): implement schema introspection with fail-closed backends"
```

### Task 4: Python CRUD 改为标识符校验与值绑定

**Files:**
- Modify: `packages/sz-orm-python/src/pool.rs:114-150,390-431`
- Test: `packages/sz-orm-python/tests/test_pool_crud.py`

**Interfaces:**
- Consumes: `serde_json::Value`、`sz_orm_core::Value`。
- Produces: 内部 `fn execute_with_values(&self, sql: &str, params: Vec<sz_orm_core::Value>) -> PyResult<u64>`；`insert(table, data_json)` 不变，`update/delete/find` 的 `where_clause` 改为 `where_json` 对象，逐字段生成绑定条件，不再接收 SQL 片段。

- [ ] **Step 1: 增加失败测试**

```python
def test_insert_binds_values_and_quotes_identifiers():
    pool = Pool("sqlite")
    pool.connect("sqlite::memory:")
    pool.execute('CREATE TABLE "odd table" ("select" INTEGER NOT NULL)')
    assert pool.insert("odd table", '{"select": 42}') == 1
    rows = pool.query('SELECT "select" FROM "odd table"')
    assert "42" in rows
```

- [ ] **Step 2: 运行测试确认失败**

Run: `python -m pytest packages/sz-orm-python/tests/test_pool_crud.py -q`
Expected: FAIL，当前 SQL 语法或绑定错误。

- [ ] **Step 3: 实现标识符校验**

表名和列名先做标识符校验，再统一按方言 quote；允许通过校验的安全名称（含空格）使用 quote，拒绝引号、分号、注释符等可改变 SQL 结构的输入。不得先拼接再校验。

- [ ] **Step 4: 实现值绑定**

将 JSON 值转换为 `sz_orm_core::Value`，调用 `execute_with_values`；禁止只生成占位符而不传参数。

- [ ] **Step 5: 增加注入回归**

```python
def test_insert_rejects_malicious_identifier():
    pool = Pool("sqlite")
    pool.connect("sqlite::memory:")
    with pytest.raises(Exception):
        pool.insert('users; DROP TABLE users; --', '{"id": 1}')


def test_delete_binds_where_values_and_rejects_raw_sql():
    pool = Pool("sqlite")
    pool.connect("sqlite::memory:")
    pool.execute('CREATE TABLE users (id INTEGER PRIMARY KEY)')
    pool.insert("users", '{"id": 1}')
    assert pool.delete("users", '{"id": 1}') == 1
    assert pool.query("SELECT id FROM users").strip() == "[]"
    with pytest.raises(Exception):
        pool.delete("users", "id = 1 OR 1 = 1")
```

- [ ] **Step 6: 运行验证**

Run: `python -m pytest packages/sz-orm-python/tests/test_pool_crud.py -q`
Expected: 全部 PASS。

- [ ] **Step 7: 提交**

```bash
git add packages/sz-orm-python/src/pool.rs packages/sz-orm-python/tests/test_pool_crud.py
git commit -m "fix(python): bind CRUD values and validate identifiers"
```

### Task 5: Python 事务固定连接

**Files:**
- Modify: `packages/sz-orm-python/src/pool.rs:322-388`
- Modify: `packages/sz-orm-python/src/transaction.rs:45-58,94-132`
- Test: `packages/sz-orm-python/tests/test_pool_transaction.py`

**Interfaces:**
- Consumes: 既有 `Pool.create_transaction() -> PyTransaction`，该实现已持有独占 `PooledConnection`。
- Produces: 兼容入口 `begin_transaction/commit_transaction/rollback_transaction/execute_transaction` 明确返回错误并指向 `create_transaction`，不再提供无法保证连接语义的 bool API；`PyTransaction` commit/rollback 完成前保留连接所有权，失败后可继续 rollback。

- [ ] **Step 1: 增加失败测试**

```python
import pytest


def test_legacy_transaction_api_fails_explicitly():
    pool = Pool("sqlite")
    pool.connect("sqlite::memory:")
    with pytest.raises(RuntimeError, match="create_transaction"):
        pool.begin_transaction()


def test_transaction_is_atomic_on_single_connection():
    pool = Pool("sqlite")
    pool.connect("sqlite::memory:")
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    tx = pool.create_transaction()
    tx.execute("INSERT INTO t (id) VALUES (1)")
    tx.rollback()
    assert pool.query("SELECT * FROM t").strip() == "[]"
```

- [ ] **Step 2: 运行测试确认失败**

Run: `python -m pytest packages/sz-orm-python/tests/test_pool_transaction.py -q`
Expected: 第一条 FAIL，当前 legacy 入口返回 True；第二条预期 PASS。

- [ ] **Step 3: 收敛 legacy API**

四个 legacy 入口统一返回 `PyRuntimeError("... use Pool.create_transaction()")`；文档和示例仅保留真实事务 API。

- [ ] **Step 4: 修复错误路径连接所有权**

commit/rollback 在命令成功前不要 `take()` 连接；失败时保持事务 active，允许调用 rollback。Drop 使用 runtime block_on 等待归还并记录回滚失败。

- [ ] **Step 5: 增加失败与释放测试**

使用注入 COMMIT 失败的连接测试 commit 后仍可 rollback；未 commit 的 `del tx` 后立即查询，断言插入不可见。

- [ ] **Step 6: 运行验证**

Run: `python -m pytest packages/sz-orm-python/tests/test_pool_transaction.py -q`
Expected: 全部 PASS。

- [ ] **Step 7: 提交**

```bash
git add packages/sz-orm-python/src/pool.rs packages/sz-orm-python/src/transaction.rs packages/sz-orm-python/tests/test_pool_transaction.py
git commit -m "fix(python): fail closed on legacy transaction API and retain connections on errors"
```

### Task 6: JWT access token 严格校验

**Files:**
- Modify: `packages/sz-orm-auth/src/auth.rs:258-275`
- Modify: `packages/sz-orm-auth/src/jwt.rs:157-225`
- Test: `packages/sz-orm-auth/src/auth.rs` 内测试模块

**Interfaces:**
- Consumes: `JwtClaims`、`JwtEncoder`。
- Produces: 新增 `JwtAuthenticator::with_audiences(Vec<String>) -> Self` 和 `JwtClaims::with_audiences(Vec<String>) -> Self`；`verify_token` 仅接受 `token_use=access`、`iss=self.issuer`、`aud` 与配置受众有交集，任一缺失即拒绝。未调用 `with_audiences` 时按无受众配置处理，所有 access token 均拒绝，调用方必须显式配置。

- [ ] **Step 1: 增加失败测试**

```rust
#[test]
fn refresh_token_is_rejected_as_access_token() {
    use sz_orm_auth::jwt::{JwtClaims, JwtEncoder};

    let auth = JwtAuthenticator::new(
        "0123456789abcdef0123456789abcdef",
        "issuer-a",
        3600,
    );
    let refresh = JwtEncoder::new("0123456789abcdef0123456789abcdef")
        .encode(
            &JwtClaims::new("user", 4_000_000_000)
                .with_user_id(1)
                .with_issuer("issuer-a")
                .with_token_use("refresh"),
        )
        .unwrap();
    let err = auth.verify_token(&refresh).unwrap_err();
    assert!(matches!(err, AuthError::TokenInvalid(_)));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-auth refresh_token_is_rejected_as_access_token -- --nocapture`
Expected: FAIL。

- [ ] **Step 3: 实现校验**

在 `verify_token` 中依次检查：`claims.is_token_use("access")`、`claims.iss == self.issuer`、`claims.aud` 与 `self.audiences` 有交集；失败返回 `AuthError::TokenInvalid`。`authenticate` 签发 token 时同步写入 `token_use=access`、issuer 和配置受众，避免修复后正常签发即被拒绝。同步更新所有既有 JWT 测试，显式传入 access 用途和受众；不得以放宽校验消除旧测试失败。

- [ ] **Step 4: 增加跨签发方/受众测试**

构造相同密钥、不同 issuer/audience 的 token，断言全部拒绝。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-auth`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-auth/src/auth.rs packages/sz-orm-auth/src/jwt.rs
git commit -m "fix(auth): enforce access token use issuer and audience"
```

### Task 7: TLS 配置接入建连路径并失败关闭

**Files:**
- Modify: `packages/sz-orm-sqlx/src/unified_pool.rs:65-78`
- Modify: `packages/sz-orm-core/src/pool.rs:706-719`
- Test: `packages/sz-orm-sqlx/tests/tls_config_tests.rs`

**Interfaces:**
- Consumes: `PoolConfig.tls: Option<TlsConfig>`。
- Produces: `UnifiedPool::connect_with_config` 在 TLS 启用时构建对应后端 connect options；不支持的后端返回 `DbError::Unsupported`。

- [ ] **Step 1: 增加失败测试**

```rust
#[tokio::test]
async fn enabled_tls_without_backend_support_fails_closed() {
    use sz_orm_core::pool::TlsConfig;
    use sz_orm_core::{DbError, PoolConfigBuilder};
    use sz_orm_sqlx::UnifiedPool;

    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(TlsConfig { enabled: true, ..Default::default() });
    let result = UnifiedPool::connect_with_config("sqlite::memory:", config).await;
    assert!(matches!(result, Err(DbError::Unsupported(_))));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-sqlx enabled_tls_without_backend_support_fails_closed`
Expected: FAIL，当前忽略 TLS 并成功连接。

- [ ] **Step 3: 实现后端 TLS options**

MySQL/PostgreSQL 使用 SQLx connect options 设置 CA、客户端证书、最低版本；SQLite 不支持网络 TLS，启用时直接返回 `Unsupported`。

- [ ] **Step 4: 增加配置消费测试**

使用测试 CA 启动本地 TLS PostgreSQL，验证 `ca_cert_path` 生效；错误 CA 必须连接失败。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-sqlx tls_config_tests`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-sqlx/src/unified_pool.rs packages/sz-orm-core/src/pool.rs packages/sz-orm-sqlx/tests/tls_config_tests.rs
git commit -m "fix(sqlx): consume TLS config and fail closed when unsupported"
```

### Task 8: RLS、日志脱敏、撤销密钥统一失败关闭

**Files:**
- Modify: `packages/sz-orm-core/src/query.rs:2321-2325`
- Modify: `packages/sz-orm-observability/src/query_logger.rs:172-184`
- Modify: `packages/sz-orm-crypto/src/key_management.rs:743-763`
- Test: 对应 crate 单元测试

**Interfaces:**
- Produces: RLS 增强错误转换为拒绝全部行的谓词 `1 = 0`，不改变 WHERE 构建器的 `(String, Vec<Value>)` 接口；脱敏结果 `"***"` 必须保留；`get_key` 拒绝 `Revoked/Expired` 密钥。

- [ ] **Step 1: 增加三个失败测试**

```rust
#[test]
fn mask_params_keeps_full_mask_marker() {
    use sz_orm_masking::MaskingRule;

    let rules = vec![MaskingRule::Password];
    assert_eq!(mask_params(&["secret".into()], &rules), vec!["***".to_string()]);
}
```

```rust
#[test]
fn revoked_key_cannot_be_retrieved() {
    use sz_orm_crypto::key_management::{KeyAlgorithm, KeyPurpose, RotationPolicy};

    let vault = KeyVault::new(RotationPolicy::Never);
    let id = vault
        .generate_key("api-key", KeyAlgorithm::HmacSha256, KeyPurpose::Signing)
        .unwrap();
    vault.revoke_key(&id).unwrap();
    assert!(vault.get_key(&id).is_none());
}
```

在 `query.rs` 的 `#[cfg(all(test, feature = "tenant-quota-rls-enhanced"))]` 模块中增加以下测试。策略属于租户 2、请求属于租户 1，必须产生 `1 = 0`，而不是静默省略 RLS：

```rust
#[cfg(feature = "tenant-quota-rls-enhanced")]
#[test]
fn rls_policy_conflict_fails_closed() {
    use std::sync::Arc;
    use sz_orm_core::dialect::SqliteDialect;
    use sz_orm_core::tenant_quota_rls::{EnhancedRlsPolicy, RlsPolicyEnhancer};
    use sz_orm_core::tenant_security::Principal;

    struct M;
    impl sz_orm_core::Model for M {
        type PrimaryKey = i64;
        fn table_name() -> &'static str { "users" }
        fn pk(&self) -> Self::PrimaryKey { 0 }
        fn set_pk(&mut self, _: Self::PrimaryKey) {}
    }

    let enhancer = Arc::new(RlsPolicyEnhancer::new());
    enhancer
        .with_policy(EnhancedRlsPolicy::new("users", Principal::new(2, vec![])))
        .unwrap();
    let query = sz_orm_core::QueryBuilder::<M>::new(Box::new(SqliteDialect))
        .table("users")
        .with_tenant_id(1)
        .with_rls_policy_enhancer(enhancer);
    let (sql, _) = query.build_select_with_params();
    assert!(sql.contains("1 = 0"), "SQL must fail closed: {sql}");
}
```

该测试使用同一模块内的私有 WHERE 构建入口，避免为了测试扩大公开 API；若测试放在独立集成测试文件，则对公开的 `build_select_with_params()` 做等价断言。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-observability mask_params_keeps_full_mask_marker && cargo test -p sz-orm-crypto revoked_key_cannot_be_retrieved && cargo test -p sz-orm-core --features tenant-quota-rls-enhanced rls_policy_conflict_fails_closed`
Expected: FAIL。

- [ ] **Step 3: 最小修复**

RLS：将 `Err(_) => None` 改为 `Err(_) => Some(("1 = 0".to_string(), Vec::new()))`，并保留一条 `tracing::error!` 记录原始策略冲突；脱敏：删除 `masked != "***"` 条件；密钥：读取后检查 `metadata.status.is_dead()`，是则返回 `None` 或 `KeyError::KeyRevoked`。

- [ ] **Step 4: 运行验证**

Run: `cargo test -p sz-orm-core -p sz-orm-observability -p sz-orm-crypto`
Expected: 全部 PASS。

- [ ] **Step 5: 提交**

```bash
git add packages/sz-orm-core/src/query.rs packages/sz-orm-observability/src/query_logger.rs packages/sz-orm-crypto/src/key_management.rs
git commit -m "fix(security): fail closed on RLS masking and revoked keys"
```

---

## Phase P1：可靠性、性能与工程门禁

### Task 9: 查询超时覆盖所有生产执行路径

**Files:**
- Modify: `packages/sz-orm-core/src/pool.rs`
- Modify: `packages/sz-orm-core/src/error.rs`
- Test: `packages/sz-orm-core/src/pool.rs` 内 `#[cfg(test)]` 模块

**Interfaces:**
- Consumes: `PoolConfig.query_timeout`。
- Produces: `PooledConnection` 新增构造时从池配置复制的 `query_timeout: Option<Duration>` 字段；对 `Connection` 的 `query/query_with_params/execute/execute_with_params` 提供同名 inherent 方法，覆盖 `Deref/DerefMut` 方法查找，统一受超时约束；新增 `DbError::QueryTimeout(Duration)`。

- [ ] **Step 1: 扩展既有 MockConnection 并增加失败测试**

将测试模块 `MockConnection::query` 对 `"SELECT slow_function()"` 的实现改为 `std::future::pending().await`，其余 SQL 保持返回空结果；`query_with_params` 同样对该 SQL 永不完成。新增：

```rust
#[tokio::test]
async fn default_query_timeout_applies_to_plain_query() {
    let config = PoolConfigBuilder::new()
        .query_timeout(Duration::from_millis(25))
        .build()
        .unwrap();
    let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let started = std::time::Instant::now();
    let err = conn.query("SELECT slow_function()").await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(matches!(err, DbError::QueryTimeout(timeout) if timeout == Duration::from_millis(25)));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core default_query_timeout_applies_to_plain_query -- --nocapture`
Expected: FAIL 或测试挂起；由测试命令外层超时终止并记录。

- [ ] **Step 3: 最小修复**

新增 `DbError::QueryTimeout(Duration)`，在 `PooledConnection` 的四个 inherent 执行入口统一使用 `tokio::time::timeout`；inherent 方法内部通过 `self.conn` 字段调用底层 `Connection`，不能经 `Deref` 自调用；`Pool::query_with_timeout` 复用同一映射，避免嵌套 timeout。

- [ ] **Step 4: 增加四条路径测试**

分别对 `query/query_with_params/execute/execute_with_params` 使用慢 SQL，断言返回 `QueryTimeout` 且 elapsed 有界。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-core query_timeout -- --nocapture`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-core/src/pool.rs packages/sz-orm-core/src/error.rs
git commit -m "fix(pool): enforce query timeout on all execution paths"
```

### Task 10: 对齐双层连接池容量

**Files:**
- Modify: `packages/sz-orm-sqlx/src/unified_pool.rs:65-78`
- Modify: `packages/sz-orm-sqlx/src/any.rs`
- Test: `packages/sz-orm-sqlx/tests/real_db_pool_tests.rs`

**Interfaces:**
- Consumes: `PoolConfig.max_size`。
- Produces: 所有后端内层池容量等于外层 `max_size`；Oracle/MSSQL 不支持时返回明确错误。

- [ ] **Step 1: 增加失败测试**

```rust
#[tokio::test]
async fn unified_pool_respects_outer_max_size() {
    let config = PoolConfigBuilder::new().max_size(32).build().unwrap();
    let pool = UnifiedPool::connect_with_config("sqlite::memory:", config).await.unwrap();
    let acquired = tokio::time::timeout(Duration::from_secs(2), async {
        let mut guards = Vec::new();
        for _ in 0..32 {
            guards.push(pool.acquire().await.unwrap());
        }
        guards
    })
    .await;
    assert!(acquired.is_ok(), "inner pool must allow 32 simultaneous leases");
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-sqlx unified_pool_respects_outer_max_size`
Expected: FAIL，内层固定 10。

- [ ] **Step 3: 最小修复**

MySQL/PostgreSQL/SQLite 分别调用 `connect_with_max(dsn, config.max_size)`；删除默认 `connect` 路径或仅用于显式默认配置。

- [ ] **Step 4: 增加容量饱和测试**

创建 32 个并发 acquire，断言不会在 10 个连接处提前超时。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-sqlx real_db_pool_tests`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-sqlx/src/unified_pool.rs packages/sz-orm-sqlx/src/any.rs packages/sz-orm-sqlx/tests/real_db_pool_tests.rs
git commit -m "fix(sqlx): align inner pool capacity with outer config"
```

### Task 11: 修复 L2 实体缓存

**Files:**
- Modify: `packages/sz-orm-core/src/l1_cache.rs:212-278`
- Test: `packages/sz-orm-core/src/l1_cache.rs` 内 `#[cfg(test)]` 模块

**Interfaces:**
- Produces: `pub struct L1L2Coordinator<T: Clone + Serialize + DeserializeOwned>`；L2 命中时反序列化实体，不调用 `db_loader`。

- [ ] **Step 1: 增加失败测试**

```rust
#[test]
fn l2_hit_does_not_call_db_loader() {
    use serde::{Deserialize, Serialize};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use sz_orm_core::l2_cache::{CacheKey, L2Cache};
    use sz_orm_core::Value;

    #[derive(Serialize, Deserialize)]
    struct User { id: i64 }

    let l2 = Arc::new(L2Cache::new(100));
    l2.put(
        &CacheKey::by_pk("users", 1),
        Value::String(r#"{"id":1}"#.into()),
        None,
    );
    let mut cache = L1L2Coordinator::<User>::new(10).with_l2(l2);
    let calls = AtomicUsize::new(0);
    let value = cache.get_or_load("users", 1, || {
        calls.fetch_add(1, Ordering::SeqCst);
        panic!("DB loader must not run on L2 hit")
    });
    assert_eq!(value.unwrap().id, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core l2_hit_does_not_call_db_loader`
Expected: FAIL，当前调用 `db_loader().unwrap()`。

- [ ] **Step 3: 最小修复**

L2 写入 `serde_json::to_vec(entity)`；命中时 `serde_json::from_slice::<T>`；反序列化失败按 miss 处理并记录指标。

- [ ] **Step 4: 增加损坏缓存测试**

写入非法 JSON，断言回源 DB 且不 panic。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-core l2_hit -- --nocapture`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-core/src/l1_cache.rs
git commit -m "fix(cache): store and hydrate entities from L2"
```

### Task 12: SingleFlight 取消安全与 prepared cache 写入

**Files:**
- Modify: `packages/sz-orm-core/src/l2_cache.rs:958-996`
- Modify: `packages/sz-orm-core/src/pool.rs:522-543`
- Modify: `packages/sz-orm-sqlx/src/any.rs`
- Test: `packages/sz-orm-core/tests/singleflight_cancel_tests.rs`、`packages/sz-orm-core/tests/v65_prepared_cache_benefit.rs`

**Interfaces:**
- Produces: `SingleFlightGuard` Drop 时仅在仍是 leader 时清理 inflight；新增可选 `PreparedQuery` capability，由 SQLx 适配器实现，返回绑定到当前物理连接的闭包；`PooledConnection::query_prepared` 在 miss 且能力存在时保存该闭包，默认 capability 不提供句柄。

- [ ] **Step 1: 增加取消失败测试**

```rust
#[tokio::test]
async fn cancelled_leader_does_not_poison_inflight() {
    use sz_orm_core::l2_cache::L2Cache;
    use sz_orm_core::{DbError, Value};

    let cache = L2Cache::new(100);
    let first = cache.get_or_load_query(
        "users",
        "SELECT id FROM users WHERE id = ?",
        &[Value::I64(1)],
        Duration::from_secs(30),
        || async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(vec![])
        },
    );
    tokio::select! {
        _ = first => {},
        _ = tokio::time::sleep(Duration::from_millis(10)) => {},
    }
    let second = tokio::time::timeout(
        Duration::from_secs(1),
        cache.get_or_load_query(
            "users",
            "SELECT id FROM users WHERE id = ?",
            &[Value::I64(1)],
            Duration::from_secs(30),
            || async { Ok::<_, DbError>(vec![]) },
        ),
    )
    .await;
    assert!(second.unwrap().is_ok());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core cancelled_leader_does_not_poison_inflight`
Expected: FAIL 或 timeout。

- [ ] **Step 3: 实现取消守卫**

使用 RAII guard 记录 leader token；Drop 时锁定 inflight，仅删除匹配 token 的条目，并向 follower 广播取消结果。

- [ ] **Step 4: prepared cache 接线**

SQLx 适配器实现 `PreparedQuery`，在 query 成功后创建 execute closure 并返回给 `PooledConnection::query_prepared`；后者调用 `PreparedStatementCache::store_handle(conn_id, sql, tables, closure)`。缓存键包含连接 ID 和规范化 SQL，连接归还/失效时随 conn_id 淘汰。适配器不能访问池私有 cache，因此必须由 `PooledConnection` 统一存储，不能要求适配器自行查找缓存。

- [ ] **Step 5: 增加命中计数测试**

同一 SQL 执行两次，断言第二次 prepared cache hit 增加 1。

- [ ] **Step 6: 运行验证**

Run: `cargo test -p sz-orm-core --test singleflight_cancel_tests && cargo test -p sz-orm-core --test v65_prepared_cache_benefit`
Expected: 全部 PASS。

- [ ] **Step 7: 提交**

```bash
git add packages/sz-orm-core/src/l2_cache.rs packages/sz-orm-core/src/pool.rs packages/sz-orm-sqlx/src/any.rs
git commit -m "fix(cache): make singleflight cancellation safe and persist prepared handles"
```

### Task 13: 事务 Drop 回滚完成语义

**Files:**
- Modify: `packages/sz-orm-core/src/transaction.rs:714-733`
- Test: `packages/sz-orm-core/tests/transaction_drop_tests.rs`

**Interfaces:**
- Produces: `Transaction::drop` 在异步运行时存在时阻塞等待回滚完成，或使用同步回滚通道；禁止先标记 `RolledBack` 后 fire-and-forget。

- [ ] **Step 1: 增加失败测试**

```rust
#[path = "common/mod.rs"]
mod common;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drop_waits_for_rollback_before_returning() {
    use common::{InMemoryDb, TransactionalConnection};
    use sz_orm_core::transaction::{Transaction, TransactOptions};
    use tokio::sync::Mutex;

    let db = std::sync::Arc::new(Mutex::new(InMemoryDb::new()));
    db.lock().await.create_table("users");
    let mut conn = TransactionalConnection::new(db.clone());
    conn.begin_transaction().await.unwrap();
    let mut tx = Transaction::new(Box::new(conn), TransactOptions::default());
    tx.execute("INSERT INTO users (id, name, age) VALUES (1, 'Alice', 30)")
        .await
        .unwrap();
    drop(tx);
    assert_eq!(db.lock().await.count("users"), 0);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-core --test transaction_drop_tests drop_waits_for_rollback_before_returning`
Expected: 偶发 FAIL 或竞态。

- [ ] **Step 3: 最小修复**

使用 `tokio::task::block_in_place` + `Handle::block_on` 等待回滚，或将事务状态改为 `RollbackPending` 并由池回收路径完成回滚后再标记 `RolledBack`。

- [ ] **Step 4: 增加 runtime 关闭测试**

在 runtime 关闭场景断言连接不会带着未回滚事务归还池。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-core --test transaction_drop_tests`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-core/src/transaction.rs packages/sz-orm-core/tests/transaction_drop_tests.rs
git commit -m "fix(tx): wait for rollback completion on drop"
```

### Task 14: 修复真实数据库 CI 并提高门禁阻断等级

**Files:**
- Modify: `.github/workflows/ci.yml:448-508`
- Modify: `.github/workflows/ci.yml:300-364`
- Test: GitHub Actions `db-integration`、`feature-matrix`、`unused-deps`

**Interfaces:**
- Produces: workflow 导出 `SZ_ORM_MYSQL_URL/SZ_ORM_PG_URL`；service 密码与测试默认密码一致或全部由 secret 注入；feature matrix 和 unused-deps 在 main 阻断。

- [ ] **Step 1: 修改 workflow 环境变量**

```yaml
env:
  SZ_ORM_MYSQL_URL: mysql://root:${{ secrets.MYSQL_ROOT_PASSWORD }}@127.0.0.1:3306/sz_orm_test
  SZ_ORM_PG_URL: postgres://postgres:${{ secrets.POSTGRES_PASSWORD }}@127.0.0.1:5432/sz_orm_test
```

- [ ] **Step 2: 统一 service 密码**

MySQL `MYSQL_ROOT_PASSWORD` 与 Postgres `POSTGRES_PASSWORD` 使用同一组 secret；health check 使用相同 secret。

- [ ] **Step 3: 增加配置自检 job**

在运行测试前打印变量名（不打印值）并断言存在：

```bash
test -n "$SZ_ORM_MYSQL_URL"
test -n "$SZ_ORM_PG_URL"
```

- [ ] **Step 4: 提高阻断等级**

main 分支 feature matrix 和 unused-deps 失败即红；PR 可 warning，但必须记录失败 job。

- [ ] **Step 5: 验证**

Run: 手动触发 GitHub Actions `db-integration`。
Expected: MySQL/Postgres ignored 套件真实执行并 PASS，不是 fallback 或 skip。

- [ ] **Step 6: 提交**

```bash
git add .github/workflows/ci.yml
git commit -m "fix(ci): correct real database env and blocking gates"
```

### Task 15: 修正 MSRV 并增加工具链矩阵

**Files:**
- Modify: `Cargo.toml:8`
- Modify: `.github/workflows/ci.yml`
- Test: GitHub Actions `msrv`

**Interfaces:**
- Produces: workspace `rust-version = "1.94"`；CI 至少验证 1.94 与 stable。

- [ ] **Step 1: 修改 MSRV**

```toml
rust-version = "1.94"
```

- [ ] **Step 2: 增加 MSRV job**

```yaml
strategy:
  matrix:
    toolchain: ["1.94", "stable"]
steps:
  - uses: dtolnay/rust-toolchain@master
    with:
      toolchain: ${{ matrix.toolchain }}
  - run: cargo check --workspace --all-targets --locked
```

- [ ] **Step 3: 本地验证**

Run: `cargo +1.94.0 check -p sz-orm-sqlx --locked --offline`
Expected: 退出码 0。

- [ ] **Step 4: 更新文档**

更新 README、STABILITY、quickstart 中的 Rust 版本要求。

- [ ] **Step 5: 提交**

```bash
git add Cargo.toml .github/workflows/ci.yml README.md README.zh.md STABILITY.md docs/quickstart.md
git commit -m "build: align MSRV with sqlx 0.9 requirement"
```

### Task 16: 建立跨数据库性能预算

**Files:**
- Modify: `packages/sz-orm-bench/src/real_db.rs:1156-1163`
- Modify: `packages/sz-orm-bench/tests/real_db_bench.rs`
- Test: `cargo test -p sz-orm-bench --features real-bench --test real_db_bench`

**Interfaces:**
- Produces: sz-orm 在 SQLite/MySQL/PostgreSQL 上可运行同口径负载；输出 p50/p95/p99、QPS、错误率；CI 使用基线文件比较。

- [ ] **Step 1: 增加失败测试**

```rust
#[tokio::test]
async fn szorm_mysql_benchmark_is_supported() {
    use sz_orm_bench::{run_workload_real, BenchConfig, FrameworkType, WorkloadType};

    let mut config = BenchConfig::default();
    config.db_connection = std::env::var("SZ_ORM_BENCH_MYSQL_URL")
        .expect("set SZ_ORM_BENCH_MYSQL_URL to a disposable MySQL database");
    config.measure_rounds = 1_000;
    let result = run_workload_real(FrameworkType::SzOrm, WorkloadType::SingleRowQuery, &config).await;
    assert!(result.is_ok(), "{}", result.unwrap_err());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p sz-orm-bench --features real-bench szorm_mysql_benchmark_is_supported`
Expected: FAIL，当前返回“暂不支持”。

- [ ] **Step 3: 实现 MySQL/PostgreSQL workload**

复用 SQLx workload 的连接和数据集初始化，通过 sz-orm QueryBuilder 执行相同 SQL；保持绑定参数和分页语义一致。

- [ ] **Step 4: 增加性能预算**

基线示例：point-get p99 不超过基线 110%；错误率必须为 0；样本数不少于 1000。

- [ ] **Step 5: 运行验证**

Run: `cargo test -p sz-orm-bench --features real-bench --test real_db_bench -- --nocapture`
Expected: 三后端全部 PASS，报告包含实测数据。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-bench/src/real_db.rs packages/sz-orm-bench/tests/real_db_bench.rs
git commit -m "test(bench): add cross-database sz-orm performance budgets"
```

---

## Phase P2：产品化、发布与治理

### Task 17: 发布矩阵覆盖全部公开包并按依赖拓扑编排

**Files:**
- Modify: `.github/workflows/publish.yml:20-57`
- Create: `scripts/check-publish-matrix.py`
- Test: `scripts/check-publish-matrix.py` 自测；GitHub Actions `publish` dry-run

**Interfaces:**
- Produces: 发布包清单从 workspace 元数据生成；按内部依赖拓扑分批；每批 `cargo package --no-verify` 后先 dry-run publish。

- [ ] **Step 1: 增加清单校验脚本**

```bash
python scripts/check-publish-matrix.py
```

脚本断言：每个 `publish = true` 的 crate 都在发布矩阵中，且依赖顺序合法。

- [ ] **Step 2: 运行校验确认失败**

Run: `python scripts/check-publish-matrix.py`
Expected: FAIL，当前缺少 oracle/mssql 等包且无拓扑。

- [ ] **Step 3: 生成拓扑矩阵**

使用 `cargo metadata --no-deps` 生成包列表和内部依赖边，按拓扑层级输出 matrix；禁止手写 37 包清单。

- [ ] **Step 4: 增加 dry-run**

每批发布前执行 `cargo publish -p <crate> --dry-run`，失败即阻断后续批次。

- [ ] **Step 5: 验证**

Run: GitHub Actions `publish`，选择 dry-run。
Expected: 所有公开包按拓扑通过。

- [ ] **Step 6: 提交**

```bash
git add .github/workflows/publish.yml scripts/check-publish-matrix.py
git commit -m "fix(release): generate publish matrix from dependency topology"
```

### Task 18: 收敛版本线、文档和注册表安装承诺

**Files:**
- Modify: `STABILITY.md:5`
- Modify: `packages/sz-orm-core/README.md:21`
- Modify: `README.md:467,640,683-687`
- Modify: `packages/sz-orm-python/README.md`
- Modify: `packages/sz-orm-js/README.md`
- Create: `tests/test_doc_version_drift.py`
- Test: `scripts/check-doc-version-consistency.py`、`scripts/check-publish-consistency.py`

**Interfaces:**
- Produces: README/STABILITY/包文档与 workspace 11.0.0、默认 feature、注册表实际状态一致；未发布包删除安装命令或标注 path-only。

- [ ] **Step 1: 增加文档漂移测试**

```python
from pathlib import Path

def test_stability_scope_matches_workspace_version():
    assert "适用范围：v11.0.0" in Path("STABILITY.md").read_text(encoding="utf-8")

def test_core_readme_install_version_is_not_v1():
    assert 'sz-orm-core = "1.0"' not in Path("packages/sz-orm-core/README.md").read_text(encoding="utf-8")
```

- [ ] **Step 2: 运行测试确认失败**

Run: `python -m pytest tests/test_doc_version_drift.py -q`
Expected: FAIL。

- [ ] **Step 3: 更新文档**

STABILITY 改为 v11.0.0；core README 改为 `sz-orm-core = "11.0"`；README 删除“Redis L2 enabled by default”，改为“需显式启用 `redis` feature 并接入 L2Cache”；PyPI/npm 未发布前删除安装承诺。

- [ ] **Step 4: 增强版本检查器**

将 `_ver_key` 从 major.minor 改为完整 semver tuple，并扫描 STABILITY 和包级 README。

- [ ] **Step 5: 运行验证**

Run: `python scripts/check-doc-version-consistency.py && python scripts/check-publish-consistency.py --check-crates-io`
Expected: 全部 PASS。

- [ ] **Step 6: 提交**

```bash
git add STABILITY.md README.md packages/sz-orm-core/README.md packages/sz-orm-python/README.md packages/sz-orm-js/README.md scripts/check-publish-consistency.py tests/test_doc_version_drift.py
git commit -m "docs: align stability defaults and install claims with v11"
```

### Task 19: 清理幻影测试并建立有效覆盖基线

**Files:**
- Modify: `packages/sz-orm-back/src/lib.rs:489-500`
- Modify: `packages/sz-orm-core/tests/timeseries_adapter_e2e.rs:9-16`
- Modify: `scripts/check-phantom-tests.py`
- Test: `tests/test_check_phantom_tests.py`

**Interfaces:**
- Produces: 每个测试必须断言行为副作用；存量豁免数量逐版本下降；新增零断言测试默认硬失败。

- [ ] **Step 1: 修复备份构造器测试**

```rust
#[tokio::test]
async fn test_backup_manager_new_initializes_empty_state() {
    let temp_dir = test_data_base().join(format!(
        "sz-orm-back-init-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let manager = BackupManager::new(BackupConfig::default());
    manager.register_table("users", vec![serde_json::json!({"id": 1})]);
    let result = manager.backup("init_pool", &temp_dir).await.unwrap();
    assert_eq!(result.total_rows, 1);
    assert!(std::path::Path::new(&result.output_path).is_file());
    let _ = std::fs::remove_file(&result.output_path);
    let _ = std::fs::remove_dir(temp_dir);
}
```

- [ ] **Step 2: 修复 timeseries 测试**

```rust
#[test]
fn test_timeseries_insert_and_query() {
    let name = format!("cpu-{}", Utc::now().timestamp_nanos_opt().unwrap());
    let metric = Metric::new(&name, Utc::now(), 42.0);
    timeseries_insert_metric(&metric).unwrap();
    let start = Utc::now() - chrono::Duration::hours(1);
    let end = Utc::now() + chrono::Duration::hours(1);
    let rows = timeseries_query_range(&name, start, end).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value, 42.0);
}
```

- [ ] **Step 3: 运行测试确认原测试弱断言**

Run: `cargo test -p sz-orm-back test_backup_manager_new_initializes_empty_state && cargo test -p sz-orm-core --test timeseries_adapter_e2e`
Expected: 修复前失败，修复后 PASS。

- [ ] **Step 4: 收紧门禁**

新文件零断言测试直接硬失败；存量豁免必须包含责任人和移除版本。

- [ ] **Step 5: 运行验证**

Run: `python scripts/check-phantom-tests.py`
Expected: 硬规则 0，豁免数量低于 182。

- [ ] **Step 6: 提交**

```bash
git add packages/sz-orm-back/src/lib.rs packages/sz-orm-core/tests/timeseries_adapter_e2e.rs scripts/check-phantom-tests.py tests/test_check_phantom_tests.py
git commit -m "test: replace phantom assertions with behavior checks"
```

### Task 20: 建立企业级发布准入清单

**Files:**
- Create: `docs/assessment/2026-12-31-production-readiness-retest.md`
- Create: `docs/assessment/2026-12-31-production-readiness-redteam-review.md`
- Modify: `CHANGELOG.md`
- Modify: `AGENTS.md`

**Interfaces:**
- Produces: 复评报告、独立红队回执、CHANGELOG 和 AGENTS 登记；P0/P1 清零后才可标记企业级候选。

- [ ] **Step 1: 执行全量验证**

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace --tests -- --ignored
cargo audit
cargo deny check
```

- [ ] **Step 2: 运行项目门禁**

```bash
python scripts/check-sql-injection-auto.py --strict
python scripts/check-secrets.py
python scripts/check-unsafe-audit.py
python scripts/check-phantom-tests.py
python scripts/check-publish-consistency.py --check-crates-io
python scripts/check-ci-deny-sync.py
python scripts/check-doc-version-consistency.py
```

- [ ] **Step 3: 写入复评报告**

逐项引用本计划 Task 1-19 的 commit hash、测试输出和退出码；不得使用“已修复”替代证据。

- [ ] **Step 4: 独立红队复核**

由非实施 Agent 复现 P0/P1 场景，输出 P0/P1/P2/P3 数量和阻断结论。

- [ ] **Step 5: 登记**

更新 CHANGELOG `[Unreleased]`、AGENTS.md 评估状态和本报告链接。

- [ ] **Step 6: 提交**

```bash
git add docs/assessment/2026-12-31-production-readiness-retest.md docs/assessment/2026-12-31-production-readiness-redteam-review.md CHANGELOG.md AGENTS.md
git commit -m "docs: record production readiness retest and redteam gate"
```

---

## 执行顺序与依赖

1. Task 1-8 可并行分组，但 Task 4/5 同文件，必须串行。
2. Task 9-13 依赖 Task 1-8 的核心行为稳定后执行。
3. Task 14-16 依赖 Task 9-13 的本地验证通过。
4. Task 17-19 可与 P1 后期并行，但 Task 18 依赖最终版本决策。
5. Task 20 必须在 Task 1-19 全部完成后执行。

---

## 验收与退出标准

### P0 退出标准

- Task 1-8 全部合入；
- 每个缺陷都有失败测试和通过测试；
- Python CRUD/事务、JWT、TLS、RLS、SQLite、CTE、SchemaSync 场景全部有行为级证据；
- `cargo audit` 无未处置的 critical/high 生产可达漏洞；
- 独立红队 P0 = 0。

### P1 退出标准

- Task 9-16 全部合入；
- MySQL/PostgreSQL/SQLite 真实数据库 CI 按配置运行；
- MSRV 1.94 与 stable 矩阵通过；
- 查询超时、池容量、L2、SingleFlight、prepared cache、事务 Drop 有测试证据；
- 三后端性能预算通过；
- 独立红队 P1 = 0。

### P2 退出标准

- Task 17-19 全部合入；
- 发布矩阵覆盖全部公开包；
- 文档、默认 feature、注册表状态一致；
- 幻影测试豁免数量显著下降；
- Task 20 复评与红队登记完成。

---

## 风险与回滚

- **MSRV 提升**：可能影响仍使用 Rust 1.81-1.93 的用户；必须在 CHANGELOG 和迁移指南中明确标注。
- **SQLite 解码错误传播**：可能让此前“静默 NULL”的应用暴露错误；属于正确性修复，但需要发布说明。
- **SchemaSync 失败关闭**：不支持的后端会从“成功返回空”变为报错；可能影响依赖旧行为的用户，必须标记 breaking change。
- **Python API 变化**：事务返回值从 bool 改为对象属于破坏性变更；需要提供迁移示例和版本说明。
- **TLS 失败关闭**：启用不支持的 TLS 配置会连接失败；比静默忽略更安全，但需要文档明确支持矩阵。
- **发布拓扑调整**：首次运行可能暴露历史未发布依赖；先 dry-run，禁止直接全量发布。
