# sz-orm 11.0.0 发布说明（已发布·签字栏待所有者勾）

> 状态：**已发布（11.0.0，2026-12-15，crates.io 69 库包+cli 全量）**。本稿覆盖 11.0.0 两批破坏性变更（B7 批次 + 生产就绪整改批次），供产品/下游签字确认后发布。
> 证据来源：`CHANGELOG.md` 的 `[11.0.0]` 与 `[Unreleased]`、`docs/assessment/2026-12-01-production-readiness-retest.md`（§6.1、§6.8、§6.9）、`docs/migration-v10-to-v11.md`。
> 分支：`fix/production-readiness-remediation`（基线 `99b4ea30`）。

## 一、发布前必须完成的签字项

以下 3 条依赖公告**无上游可用修复版本**，工程侧已给出可达性证据并登记在 `deny.toml [advisories].ignore`（与 CI `--ignore` 一致，G26 校验 16 == 16）。发布需要产品明确接受风险：

| RUSTSEC | 包 | 引入路径 | 本轮可达性结论 | 签字 |
|---|---|---|---|---|
| 2026-0594 | cookie 0.16.2 | actix-web 4.20（最新）仍锁 `^0.16`；0.18 为不兼容大版本 | **本构建不可达**：仅启用 `percent-encode`，`private`/`signed`/`key-expansion` 未启用（`cargo tree -e features` 实测），PrivateJar nonce 代码不参与编译 | ☐ 接受 |
| 2026-0620 | curve25519-dalek 4.1.3 | async-nats 0.53 → nkeys `^0.4` | 仅 `nats` feature 的凭据签名路径，且需 AVX-512 后端；`nats` 非默认 feature | ☐ 接受 |
| 2026-0382 | rustls-webpki 0.102.8 | rumqttc 0.25 → rustls-webpki `^0.102.8` | 仅 `real-broker`（MQTT）feature；上游修复线 0.103 为大版本 | ☐ 接受 |

> 说明：`deny.toml` 与 CI 共登记 **16 个 RUSTSEC ID**（含历史登记项与同一 `rustls-webpki 0.102.8` 的多条公告）；上表是**本轮新增登记的三条依赖路径**。CI 与配置集合一致性由 G26 机器校验，不靠人工比对。

## 二、破坏性变更清单（按影响面排序）

### 2.1 默认 feature 缩减（影响最大）

`sz-orm-core` 的 `default` 由 38 项缩为 4 项：`l1-cache`、`plan-cache`、`prepared-stmt-cache`、`async-row-stream`。旧 10.13.x 的全量能力迁移到聚合 feature `full`。

- **迁移动作**：`sz-orm-core = { version = "11", features = ["full"] }`，或按实际能力逐项启用。
- 附带修复：`dist-cache` / `dist-cache-cluster` 此前隐式依赖 `redis`，现补齐 `dep:redis` 声明——10.x 靠 default 恒带 redis 掩盖了该耦合。

### 2.2 deprecated API 移除

| 被移除项 | 替代 |
|---|---|
| `Query` 门面（query-builder，v3.5.0 起弃用） | `SelectQuery::new()` / `InsertQuery::new()` / `UpdateQuery::new()` / `DeleteQuery::new()` |
| `Nl2SqlEvaluator::evaluate()`（模拟执行） | `evaluate_with_executor` + `SimulatedExecutor` |
| `InMemoryAlertHook::url()` | `identifier()` |
| `MemoryFusionCache` 公共 re-export | 仅 `db-fusion`（无 v2）场景；生产用 `TtlFusionCache` |

### 2.3 语义收紧（整改批次）

| 变更 | 影响 | 迁移动作 |
|---|---|---|
| SQLite 解码错误不再静默降为 `NULL` | 之前"看似有值/为空"的数据现在会返回 `DbError` | 修正列类型或显式处理错误；不要依赖 NULL 兜底 |
| `SchemaSync` 对不支持的后端由"成功返回空表清单"改为 `DbError::Unsupported` | 启动期同步失败会显性报错 | 对不支持的后端关闭 schema 同步，或补齐支持 |
| Python 四个遗留事务入口（`begin/commit/rollback/execute_transaction`）改为抛错 | 旧调用直接失败 | 改用 `create_transaction()` |
| Python `update/delete/find` 的 `where` 由字符串改为 JSON 对象 | 字符串条件不再接受 | 按新签名传对象 |
| `CacheCoordinator`/`L1L2Coordinator` 泛型约束收紧为 `T: Clone + Serialize + DeserializeOwned` | L2 需存完整实体 | 为缓存实体补 serde 派生 |
| 启用 TLS 但后端不支持（SQLite/Oracle/MSSQL）时连接失败 | 不再静默降级明文 | 关闭 TLS 或换支持 TLS 的后端 |
| MSRV：1.81 → **1.94**（sqlx 0.9 要求） | 旧工具链构建失败 | 升级 rust-toolchain |

### 2.4 依赖大版本升级

`sqlx` 0.9.0 → 0.9.1、`rusqlite` 0.32 → 0.43（`sz-orm-studio` 公共字段 `Arc<Mutex<rusqlite::Connection>>` 类型随之变化）、`sea-orm` 1.1 → 2.0（`bench-seaorm` / `real-bench` 可选依赖）、`async-nats` 0.38 → 0.53、`actix-web` 4.20 / `actix-http` 3.22。

## 三、升级顺序（有硬约束，必须按序）

```
① sz-rust（上游 facade）  →  ② sz-orm 11.0.0  →  ③ 下游业务（如 sz-pay）
```

依据（影子副本实测，未修改下游任何文件）：

- 下游若保留旧 `_upstream/sz-rust` 快照（2026-11-21）而只升级 sz-orm：**编译失败** `E0432: unresolved import sz_orm_query_builder::Query`——旧快照仍在 re-export 已被 11.0.0 移除的门面。
- 换用当前上游 sz-rust（`f7d459e5 refactor!: facade 同步 sz-orm 11.0.0——移除 Query 门面 re-export`）后：`cargo check` **EXIT=0**。

**先升 sz-rust、再升 sz-orm、最后升业务**，顺序颠倒会把上游的破坏性变更误判为 sz-orm 缺陷。

## 四、验证证据（发布前复核口径）

| 项 | 结果 |
|---|---|
| 核心库单测 | `cargo test -p sz-orm-core --lib`：**2910 passed / 0 failed** |
| 静态检查 | `cargo clippy -p sz-orm-core --all-targets -- -D warnings`：**0**；`cargo fmt`：0 |
| 真库集成（本机实跑） | MySQL 25 / PG 22 / 内省 2 / 事务 Drop 1 / Oracle 10 / Redis 4 / NATS 1 / MQTT 1，**全 passed，0 failed** |
| 审计证据 | `audit-verify.sh`：**10/10**，0 失败 0 警告 |
| 依赖公告 | `cargo deny check` EXIT=0；G26 CI==deny 16==16 |
| 下游 | 影子副本 `cargo check`（lib + bins）EXIT=0（当前上游 sz-rust，分支最终状态） |

> 下游 `--all-targets` 目前有 2 个错误，但均在 sz-pay 自己的 `src/config.rs` 测试构造（`DatabaseConfig` 缺 `read_url`/`write_url`，源于其 2026-12-02 未提交的读写分离改造），不属 11.0.0 兼容性问题；升级后需下游自行补齐。

## 五、已知限制（不阻断本稿，但需在发布时说明）

1. **全 workspace 覆盖率报告**（G22）：Windows 命令行上限导致 `llvm-cov report` 无法列出 500+ 二进制（`os error 206`）；测试本身 0 FAILED。需 Linux CI 出数。
2. **变异全量**（G20）：diff 口径 97 变异体，实测 24 分钟完成 15 个（外推约 2.6 小时），本轮未跑完；`transaction.rs` 定向 2/2 caught。归 CI 长时任务。
3. **术语一致性**：14 组"中英/连字符"混用为告警不阻断——其中 `zero_copy`、`multi_tenant` 等是**真实 API/feature 标识符**，不能靠文本替换消红。
4. **未供给引擎**：MSSQL / Kafka / RabbitMQ / Pulsar 等沿用历史真连记录，不在本轮实跑口径内。

## 六、签字

| 角色 | 结论 | 日期 |
|---|---|---|
| 产品/负责人（三条公告风险接受） | ☐ 同意发布　☐ 暂缓 | |
| 下游负责人（升级顺序确认：先 sz-rust） | ☐ 确认 | |
| 发布执行人（CI 全量 + G22/G20 出数后放行） | ☐ 确认 | |
