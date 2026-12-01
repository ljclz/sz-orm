# sz-orm 知识图谱（Knowledge Map）

> **用途**：任何 AI 或新成员读完本文档，即可对 sz-orm 建立最深入、真实、全盘的认知，并知道"下一步读什么、跑什么、改什么、验什么"。
> **机器可读版**：[docs/knowledge-map.json](knowledge-map.json)（节点/边数组，由 `scripts/generate-knowledge-map-json.py` 从 Cargo.toml/db_type.rs/AGENTS.md/adr 目录自动生成，版本变更后重新生成即可）。
> **维护规则**：本图随版本演进更新（当前同步至 workspace **11.0.0**（11.0.0 待发布，crates.io 现存最新为 10.13.5））；数字一律以门禁实测为准，禁止手写。生成于 2026-11-25，依据：全量文档盘点（1501 份 md 引用图）、13 站深度差分、37 道门禁实测、多轮角色化评测。

---

## 1. 一分钟速览

**sz-orm（鲜视达 ORM）** 是纯 Rust 异步 ORM 工作空间：73 个成员（70 lib + cli + examples + quickstart-sqlite），ThinkORM 风格链式 API，29 种数据库方言（22 默认 + 7 feature 门控），自研无锁连接池，37 道门禁 + 六环评测闭环的质量体系。当前版本 **10.13.5**（crates.io 69 库包 + cli 全量同步）。定位：**早期生产可用（内部项目）**——sz-pay 支付中台为生产试点。

一句话架构：**应用代码 → QueryBuilder（只生成 SQL）→ Dialect（方言渲染）→ Pool（自研无锁池）→ Connection（sqlx/原生驱动适配）→ 数据库**；横切面是 Hooks/审计/缓存/指标，全部可选、按需启用。

三个最该先看的文件：[AGENTS.md](../AGENTS.md)（协作规则 + 37 道门禁）、[docs/quickstart.md](quickstart.md)（跑通第一条查询）、[docs/sz-orm-engineering-practices.md](sz-orm-engineering-practices.md)（工程规范）。

---

## 2. 项目身份卡（实测口径）

| 维度 | 事实 | 证据/口径 |
|---|---|---|
| 版本 | workspace **11.0.0**（已切换，待发布）；crates.io 现存最新 10.13.5 | Cargo.toml `workspace.package.version`；AGENTS.md「已发布」行（2026-11-22 crates.io API 逐包核实） |
| 规模 | 72 workspace 成员（70 lib + cli + examples）；~64 万行 | AGENTS.md；G18 度量门禁 |
| 测试 | **21630+**（2026-11-25 G18 实测，README 同步） | `scripts/check-metrics-real.py` |
| 方言 | **29 种** = 22 默认 + 7 feature 门控（含自研 SzRSQL） | README 顶部；`DbType` 枚举 |
| 行覆盖率 | 86.45%（2026-11 复测，G22 门禁线 60%） | collect-coverage 报告 |
| 变异测试 | 三口径策略（见 §8），sqlx 全量杀率 43.9% 基线 | cargo-mutants 实测 |
| 深度差分 | **13 站引擎** + SzRSQL 自身，能力块→对应物逐站验证 | docs/assessment/2026-11-* 系列 |
| 门禁 | **37 道**（核心 25 + 增强 26~37） | AGENTS.md 门禁清单（G33 以行数为权威） |
| 异步运行时 | 仅 Tokio（ADR-0011） | docs/adr/0011 |
| Rust | 1.94+（2021 edition，与 sqlx 0.9 要求对齐） | Cargo.toml `rust-version` |
| 生产试点 | sz-pay（6 个 sz-orm 包） | AGENTS.md |
| 诚实声明 | 单作者；部分方言仅 SQL 生成无真驱动；RocketMQ 为 stub；对象存储 6/7 为内存 mock；组件默认"需手动接入" | README 诚实声明；AGENTS.md 约束 11 |

---

## 3. 架构全景图

```
┌────────────────────────── 应用 / 框架层 ──────────────────────────┐
│  你的业务代码（Model + QueryBuilder 链式 API）                      │
│  CLI (sz-orm)   examples/   绑定: C ABI → java/go/cpp/python/js    │
│  Web 框架适配: sz-orm-axum / actix / swagger / graphql / grpc      │
└──────────────────────────────┬───────────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────────┐
│                    sz-orm-core（ORM 引擎，扁平模块）                │
│  QueryBuilder（只生成 SQL，不执行 —— ADR-0009）                     │
│   ├ where_eq/where_in/CTE/FTS/upsert/锁/分页/聚合（参数化强制）      │
│   ├ Dialect trait + 29 方言（quote/占位符/分页/UPSERT/JSON/FTS）    │
│   ├ Pool：AtomicU32 + crossbeam ArrayQueue + Notify（无锁）         │
│   ├ Transaction：SAVEPOINT 嵌套（默认深度 8，可配）+ 隔离级别        │
│   ├ Migration：文件迁移 + SchemaBuilder + Migrator(up/down/…)       │
│   ├ Hooks（16 生命周期事件）/ SoftDelete / 多租户 / 审计             │
│   └ 21 高级模块（repository/result_map/lambda/entity_graph/…）      │
├──────────────────────────────────────────────────────────────────┤
│  sz-orm-macros：sql_string!（编译期 SQL 校验）/ query!（可连真库     │
│  db-verify）/ #[derive(Schema, FromQueryResult, Relation, …)]       │
│  sz-orm-query-builder / sz-orm-sql-validator（注入检测）            │
├──────────────────────────────────────────────────────────────────┤
│              sz-orm-sqlx（真实数据库适配器，sqlx 0.9）               │
│   MySQL │ PostgreSQL │ SQLite │ Oracle* │ MSSQL* │ SapHANA*         │
│   （* 经 feature/独立包；MetricsConn 包装连接 → 自动埋点钩子）        │
├──────────────────────────────────────────────────────────────────┤
│  数据库：29 方言 —— 真连验证 13 站深度差分（§7）；SzRSQL 为自研      │
│  PG 兼容库（szrsql://，一等公民支持）                                │
└──────────────────────────────────────────────────────────────────┘
┌────────────────────────── 横切能力层（可选，按需启用）──────────────┐
│ observability（MetricsRegistry/告警指标/QueryPathMetrics）           │
│ ai（NL2SQL/索引建议/改写）  audit（哈希链审计日志）  crypto/auth      │
│ config/search/vector/timeseries/postgis/queue/storage/mqtt/ws       │
│ batch/dtx(2PC,TCC,Saga)/rw/sharding/limit/health/logger/masking     │
│ explain/flamegraph/adaptive/fusion/n1-lint/advisor/diagnosis        │
│ parallel/stream/anomaly/studio/lsp/agent/governance/designer/bench  │
└──────────────────────────────────────────────────────────────────┘
```

依赖方向铁律：**core 不依赖任何上层**（含 observability）；上层依赖 core。可观测性经 `metrics_hook`（core 内回调接口）+ `install_query_metrics()` 反向接线——详见 `packages/sz-orm-sqlx/src/metrics_conn.rs` 与 `sz-orm-observability` 文档。

---

## 4. 一次查询的生命周期（数据流）

```
QueryBuilder::new(dialect)            ① 构造：链式条件（全部参数化）
  .table("users").where_eq(…)
  .build_select_with_params()         ② 生成 (SQL, Vec<Value>)，方言负责
                                         标识符 quote 与 ?→$n 占位符转换
          │
          ▼
sql_string! / query! / validate()     ③ 校验：编译期或运行时（注入检测）
          │
          ▼
Pool::acquire()                       ④ 取连接：无锁队列 + 断路器 + 预热
          │  （MetricsConn 包装 → record_query 延迟/操作/错误 → 告警指标）
          ▼
conn.query_with_params(&sql, &params) ⑤ 执行：sqlx/原生驱动；事务经
          │                             begin_transaction/SAVEPOINT
          ▼
结果映射                              ⑥ FromQueryResult / Queryable /
   │                                     result_map → 模型或值矩阵
   ▼
Hooks / 审计 / 慢查询守卫              ⑦ 横切面（需按文档接入）
```

---

## 5. 包地图（72 成员分组）

| 分组 | 包 |
|---|---|
| 引擎与宏 | `sz-orm-core`、`sz-orm-macros`、`sz-orm-query-builder`、`sz-orm-sql-validator` |
| 真实 DB 适配 | `sz-orm-sqlx`（MySQL/PG/SQLite/Oracle/MSSQL/SapHANA）、`sz-orm-oracle`、`sz-orm-mssql` |
| Web/接口 | `sz-orm-axum`、`sz-orm-actix`、`sz-orm-swagger`、`sz-orm-graphql`、`sz-orm-grpc`、`sz-orm-wasm` |
| 可观测性 | `sz-orm-observability`、`sz-orm-tracing`、`sz-orm-explain`、`sz-orm-flamegraph` |
| AI 族 | `sz-orm-ai`、`sz-orm-ai-designer`、`sz-orm-ai-migration`、`sz-orm-nl-query`、`sz-orm-agent` |
| 数据能力 | `sz-orm-search`、`sz-orm-vector`、`sz-orm-timeseries`、`sz-orm-postgis`、`sz-orm-es` |
| 消息/存储 | `sz-orm-queue`、`sz-orm-storage`、`sz-orm-mqtt`、`sz-orm-websocket` |
| 安全/合规 | `sz-orm-crypto`、`sz-orm-auth`、`sz-orm-masking`、`sz-orm-governance` |
| 运维/治理 | `sz-orm-config`、`sz-orm-health`、`sz-orm-logger`、`sz-orm-audit`、`sz-orm-limit`、`sz-orm-batch`、`sz-orm-mig`、`sz-orm-back`、`sz-orm-dtx`、`sz-orm-rw`、`sz-orm-sharding` |
| 性能/分析 | `sz-orm-bench`、`sz-orm-adaptive`、`sz-orm-fusion`、`sz-orm-advisor`、`sz-orm-diagnosis`、`sz-orm-parallel`、`sz-orm-stream`、`sz-orm-anomaly`、`sz-orm-model-ops`、`sz-orm-multimodal`、`sz-orm-mcp` |
| 工具/生态 | `sz-orm-designer`、`sz-orm-studio`、`sz-orm-lsp`、`sz-orm-cabi`（+java/go/cpp/python/js 绑定）、`sz-orm-lc` |
| 入口 | `cli`（sz-orm 命令行）、`examples`（38 个可运行示例） |

完整逐包说明：[docs/sz-orm架构设计.md](sz-orm架构设计.md)；示例清单：根 README Examples 表（G24 门禁保证与 `examples/src/bin/` 双向一致）。

---

## 6. 关键设计决策（ADR 速查）

| ADR | 决策 | 一句话理由 |
|---|---|---|
| [0001](adr/0001-连接池用-AtomicU32-而非-Mutex.md) | 连接池计数用 AtomicU32 而非 Mutex | 无锁消除瓶颈，实测吞吐 ~3x |
| [0002](adr/0002-SQL标识符校验用白名单而非-quote.md) | SQL 标识符白名单校验 | 防注入不能只靠 quote |
| [0003](adr/0003-事务嵌套用-SAVEPOINT-加深度限制.md) | 嵌套事务 = SAVEPOINT + 深度限制（默认 8） | 防递归耗尽资源 + 保存点名注入 |
| [0004](adr/0004-批量插入分片防止超限.md) | 批量插入分片 | 防止参数/包大小超数据库上限 |
| [0005](adr/0005-Connection-trait-手动解糖-async.md) | Connection trait 手动解糖 async | 稳定 trait 对象边界 |
| [0006](adr/0006-关联关系加载三策略-eager-join-subquery.md) | 关联加载三策略（eager/join/subquery） | N+1 与性能权衡 |
| [0007](adr/0007-ResultMap分组聚合用主键字符串拼接.md) | ResultMap 分组聚合主键串拼 | 正确性优先 |
| [0008](adr/0008-连接池acquire持锁不await-close.md) | acquire 持锁期间不 await close | 避免死锁 |
| [0009](adr/0009-QueryBuilder只生成SQL不执行.md) | QueryBuilder 只生成 SQL 不执行 | core 零 DB 依赖、可独立测试、驱动可替换 |
| [0010](adr/0010-workspace-包数量冻结在72.md) | workspace 包数量冻结在 72 | 防止包蔓延 |
| [0011](adr/0011-异步运行时仅支持tokio.md) | 异步运行时仅支持 Tokio | 专注、减少组合爆炸 |

---

## 7. 质量门禁体系（37 道 + 六环闭环）

**核心 25 道**：G1 fmt · G2 check · G3 clippy · G4 test · G5 doc(-D warnings) · G6 audit/deny · G7 真实服务集成 · G8 占位/unsafe · G9 SQL 注入+secrets · G10 feature 全组合 · G11 上游未修改 · G12 文档一致性 · G13 审计证据验证 · G14 文档同步 · G15 幻影交付 · G16 语义反模式 · G17 架构一致性 · G18 度量真实性 · G19 发布一致性 · G20 变异测试 · G21 攻击测试 · G22 覆盖率 · G23 未用依赖 · G24 示例清单 · G25 文档代码可编译性

**增强 26~37**：G26 CI/deny 一致性 · G27 门禁脚本自检 · G28 安全文档版本 · G29 幻影测试引用 · G30 幻影测试 · G31 CI 阻断语义 · G32 文件名编码 · G33 版本声明一致性 · G34 生成器产物编译 · **G35 文档链接健康** · **G36 CHANGELOG 版本线** · **G37 dialect 裸标识符检测**

**六环评测闭环**（2026-11-04 起所有评测批次必须走全）：①提示词 → ②报告（audit-verify 自证）→ ③实施批（commit+测试+门禁）→ ④复评（独立机械验证）→ ⑤红队独立复核（非报告作者）→ ⑥登记（CHANGELOG + AGENTS + commit）。

门禁命令逐条见 [AGENTS.md 门禁清单](../AGENTS.md)；本地入口 `scripts/gate.ps1`。

---

## 8. 测试与验证矩阵（13 站深度差分）

方法论：把功能拆成"能力块"（建表/索引/FK/UPSERT/CTE/FTS/事务隔离/锁/JSON/分页/类型边界…），在每个引擎上找"对应物"做行为级真连验证，配独立红队复核。

| 站 | 引擎 | 套件 | 关键引擎事实 |
|---|---|---|---|
| 1 | MySQL 8.0.29（宝塔@8802） | 17/17 | IS NULL 四渲染路径、索引/FK/约束名 quote、64 字节标识符上限 |
| 2 | PostgreSQL 18 | 26/26 | 大小写保留语义、NUMERIC 38 位、CTE/DISTINCT ON/SKIP LOCKED |
| 3 | SQLite 3.54.1（bundled） | 16/16 | STRICT 表、RETURNING 回填、bundled 默认 foreign_keys=ON |
| 4 | SQL Server 2022 | 18/18 | OFFSET 须 ORDER BY、HOLDLOCK、@P 占位符 |
| 5 | MariaDB 11.8 | 13/13 | SEQUENCE/RETURNING 引擎扩展、CHECK 真执行 |
| 6 | TiDB v8.5 | 13/13 | 悲观锁语句级、SI 快照首读建立 |
| 7 | ClickHouse 26.10 | 13/13 | UInt64→BIGINT UNSIGNED、LEFT JOIN 默认值填充、mutations 异步 |
| 8 | DB2 12.1.5 | 21/21 | CLP autocommit 摧毁 savepoint、主键须显式 NOT NULL、四级隔离 |
| 9 | openGauss 6.0 | 13/13 | lock_timeout GUC、密码 @ 须 %40 编码 |
| 10 | Oracle 26ai Free | 28/28 | 空串即 NULL、RETURNING INTO、DDL 隐式提交、128 字节标识符 |
| 11 | 达梦 DM8 | 12/12 | Oracle 风格 DDL、disql CLI 纪律 |
| 12 | 金仓 KingbaseES V8R3 | 13/13 | PG 协议直连、UPSER T EXCLUDED 差异化 |
| 13 | GBase 8s | 11/11 | Informix 社区版 [bracket] 边界（企业 TDS 实例才支持委托） |
| + | SzRSQL（自研） | 20/20 | pgwire v3.0；上游缺陷反馈-修复-复测闭环范例 |

结论：**sz-orm 生成面方言缺口 0 处**（G37 机器门禁持续守护）。环境/供给坑位（容器镜像、探活、编码）逐站登记于各 `docs/assessment/2026-11-*-…matrix*.md`。

---

## 9. 文档地图（按"我想做什么"导航）

| 我想… | 去哪 |
|---|---|
| 快速跑通第一条查询 | [docs/quickstart.md](quickstart.md)；零依赖：`cargo run -p sz-orm-examples --bin real_db_crud` |
| 系统学习 / 概念 | [docs/sz-orm学习路线图.md](sz-orm学习路线图.md) → [docs/sz-orm使用指南.md](sz-orm使用指南.md) |
| 查 API 签名 | [docs/sz-ormAPI参考.md](sz-ormAPI参考.md) + rustdoc（`cargo doc --workspace --no-deps`） |
| 理解架构与设计决策 | [docs/sz-orm架构设计.md](sz-orm架构设计.md) + [docs/adr/](adr/README.md) |
| 从 SQLx/Diesel/SeaORM 迁移 | [docs/migration-guide-sqlx.md](migration-guide-sqlx.md) / [diesel](migration-guide-diesel.md) / [seaorm](migration-guide-seaorm.md) |
| 看安全策略与漏洞披露 | [SECURITY.md](../SECURITY.md) |
| 看 API 稳定性/契约 | [docs/API-STABILITY.md](API-STABILITY.md) / [docs/api-contracts.md](api-contracts.md) |
| 遵守工程规范与门禁 | [AGENTS.md](../AGENTS.md) + [docs/sz-orm-engineering-practices.md](sz-orm-engineering-practices.md) |
| 查术语中英对照 | [docs/glossary-zh-en.md](glossary-zh-en.md) |
| 看版本历史 | [CHANGELOG.md](../CHANGELOG.md)（81+ 条版本线） |
| 看历史评测证据 | [docs/assessment/](assessment/)（活跃）与 [docs/assessment/archive/](assessment/archive/)（零证据历史存档） |
| 新会话/新成员入职 | [docs/handoff-prompt-2026-11-02.md](handoff-prompt-2026-11-02.md) + 本文件 |

---

## 10. 已知边界与诚实声明（不要踩的坑）

- **手动接入组件**：可观测性指标写入（`install_query_metrics()` 一行启用全局钩子，见 `packages/sz-orm-observability/src/query_path_metrics.rs`）、Hooks 触发、缓存接入——文档均已如实标注，符合 AGENTS.md 硬约束 11。
- **方言边界**：GBase 委托仅 TDS 网关企业实例可执行；PolarDbDialect 仅适用 PolarDB for PostgreSQL（PolarDB-X 走 MySQL 方言）；Snowflake/Informix 无社区镜像、真连验证留在 CI。
- **变异测试现实**：core 全量 11725 变异体 ≈ 12 天+ 不可单次执行，采用三口径（发布 diff 主门禁 / 模块滚动 / sqlx 全包基线 43.9%）。
- **历史报告**：39 份零证据历史评测已隔离至 [docs/assessment/archive/](assessment/archive/)（页首存档声明），不作为证据来源；引用历史结论前先看 [2026-10-29-legacy-citation-ledger.md](assessment/2026-10-29-legacy-citation-ledger.md)。
- **协作纪律**：ADR-0001 严禁下游改上游；共享工作区有并行会话，git index 高频变化——`git add` 后立即 commit，Edit 冲突先重读。

---

## 11. AI 协作标准动作序列（照做即可）

1. **读**：本文件 → AGENTS.md（门禁 + 13 条硬约束）→ 对应领域文档。
2. **跑**：`cargo check -p <包> && cargo test -p <包>` 起步；涉及文档改动后跑 G12/G18/G24/G25/G32/G33/G35/G36。
3. **改**：小步修改；参数化查询；新公开 API 同步调用方与契约；避免动 `packages/sz-orm-core/src/pool.rs` 等高频冲突文件（或先确认无并行会话）。
4. **验**：相关测试 + `audit-verify` 自证 + 门禁退出码。
5. **提交**：conventional commit，附验证输出；不打包他人 WIP。

---

## 12. 版本演进速览（要点）

- **1.0.0（2026-07-23）** 首发 crates.io → **4.x** feature 体系成型 → **5.0.0** 架构精简 → **6.x** 性能与缓存深化 → **7.x** 高可用/AI/生态 → **8.x** 质量基线与 CI/CD 门禁自动化 → **9.x** 覆盖率战役与审计闭环 → **10.x** 安全加固（rustls 漏洞链消除、OWASP 套件）、SzRSQL 一等公民、13 站深度差分、文档治理与门禁固化（G35/G36、G13 fail-closed）。
- 完整版本线（81+ 条）：[CHANGELOG.md](../CHANGELOG.md)。

---

*本知识图谱由 2026-11-25 TW 全量文档治理轮生成；数据源：`doc_inventory.py` 全量盘点、37 道门禁实测、13 站深度差分报告与多轮角色化评测。如发现失实，请以门禁实测为准并更新本图。*
