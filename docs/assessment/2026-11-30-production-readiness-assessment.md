# sz-orm 生产就绪度深度评估报告（2026-11-30）

- **评估对象**：sz-orm v11.0.0，HEAD `99b4ea30`
- **评估方式**：实际源码审查 + 本机动态验证 + 官方公开资料对标；不以 README 或历史审计报告作为唯一证据
- **评估范围**：核心 ORM、数据库方言、连接池/缓存/事务、安全边界、测试与 CI、发布治理、跨语言绑定、产品化与开发者体验
- **审计性质**：只读评估；未修改源码、未安装依赖、未提交、未启动业务服务
- **配套文档**：[整改实施计划](../superpowers/plans/2026-11-30-production-readiness-remediation.md)

---

## 一、结论摘要

**sz-orm 当前是功能广度较高、工程投入较大的企业级 ORM 平台雏形，但尚未达到企业级生产就绪。综合评分约 2.5/5。**

本项目不是“文档驱动玩具”：workspace 有 73 个成员，约 1,800 个 Rust 文件、67 万行 Rust 代码、约 2.18 万个测试标注；core 单测、SQLite 真连测试、数据库方言矩阵、安全扫描和变异测试均有真实投入。

但本轮基于实际代码发现了多个会直接影响**数据正确性、事务原子性、认证边界和配置可信度**的问题，包括 CTE 参数覆盖、SchemaSync 空内省、SQLite 解码错误静默转为 NULL、Python CRUD 注入、JWT 令牌用途混淆、TLS 配置未接入建连路径等。因此现阶段更适合内部低风险服务、PoC 和受控原型，不建议直接承载关键交易、敏感数据或强多租户隔离业务。

### 1.1 评分

| 维度 | 评分 | 判断 |
|---|---:|---|
| 功能广度 | 4.5/5 | 73 个 workspace 成员、29 个方言生成面、多租户/审计/分片/分布式事务/可观测性等覆盖广 |
| 核心正确性 | 3.0/5 | 基础 ORM 能力完整，但 CTE 参数、SchemaSync、SQLite 解码存在高置信缺陷 |
| 性能与运维 | 2.0/5 | 超时、双层池容量、L2、SingleFlight、prepared cache 存在未真正生效问题 |
| 安全 | 2.5/5 | 核心参数化、密码学和租户默认拒绝较好；Python 绑定、JWT、TLS、RLS、日志脱敏存在实质风险 |
| 工程质量 | 3.5/5 | 测试和门禁体系强，但真实数据库 CI 配置错配、部分门禁不阻断、幻影测试豁免较多 |
| 产品化与开发者体验 | 2.0/5 | 发布矩阵、版本线、包级文档、注册表交付和绑定层成熟度落后于功能广度 |
| **综合生产就绪度** | **2.5/5** | **具备企业级功能清单，但还未达到企业级交付质量** |

### 1.2 风险分级定义

| 等级 | 定义 | 处置要求 |
|---|---|---|
| **P0** | 可直接导致数据错误、隔离失效、认证边界破坏或严重注入 | 必须在任何关键生产接入前修复并补充回归测试 |
| **P1** | 影响可靠性、性能可预测性、运维安全或门禁可信度 | 必须在企业级推广前修复 |
| **P2** | 影响产品化、维护效率、兼容性承诺和生态采用 | 纳入版本路线图，按发布周期收敛 |

---

## 二、评估基线与动态证据

### 2.1 仓库基线

| 项目 | 实测值 | 证据 |
|---|---|---|
| workspace 成员 | 73 | `Cargo.toml:2` |
| workspace 版本 | 11.0.0 | `Cargo.toml:6` |
| 声明的 MSRV | 1.81 | `Cargo.toml:8` |
| Rust 文件规模 | 约 1,800 个文件、67 万行 | 本会话静态统计 |
| 测试标注 | 约 2.18 万个 `#[test]`/`#[tokio::test]` | 本会话静态统计 |
| core 生产形态代码估算 | 约 16.3 万行（首个 `#[cfg(test)]` 前） | 本会话静态统计，近似值 |
| 最大核心文件 | `dialect.rs` 7,715 行、`query.rs` 7,154 行、`pool.rs` 6,423 行 | 本会话静态统计 |
| 内部依赖 | 生产必需内部边 57 条，可选内部边 109 条 | 本会话静态解析 |
| Git 状态 | 源码审计期间无修改 | `git status --short` 无输出；本轮仅新增评估与计划文档 |

### 2.2 本会话动态验证

| 验证项 | 命令 | 结果 |
|---|---|---|
| 核心编译 | `cargo check -p sz-orm-core -p sz-orm-sqlx --all-targets` | 退出码 0 |
| core 单测 | `cargo test -p sz-orm-core --lib` | **2842 passed / 0 failed / 0 ignored** |
| SQLite 真连 | `cargo test -p sz-orm-core --test integration_sqlite` | **25 passed / 0 ignored**，含 10 万行插入、8 任务场景 |
| 全仓格式检查 | `cargo fmt --all -- --check` | 退出码 1：Windows `文件名或扩展名太长 (os error 206)`，属于 not-run |
| 重点包格式检查 | `cargo fmt -p sz-orm-core -p sz-orm-sqlx -- --check` | 退出码 0 |
| MSRV 反证 | `cargo +1.90.0 check -p sz-orm-sqlx --locked --offline` | 退出码 101：`sqlx@0.9.0 requires rustc 1.94.0` |
| SQL 注入扫描 | `python scripts/check-sql-injection-auto.py --strict` | 46 Safe / 0 Unsafe |
| 秘密扫描 | `python scripts/check-secrets.py` | 2743 个文件，未发现秘密 |
| unsafe 审计 | `python scripts/check-unsafe-audit.py` | 真实 unsafe 缺少 SAFETY 双口径：0 |
| 方言 DDL quote 门禁 | `python scripts/check-dialect-ddl-quoting.py` | 0 命中 |
| 幻影测试扫描 | `python scripts/check-phantom-tests.py` | 硬规则 0；软提示 876；存量豁免 182 |
| 发布一致性 | `python scripts/check-publish-consistency.py --check-crates-io` | 本地通过；crates.io core/sqlx 最高 10.13.5 |
| CI/deny 豁免一致性 | `python scripts/check-ci-deny-sync.py` | CI 14 条 ignore 与 deny.toml 14 条一致 |
| 文档版本门禁 | `python scripts/check-doc-version-consistency.py` | 通过，但未覆盖 STABILITY.md 和包级 README 的明显漂移 |
| 依赖安全审计 | `cargo audit` | 退出码 1，13 个漏洞公告 |

### 2.4 文档证据自检

2026-11-30 对本报告执行工作区与 `-AtHead` 两种 `audit-verify` 模式，均为 **42 条通过、0 条失败、36 条弱语义警告**。警告表示被引物理行与结论未共享标识符，不表示行号越界；本报告不将其冒充为强语义证明。`check-doc-links.py` 检查 301 份文档，**0 个死链**。上述文档门禁不替代源码构建、测试或生产验证。

### 2.5 责任边界

| 责任方 | 职责 | 不代表什么 |
|---|---|---|
| ORM 维护者 | 核心执行语义、安全边界、回归测试、版本与发布制品 | 不替代业务方完成业务授权和数据分级 |
| 数据库/基础设施负责人 | 真实实例、TLS 证书、网络策略、备份、容量和故障演练 | 不能把基础设施配置当作 ORM 缺陷已修复 |
| 业务接入方 | 租户上下文传递、鉴权、审计接入、超时与数据校验 | 不应通过改下游副本绕过 ADR-0001 |
| 安全/合规负责人 | 漏洞分级、依赖豁免、红队准入和合规要求 | 本报告不是安全认证或合规认证 |
| 发布负责人 | MSRV、SemVer、注册表发布、回滚与支持政策 | dry-run 通过不等于生产发布获批 |

### 2.3 未执行或不能证明的事项

- 未执行全 73 包 `--all-features` 和全量 ignored 真实数据库测试。
- 未取得 GitHub branch protection 配置，不能声称所有 CI job 都是合并必需项。
- `cargo audit` 的 13 个公告包含开发和传递依赖，尚未逐项证明生产可达性。
- 未在 MySQL/PostgreSQL/Oracle 上完成 sz-orm 同口径性能基准。
- 未验证所有可选 feature 组合、所有绑定层 ABI 和所有国产数据库生产语义。
- 全仓 `cargo fmt --all` 因 Windows 路径长度失败，不能记作格式通过。

---

## 三、实际能力盘点

### 3.1 核心 ORM

项目具备完整的动态 ORM 能力：

- QueryBuilder、typed AST、Model/ActiveRecord、Repository；
- 事务、savepoint、迁移运行时、SchemaSync；
- 关系加载、批量操作、流式结果、分页、锁 clause；
- 多租户、RLS、审计、脱敏、分片、分布式事务、读写分离；
- L1/L2、PlanCache、PreparedStatementCache、SingleFlight；
- C ABI、Python、JS、Go、Java、C++ 绑定。

核心参数化查询和标识符转义基础较好，多租户默认拒绝策略正确：无上下文返回 `1 = 0`，见 `packages/sz-orm-core/src/query.rs:860`；增强模式下无上下文直接返回 `TenantContextRequired`，见 `packages/sz-orm-core/src/query.rs:881`。

### 3.2 数据库支持必须分层理解

| 层级 | 代表数据库 | 实际含义 |
|---|---|---|
| 真实驱动 | MySQL、PostgreSQL、SQLite | SQLx 驱动，默认路径 |
| 可选真实驱动 | Oracle、MSSQL、SAP HANA | feature gate，依赖额外适配器 |
| 协议复用 | Kingbase、openGauss、SzRSQL、CockroachDB、YugabyteDB | 复用 PostgreSQL 协议或方言族 |
| 仅 SQL 生成/CLI 验证 | Snowflake、Redshift、Informix、Firebird、DB2、Dameng、GBase 等 | 不等同于成熟驱动连接 |

README 自身也明确说明 dialect layer 是 SQL generation，而不是 connection driver，见 `README.md:135`。因此“29 dialects”不能理解为 29 个成熟驱动。

### 3.3 跨语言绑定

README 的绑定矩阵本身已承认多数绑定仍为 experimental 或 partial，见 `README.md:671`：

- C#：真实但窄，22/41 exports，无 NuGet 包；
- Python/JS：真实后端主要是 SQLite；
- Java：pool-level CRUD，事务/model/querybuilder 尚无完整 Java wrapper；
- Go：partial，Windows only；
- C++：partial，无 Transaction/Model，无 C++ 侧测试。

---

## 四、高置信缺陷清单

### 4.1 P0：数据正确性与安全边界

#### F-01 Python 便捷 CRUD 存在 SQL 注入且值未绑定

**证据**：`packages/sz-orm-python/src/pool.rs:390-431`。

`insert/update/delete/find` 直接将表名、JSON 键和 `where_clause` 拼进 SQL；`insert/update` 只生成 `?` 占位符，却调用不接收参数的 `execute`，见 `packages/sz-orm-python/src/pool.rs:114-130`。

**影响**：注入风险；正常值绑定路径不完整；便捷 API 可能直接返回绑定错误。

#### F-02 JWT 访问令牌未校验用途、签发方和受众

**证据**：`packages/sz-orm-auth/src/auth.rs:258-275`。

`verify_token` 只解码并构造用户，没有检查 `token_use == "access"`、`iss`、`aud`。刷新令牌路径反而严格检查 `token_use="refresh"`，见 `packages/sz-orm-auth/src/auth.rs:278-293`。

**影响**：合法 refresh token 可被当作 access token；共享密钥时存在跨服务令牌替换风险。

#### F-03 TLS 配置未进入 SQLx 建连路径

**证据**：`packages/sz-orm-core/src/pool.rs:708-719`、`packages/sz-orm-sqlx/src/unified_pool.rs:65-78`。

核心定义了 `TlsConfig.enabled/ca_cert_path/client_cert_path/client_key_path/min_version`，但 `UnifiedPool::connect_with_config` 只根据 DSN 创建 handle，没有消费这些字段；SQLx 生产源码中没有 `TlsConfig` 使用点。

**影响**：用户设置 TLS 后可能得到“配置成功但实际未按预期启用”的假象。

#### F-04 CTE 参数在慢路径被覆盖

**证据**：`packages/sz-orm-core/src/query.rs:2912-2917`、`packages/sz-orm-core/src/query.rs:3057-3068`。

CTE 参数首先被收集，但 OR、软删除、租户、RLS、keyset 等慢路径直接执行 `params = where_params`。

**影响**：CTE 占位符与绑定参数数量/顺序错位，表现为绑定错误或错误查询。现有测试主要覆盖快速路径。

#### F-05 SQLite 解码错误被静默转换为 NULL

**证据**：`packages/sz-orm-sqlx/src/any.rs:58-150`。

多种类型使用 `Err(_) => Value::Null`。

**影响**：类型不匹配、溢出或解码失败可能被应用误认为真实 NULL，属于静默数据正确性风险。

#### F-06 SchemaSync 内省是空实现

**证据**：`packages/sz-orm-core/src/schema_sync.rs:920-928`。

`introspect` 永远返回空列表，并注明“简化实现”。dry-run 和破坏性同步均依赖该结果。

**影响**：非空数据库被当作空库，schema diff 和破坏性变更分析不可信。

### 4.2 P1：可靠性与生产运维

#### F-07 Python legacy 事务 API 没有固定连接

**证据**：`packages/sz-orm-python/src/pool.rs:323-388`。

`begin_transaction/commit_transaction/rollback_transaction/execute_transaction` 每次重新 acquire，无法保证同一连接；但 `create_transaction` 已有真实连接固定实现，见 `packages/sz-orm-python/src/pool.rs:310-320`、`packages/sz-orm-python/src/transaction.rs:16-35`。此外 commit/rollback 在命令执行前就取走连接，错误路径不利于继续回滚，见 `packages/sz-orm-python/src/transaction.rs:94-132`。

**影响**：legacy bool API 破坏原子性，却与正确 API 并存，误用风险高；真实事务 API 的错误路径和 Drop 语义也需加固。

#### F-08 RLS 增强失败时 fail-open

**证据**：`packages/sz-orm-core/src/query.rs:2321-2325`。

RLS enhancer 返回错误时直接 `Err(_) => None`。

**影响**：策略冲突或增强器错误时附加限制消失，多租户/RLS 场景应默认拒绝或显式报错。

#### F-09 查询超时默认值没有全局生效

**证据**：`packages/sz-orm-core/src/pool.rs:2943-2953`。

只有显式 `query_with_timeout` 使用 `query_timeout`；普通查询路径不会自动应用。

**影响**：默认 30 秒配置可能给人错误的安全感。

#### F-10 双层连接池容量不一致

**证据**：`packages/sz-orm-sqlx/src/unified_pool.rs:65-78`、`packages/sz-orm-sqlx/src/any.rs:159-170`。

外层使用 `PoolConfig.max_size`，内层 handle 调用默认 `connect`，SQLite 内层默认容量固定为 10。

**影响**：外层 `max_size > 10` 时实际并发被内层截断，可能出现确定性 acquire 超时。

#### F-11 L2 缓存命中仍访问 DB，且缓存内容只是主键

**证据**：`packages/sz-orm-core/src/l1_cache.rs:241-278`。

L2 命中时丢弃缓存字符串，仍调用 `db_loader()`；写入 L2 的值只是主键字符串。

**影响**：当前 L2 不能实现预期的数据库规避，缓存收益和一致性语义均不可信。

#### F-12 SingleFlight leader 取消后遗留 inflight

**证据**：`packages/sz-orm-core/src/l2_cache.rs:958-996`。

leader 执行 `loader().await` 前插入 inflight，但没有取消守卫。

**影响**：leader future 被取消时不会清理条目，后续 follower 可能长时间等待。

#### F-13 prepared cache 未形成生产闭环

**证据**：`packages/sz-orm-core/src/pool.rs:522-543`。

prepared miss 时只执行查询，不保存句柄；SQLx 生产适配器中没有 `store_handle` 调用。

**影响**：启用 `prepared-stmt-cache` 不等于真正复用预编译句柄。

#### F-14 真实数据库 CI 环境变量错配

**证据**：`.github/workflows/ci.yml:483-485`、`packages/sz-orm-core/tests/integration_mysql.rs:20-25`、`packages/sz-orm-core/tests/integration_pg.rs:20-25`。

workflow 注入 `MYSQL_URL/PG_URL`，测试读取 `SZ_ORM_MYSQL_URL/SZ_ORM_PG_URL`；测试默认密码为 `test123`，service 密码为 `<your-password>`。

**影响**：workflow 注入被忽略，真实数据库 CI 链路没有按配置工作。

#### F-15 MSRV 声明失真

**证据**：`Cargo.toml:8`、`packages/sz-orm-sqlx/Cargo.toml:19`。

workspace 声明 Rust 1.81，但默认 SQLx 适配器依赖 sqlx 0.9；本次 Rust 1.90 编译被拒绝，因为 sqlx 0.9 要求 1.94。

**影响**：对 `sz-orm-sqlx` 而言实际 MSRV 至少是 1.94，文档承诺与默认依赖不一致。

#### F-16 依赖安全公告未清零

**证据**：本会话 `cargo audit` 退出码 1，共 13 个漏洞公告。

涉及 actix-http/actix-web、cookie、curve25519-dalek、libsqlite3-sys、libz-sys、rustls-webpki、url 等。

**影响**：包含开发和传递依赖，生产可达性尚未证明，但企业级交付前必须分级处置。

### 4.3 P1/P2：工程质量与产品治理

#### F-17 多项质量门禁实际不阻断

**证据**：`.github/workflows/ci.yml:300-304`、`.github/workflows/ci.yml:338-364`。

feature matrix 永久 `continue-on-error`；unused-deps 显式 `|| true`；PR 真实服务测试允许失败。

**影响**：门禁存在但风险覆盖不完整。

#### F-18 幻影测试“0 命中”依赖存量豁免

**证据**：`python scripts/check-phantom-tests.py` 输出存量豁免 182 条；`packages/sz-orm-back/src/lib.rs:489-500` 只构造对象不断言；`packages/sz-orm-core/tests/timeseries_adapter_e2e.rs:9-16` 丢弃插入结果，只断言查询返回 `Ok`。

**影响**：测试数量不能直接等同于有效覆盖。

#### F-19 发布矩阵不完整且无依赖拓扑

**证据**：`.github/workflows/publish.yml:20-57`。

73 个 workspace 成员只覆盖 37 个发布包；矩阵并行执行，没有按内部依赖拓扑编排；打包使用 `--no-verify`。

**影响**：可选依赖包可能无法发布，发布顺序和失败恢复不可控。

#### F-20 版本线与文档漂移

**证据**：

- `STABILITY.md:5` 仍写 v10.13.5，workspace 已是 11.0.0；
- `packages/sz-orm-core/README.md:21` 仍示例 `sz-orm-core = "1.0"`；
- `README.md:640` 声称 Redis L2 默认启用，但 `packages/sz-orm-core/Cargo.toml:16` 默认 feature 不含 Redis；
- `scripts/check-publish-consistency.py:87-107` 只比较 major.minor，无法发现 10.13 与 10.13.5、11.0.0 之间的完整版本漂移。

**影响**：用户按文档安装和配置时可能得到与源码不同的行为。

#### F-21 基准不足以证明跨数据库性能领先

**证据**：`packages/sz-orm-bench/src/real_db.rs:1156-1163`。

sz-orm 真实基准只支持 SQLite；MySQL/PostgreSQL/Oracle 明确返回不支持。测试主要验证真实执行、延迟数组和分位数关系，没有严格性能预算。

**影响**：不能据此声称跨数据库性能领先。

---

## 五、优势与劣势

### 5.1 主要优势

1. **功能广度领先**：ORM、方言、缓存、租户、审计、分片、分布式事务、可观测性、绑定和工具链覆盖广。
2. **数据库验证投入真实**：存在多引擎行为级矩阵和深度差分测试，不只是文档声称。
3. **核心安全基础较好**：QueryBuilder 参数化、标识符转义、PBKDF2、AES-GCM、多租户默认拒绝、C ABI panic/UTF-8/重复释放防护。
4. **测试和门禁体系规模大**：core 2842 单测、SQLite 25 真连测试、37 道门禁、安全扫描和变异测试均有实际执行。
5. **国产数据库和跨语言组合有差异化价值**：如果继续补齐正确性和发布治理，组合竞争力较强。

### 5.2 主要劣势

1. **正确性缺陷位于核心路径**：CTE、SchemaSync、SQLite 解码等问题直接影响数据正确性。
2. **多项配置和优化未真正接线**：TLS、query timeout、L2、prepared cache 等存在“有配置无行为”问题。
3. **安全边界不一致**：核心 Rust 路径较好，但 Python 绑定、JWT、RLS、日志脱敏存在明显缺口。
4. **CI 可信度不足**：真实数据库环境变量错配，部分门禁不阻断，幻影测试豁免较多。
5. **产品化落后**：发布矩阵、版本线、包级文档、注册表交付和绑定层成熟度不足。
6. **维护复杂度高**：73 个成员、511 个 feature、core 超大文件、单一维护者，回归成本和 bus factor 风险高。

---

## 六、与同类产品对比

| 产品 | 官方定位 | 相对优势 | sz-orm 的相对优势 |
|---|---|---|---|
| SeaORM | async & dynamic ORM，entity/relation 优先 | 定位聚焦，entity/relation 生态和用户基础成熟 | 功能面更广，企业级模块和方言生成覆盖更多 |
| Diesel | 编译期安全 ORM/Query DSL | 编译期 schema/类型安全最强 | 更偏动态 SQL 和异步，功能模块更广 |
| SQLx | Rust SQL Toolkit，明确“不是 ORM” | 异步驱动、连接池、迁移、编译期 SQL 检查，层次简单 | 提供 Model、Repository、租户、审计、分片等完整 ORM 平台能力 |

sz-orm 的差异化是“batteries included”，但自定义层更多，正确性负担更重。当前缺陷恰恰集中在这些自定义层，而不是基础 SQL 生成。

---

## 七、生产就绪度判定

### 7.1 当前可以做什么

- 内部低风险服务；
- PoC、原型和受控试点；
- 原生 Rust + SQLite/MySQL/PostgreSQL；
- 锁定精确版本、增加外部超时和 TLS 策略、严格 code review 的场景。

### 7.2 当前不建议做什么

- 关键交易、支付、订单、账务等强一致性业务；
- 敏感个人信息、医疗、金融等强合规业务；
- 依赖 Python 便捷 CRUD 或事务 API 的生产服务；
- 依赖 TLS、RLS、L2、SchemaSync 默认正确性的场景；
- 未做额外验证的跨语言生产绑定。

### 7.3 企业级准入条件

必须同时满足：

1. 本报告 P0 缺陷全部修复并有红绿测试证据；
2. P1 可靠性问题全部修复或有明确、可验证的临时缓解措施；
3. MySQL/PostgreSQL/SQLite 真实数据库 CI 链路按配置运行；
4. MSRV、发布拓扑、SemVer、注册表安装和包级文档一致；
5. 关键路径具备性能预算、故障注入、 soak 和依赖安全处置记录；
6. 完成独立红队复核，P0/P1 清零。

---

## 八、实施优先级

详细任务、文件、测试和验收命令见[整改实施计划](../superpowers/plans/2026-11-30-production-readiness-remediation.md)。

| 阶段 | 目标 | 周期建议 | 退出标准 |
|---|---|---|---|
| P0 | 修复数据正确性与安全边界 | 1-2 周 | P0 缺陷回归测试全绿，安全扫描无未处置严重项 |
| P1 | 修复可靠性、性能接线和 CI 可信度 | 2-6 周 | 真实 DB CI、MSRV、超时、池、缓存、prepared cache 全部有行为级证据 |
| P2 | 完成产品化与治理 | 1-3 个月 | 发布矩阵、版本线、文档、注册表、支持政策一致 |

---

## 九、评估边界与声明

- 本报告只反映 2026-11-30、HEAD `99b4ea30` 的代码状态。
- 评分是工程判断，不是数学测量；用于排序和准入，不替代具体业务风险评估。
- 未执行项已在 §2.3 明示，不能将 not-run 视为通过。
- 竞品对比基于官方公开资料，未对竞品代码做同等深度审计。
- 本报告不构成安全认证或合规认证。
