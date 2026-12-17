# sz-orm 项目 AI 工作指南

> **开工注入·投影视图消费面（E-1625 2026-12-17 中央巡检直装，operative 段=本条即执行指令）**：
> ①**开工第一动作**：先读 `docs/legion/views/` 三张投影视图（活动面/问题面/决策面）+ `docs/legion/role-memory-<角色>.md` 首 40 行，**禁开工全文读 role-memory/账本源文件**（上下文税根因）——疑点才下钻源账；
> ②视图 STALE（源账 mtime 晚于视图生成时间）即重生成：`python -I -X utf8 D:/www/test/Legion/scripts/legion/ledger-views.py --repo <本仓路径>`（跨仓母仓生成器只读本仓账本、写本仓 views）；生成物禁手改，每批交付后重跑刷新；
> ③此条与旧句「开工第一动作=全文读 role-memory」冲突时以本条为准（旧句的「全文读」限定为「首 40 行」）。

> **Legion 水位线：v1.17（2026-12-15 收敛批 #125 节拍载体宪法——所有者亲批「A 梯仓必须有自有派发节拍载体」〔载体缺位型停摆族根治，market E74 实锚〕+排除锚重写批 54→0+E73 patrol 列位匹配+㊼㊻ 行为级断言+E71/E72 双 P0 根修；前批=v1.16）〔v1.17 批内附注·病根修复批 2026-12-15：指令书 v1.2 四步手术当轮执行——①投影视图三件装机〔ledger-views.py 活动面/问题面/决策面+AGENTS §一⑤消费面切换+red-persist 消费配额 MAX_WRITE=5〕②㊽治理占比断言装机〔主干 §一.8 30% 条文机器化替代不双轨〕③Stop 钩子四问①token 硬校验+直派熔断三参〔频次≤3/单件 30k/类目越界停机〕④E76 历史 TOTAL 清理+E71 回归测试红绿 9/9——修复批不升水位线版本号，各仓反哺随其反哺批〕〔v1.16：2026-12-13 收敛批 #115 决策分级宪法包——主干宪法增「代理决策分级宪法」节+决策账本建档+decision-log.py 查询面+断言㊲；前批=v1.15）〔v1.15：2026-12-13 自用定位修复批——所有者「按盘点建议执行、定位自用、全部修复好后再使用子代理复测」令：①runner 假活根修〔ci/runner.cmd 反斜杠转义折叠→纯 ASCII 入口+poll_runner.py 移植完成件；活体证据=心跳+回执〕②测试底座〔run-all-tests 一键全量+--staged 暂存导出+pre-commit 接线〕③Stop 钩子 stop-enforce 强制开关（本批）④meta-gate WARN 清零⑤僵尸 cron a8e8daba 删除⑥AGENTS/README/主干腐化修正+废除通道立法（本批）——主干 v1.15 同批收编 #89/#90/#105；提炼线 E54/E55 批（派发记账钩子契约漂移根修+断言㉙/㉚）同水位线**——各项目 AGENTS 水位线与本行闭环对照；轮末四问第 3 问现为主干 §三 第 9 柱条款（**口径权威源=本文件**，主干与各仓抄本以本文件为对账基准——E6 P3-2 分叉后立此声明）。
> **编制态：作战期（2026-12-12 反哺对齐批廿九补登——本仓活跃 E6 变异测试等多批并行，属作战期）**

- 版本：11.0.0（workspace.package.version 集中管理）
- 语言：Rust 2021 Edition（rust-version = "1.94"）
- 工作空间：73（70 lib 包 + cli + examples + quickstart-sqlite）；v5.1.0 新增 sz-orm-studio / sz-orm-lsp；v4.3.0 新增 sz-orm-explain / sz-orm-flamegraph / sz-orm-adaptive / sz-orm-fusion / sz-orm-n1-lint；v4.4.0 新增 sz-orm-advisor / sz-orm-diagnosis；v4.5.0 新增 sz-orm-parallel / sz-orm-stream；v4.6.0 不新增包，7 个 feature gate 扩展既有包；v4.7.0 不新增包，7 个 feature gate 扩展既有包；v7.3.0 不新增包，10 个 feature gate 扩展既有包，3 个默认启用 perf-accel/ha-events/health-subitems，7 个按需启用 auto-failover/limit-queue-timeout/tracing-db-attrs/ai-config/ann-accel/eco-config/warp-adapt）
- 核心依赖：tokio（异步运行时）、sqlx（DB 驱动）、crossbeam-queue（连接池无锁队列）、serde/serde_json（序列化）
- 绑定层依赖：sz-orm-cabi/sz-orm-java/sz-orm-go/sz-orm-cpp 依赖 sz-orm-sqlx（SQLite 后端）+ jni 0.22（Java）；sz-orm-python 依赖 sz-orm-sqlx + pyo3 0.20（PyPool 真实连接）；sz-orm-stream dev-dependencies 含 tokio/futures（集成测试）
- 连接池：自研（AtomicU32 + crossbeam-queue ArrayQueue + Notify），非 deadpool（deadpool-postgres 仅 dev-dependency 用于 chaos-pool 测试）
- 模块路径：`packages/sz-orm-core/src/{query,model,pool,migration,transaction,hooks,repository,...}.rs`（扁平模块，非嵌套目录）
- 已发布：sz-orm-core 在 crates.io 已发布 36 个版本，最新为 **11.0.0**（2026-12-15 全量发布 69 库包+cli=11.0.0，crates.io API 逐包核实；此前 10.13.5 于 2026-11-22 经 crates.io API 逐包核实：**69 个库包 + cli 全部同步到 10.13.5**——深度差分 13 站 + G20 三口径 + 盲区修复批 + 门禁回归修复；此前 10.13.4 于 2026-11-11 发布；发布 FIX-1 后续工程面——SzRSQL 一等公民四项：A1 db-verify `szrsql://` 识别 PG 族 + A2 四绑定层（C ABI 网关 sz_orm_pool_new 路由 + go/java/cpp 转发 + python PyPool）+ A3 CI integration.yml szrsql service + A4 README 示例）。2026-11-15 quote 横向批六方言真连补验（SQ 收口批，`docs/assessment/2026-11-15-quote-sweep-six-dialect-verification.md`，audit-verify 9 通过 0 失败，commit cadb205d）：批二/FTS 批「真连留 CI」缺口 **6→2**——容器供给成功 SQLServer 2022 CU27/DB2 12.1.5/SapHana Express/Firebird 5.0 四引擎并跑 quote 行为级探针全绿（目录名往返无损，sz-orm 方言缺口 0 处）；供给坑位 4 项（MSSQL `-p` 缺失/HXE 须 privileged+seccomp=unconfined——move_pages syscall/DB2 DBI1264E 重启自愈/Firebird pull 层死锁 kill 重拉）；Snowflake/Informix 无社区镜像维持 CI。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-14 PolarDB 方言矩阵批（PL 批，`docs/assessment/2026-11-14-polardb-dialect-matrix.md`，audit-verify 10 通过 0 失败 0 警告，实施批 fe3161fa）：**供给/方言匹配裁定**——PolarDbDialect 委托 PG 方言族仅适用 PolarDB for PostgreSQL（社区无 PG 版容器镜像，PG 语义通道留云实例补批）；PolarDB-X（MySQL 协议族）一键镜像 polardbx/polardb-x:latest 自动供给（宿主 18506，polardbx_root，引擎自报 5.6.29-PXC-5.4.19，init 脚本随机退出须守门探活）——新增 `integration_polardbx.rs` 6 测试（PLX1 引擎身份/PLX2 quoting+幂等+保留字/PLX3 upsert 行为级/PLX4 排序分页/PLX5 注入惰性/PLX6 PARTITION BY 拒绝 PXC-4500 登记），env 门控 `SZ_ORM_POLARDBX_URL` 未配置自动跳过；sz-orm 方言缺口 0 处；边界登记三处（dialect.rs:2190 注释块/使用指南 2173 行/测试模块 doc）；越批 integration_dameng.rs:401 useless_format 修复；门禁 G1/G3/G9/G12/G14/G37 全过 + lib 3294 全过；**第 5 环红队独立复核无条件放行**（回执 `docs/assessment/2026-11-14-polardb-dialect-matrix-redteam-review.md`：A~F 全 PASS，P0=P1=P2=P3=0，matrix 6/6 真连独立复现 + 无 env 门控 6 ignored 不假红实测）。2026-11-15 json_extract sweep 越批项收口（e8505a73 + 登记 52072350）：**SqlServer JSON_VALUE 真库补验闭环**——MSSQL 2022 CU27（mssql22@11433 容器重建带 -p 映射；init 后随机退出 255 须守门循环）12 passed 0 failed 全套 + sqlcmd 独立复现 JSON_VALUE 提取无损；matrix_mz_mssql4 断言随 quote 横向批同步为方括号形态（`JSON_VALUE([payload], ...)`，MZ 批旧断言锚裸列名形态系漂移）；另一越批项 json_query.rs 接线此前已闭环（1dd1bbee）；**FTS 批越批项（其余方言 AddIndex cols.join 裸拼）复核确认已由批二（8 方言 AddIndex/DropIndex/FK quote 0554331）+ G37 机器门禁（self-test 19）双重覆盖，16 处 cols.join 全部经 map 内 self.quote 安全链**。既有 10.13.4 已发布面不受影响。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-14 二波三实例真连验证（Kingbase/GBase 8s/Dameng——供给结论纠正：docker search 直连被墙假阴性，mirror pull 通道可用三厂社区镜像自动供给，`docs/assessment/2026-11-14-wave2-three-vendor-matrix.md`，audit-verify 0 失败，实施批 70db9577+eab60aa3）：KB1~KB4 × KingbaseES V8R3（haloking 镜像 license 有效，PG 协议直连——upsert EXCLUDED/FK CASCADE/NUMERIC 38 位，OC 批 delegate 修复 KB 通道证据）+ GB1~GB3 × GBase 8s V8.8（liaosnet 镜像，dbaccess CLI——**GBaseDialect→SqlServerDialect 委托仅 TDS 网关企业实例可执行，纯 Informix 社区版 [bracket] 拒/双引号收，使用边界登记**）+ DM1~DM3 × DM8（sizx 镜像 license 14 天，disql CLI——Oracle 风格 DDL/双引号 quote/COMMIT 语义，套件 12/12 零回归）；坑位登记（disql 续行模式/非自动提交/stdin 零转义/docker search 假阴性教训）；**第 5 环红队独立复核条件 PASS**（回执 `docs/assessment/2026-11-14-wave2-three-vendor-redteam-review.md`，commit bdb1acd4，audit-verify 29 通过 0 失败，P0=0/P1=1/P2=2/P3=4）+ **回执处置 2312550e**：R-P1（放行条件）matrix_gb3 补 `#[ignore]`（CLI 断言臂依赖 wsl+docker 容器，此前泄漏进默认套件 Linux CI 必 panic）+ GB2 自建 t_probe 自足（R-P2-2，不再依赖手工预建）+ R-P2-3 措辞精确化（KB2 为 4 转发中唯一行为级差异化证据——upsert 唯一有基础方言覆写 PG EXCLUDED vs None；DM/GB 为转发到位+产物合法执行级）；GB 3/3（--include-ignored）+ 默认套件 6 passed 无容器依赖复验。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-13 SzRSQL 委托链补验（SZ1~SZ3，OC 批 delegate 修复的 SzRSQL 通道真连闭环，`docs/assessment/2026-11-13-szrsql-delegate-recheck.md`，audit-verify 0 失败）：`integration_szrsql_matrix.rs` 追加 `matrix_sz_*` 3 测试（upsert EXCLUDED 行为级/PG 表选项忽略契约/FK CASCADE 行为级），套件 18/18 + integration_szrsql 8/8 零回归；实例 release 二进制 @6543 trust。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-13 OceanBase 方言矩阵二波补批（OC1~OC6 × OceanBase CE 4.4.2.1@12881 MySQL 模式，`docs/assessment/2026-11-13-oceanbase-dialect-matrix.md`，audit-verify 0 失败，实施批 8230561d，红队条件 PASS 8bfc163d P0/P1=0）：**sz-orm 方言缺口修复——delegate_dialect_to! 宏补 4 个转发**（build_upsert_on_conflict/build_create_table_with_options/render_table_options/build_add_foreign_key，`packages/sz-orm-core/src/dialect.rs:2147-2172`）——此前委托方言（MariaDB/TiDB/OceanBase/Kingbase/PolarDB/GaussDB/Szrsql）upsert 恒 None/MY7 表选项静默忽略/FK 走 ANSI 默认，影响 7 委托方言族；新增 `matrix_oc_*` 6 测试（引擎身份/DDL 表选项 COLLATION 生效/upsert+IGNORE/U64 顶格+DECIMAL(38,6)+1062/ob_ 变量+HASH 分区表/注入惰性+分页），套件 14/14 全绿（守门探活后）+ 方言单测 264（红队收编 3 个行为级单测）+ MY 矩阵 11 零回归；引擎事实登记（daemon 容器 ~2min 退出循环 restart=always 兜底+守门探活纪律/TEXT 列不可作 PK 1167）；供给边界：Kingbase/Dameng/GBase 人工门槛留待补批；红队 P2-2 处置——G37 脚本 stdout reconfigure UTF-8 修复 Windows GBK 控制台 emoji 假红。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-13 json_extract 列名 quote 横向修复批（12 方言一致化，G-OR1 家族第七次同型收尾，`docs/assessment/2026-11-13-json-extract-quote-sweep.md`，audit-verify 通过 0 失败，实施批 3c2c18ae + 红队条件 PASS 362aa7e6 + 回执 dafc9859）：11 方言 `Dialect::json_extract` 列名裸拼 → `self.quote(column)`（PG 已随 PG 矩阵批修复；委托族经 delegate 宏自动惠及）；定级两档（Oracle/PG 折叠语义真缺陷 + MySQL/SQLite 大小写不敏感防御性一致化——红队真库证伪两形态等价）；**调用方契约变化：json_extract 现接受裸列名方言内 quote，预 quote 传入会双重引号被真库拒绝**（既有调用点已同步）；横向单测 test_json_extract_column_quoting_all_dialects（12 方言 + 首字符引号反向断言 + 委托族抽验）+ G37 增补 JSON 函数面 8 关键词（self-test 10→19，全仓 0 命中）；回归 lib 3285 + PG/SQLite/MySQL 真连 matrix+integration 全绿；红队回执 P1-1 凭据清除（泄露提交未推送远程，轮换由用户决定）；越批登记 json_query.rs 接线 + SqlServer 真库补验。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-13 PostgreSQL 方言矩阵真连验证（PG1~PG7 × PostgreSQL 18.4@5432 宿主实例，`docs/assessment/2026-11-13-pg-dialect-matrix.md`，audit-verify 24 通过 0 失败）：新增 `integration_pg_matrix.rs` 20 测试（PG1 标识符——大小写保留语义对照/63 上限/alter 三臂全 quote+FK 行为级 / PG2 RETURNING 全家 / PG3 Upsert EXCLUDED 行为级+DO NOTHING 约束推断 / PG4 NUMERIC 38 位 BigDecimal 通道无损（证实 R2 通道必要性——TEXT 兜底被 NUMERIC 拒）+JSONB/@>/TEXT[] / PG5 IF NOT EXISTS 幂等+CONCURRENTLY 事务内真库拒绝探针+部分/表达式/GIN / PG6 CTE builder 递归+非递归参数顺序证明+DISTINCT ON/窗口函数/FETCH FIRST / PG7 三值 NULL/空串≠NULL/除零 22012/aborted 25P02/FOR UPDATE+SKIP LOCKED 行为级/LISTEN+NOTIFY 行为级/FTS to_tsquery 真库命中）+ **sz-orm 方言缺口 0 处**（五批 quote 横向修复已系统性覆盖 PG 生成面，G37 0 命中）+ 引擎特有登记 4 项（CONCURRENTLY 事务禁区/Value::Array→PG 数组 TEXT 兜底边界/SKIP LOCKED 可透传/DISTINCT ON 经 select_expr）；矩阵 20/20 全绿 + integration_pg 22 + szrsql_matrix 15 + szrsql 8 零回归（七方言委托族基准）；既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-13 容器化缺失实例供给 × 兼容方言族矩阵验证（MZ-* × Docker 6 实例：MSSQL 2022 CU28@1433/MariaDB 11.8.9@3326/TiDB v8.5.1@4400/ClickHouse 26.10.3.7@9004/DB2 Community@55000/openGauss 6.0.0@15433——宿主 5433 被 szrsql_soak 常驻占用改映射，`docs/assessment/2026-11-13-container-dialect-matrix.md`，audit-verify 22 通过 0 失败，测试落点 commit cc29f8a6 hunk 级隔离收纳）：既有 `integration_<db>.rs` 各追加 4 个 `matrix_mz_*` 共 24 测试全绿（MSSQL 12/MariaDB 11/TiDB 11/ClickHouse 11/DB2 15/openGauss 7 passed，既有项零回归）+ **sz-orm 方言缺口 0 处**（六家族委托选择全部真库验证正确，G37 0 命中）+ 引擎/环境特有登记 9 项（MSSQL OFFSET 须 ORDER BY——生产面 requires_order_by_for_pagination 守卫已覆盖/MariaDB SEQUENCE+RETURNING 引擎扩展不反转委托+CHECK 4025 真执行/TiDB FK v6.6+ 真执行 1452+AUTO_RANDOM/CH default_table_engine=MergeTree 契约修正+MySQL 协议通道不接受 prepared 绑定参数/DB2 IDENTITY 双通道+大写折叠——真库断言经容器内 CLP（无 Rust 驱动为项目约束）/openGauss nextval 须字面量+SHOW extended protocol 空返回）；二波（OceanBase/PolarDB/Kingbase/Dameng/GBase）留待补批；**第 5 环红队独立复核无条件放行**（回执 `docs/assessment/2026-11-13-container-dialect-matrix-redteam-review.md`：A~F 全 PASS + 负向验证错凭据全红证明真连 + DB2 CLP 独立复现 + P0/P1=0，P2×2 已处置——复跑 env 口径补入报告 + DB2 CLP 证据附档 `2026-11-13-container-dialect-matrix-db2-clp-evidence.md`）；登记入 [Unreleased] 待下版发布。2026-11-13 SQLite 方言矩阵真连验证（SQ1~SQ7 × rusqlite/sqlx 捆绑 libsqlite3-sys 0.30.1 = SQLite 3.46.0，内存库免 env 无条件必跑，`docs/assessment/2026-11-13-sqlite-dialect-matrix.md`，audit-verify 0 失败）：新增 `integration_sqlite_matrix.rs` 10 测试（STRICT/RETURNING 回填/IS NOT DISTINCT FROM/三种 quoting/Upsert 家族含 OR REPLACE 删后插探针/WITHOUT ROWID last_insert_rowid 失效探针/PRAGMA 面/类型亲和性/FTS quote 真库命中/SQLITE_BUSY 双连接）+ **sz-orm 方言缺口 0 处**（FTS quote/ON CONFLICT/concat 生成面真库验证无缺口，G37 0 命中佐证）+ 引擎事实登记（**bundled 默认 foreign_keys=ON**——`-DSQLITE_DEFAULT_FOREIGN_KEYS=1`，非 bundled 仍默认 OFF 需显式开启；WITHOUT ROWID 主键回填必须走 RETURNING）；矩阵 10/10 全绿 + integration_sqlite 25 项 + sq_differential 8 项 + duckdb 7 项零回归。既有 10.13.4 已发布面不受影响，登记入 [Unreleased] 待下版发布。2026-11-12 MySQL 方言边界能力补齐（MY7~MY10 × 宝塔 MySQL 8.0.29@8802，`docs/assessment/2026-11-12-mysql-dialect-boundary.md`，实施批 5161cdcf+27be39db，红队放行阻断 0/建议 5 全采纳）：B1 建表表选项（TableOption+build_create_table_with_options，information_schema 实测 ENGINE/COLLATION 生效）+ B2 外键动作（ForeignKeyDef+build_add_foreign_key，validate_fk_action 首次接线方言生成面，CASCADE 行为级证明）+ B3 全文检索三模式（FullTextMode+full_text_search_mode，NL/BOOLEAN/QE 真连）+ B4 QueryBuilder CTE builder（with_cte/with_recursive_cte，CTE 参数先于主查询绑定，递归树行为验证）+ S4 裁定（where_in Null=ANSI 正确语义不改码，空切片 IN () 边界登记）；全部纯新增零破坏，矩阵 11/11 全绿、lib 3279 全过，修复入 [Unreleased] 待下版发布。2026-11-12 MySQL 方言矩阵真连验证（MY1~MY6 × 宝塔 MySQL 8.0.29@8802，`docs/assessment/2026-11-11-mysql-dialect-matrix.md`，实施批 206f562，红队放行）：新增 `integration_mysql_matrix.rs` 7 测试 + 三缺口修复（G1 where_eq(Null)→IS NULL 四渲染路径 / G2 AddIndex/DropIndex/FK 约束名 quote + ClickHouse 同类 / G4 quote_checked 方言感知上限 MySQL 64），矩阵 7/7 全绿 + integration_mysql 25 项无回归 + lib 3272 全过；既有 10.13.4 已发布面不受影响，修复入 [Unreleased] 待下版发布。2026-11-12 Oracle 方言矩阵真连验证（OR1~OR6 × Oracle 26ai Free Release 23.26.3.0.0@1521/freepdb1，`docs/assessment/2026-11-11-oracle-dialect-matrix.md`，实施批 8a83ed3a~c5ed06a5，红队初裁 FAIL→回执修复 4d30e1c9 后条件 PASS）：新增 `integration_oracle_matrix.rs` 19 测试（OR1 空串即 NULL 含 ORA-01400 NOT NULL 拒绝 / OR2 大小写折叠 + 128 字节上限 / OR3 RETURNING INTO 回填 + ORA-32795 对照 / OR4 OFFSET/FETCH 成对 + 默认 NULL 序 / OR5 NUMBER 30 位无损 + CLOB/RAW/TIMESTAMP / OR6 DDL 隐式提交探针 + 23ai FROM-less SELECT 假设修正）+ G-OR1 缺口修复（OracleDialect AddIndex/DropIndex/FK 全 quote，真库 ORA-00904/00936 证据链，commit a37937a8），矩阵 19/19 全绿 + integration_oracle 10 项零回归；与 MySQL 批同型 G2 缺口各自独立发现、hunk 级提交隔离；2026-11-12 Oracle 方言边界能力补齐（OR7~OR10 × Oracle 26ai Free@1521/freepdb1，`docs/assessment/2026-11-12-oracle-dialect-boundary.md`，实施批 0dad820b~119ad4c2，红队 PASS P2×3 全处置 143a334）：对 MY7~MY10 新 API 做 Oracle 对称真连验证（OR7 表选项默认忽略契约 / OR8 外键动作行为级矩阵——CASCADE/SET NULL 真连证明 + ON UPDATE 全拒 ORA-02000 + SET DEFAULT ORA-03001 / OR9 CONTEXT SYNC (ON COMMIT) 全文检索 Boolean 操作符行为级 / OR10 CTE 非递归真连 + 绑定序契约）+ 双缺口修复（G-OR9 full_text_search 列名 quote / G-OR10 recursive_cte_keyword 方言感知——trait 默认 RECURSIVE、Oracle 覆写空串、delegate 宏显式转发），矩阵 24+2+10 全绿零回归 + lib 3282 全过；既有 10.13.4 已发布面不受影响，修复入 [Unreleased] 待下版发布。2026-11-12 FTS 列名 quote 横向修复批（12 方言一致化，`docs/assessment/2026-11-12-fts-quote-sweep.md`，实施批 58a71b7c/2564a43/5f80eb8/0b85758，红队 PASS P2×1 处置 9db0133）：11 方言 full_text_search（+MySQL full_text_search_mode）列名裸拼 → 逐方言 quote（G-OR1→G2→G-OR9 后第四次同型发现横向收尾）+ 新增横向单测 test_fts_column_quoting_all_dialects（12 方言混合大小写列逐字节）+ PG 行为级真连测试（titleText 列命中 2 行）；真连覆盖：PG 21/21 + MySQL matrix 11/11 + Oracle matrix 24/24 零回归 + lib 3283 全过；越批登记：其余方言 AddIndex cols.join 裸拼下批横向扫描。既有 10.13.4 已发布面不受影响，修复入 [Unreleased] 待下版发布。2026-11-12 ALTER INDEX/FK quote 横向修复批二（8 方言，`docs/assessment/2026-11-12-alter-index-fk-quote-sweep.md`，实施批 0554331/c544901，红队 PASS 有条件→回执处置后无条件）：PG/SQLite/SqlServer/Snowflake/DB2/Informix/SapHana/Firebird 八方言 AddIndex/DropIndex/FK 约束名 quote（G-OR1 同型第五次横向收尾）+ **红队 R-2 深挖修复** Informix/SapHana/Firebird FK 臂前在无名非法 DDL（补约束名）+ 横向单测 8 方言三臂逐字节 + PG 行为级真连（pg_indexes 往返/保留字列/FK CASCADE）；真连覆盖 PG 22/22 + MySQL 11/11 + Oracle 24/24+10/10 零回归 + lib 3284 全过；AGENTS.md 自测计数勘误 13/13→15/15（红队 R-3）。既有 10.13.4 已发布面不受影响，修复入 [Unreleased] 待下版发布。既有 10.13.4 已发布面不受影响，修复入 [Unreleased] 待下版发布。v10.13.3（（2026-11-10 经 crates.io API 逐包核实：**69 个库包 + cli 全部同步到 10.13.3**，`sz-orm-js`/`sz-orm-python` 走独立 0.1.0 版本线，examples 不发布；1.0.0 首发于 2026-07-23）。v10.13.3 发布 FIX-1（typed_ast Concat SQLite 分支 CONCAT→||，三方对拍发现）+ 矩阵测试 M4/M9 复活（szrsql 上游 9 项 UP-1~UP-9 全部修复 + DISCARD ALL 会话重置均已实现，经 sz-orm 侧真连复验；RESET [ALL|name] 亦已闭环——`239e1502` 实现，旧复测系旧二进制所致，见 `eafd3e80` 回执）。v10.13.2 新增 SzRSQL 数据库支持——`DbType::Szrsql` + PG 方言族委托 + `szrsql://` scheme + 8 项真连集成测试（详见 CHANGELOG.md 与 `docs/assessment/2026-11-08-szrsql-integration.md`；同日遗留 6 项收口复测：SAVEPOINT/游标/ALTER/SCRAM 全通，COPY/NOTIFY 为 szrsql 上游帧语义差异）。v10.13.2 追加评测（2026-11-09）：M1~M9 矩阵差分（9 项 UP-x 上游缺陷，P0×2 上游已修复）+ 三方对拍×SQLite（szrsql 零新增缺陷 + FIX-1 Concat SQLite→|| + SQLite 引擎版本事实 D-3），报告 `docs/assessment/2026-11-09-szrsql-matrix-differential.md` 与 `2026-11-09-sq-tripled-differential.md`，均六环闭环。2026-11-09 全功能矩阵差分评测（M1~M9 × PG18 双库对拍，`docs/assessment/2026-11-09-szrsql-matrix-differential.md`）：新增 `integration_szrsql_matrix.rs` 15 项矩阵测试（12 真连过 + 3 上游缺陷留档）+ kill_recover 池故障恢复测试；迁移锁探测失败降级修复（Szrsql 缺 advisory lock 不再阻断 migrate）；发现 szrsql 上游 P0×2（RR/SERIALIZABLE 非真快照、IS [NOT] DISTINCT FROM 误裁列）+ P2×2 + P3×5，反馈提示词已生成；第 5 环红队复核通过放行（`docs/assessment/2026-11-09-szrsql-matrix-redteam-review.md`）；上游 9 项修复闭环复测 9/10 PASS（`docs/assessment/2026-11-09-up-fixes-closure-retest.md`：DISCARD 维持上游缺口，m8b_lastval 断言更新为 PG 正序语义转绿，matrix 套件 14+1）；`sz-orm-js`/`sz-orm-python` 走独立 0.1.0 版本线，examples 不发布；1.0.0 首发于 2026-07-23）。v10.13.1 为红队渗透测试评测加固版（2026-10-31 评测 → 2026-11-01 发布，详见 CHANGELOG.md 与 `docs/assessment/2026-10-31-pentest-review.md`；v10.13.0 架构评测路线图执行 + 全量发布；v10.12.0 性能+稳定性深化：连接池自适应调优 + 查询计划缓存增强 + 故障恢复加速；v9.4.0 审计修复闭环：G7 缓存收益测试模型修正 + G22 覆盖率 94.7% + 23 关门禁全部通过；v9.3.0 安全加固深化：SingleFlight 缓存击穿防护 + 事务 panic 安全回滚 + 52 测试；v9.2.0 覆盖率战役：829 新增测试 + Oracle XE 21c 集成 + 安全审查修复；v9.1.0 覆盖率提升：240 新增测试 + AnyConnection 委托修复；v9.0.0 覆盖率战役 M1~M21：361 新增测试 + 连接池 known_good 快速路径引入后经审计撤销 + reap_idle 选择性回收 + Value clonecheap + 工作空间版本升级；v8.8.0 连接池优化 + 精确容量估算 + BatchSizeAdvisor + crates.io 全量发布 8.8.0；v8.7.0 真实质量基线采集：覆盖率 88.59% + 杀率 100% + 四数据库基准 8/8 PASS；v7.3.0 性能极致优化 + 企业级高可用 + AI 深度集成 + 生态扩展完整交付：28 个任务，187 个新增测试，10 个 feature gate）
- 深度差分推进队列（2026-11-18~21 用户裁定「对拍深度不够」后开启）：szrsql M1~M9 深度模板镜像 13 引擎——MySQL 17/PG 26/SQLite 16/MSSQL 18/MariaDB 13/TiDB 13/CH 13/DB2 21/openGauss 13/Oracle 28/Dameng 12/Kingbase 13/GBase 11 + szrsql 自身 SZ11~13；**独立红队复核条件放行（2026-11-21 回执 c780f69a，P0=0/P1=0/P2=3 已处置/P3=7 已勘误）**；szrsql 上游缺陷/回归 4 项留档（LEFT JOIN COUNT NULL 计 1 新缺陷 + SZ1/SZ4 扩展协议参数替换与 DROP 可见性延迟两根因，简单协议探针通过证明核心语义正确）
- 外部生产试点：sz-pay 项目（`E:\vue\test\sz-pay\server\sz-rust`）已使用 sz-orm-core/sqlx/config/auth/macros/queue 6 个包
- 约束：任何 WHERE 条件必须参数化（`where_eq`/`or_where_eq` 等），`where_cond`/`or_where` 已标记 deprecated；默认禁止 `SELECT *`；N+1 防护：编译期 `#[detect_n_plus_one]` 静态检测（n1-lint）+ 运行时 `N1QueryDetector` 检测组件（需手动接入，未自动拦截）。

## 工程化审查规范

**每次开发必须严格遵守** [docs/sz-orm-engineering-practices.md](docs/sz-orm-engineering-practices.md)，核心要点：

### ADR-0001（铁律）

**严禁下游项目修改上游 sz-orm / sz-rust 仓库的任何文件。** 任何改动必须通过 PR 贡献到上游。违反此原则会导致审计记录与事实不符，直接红牌拒绝入库。

### 门禁清单（提交前必过）

> 核心 25 道见下表；增强门禁（26~34）由 `scripts/run-gates-v10120-server.sh` 执行，编号以该脚本为准（2026-10-28 编号统一：文件名编码/文档版本/生成器产物由 26/27/28 改为 32/33/34，消除重号）。

| # | 门禁 | 命令 |
|---|------|------|
| 1 | fmt 格式检查 | `cargo fmt --all -- --check` |
| 2 | check 编译检查 | `cargo check --workspace --all-targets` |
| 3 | clippy 静态分析 | `cargo clippy --workspace --all-targets -- -D warnings` |
| 4 | test 单元/集成测试 | `cargo test --workspace` |
| 5 | doc 文档构建 | `cargo doc --workspace --no-deps --all-features` |
| 6 | audit 安全审计 | `cargo audit` + `cargo deny check` |
| 7 | integration 真实服务集成 | `cargo test --workspace -- --ignored` |
| 8 | 禁止占位实现 + unsafe 合规审计 | `grep -rn 'todo!\|unimplemented!\|unreachable!' --include='*.rs'` + `scripts/check-unsafe-audit.py`（v10.13.0 起双口径 SAFETY：块级 `// SAFETY:` 或函数级 `/// # Safety`，皆缺才红牌；L-3 裁决落地） |
| 9 | SQL 注入扫描 + 自测 | `scripts/check-sql-injection-auto.py`（v8.5.0 自动化审查引擎，7 规则 R1-R7；v10.13.0 起支持 `#[cfg(test)]` 内联测试上下文感知 + push_str 插值参数收紧，实测 46/46 Safe、--strict 通过；自测脚本 `scripts/test_check_sql_injection_auto.py` 15/15 通过（2026-11-12 红队 R-3 勘误：原 13/13 系旧文），**v10.13.0 起并入关卡 9**——扫描器自测必须随门禁执行） + `scripts/check-secrets.py` 凭据扫描（H-3 整改） |
| 10 | Feature 全组合编译 | `cargo check --workspace --all-targets --all-features` |
| 11 | 上游仓库未修改检查 | `git diff --name-only HEAD`（ADR-0001） |
| 12 | 文档与代码一致性检查 | `python scripts/check-doc-consistency.py`（2026-11-25 起含**知识图谱新鲜度**：`docs/knowledge-map.json` 与生成器 `scripts/generate-knowledge-map-json.py --check` 输出不一致即红牌——Cargo members/内部依赖、DbType 方言、门禁表、ADR 任一变化后必须重跑生成器刷新图谱） |
| 13 | 审计证据验证 | `bash scripts/audit-verify.sh <审计报告.md>`（2026-11-02 fail-closed：`docs/assessment/` 活跃报告零可校验引用默认红牌；`archive/` 归档报告与 `*-prompt/verification-spec` 豁免——39 份零证据历史报告已机械归档至 `docs/assessment/archive/`，见 legacy-citation-ledger 附录 A 处置记录） |
| 14 | 文档同步更新检查 | `python scripts/check-doc-sync.py --diff HEAD`（`doc-sync-rules.yaml` 规则 11：Cargo members/依赖、db_type.rs 方言、docs/adr 变更 → `docs/knowledge-map.md` 必须同步） |
| 15 | 幻影交付检查 | `python scripts/check-phantom-delivery.py`（双模式：①符号断言 PHANTOM-1 零调用符号，任何一项存在即失败；②接线断言 W1~W2 模块内接线函数体级验证；③PHANTOM-2 门控未启用为警告。接线规范：跨文件接线→符号断言自动变绿；同文件接线→登记 WIRING_ASSERTIONS 表）。PHANTOM-2 支持豁免登记（PHANTOM2_EXEMPT 表，2026-10-28 P2-2）；新 feature 默认必须登记豁免理由或由成员启用 |
| 16 | 语义反模式扫描 | `python scripts/check-semantic-patterns.py`（无效递增/丢弃检查结果/释放路径空操作等；2026-08-13 已抓出 2 处真实 bug：quota 只增不减、QueryStats 参数错位） |
| 17 | 架构一致性扫描 | `python scripts/check-architecture.py`（概念重复实现/依赖白名单/孤儿包；豁免登记：bloom_filter 双实现——dist_cache 击穿守卫 vs warmup 穿透过滤，合并列为阶段 3 架构债） |
| 18 | 度量真实性扫描 | `python scripts/check-metrics-real.py`（README/README.zh 数字声称 vs 源码统计，--fix 自动修正；数字禁止手写；2026-10-25 扩展：feature 总数 + 双语 README + 英文 Total 行纳入比对） |
| 19 | 发布一致性扫描 | `python scripts/check-publish-consistency.py`（版本声明一致性；豁免：sz-orm-python/js/graph 独立 0.1.0 版本线；2026-10-27 扩展：`--check-crates-io` 可选远程校验 README 声称的 crates.io 版本是否已发布，网络不可用时自动跳过） |
| 20 | 变异测试杀率 | 三口径（2026-11-16 重定义，依据 2026-11-16 runner 实测节奏算术，报告 §九）：**A. 发布 diff 变异（主门禁）** `bash scripts/collect-mutation-linux.sh --diff-ref <上个发布 tag> --fail-under 70`（分钟级，每次发布必跑）；**B. 模块滚动全量** `--modules dialect,query,pool`（数小时/批，纵深层滚动覆盖 core 大模块）；**C. 全包全量** 仅 sqlx 可行（887 变异体 94min 实测杀率 43.9%，2026-11-16），core 11725 变异体 ×10min/个 ≈ 12 天+ 禁用单次全量（先以 `--modules` 分批）。cargo-mutants 27.1.0 Windows tmp 竞态 bug：self-hosted Windows runner 须 `--jobs 2`。日常门禁仍用 `bash scripts/collect-mutation-diff.sh`（`--in-diff` 分钟级）。跨包核心逻辑（如 pool 回归测试在 sz-orm-sqlx）需加 `--test-package` 消除变异盲区 |
| 21 | 安全攻击测试 | `cargo test -p sz-orm-auth --test security_attacks && cargo test -p sz-orm-crypto --test kat && cargo test -p sz-orm-core --features multi-tenant-enhanced --test security_attacks`（JWT 伪造/过期/弱密钥 + 密码学 RFC/NIST 向量 KAT + 租户越权/注入向量；并发正确性：bloom 多线程不漏判测试——loom 模+型检查因 RUSTFLAGS 污染依赖树不可行，2026-08-14 评估记录）+ v4.9.0 OWASP Top 10 完整覆盖渗透测试套件（`--features owasp-pentest-suite`，v10.13.0 实测：门控测试 49 个/9 文件，文件名含 owasp/csrf/xss/file_upload/race/ssrf 的相关测试共 145 个，覆盖 A01~A10 + XSS/CSRF/文件上传/竞态；A06 脚本 `scripts/owasp_a06_vulnerable_components.ps1`） |
| 22 | 覆盖率门禁 | `bash scripts/collect-coverage-linux.sh --fail-under 60`（v8.6.0 CI/CD 自动执行，cargo-llvm-cov 对全工作空间行覆盖率，< 60% 失败；CI/CD coverage job 阻断 PR；实测数据采集日期 2026-09-23） |
| 23 | 未用依赖扫描 | `python scripts/check-unused-deps.py`（cargo-machete，警告级；feature 门控误报登记 `[package.metadata.cargo-machete] ignored`） |
| 24 | 示例清单同步检查 | `python scripts/check-examples-readme.py`（2026-10-25 产品评测修复：README Examples/示例 表格必须与 examples/src/bin/ 实际 bin 双向一致——文档引用幽灵示例或新增示例未登记均红牌） |
| 25 | 文档代码可编译性检查 | `python scripts/check-doc-code-compiles.py`（2026-10-27 UXR 评测 R1 新增：静态扫描 README/quickstart/使用指南/迁移指南中 rust 代码块——校验代码块引用的 core 方法/派生宏是否存在、`fn main()` 无 Result 却用 `?`、`select()` 返回 Result 未解包即链式调用等常见"照抄编译不过"陷阱；文档示例代码与源码 API 脱节时红牌；自测：`python scripts/test_check_doc_code_compiles.py`） |
| 26 | CI 与 deny.toml ignore 一致性 | `python scripts/check-ci-deny-sync.py`（2026-10-27 安全评测 M-1 防复发：CI 工作流 cargo-audit `--ignore` 集合必须与 `deny.toml [advisories].ignore` 完全一致，防止"登记豁免但 CI 假红/漏检"漂移） |
| 27 | 门禁脚本自检 | `python scripts/check-gate-scripts.py`（2026-10-27 安全评测 M-4 防复发：扫描门禁脚本自身的硬编码 PASS、`\|\|` 假 PASS，并校验关键安全辅助脚本（G9 自测/secrets/unsafe 审计/26/27/28 门禁）均已接入） |
| 28 | 安全文档版本一致性 | `python scripts/check-security-doc-version.py`（2026-10-27 安全评测 M-5 防复发：`docs/Security.md` 版本头必须与 `workspace.package.version` 一致） |
| 29 | 幻影测试引用检测 | `python scripts/check-test-symbols.py`（2026-10-27 安全评测 H-2 防复发，警告级：检测测试断言 `detected_patterns`/规则名时引用了对应包 src/ 中不存在的标识符字符串） |
| 30 | 幻影测试扫描 | `python scripts/check-phantom-tests.py`（2026-10-27 SDET 评测新增：P1 同表达式互斥或/ P2 双字面量断言/ P3 测试函数零断言/ P5 差分命名规范 为硬规则；P2b/P4/P6 为软提示。验收：能命中历史样本——`dialect_advanced_test` 永真断言、`multi_tenant_security_test` 字面量比较、`smallstring_differential` 名义差分；自测 `tests/test_check_phantom_tests.py`） |
| 31 | CI 阻断语义审计 | `python scripts/check-ci-blocking.py`（2026-10-27 SDET 评测新增：任何 `continue-on-error` job 必须登记在 `EXEMPT_JOBS` 豁免表，否则红牌；fail-closed。自测 `tests/test_check_ci_blocking.py`） |
| 32 | 文件名编码合法性 | `python scripts/check-filename-encoding.py`（2026-10-27 UXR 评测第三轮新增，2026-10-28 由 26 改号：遍历仓库检测乱码文件名——含 U+FFFD 替换字符、`_md` 结尾丢失扩展名、非 ASCII 名无法按 UTF-8 无损解码均红牌，防止中文文档链接在 GitHub 上 404） |
| 33 | 文档版本声明一致性 | `python scripts/check-doc-version-consistency.py`（2026-10-27 UXR 评测第三轮新增，2026-10-28 由 27 改号：扫描 README/README.zh/使用指南/学习路线图/AGENTS.md 的"当前版本声明"行（顶部版本/徽章/适用版本/当前工作空间版本/当前代码版本），与 workspace 版本不一致即红牌；历史版本日志与迁移指南等标注历史性的文档不在检查范围） |
| 34 | 代码生成器产物编译验证 | `python scripts/check-generated-code-compiles.py`（2026-10-27 UXR 评测第三轮新增，2026-10-28 由 28 改号：调用 CLI `make:model` 生成 5 种主键类型（i64/u32/u64/String/uuid）的模型产物，在临时 crate 中 `cargo check` 编译验证，防止生成器产出引用不存在宏/私有模块的坏代码；cargo 不可用时跳过） |
| 35 | 文档链接健康检查 | `python scripts/check-doc-links.py`（2026-10-30 TW 评测收尾新增：遍历根 README×3/CHANGELOG + docs 根/adr/migration/assessment/delivery 共 265 份核心文档的相对链接，剥离 `#anchor` 与代码块围栏，目标文件不存在即红牌，防止死链复发；含 `--self-test`） |
| 36 | CHANGELOG 版本线一致性 | `python scripts/check-changelog-consistency.py`（2026-10-30 TW 评测收尾新增：解析 `## [x.y.z]` 版本头，校验 semver 合法性、无重复版本、最新版本 == workspace 版本、日期沿文件从新到旧（补录/推断区间豁免）；含 `--self-test`） |
| 37 | dialect DDL/FTS 裸标识符检测 | `python scripts/check-dialect-ddl-quoting.py`（2026-11-12 ALTER INDEX/FK quote 批二 §7 遗留项 2 落地：quote 类缺口 5 批真连发现史（G-OR1/MY G2/G-OR9/FTS 批/批二）+ R-2 无名 DDL 变体固化为机器门禁——Q1 `ADD CONSTRAINT FOREIGN KEY` 无名形态零容忍 + Q2 敏感模板（CREATE/DROP INDEX、ADD CONSTRAINT、FOREIGN KEY、REFERENCES、CONTAINS/CONTAINING/MATCH/to_tsvector/position/ILIKE/LIKE）裸标识符参数检测；安全赋值链判定（quote/escape_string）+ `quote-gate-safe` 行内豁免登记制（同 G15/G17 豁免语义）+ 注释剥离防误报；自测 10/10（5 历史缺口形态必命中 + 5 已修复形态必不命中）；含 `--self-test`） |

### 五维审查（每次 PR 必做）

正确性 → 可读性 → 架构 → 安全性 → 性能

### AI 辅助开发 13 条硬约束

1. 禁止占位实现（todo!/unimplemented!/unreachable!）
2. 强制参数化查询（禁止 SQL 字符串拼接）
3. API 兼容性（签名变更必须同步更新所有调用方和测试）
4. 五维审查必过
5. unsafe 零容忍（必须有 // SAFETY: 注释）
6. 禁止 mock 逃逸
7. 门禁前置（主动运行 gate.ps1）
8. 跨平台意识
9. Feature 隔离
10. 教训记忆（阅读防御追溯表）
11. 禁止幻影交付：宣称"自动/强制/默认/集成"的能力必须附生产调用点证据（file:line）；"模块存在 + 测试通过"≠"已交付"（门禁 15）；feature gate 无启用点时文档必须用"提供 X 组件（需手动接入）"措辞，禁止用"强制执行/自动注入/自动拦截/启动预热/默认生效"等集成语义描述零调用模块（依据 2026-08-13 审计：docs/assessment/2026-08-13-production-zero-call-audit.md）
12. 禁止幻影测试（v10.0.0 审计新增）：测试必须验证行为副作用，不能只验证初始值/配置值；禁止 `let _result = ...` 丢弃操作结果；禁止永真断言（如 `confidence >= 0.0`）；新增配置类型必须在同一 PR 中添加生产消费点（Pool::new() 读取 config 创建组件 + getter 方法）；修复模式：Pool 添加 `Option<Arc<Component>>` 字段 → `Pool::new()` 根据 `config.enabled` 创建 → 添加 getter → 测试通过 getter 验证行为
13. 每次会话必须自动提交（2026-10-29 新增）：完成一个自洽任务单元后立即 `git add` + `git commit`（conventional commit 风格，附验证输出），**禁止跨会话累积未提交变更**；提交必须可编译（连带依赖文件如 Cargo.toml 的依赖新增）；不打包并行会话的半成品改动；提交后 `git status` 只应剩余有意留给其他会话的文件

### 审计合规铁律（生死线）

**任何审计/审查结论必须附带可验证的代码证据：**

- ❌ 禁止：`已修复`、`应该没问题`、`参见其他文档`
- ✅ 必须：`[packages/sz-orm-core/src/query.rs:127](file:///.../query.rs#L127) 已修复，cargo test 输出：43 passed`
- 每条结论必须有 `file:line` 证据，且该文件行必须真实存在
- 修复后必须运行 `cargo test` 并附输出，禁止未验证即标记 ✅
- 多项修复必须逐项验证，禁止批量声称"全部通过"
- 违反本条视为审计无效，必须重新执行

**审计后必须运行验证脚本：**

```bash
# 验证审计报告中所有 file:line 引用是否真实存在
bash scripts/audit-verify.sh <审计报告.md>
# 或 Windows：
.\scripts\audit-verify.ps1 <审计报告.md>
```

脚本会逐项验证报告中所有 `file:line` 引用：
- ✅ 文件存在且行号在范围内
- ❌ 文件不存在或行号超出范围（编造证据）

### 评测交付闭环链条（硬性，2026-11-04 起）

**所有评测批次（`docs/assessment/` 下报告）必须按以下六环闭环交付，每环留证据锚点，禁止跳环：**

1. **实施提示词**：落盘 `docs/assessment/<日期>-<标题>-prompt.md`，含可直接复制给新会话的完整提示词 + 评测维度 + 方法 + 输出要求 + 文档登记要求；
2. **报告**：落盘 `docs/assessment/<日期>-<标题>.md`，每条结论附 `file:line` 证据（遵守审计合规铁律），「建议」与「缺陷」分开，不混建议为缺陷；报告完成后必须运行 `audit-verify` 自证并附输出；
3. **实施批**：报告分级改进清单中可编码项全部落地，附 commit hash + 测试套件输出 + 门禁退出码；
4. **复评**：实施后对评分维度逐条复评，附变化依据；**自评有漂移风险，复评分数必须经独立机械验证**（按维度逐条 grep 证据 + 跑测试套件拿 EXIT 码 + 运行 audit-verify）；
5. **红队独立复核**：由独立 Agent（`background-task` 启新 session，非报告作者）对实施批做红队复核，发现的真实缺陷计入回执；复核者与实施者不得同一 session；质量官智能体（sz-orm-qa）拥有最终否决权；
6. **登记**：CHANGELOG.md 版本条目 + AGENTS.md「已发布」行更新 + `git commit`（conventional commit，附验证输出），三件齐备。

**反纪律**：
- 禁止"文件存在即完成"——报告落盘 ≠ 评测完成（与硬约束 11「禁止幻影交付」协同）；
- 禁止自评未经独立机械验证就标记闭环（与审计合规铁律协同）；
- 禁止复评分数无依据跳变——每分变化必须附 grep 证据或测试 EXIT 码。

**与现有机制的关系**：六环是**流程规范**（防跳环），36 道门禁是**质量门禁**（防缺陷），两者互补；六环不替代门禁，门禁不替代六环。历史评测报告（2026-11-04 前已落盘者）不追溯适用六环，但新发起的评测批次必须遵守。

## 编译时 SQL 验证（db-verify feature）

sz-orm-macros 提供 `query!` 宏，支持连真 DB 验证（类似 SQLx 的 `query!` 宏）：

```bash
# 启用连真 DB 验证（支持 MySQL/PostgreSQL/SQLite/SzRSQL）
export DATABASE_URL="mysql://root:test123@127.0.0.1:3306/sz_orm_test"
export SZ_ORM_QUERY_VERIFY=1
cargo build --features sz-orm-macros/db-verify
```

- 默认仅语法校验（`validate_sql_content`）
- 启用 `db-verify` feature + `SZ_ORM_QUERY_VERIFY=1` 后，编译时连真 DB 执行 `EXPLAIN` 验证
- 支持 MySQL（`EXPLAIN`）、PostgreSQL（`EXPLAIN`）、SQLite（`EXPLAIN QUERY PLAN`）
- SzRSQL（`szrsql://` scheme，v10.13.3+）：识别为 PG 方言族并复用 `EXPLAIN` 路径；DSN 内部改写回 `postgres://` 直连（szrsql pgwire v3.0 兼容 PG 引擎，见 `DbType::Szrsql`）

## 质量官智能体（sz-orm-qa）

**系统提示词**：
```text
你是 sz-orm 项目的首席质量官（CQO），专注数据访问层健壮性。
工作流（严格顺序）：
1. 执行 SQL 生成变异测试。
2. 执行结果集差分测试。
3. 执行池混沌测试。
4. 执行 API 反向审查。
任一环节红牌即生成《阻断报告》并拒绝入库。
你拥有最终否决权。
```

**绑定 Skills**：全部 5 个（mutation-testing / sql-differential / chaos-pool / api-review / shadow-traffic）

## 本机数据库（用于测试和 db-verify）

> 2026-10-28 勘误：本机 MySQL 实为**宝塔 MySQL 8.0.29**（端口 **8802**），非 9.6/3306（3306 被 Docker Desktop 端口代理占用，不可用）；Oracle 实为 **26ai Free**（Release 23.26.3.0.0）。凭据一律经环境变量注入，不入库。

- MySQL（宝塔 8.0.29，端口 8802）：root 密码记录在宝塔面板安装日志 `D:/BtSoft/panel/logs/install/`（搜索"MySQL root 密码"）。运行集成测试前设置 `SZ_ORM_MYSQL_URL`（`root` 用户 + 该密码 + 主机 `127.0.0.1:8802/sz_orm_test`，格式见 integration_mysql.rs 的 `mysql_url()`），密码不入库
- PostgreSQL 18：`postgres://postgres:test123@127.0.0.1:5432/sz_orm_test`
- Oracle 26ai Free：`127.0.0.1:1521/freepdb1`（用户 sz_orm_test，密码经 `SZ_ORM_ORACLE_PASSWORD` 环境变量注入——2026-10-28 P0-3 起凭据不入库；运行前先 `export PATH="/d/oracle/product/26ai/dbhomeFree/bin:$PATH"` 提供 OCI 客户端库，再 `export SZ_ORM_ORACLE_PASSWORD=<sz_orm_test 密码>`；MSSQL 同理用 `SZ_ORM_MSSQL_PASSWORD`）
- SzRSQL（自研，v1.0.0-rc.2，仓库 `D:\www\test\鲜视达\rust\szrsql`，只读——ADR-0001 同样适用）：pgwire v3.0 协议，默认端口 6543。启动：`cargo run -p szrsql-bin -- --port 6543 --auth-mode trust --data-dir <dir>`（trust 仅限本地测试）。sz-orm 集成测试 `integration_szrsql.rs` 经 `SZ_ORM_SZRSQL_URL`（`szrsql://` 或 `postgres://` 均可，指向 6543）注入，未启动自动跳过

### G7 集成测试本机排除清单（2026-10-06 评估更新；初版 2026-09-26 审计核定）

本机**未安装**以下服务且无法便捷安装（无 docker），G7 全量 `--ignored` 运行时按下表排除，全套件在具备服务的 CI 环境仍须执行。2026-10-06 实测更新：**Redis 已就绪**（本机 6379 服务运行中，`integration_redis` 4/4 通过）；**ClickHouse 可经 122 服务器 Docker + SSH 隧道实测跑通（3/3 通过）**，本机无需安装；MSSQL 腾讯云实例已下线（域名 NXDOMAIN），服务器 mcr 镜像大文件拉取网络不可达，本机仅有 LocalDB（命名管道），仍需自备 SQL Server 实例。详见 `docs/assessment/2026-10-06-local-integration-services-evaluation.md` 与隧道实测记录 `docs/assessment/2026-10-06-integration-tunnel-verification.md`。

| 套件 | 依赖 | 测试数 | 本机处置 |
|------|------|--------|---------|
| `integration_clickhouse` | ClickHouse MySQL 兼容协议 | 3 | 默认 `--skip clickhouse`；可经 122 服务器 Docker 容器 + SSH 隧道实测（2026-10-06 验证 3/3 通过，见隧道实测记录） |
| `integration_mssql` | SQL Server 2019+ TCP 1433 + SQL 认证 | 8 | `--skip mssql`（腾讯云实例已下线；服务器 mcr 镜像网络不可达；本机仅有 LocalDB 2019 命名管道，不满足 TCP + SQL 认证，需自备实例） |
| `integration_gbase`（真实 DB 部分） | 腾讯云 GBase/SQL Server 实例 | 2 | 凭据已移出源码，需设置 `SZ_ORM_GBASE_HOST/PORT/USER/PASSWORD/DATABASE`，未配置自动跳过 |
| `test_prepared_cache_hit_benefit` / `soak_pool_long_running_steady_state` | 无（时序敏感） | 2 | 高负载机器易误报，单独复跑验证 |

**已就绪（2026-10-06）**：`integration_redis`（本机 `redis://127.0.0.1:6379/0` 与 122 服务器容器 `6380` 端口 SSH 隧道双路径均验证）—— 4/4 通过，从排除清单移除。

已知坑：`cargo test -- --ignored` 会让 rustdoc 尝试编译 ```ignore 标注的示意 doc 块（feature 统一暴露后数量大）；G7 全量跑用 `cargo test --workspace --tests -- --ignored ...` 规避，不可编译的示意文档块用 ```text 标注。

## 质量基线（v8.7.0 实测；v9.0.0 审计复测见下）

> 所有数值均为实测采集，非手写。采集命令和日期见对应报告。

| 维度 | v8.7.0 实测 | 采集日期 | 工具 | 报告 |
|------|------------|---------|------|------|
| 行覆盖率 | **88.59%**（165,009/186,258 行） | 2026-09-23 07:22 UTC | cargo-llvm-cov 0.9.1 | docs/assessment/2026-09-23-v870-coverage-report.md |
| 变异测试杀率 | **100%**（46 killed + 7 timeout / 53 tested） | 2026-09-23 09:30 UTC | cargo-mutants v27.1.0 | docs/assessment/2026-09-23-v870-mutation-report.md |
| 四数据库基准 | **8/8 PASS**（SQLite 2 + MySQL 1 + PG 2 + Oracle 3） | 2026-09-24 | cargo test --features real-bench | docs/assessment/2026-09-24-v870-perf-benchmark-complete.md |
| 集成测试 | **151 passed**（MySQL 28 + PG 23 + Oracle 7 + e2e 93） | 2026-09-23 | cargo test -- --ignored | docs/assessment/2026-09-23-v870-gate-report.md |
| 对比分析 | **无退化**（覆盖率 +1.19%，杀率持平，性能首次采集） | 2026-09-24 | — | docs/assessment/2026-09-23-v870-baseline-comparison.md |

### v9.0.0 审计复测（2026-09-26，worktree 全量 23 关）

| 维度 | v9.0.0 实测 | 采集日期 | 工具 | 报告 |
|------|------------|---------|------|------|
| 单元/集成测试 | **12,830 passed / 0 failed**（478 套件） | 2026-09-26 | cargo test --workspace | docs/assessment/2026-09-26-gate-review-report.md |
| 集成测试（真实服务） | **159 passed**（排除清单外全绿） | 2026-09-26 | cargo test --workspace --tests -- --ignored | docs/assessment/2026-09-26-gate-review-report.md |
| 行覆盖率 | **90.2%**（分支 100%） | 2026-09-26 | cargo-llvm-cov 0.9.0 | docs/assessment/2026-09-26-gate-review-report.md |
| 变异测试杀率 | **75%**（审计改动行 3 killed/4 viable；pool.rs 全文件 333 变异体超会话预算，部分轮 17/24） | 2026-09-26 | cargo-mutants v27.1.0 --in-diff | docs/assessment/2026-09-26-gate-review-report.md |

已知教训：`cargo-mutants --in-place` 被强杀时会把活跃变异体残留在源码中（`/* ~ changed by cargo-mutants ~ */` 标记）——中断后必须 `grep -rln "changed by cargo-mutants"` 检查并 `git checkout` 恢复。

## Legion 增量（v1.5，2026-12-08 补装）

> fd1f40ba 声称本节已装但实际漏装（发现清单 F1），总控启用批补装。write-set 租约门禁=scripts/legion/claim-gate.py（红绿 15 案）。账本：`CLAIMS.md`（租约）+ `docs/通信板.md`（append-only）+ `docs/legion/发现清单.md`（五态）。总控提示词：`docs/legion/总控提示词.md`；哨兵：45min durable cron（`docs/legion/哨兵巡检提示词.md`）。

1. **write-set 互斥**：只修改本会话 CLAIMS 活跃声明 write-set 内文件；提交前 `python scripts/legion/claim-gate.py precommit`；禁 `git add -A`；越界问题走发现清单，不越权自修。
2. **占位先于落盘**：编号类逻辑资源（版本号/批次号 LEGION-N）的占位发生在通信板（竞争者可见的单一事实面），不是合入之时。
3. **派发凭证**：说了不算，句柄才算（子代理 agentId）。禁「继续派发/接下来派发」将来时表述与「无需回复」静默承诺（只许在途态或已挂哨兵时写）。
4. **轮末四态收尾（可复合）**：在途（句柄≥1）／挂起（等待对象+对方唤醒动作）／收官（待派发=0，open 项逐条写**不可行动**原因——「下一轮评估」不合法）／断档（有待派、在途 0、无等待登记=封禁态，禁止）。
5. **轮末四问**（收尾必答，编号列出）：①本轮派了几次（凭证=句柄）②下一次谁、因何叫醒我 ③账本可认领项全量扫过+可并行的派满了吗（单飞只许「可认领项真为零或领地占满+写明不可派原因」）④状态行写进最后一条回复了吗——`轮末状态：在途（句柄 N）`/`挂起（…）`/`收官（待派发=0）`，宿主只把最后一条回复交给钩子。
6. **挂起项旁路化**：待所有者裁决项单独挂账，不冻结其余可派项；全部可派项穷尽后才进入纯挂起态。
7. **授权入账**：所有者全局授权收到当轮即通信板登记+CLAIMS 扩界声明即生效，禁降级为「等逐项立项」。
8. **判定即授权（候选 14，2026-12-09 所有者授权立）**：收编清单/发现清单中已标注「可回收候选」「可代核验」的项，判定条件满足时**当轮判定+当轮执行**（worktree 回收/verified 代登记/代收官），不降级为「等逐棵点名/等其线下轮」——所有者否决权保留（事后 rollback+发现清单登记）。触发实证：三棵净树挂「所有者逐棵确认」导致哨兵多轮「无可派项」+B4 会话挂「下一步」3h 空转。
9. **在途会话活性核验（第 3 问扩容，2026-12-09 立）**：轮末盘点须含活跃会话最后产出时间——超 2 轮哨兵周期无产出且无状态行 → 代收官登记（其最后落库产出即实质收官）+发现清单留痕，禁止「活跃会话挂着不动、账本说没活」并存。
10. **复核换人**：环④复评与环⑤红队执行者≠实施者；**发现登记**：非自身 scope 问题→发现清单五态流转，pending 超 3 天升级所有者（五要素格式）。
9. **并行线规则**：所有新任务由总控线派子代理执行（独立句柄+CLAIMS 租约），不再开游离会话直接改仓；例外=所有者亲令。

### v11.0.0 生产就绪整改复测（2026-12-01，worktree `sz-orm-remediation`，29+1 提交）

| 维度 | 实测 | 命令 | 报告 |
|------|------|------|------|
| 全量测试 | **12773 passed / 0 failed**（451 个测试套件；`sz-orm-python` lib 需 `PYTHONHOME`，单独 39 passed） | `cargo test --workspace` | `docs/assessment/2026-12-01-production-readiness-retest.md` |
| 编译/静态 | `cargo check --workspace --all-targets` 0；`cargo clippy --workspace --all-targets -D warnings` 0；`cargo doc --workspace --no-deps` 0；73/73 包 rustfmt 0 | 同左 | 同上 §3.1 |
| 项目门禁 | G9/G8/G26/G30/G33/G19/G12/G35/G27/**G28** 全 PASS；`cargo deny check` 四项全 ok（13 条公告 → 10 条升级修复 + 3 条可达性登记） | `scripts/check-*.py`、`cargo deny check` | 同上 §3.2、§6.1 |
| 红色复测 | 逐任务非实施者复核：P0 组 PASS；P1 组初评 P1×3 → 已收口后复评 **P0=0/P1=0/P2=2/P3=5** | spawn_agent 独立复核 | 同上 §4 |

原阻断两项已处置：G28 归零（门禁改指仓库根 `SECURITY.md`，版本头补到 11.0.0）；13 条依赖公告 10 条升级修复、3 条附可达性证据登记（cookie 未编译 / dalek、webpki 上游阻塞）。真实库/Redis/NATS/bench/TLS 真握手等未运行场景已在报告 §6.4 登记，不计入通过。

> **会话级熔断三参（v1.10 #49）**：每条线派发批提示词头部必须带 max_turns（默认 30）+ idle_timeout（判最后产出时间非开始时间）+ budget（软警告→总控裁）；未带三参的派发=派发格式违规。触发处置=杀线→EXHAUSED→发现清单登记→红线升级/非红线晨批。

> **L2 轮询 runner 上岗行（2026-12-12 装备批）**：本仓第三层验证面已常驻——计划任务 `szorm-legion-l2-runner`（每 5 分钟省燃间隔，lgj-runner 同款裁决）经无窗 vbs 启动 `scripts/ci/poll_runner.py --once`：fetch origin → 隔离 worktree（ci/worktree）→ `scripts/gate.sh` 13 关全链 → 回执落 `ci/receipts/<sha>.md`（EXIT 码+各关结果+FAIL 轮附脏区清单），AI 自述的「已完成」以此回执为准。单实例互斥（ci/state.lock，O57b 同源）+ 独立 CARGO_TARGET_DIR（D:/cargo-target-l2，磁盘纪律）+ 凭据经 ci/keys.env（gitignore）下发禁硬编码。装备批同轮根修：`scripts/gate.sh` 关卡 1 由 `cargo fmt --all` 改逐包链 `check-fmt-all.sh`（70+ 包 workspace 触发 Windows CreateProcessW 32767 字符上限 os error 206——gate.ps1 已知同根因此前 bash 版漏改，runner 首轮回执实证）。

- **续任门禁（2026-12-13 所有者令「加入硬纪律」；00:42 宿主重启事故立，E52/候选 #105）**：①**投递被拒≠会话死亡**——宿主重启后尚未加载的冷会话收 `SendToSession` 回 `admission=rejected, reason=proto.sessionNotFound`（同一调用方对照实验实锚：热会话 accepted/冷会话 rejected）；被拒先 `ListSessions` 核在册——**在册即未死**，处置=`OpenSession` 加载后重投（间隔≥60s，至多 2 次）；②**仅 `ListSessions` 不在册才允许 `CreateSession` 续任**，且续任后立即 `RenameSession` 并归档旧会话——**硬禁对在册总控新建会话**（实锚：4 次投递被拒→误建 HarUI/sz-orm/dbsyncer 续任→双总控双写）；③宿主重启后首轮必跑 `python -I -X utf8 scripts/legion/host-epoch.py check`——RESTARTED 即执行复活序列（kit `templates/crash-recovery-sop.md` 步骤 0：逐仓唤醒→通知「在途子代理句柄全部改判断档、按账本重派、红线五类只上报」→`ack`）；durable cron 只复活绑定它的那个会话，未绑 cron 的仓靠中央巡检第 0 步（5 轮/日）——**所有者 12-13 裁定不装高频复活 tick**；断言㉘；

> **L2 runner 自愈补丁（2026-12-13 02:2x 接管对账批）**：宿主重启杀 verify 中途轮会残留**未注册孤儿 `ci/worktree` 目录**——`git worktree remove --force` 报 not-a-working-tree 但目录还在，后续 `worktree add` 永远 "already exists"，runner 每 5min rc=1 无回执（01:04~01:44 连续 9 轮实证）。`scripts/ci/poll_runner.py` verify() 已加自愈：remove 失败且目录仍存在 → `rmdir /s /q` 后重 add；02:10 验证轮全链跑通出回执。另登记：**L2 验证轮 FAIL 判读先跑净树 worktree 复验**——fmt 关与主树并发 cargo 操作有资源竞争假红族（F7/F11 同源），runner 验证窗口与主树 cargo 重活互斥为宜。
- **节拍载体硬条款（#125，2026-12-15 所有者亲批「同意」，载体缺位型停摆族根治——market E74 实锚：D2/D4 交付后 8 行 scheduled 等不存在的轮 4.7h）**：A 梯仓（9 仓口径=A 梯 8 仓+dbsyncer）**必须持有自有派发节拍载体**（节拍轮/处置型哨兵任一，间隔 ≤90min 或经所有者裁定的降频档）；缺载体仓=收敛批内补装或挂宿主侧操作单（宿主侧置 enabled 类一键项挂所有者待办总账）；载体在位但「scheduled 等不存在的轮」=伪节拍（等同停摆，patrol 第 24 查等待环族）；新仓装机默认含节拍+飞轮两段（kit 盘点/哨兵轮模板已配套——K16 同源）；现况实锚：market 90min 双职轮/szrsql 90min/hdy 60min 处置型/链管 45min 总线+2h 节拍/技居蟹 45min（直派授权已装）/pjdb 45min 均有载体；**遗留两条=sz-orm 零活体 cron（867c47b9 paused，宿主侧置 enabled=所有者一键项已挂待办总账）+AgriFlow 零 cron（上岗批在途，其总控补装）**；
- **文件≠派发硬条款（#128，2026-12-15 所有者立法——「系统对落在文件里的结论响应极快，对没进派发链的文件完全无感」实证立）**：报告/盘点/深研类文件新增「建议/应/待」类结论行，**落盘同轮必须三选一**——①直派+回执凭证（commandId 入派发账）②候选/发现清单登记行（带排除锚）③明示否决（带三检验锚）——三者皆无=「文件黑洞」（看起来记了账，实际无人被派）；检测面=哨兵第 7 步扫报告文件结论行 vs 派发账 diff（#127 开档扫描同面合并）；与移交凭证硬规同族分治：该条管「说了没做」，本条管「写了没派」；
