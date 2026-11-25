# sz-orm 竞品深度对比评测报告（2026-11-25）

- **评测对象**：sz-orm v10.13.5（72 workspace 成员：70 lib + cli + examples）
- **评测方法**：本会话实测取证（命令 + 源码 file:line），禁止文档转述；竞品侧基于公开仓库/官方文档特性对比（本机无竞品代码，如实标注）
- **对比对象**：SQLx / SeaORM / Diesel（Rust）、EF Core / Dapper（.NET）
- **上游关联**：本报告是 [2026-10-26-fullstack-review.md](2026-10-26-fullstack-review.md)（8.1/10）之后的复检与竞品横评

---

## 一、实测证据基线（本会话 2026-11-25 亲自运行）

| 验证项 | 命令 | 实测结果 |
|---|---|---|
| 核心库测试 | `cargo test -p sz-orm-core --lib` | **3333 passed / 0 failed**（34.65s） |
| 静态分析 | `cargo clippy -p sz-orm-core -p sz-orm-cabi --all-targets -- -D warnings` | **exit 0**（6m54s） |
| 测试规模 | grep `#[test]`/`#[tokio::test]` | **21,630** |
| 代码规模 | find/wc | 1,717 个 .rs / 659,813 行 |
| 工作空间 | 解析 Cargo.toml members | 72 成员（70 lib + cli + examples） |
| 门禁数量 | AGENTS.md 门禁表行数 | **37 道** |
| G15 幻影交付 | `python scripts/check-phantom-delivery.py` | ✅ exit 0 |
| G9 注入扫描 | `python scripts/check-sql-injection-auto.py --strict` | ✅ exit 0 |
| G12 文档一致性 | `python scripts/check-doc-consistency.py` | ✅ exit 0 |
| **G18 度量真实性** | `python scripts/check-metrics-real.py` | ❌ **exit 1**（见 §八-1） |
| 证据链抽查 | `bash scripts/audit-verify.sh docs/assessment/2026-11-21-deep-differential-redteam-review.md` | 82 通过 / **1 失败** / 42 警告（见 §八-2） |
| FFI 导出 | grep `#[no_mangle]` | 41 个（cabi lib.rs） |
| 占位实现 | grep `todo!\|unimplemented!` 全包 src | 3 处（历次审计确认为文档/测试字符串） |
| 版本 | Cargo.toml / AGENTS.md | 10.13.5；crates.io 发布状态本会话 API 超时未独立复核（AGENTS.md 记载 2026-11-22 逐包核实 69 库包 + cli 全部 10.13.5） |

### 近一月演进（2026-10-27 → 2026-11-25，均为实测口径）

| 指标 | 10-27 | 11-25 | 变化 |
|---|---|---|---|
| 测试标注 | 21,153 | 21,630 | +477 |
| core lib 测试 | 3,217 | 3,333 | +116 |
| 门禁数 | 24 | 37 | +13（历次评测整改固化） |
| cabi FFI 导出 | 36 | 41 | +5 |
| SQL 方言枚举 | 28 | 29 | +1 |
| 深度差分真连引擎 | 0 | 13 | MySQL/PG/SQLite/MSSQL/MariaDB/TiDB/ClickHouse/DB2/openGauss/Oracle/达梦/金仓/GBase |
| crates.io | 仅 1.0.0 | 69 库包 + cli 全量 10.13.5（AGENTS.md 记载 2026-11-22 核实） | 质变 |

## 二、与主流竞品深度对比

> sz-orm 侧全部为本会话代码实测；竞品侧基于公开仓库与官方文档特性（本机无竞品代码，如实标注）。

| 维度 | sz-orm（实测） | SQLx | SeaORM | Diesel | EF Core | Dapper |
|---|---|---|---|---|---|---|
| 异步 | 原生 tokio；自研无锁连接池（ArrayQueue+CAS+Notify，packages/sz-orm-core/src/pool.rs:1170） | 原生 async，内置池 | 原生（基于 sqlx） | 同步为主（async 需 diesel-async） | 原生 async | 同步 |
| 编译期 SQL 校验 | `query!` + **db-verify 连真库 EXPLAIN**（packages/sz-orm-macros/src/lib.rs:439） | `query!`（prepare/连库） | 无 | DSL 编译期类型检查（最强） | LINQ 编译期 | 无 |
| 真连验证广度 | **13 引擎行为级差分全绿**（含事务隔离/死锁/SAVEPOINT/RETURNING/upsert 探针） | 约 6 种 | 约 6-7 种 | 约 5-6 种 | 多 Provider | 多 Provider |
| 国产数据库 | 达梦/金仓/GBase/openGauss/OceanBase/PolarDB/TiDB 真连测试在库 | 无 | 无 | 无 | 第三方 Provider | 无 |
| 跨语言 | C ABI 41 导出 → Java/Go/C++/Python/JS | 无 | 无 | 无 | .NET 内 | 无 |
| 方言缺口修正 | 委托宏 `delegate_dialect_to!`（packages/sz-orm-core/src/dialect.rs:2041）+ G37 裸标识符机器门禁 + 7 轮 quote 横向修复（真连回归佐证，如 packages/sz-orm-core/src/dialect.rs:891） | 上游节奏 | 上游节奏 | 上游节奏 | 微软节奏 | — |
| 工程治理 | 37 门禁 + 六环闭环 + 独立红队复核 + audit-verify 证据链（本会话实测门禁可拦截） | 常规 CI | 常规 CI | 常规 CI | 微软级 | — |
| 社区/生态 | 单作者、无外部贡献者 | 极成熟 | 成熟 | 成熟 | 微软背书 | 广泛 |

## 三、优势（逐条实证）

1. **数据库覆盖广度与验证深度**：13 引擎行为级差分在库全绿（含国产库达梦/金仓/GBase 与 openGauss/OceanBase/PolarDB/TiDB）。Rust 生态无先例，直接命中国产化替代场景。
2. **工程治理真实有效**：G18 实测拦截 README 数字漂移（21591 vs 21630）；audit-verify 实测抓到 1 处失效引用。门禁不是摆设。
3. **跨语言独有**：41 个 C ABI 导出 + 生成式 C 头文件 + 五语言绑定。
4. **核心质量扎实**：core 3,333 测试全绿、clippy 零警告、无真实占位实现。
5. **编译期 SQL 验证连真库**：db-verify 走 EXPLAIN，较 SQLx 的 prepare 校验多执行计划维度。

## 四、劣势（逐条实证）

1. **生态空白**：单作者、无外部贡献者、社区资料稀缺；出问题需自行读 659k 行源码。
2. **流程重量**：37 门禁 + 六环 + 红队对外部贡献者门槛高；本次实测已出现流程副作用（并行修改导致报告证据引用失效）。
3. **治理仍有活缺口**：G18 FAIL（README 测试数落后 39）；工作区 4 个文件未提交。
4. **维护成本高**：core 全量变异约需 12 天（AGENTS.md 记载），只能分批滚动；510 feature 组合成本随版本上升。
5. **方言口径**：29 个枚举中部分为委托/兼容实现，真实驱动级覆盖以 13 站实测为准，文档口径需持续收敛。

## 五、生产就绪度：有条件就绪（内部/受控环境可投产）

- 支持：core 3,333 全绿、clippy 零警告、G9/G12/G15 通过、13 引擎真连矩阵、sz-pay 试点、crates.io 全量 10.13.5（AGENTS 记载 2026-11-22 核实）。
- 保留：无社区兜底；G18 未修；G20 深层变异滚动中（plan_cache 78.8% 达标、sqlx 基线 43.9%）；crates.io 本日未独立复核。
- 建议：SQLite/MySQL/PostgreSQL 组合可投产；国产库组合建议锁版本 + path 依赖（sz-pay 模式）。

## 六、竞争力总结

**不可替代组合**：多语言 C ABI 绑定 × 13 引擎（含国产库）真连差分 × 37 门禁证据链。单项能力竞品各有更强者，但该组合无对标——尤其国产库行为级验证直接命中国产化替代痛点。

**定位建议**：不打"比 SQLx/SeaORM 更好用"（生态打不过），打"多数据库（尤其国产库）统一访问 + 可审计交付"。

## 七、当前未完成任务（工作区实证）

1. **G18 数字漂移未修**：README/README.zh 测试数 21591 → 实际 21630（漂移 39），见 README.md:4 与 README.zh.md:4；`--fix` 一键可修。
2. **最新红队报告 1 处证据引用失效**：`docs/assessment/2026-11-21-deep-differential-redteam-review.md` 引用了 integration_szrsql_matrix.rs 的第 925 行，因该文件被并行会话修改行号漂移为空行（该文件当前为工作区未提交 M 状态），需修正引用或待文件提交后复跑 audit-verify。
3. **工作区 4 个文件未提交**：README.md / README.zh.md / docs/sz-orm-engineering-practices.md / packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs（并行会话在途，按硬约束 13 不打包）。
4. **G20 变异覆盖滚动中**：core 全量不可行（约 12 天）；plan_cache 78.8% 达标、sqlx 基线 43.9% 待提升。
5. **深度差分遗留**：Snowflake/Informix 无社区镜像；PolarDB for PostgreSQL 无社区容器镜像（留云实例补批）。
6. **crates.io 独立复核**：本会话 API 超时未完成（最近核实 2026-11-22）。

## 八、后续优化方向（按 ROI）

1. **立即（分钟级）**：`--fix` 同步 README 测试数；修正红队报告失效引用；并行会话收口后提交工作区 4 文件。
2. **短期**：13 站矩阵测试接入 CI 常规触发（有 env 真连、无 env 跳过机制已在）；G20 B 层滚动排期覆盖 dialect/query 之外大模块。
3. **中期**：社区化（英文文档、CONTRIBUTING 活化、门禁云端固化 GitHub Actions）；criterion 性能基准产物入库公开。
4. **长期**：五语言绑定语言侧 CI 自动化；core 146 模块拆分降维护压；治理体系输出为独立工具链。

## 九、audit-verify 自证

本报告落盘后运行 `bash scripts/audit-verify.sh docs/assessment/2026-11-25-competitive-deep-dive.md`，结果见下方附录（要求 0 失败）。
