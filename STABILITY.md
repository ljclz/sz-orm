# 稳定性分级（Stability Tiers）

本文件定义 sz-orm 各 crate 与能力的稳定性承诺。**发布说明（CHANGELOG / Release Notes）只对 Stable 层承诺语义化版本兼容**；Beta 层保证主版本内不破坏，Experimental 层可能在次版本（minor）内变更或移除。

- 适用范围：v10.13.5（2026-11-27）
- 版本策略依据：`docs/adr/` 与 `docs/sz-orm-engineering-practices.md`
- 判定口径：Stable = 有生产使用、契约有测试与门禁覆盖；Beta = 功能完整但边界仍可能调整；Experimental = 接口与行为均可能变化

## Stable

| Crate / 能力 | 说明 | 保障 |
|---|---|---|
| `sz-orm-core` | ORM 核心：模型、QueryBuilder、连接池、事务、迁移运行时、方言 trait | 破坏性变更仅随主版本；关键路径有回归测试与门禁 |
| `sz-orm-sqlx` | sqlx 驱动适配（SQLite / MySQL / PG 等） | 同上 |
| `sz-orm-mig` | 迁移工具与版本管理 | 同上 |
| `sz-orm-macros` | 派生宏与属性宏（跟随 core API） | 宏展开结果与 core 契约一致 |

> Stable 层同时包含默认启用的 SQLite/MySQL/PostgreSQL 方言与连接池、QueryBuilder、事务 API。

## Beta

| Crate / 能力 | 说明 | 边界 |
|---|---|---|
| `sz-orm-oracle` | Oracle 方言适配 | 已真连验证（OR1~OR10），Oracle 版本差异与驱动限制仍可能调整 |
| `sz-orm-mssql` | SQL Server 方言适配 | TDS 网关与企业实例行为存在差异 |
| `sz-orm-postgis` / `sz-orm-timeseries` | 空间与时间序列扩展 | 依赖扩展版本 |
| `sz-orm-rw` | 读写分离 | 路由策略与故障切换参数可能微调 |
| `sz-orm-sharding` | 分库分表 | 分片算法与路由 API 可能微调 |
| `sz-orm-dtx` | 分布式事务 | 依赖外部协调器，语义随协调器能力变化 |
| `sz-orm-stream` / `sz-orm-parallel` / `sz-orm-batch` | 流式、并行、批量能力 | 性能参数与背压策略可能调整 |
| `sz-orm-queue` / `sz-orm-scheduler` / `sz-orm-health` | 队列、调度、健康检查 | 运维接口可能新增字段 |
| 委托方言族（`dialect-*` feature） | CockroachDB / YugabyteDB / Snowflake / Redshift / Informix / SapHANA / Firebird 等 | SQL 生成面已覆盖；真实引擎行为以各矩阵报告为准 |

## Experimental

| Crate / 能力 | 说明 |
|---|---|
| `sz-orm-ai` / `sz-orm-ai-designer` / `sz-orm-ai-migration` / `sz-orm-nl-query` | AI 改写、索引建议、NL2SQL；依赖外部模型服务，接口随模型能力演进 |
| `sz-orm-vector` / `sz-orm-multimodal` | 向量检索与多模态；索引类型与距离函数可能扩展 |
| `sz-orm-studio` / `sz-orm-lsp` / `sz-orm-mcp` / `sz-orm-designer` | 工具链与协议集成；协议版本可能变化 |
| `sz-orm-agent` / `sz-orm-governance` / `sz-orm-model-ops` | 智能体、治理与模型运维；接口仍在收敛 |
| `sz-orm-graph` / `sz-orm-explain` / `sz-orm-flamegraph` / `sz-orm-advisor` / `sz-orm-diagnosis` / `sz-orm-n1-lint` | 分析与诊断辅助；输出格式可能调整 |
| 绑定层 `sz-orm-cabi` / `sz-orm-java` / `sz-orm-go` / `sz-orm-cpp` / `sz-orm-python` / `sz-orm-js` / `sz-orm-wasm` | 绑定层当前以 **SQLite 后端**为主，定位 experimental；跨语言 API 与 ABI 可能变化 |

## 使用建议

- 生产接入优先选择 Stable 层；Beta 层请在预发环境验证引擎版本差异。
- 绑定层若用于生产，请锁定精确版本并自行承担 ABI 兼容责任；需要 PG/MySQL 时优先使用 Rust 原生 `sz-orm-sqlx`。
- 跨层升级：主版本升级前阅读 `CHANGELOG.md` 与迁移指南；Experimental 层升级请预留回归时间。
