# 深度差分推进队列 13 站独立红队复核回执（2026-11-21）

> 复核对象：2026-11-18~21「深度差分推进队列」13 站 + szrsql 自身补齐（SZ11~SZ13），共 14 份报告与对应测试文件。
> 复核者：独立红队（新会话，非任一报告作者；报告中的「本会话交叉自证」不作为通过依据，全部结论由本会话独立重新验证）。
> 方法与范围：**只读静态复核**——逐报告通读、逐测试文件通读深度块函数体、git 历史考古核对套件计数（`git show <commit>^:<file>` 统计 `#[ignore]`/测试数）、断言逐条核对行为副作用。未运行 cargo test 长套件（本机需多套实例环境，静态审查优先；个别结论以报告内自带的耗时/错误码证据交叉印证）。
> 证据格式：`路径:行号` 均为仓库相对路径，行号经逐一核对真实存在且非空（可由 `bash scripts/audit-verify.sh` 机器校验）；站内连续引用同一文件时，后随 `:行号` 属该站标题标注的同一文件。

## 一、逐站判定

### 1. MySQL（MY11~MY16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_mysql_matrix.rs（下称 MY 文件）。

- 六块齐全：MY11 packages/sz-orm-core/tests/integration_mysql_matrix.rs:1503 / MY12 :1627 / MY13 :1710 / MY14 :1824 / MY15 :1904 / MY16 :1980。
- 断言为行为副作用：MY11 INNER=3 行 + 首行 alice/10.50 值锚定、LEFT carol cnt=0（packages/sz-orm-core/tests/integration_mysql_matrix.rs:1606）、RIGHT=4 孤儿 name NULL；MY16 重复主键后同连接续插 + 回滚不残留（packages/sz-orm-core/tests/integration_mysql_matrix.rs:1980 起，断言 COUNT=2）。
- MY14 FOR UPDATE：持锁读快照值断言 + 提交后并发连接读 1——与报告描述一致（真实行锁释放语义；注：未直接探针「并发写被阻塞」，报告措辞与代码一致，不构成虚报）。
- 套件计数 git 考古：e7bc339e 前后 `#[ignore]` 数 11→17，与报告「17/17（11→17）」一致。
- P3-4：MY13 首读 r1 未断言（`let _ = r1;` packages/sz-orm-core/tests/integration_mysql_matrix.rs:1817）——首读值 100 未钉死，核心断言（r2=200、s1=s2）不受影响。

### 2. PostgreSQL（PG11~PG16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_pg_matrix.rs（下称 PG 文件）。

- 六块齐全：PG11 packages/sz-orm-core/tests/integration_pg_matrix.rs:1294 / PG12 :1383 / PG13 :1432 / PG14 :1514 / PG15 :1623 / PG16 :1657。
- PG13 RC/RR 双臂：RR 同事务双读快照稳定断言（packages/sz-orm-core/tests/integration_pg_matrix.rs:1496）。
- PG14 死锁探针为**交叉二次请求成环**结构，且双向断言「恰一方 40P01」：`b_dead || a_second_dead`（packages/sz-orm-core/tests/integration_pg_matrix.rs:1609）+ `!(b_dead && a_second_dead)`（packages/sz-orm-core/tests/integration_pg_matrix.rs:1613）——报告登记的首版无环挂死教训已在结构上修正，断言方向正确。
- PG15 单语句 1000 绑定参数 + COUNT=500 + 首尾往返（packages/sz-orm-core/tests/integration_pg_matrix.rs:1623 起）。
- 套件计数：9c0eb765 前后 20→26，与报告一致。

### 3. SQLite（SQ11~SQ16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_sqlite_matrix.rs（下称 SQ 文件）。

- 六块齐全：SQ11 packages/sz-orm-core/tests/integration_sqlite_matrix.rs:671 / SQ12 :730 / SQ13 :784 / SQ14 :836 / SQ15 :888 / SQ16 :919；内存库免 env 无条件必跑。
- 引擎事实钉死：RIGHT JOIN（3.39+）真执行 + 4 行断言（packages/sz-orm-core/tests/integration_sqlite_matrix.rs:716-717）——bundled 3.46 行为级证明成立。
- SQ14 SQLITE_BUSY 精确映射：`ErrorCode::DatabaseBusy` 精确匹配（packages/sz-orm-core/tests/integration_sqlite_matrix.rs:861）+ busy_timeout 后写成功，双向断言。
- 套件计数：2c200632 前后测试数 10→16，与报告一致。

### 4. MSSQL（MSSQL11~MSSQL16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_mssql.rs（下称 MS 文件）。

- 六块齐全：MSSQL11 packages/sz-orm-core/tests/integration_mssql.rs:914 / MSSQL12 :1000 / MSSQL13 :1075 / MSSQL14 :1197 / MSSQL15 :1260 / MSSQL16 :1324。
- MSSQL13 RC 臂 1222 超时断言（packages/sz-orm-core/tests/integration_mssql.rs:1121-1122，HOLDLOCK 前提有注释与报告事实 1 一致）；SNAPSHOT 臂库级开关探针 OFF 时显式跳过登记（不判定，与报告一致）。
- MSSQL16 `SAVE TRANSACTION` 嵌套 + 2627 后恢复（packages/sz-orm-core/tests/integration_mssql.rs:1321/:1341/:1383），行为级。
- MSSQL14 双容许臂（1222 或时序成功，Ok 臂仅 eprintln，packages/sz-orm-core/tests/integration_mssql.rs:1239）——报告已明示「1222 或时序成功双容许」，披露充分，可接受。
- 套件计数：d592522c 前后 12→18，与报告一致。

### 5. MariaDB（MDB11~MDB16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_mariadb.rs（下称 MDB 文件）。

- 六块齐全：MDB11 packages/sz-orm-core/tests/integration_mariadb.rs:426 / MDB12 :510 / MDB13 :566 / MDB14 :630 / MDB15 :684 / MDB16 :738。
- 断言抽查真实：LEFT carol cnt=0（packages/sz-orm-core/tests/integration_mariadb.rs:486）、RR 快照双读、FOR UPDATE 锁释放后读 1、批量 500 首尾往返、savepoint 栈 + 1062 重复主键 `dup.is_err()`（packages/sz-orm-core/tests/integration_mariadb.rs:811）。
- 套件计数：a6a29bdc 前后 7→13，与报告一致。

### 6. TiDB（TDB11~TDB16）——**PASS（附 P3-1 计数基线勘误）**

测试载体：packages/sz-orm-core/tests/integration_tidb.rs（下称 TDB 文件）。

- 六块齐全：TDB11 packages/sz-orm-core/tests/integration_tidb.rs:459 / TDB12 :538 / TDB13 :591 / TDB14 :644 / TDB15 :692 / TDB16 :742。
- 断言抽查真实：carol cnt=0（packages/sz-orm-core/tests/integration_tidb.rs:516）、SI 快照同双读稳定（packages/sz-orm-core/tests/integration_tidb.rs:627）、FOR UPDATE 锁释放后读 1、重复主键 `dup.is_err()`（packages/sz-orm-core/tests/integration_tidb.rs:813）。
- **P3-1**：报告「13/13 全绿（0.55s；**9→13**）」（docs/assessment/2026-11-19-tidb-deep-differential.md:21）基线有误——git 考古 be631c3f^ 的 `#[ignore]` 测试数为 **7**（3 crud + 4 mz），实际 **7→13**；且报告自述算术不自洽（9+6=15≠13）。终态 13 正确、六块真实，属登记精度问题非覆盖谎报。

### 7. ClickHouse（CK11~CK16）——**PASS（附 P3-3/P3-7）**

测试载体：packages/sz-orm-core/tests/integration_clickhouse.rs（下称 CK 文件）。

- 六块齐全：CK11 packages/sz-orm-core/tests/integration_clickhouse.rs:522 / CK12 :620 / CK13 :677 / CK14 :732 / CK15 :778 / CK16 :836。
- 引擎事实钉死：LEFT JOIN defaultValue 填充使 COUNT(o.id)=1 有**行为级断言**（cnt==1，packages/sz-orm-core/tests/integration_clickhouse.rs:588-589）+ `countIf(isNull(...))=0` 反向探针——「与 PG/MySQL 返回 0 的差分点」成立。
- CK12 使用 UNION DISTINCT（packages/sz-orm-core/tests/integration_clickhouse.rs:654）与引擎事实一致；CK13 mutations 异步轮询断言；CK14 双连接并发 INSERT 均成功；CK16 DROP PARTITION 行为级（packages/sz-orm-core/tests/integration_clickhouse.rs:853-876）。
- setup_pool 为 expect fail-hard（packages/sz-orm-core/tests/integration_clickhouse.rs:33-40，连接失败即测试红）——无 skip-as-pass 假绿风险。
- **P3-3**：「裸 UNION 拒绝报 558」引擎事实（报告 §三.3）无测试断言锚——全文件无 558/EXPECTED_ALL 断言，仅以改用 UNION DISTINCT 侧面体现；事实若漂移无机器门禁。
- **P3-7**：CK11 内引擎事实注释块重复两遍（packages/sz-orm-core/tests/integration_clickhouse.rs:570 与 packages/sz-orm-core/tests/integration_clickhouse.rs:578），纯整洁问题。
- 套件计数：5b05bce6 前后 7→13，与报告一致。

### 8. DB2（DBC11~DBC16）——**条件 PASS（P2-1）**

测试载体：packages/sz-orm-core/tests/integration_db2.rs（下称 DBC 文件）。

- 六块「登记位」齐全：DBC11 packages/sz-orm-core/tests/integration_db2.rs:258 / DBC12 :271 / DBC13 :283 / DBC14 :293 / DBC15 :304 / DBC16 :314。
- **P2-1（证据强度）**：六块均为**注释登记型测试**——进程内断言仅对硬编码 SQL 字面量做 contains 自证（如 packages/sz-orm-core/tests/integration_db2.rs:262 `assert!(inner.contains("INNER JOIN"))`、packages/sz-orm-core/tests/integration_db2.rs:274 `assert!(scalar.contains("(SELECT AVG"))`），属永真型（字面量与断言同源，永不失败）；真库行为证据全部依赖报告内登记的 CLP 实测输出（SQL0880N 3B001 等），**本批未像 MZ 批那样落盘 CLP 证据附档**，仓库内无法独立复现。报告对通道限制的披露诚实（「进程内断言仅方言生成面 + CLP 实测证据登记」），且 DB2 无 Rust 驱动为项目约束——不构成幻影交付，但证据强度显著低于其余 12 站。
- 条件：补 CLP 实测输出附档（照 MZ 批 `*-db2-clp-evidence.md` 先例）归档，使 DBC 块证据可追溯。
- 套件计数：6d03d8b3 前后测试数 15→21，与报告一致（DB2 套件非 ignored、默认可跑）。

### 9. openGauss（GA11~GA16）——**条件 PASS（P2-3）**

测试载体：packages/sz-orm-core/tests/integration_gaussdb.rs（下称 GA 文件）。

- 六块齐全：GA11 packages/sz-orm-core/tests/integration_gaussdb.rs:469 / GA12 :530 / GA13 :572 / GA14 :650 / GA15 :690 / GA16 :724；GA11 断言抽查真实（carol cnt=0，packages/sz-orm-core/tests/integration_gaussdb.rs:508）。
- **P2-3（断言弱化）**：GA14 将 tx2 探针结果整体丢弃（`let _ = tx2_result;` packages/sz-orm-core/tests/integration_gaussdb.rs:676）——「锁等待/超时」行为未被断言（tx2 立即报错与阻塞后成功在该断言下等价）；仅锚定最终 v=1（packages/sz-orm-core/tests/integration_gaussdb.rs:682）。锁等待真实性目前依赖报告的 120.11s 套件耗时旁证，代码级断言缺位。同族：lock_timeout GUC 未实现（42704）引擎事实仅为注释（packages/sz-orm-core/tests/integration_gaussdb.rs:668），无测试断言锚（对照 KB14 的 55P03 精确断言，packages/sz-orm-core/tests/integration_kingbase.rs:848）。
- 条件：GA14 补 tx2 结果分类断言（阻塞后成功 / 报错码二选一锚定）+ 42704 探针固化为测试断言（或显式登记「注释级事实，无测试锚」）。
- 套件计数：ad119c8f 前后 7→13，与报告一致。

### 10. Oracle（OR11~OR16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_oracle_matrix.rs（下称 OR 文件）。

- OR11/OR12 嵌入 or1（packages/sz-orm-core/tests/integration_oracle_matrix.rs:231/:312）+ OR13 :2126 / OR14 :2220 / OR15 :2295 / OR16 :2358——六块齐全，报告对嵌入方式披露准确。
- OR13 SERIALIZABLE 快照断言（packages/sz-orm-core/tests/integration_oracle_matrix.rs:2196，并发已提交 +1 不可见 + 回滚后见 101），行为级。
- OR14 双码容许 `code == 54 || code == 30006`（packages/sz-orm-core/tests/integration_oracle_matrix.rs:2265）——rust-oracle 通道 ORA-54 / 直连 ORA-30006 的通道差异已在注释说明，两形态语义等价（锁等待立即失败），容许合理。
- OR15 INSERT ALL 500 分支 + 无主键探针表（教训注释与代码一致）；OR16 savepoint 栈 + 唯一探针表事务前建（ORA-01086 教训落地）。
- 套件计数：340eb537 前后 24→28，与报告一致（+4 独立测试、OR11/12 嵌入——报告披露无误）。

### 11. Dameng（DM11~DM16）——**PASS（附 P3-1 计数基线勘误）**

测试载体：packages/sz-orm-core/tests/integration_dameng.rs（下称 DM 文件）。

- 六块齐全：DM11 packages/sz-orm-core/tests/integration_dameng.rs:505 / DM12 :563 / DM13 :604 / DM14 :631 / DM15 :700 / DM16 :729。
- DM14 为**真跨会话锁争用探针**：容器内后台 disql 持锁（`docker exec -d` + host sleep 30）+ WAIT 3 → `-6407` 断言（packages/sz-orm-core/tests/integration_dameng.rs:688）+ 快照读不受行锁阻塞——报告登记的「Windows 侧 spawn stdin 关闭即事务终止」教训与代码双持锁结构一致。
- DM15 10×50 INSERT ALL 分支 + 同会话 COMMIT（affect rows 50×10 断言）；DM16 唯一冲突 `[-6` 错误码断言（packages/sz-orm-core/tests/integration_dameng.rs:745）+ 恢复后 affect rows 1（packages/sz-orm-core/tests/integration_dameng.rs:747）。
- **P3-1**：报告「12/12（**9→12**，+3 深度块独立测试）」（docs/assessment/2026-11-19-dameng-deep-differential.md:27）基线有误——git 考古 7e50f7dc^ 的 ignored 测试数为 **6**（3 crud + dm1~3），实际 **6→12**；9+3=12 恰好凑成但基线 9 无从对应（6 方言单测 + 3 crud 的口径混杂）。终态 12 正确、六块真实。
- 附注：DM 套件 ignored 集内含 3 个标注「需要 Oracle 23ai」的遗留 crud 测试（packages/sz-orm-core/tests/integration_dameng.rs:146/:226/:268），12/12 全绿隐含 Oracle 实例当日可用——复跑口径应注明。

### 12. Kingbase（KB11~KB16）——**PASS**

测试载体：packages/sz-orm-core/tests/integration_kingbase.rs（下称 KB 文件）。

- 六块齐全：KB11 packages/sz-orm-core/tests/integration_kingbase.rs:517 / KB12 :625 / KB13 :704 / KB14 :800 / KB15 :871 / KB16 :916。
- KB14 lock_timeout 精确错误码断言 `Some("55P03")`（packages/sz-orm-core/tests/integration_kingbase.rs:848）——「Kingbase GUC 存在」与 openGauss 42704 的分化点有行为级锚。
- KB16 23505 精确码断言（packages/sz-orm-core/tests/integration_kingbase.rs:964）+ 恢复后同事务提交。
- 套件计数：a03e8d55 前后 7→13，与报告一致。

### 13. GBase 8s（GB11~GB16）——**PASS（附 P3-2）**

测试载体：packages/sz-orm-core/tests/integration_gbase.rs（下称 GB 文件）。

- 六块齐全：GB11 packages/sz-orm-core/tests/integration_gbase.rs:434 / GB12 :495 / GB13 :544 / GB14 :575 / GB15 :618 / GB16 :643；全部经 stdin 直通 helper（run_gb8s_script，packages/sz-orm-core/tests/integration_gbase.rs:397）对真容器 dbaccess 执行，输出断言——**非登记型，是真执行**。
- GB15 500 条 INSERT「1 row(s) inserted」×500 计数断言；GB16 savepoint 栈 + -268 冲突 + 两次 COUNT 解析断言 [2,3]（packages/sz-orm-core/tests/integration_gbase.rs:686）。
- GB14 跨会话锁争用 CLI 通道不可行（单语句锁即释）——代码注释与报告均如实登记为通道限制非引擎缺陷，披露诚实。
- **P3-2（断言强度）**：① GB11 孤儿行断言含近永真析取支 `|| right.contains(" ")`（packages/sz-orm-core/tests/integration_gbase.rs:483，输出几乎必含空格）；② GB13 为同会话串行读（更新来自本会话，不能证明 RR 快照对并发写者稳定——代码注释 packages/sz-orm-core/tests/integration_gbase.rs:563 已自认，测试名 `isolation_rr_snapshot` 名实有夸大）；③ 多处数值包含判断较弱（如 `union.contains("2")`）。均不改变「真库执行」性质，建议择机收紧。
- 套件计数：78af5afe 前后 ignored 5→11，与报告一致（注：直接 grep `#[ignore]` 会把 packages/sz-orm-core/tests/integration_gbase.rs:339 注释中的字面量误计为 6/12，精确按属性行核对为 5/11——报告无误）。

### 14. szrsql（SZ11~SZ13 + SZ1/SZ3/SZ4 留档）——**PASS（附 P2-2 / P3-5）**

测试载体：packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs（下称 SZ 文件）。

- SZ11 packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1126 / SZ12 :1218 / SZ13 :1281 齐全，均真连行为级；M1~M9 既有块完整（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:38~:672）。
- **C 项定性复核**：四项上游缺陷/回归的测试侧断言全部保持 PG 正确语义、当前预期红——
  - SZ11：`carol_cnt == 0`（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1196）+ 注释明确「上游缺陷留档，当前预期 FAILED 直至上游修复」——LEFT JOIN COUNT=NULL 行计 1 的定性有 DEBUG 实测值（alice=2/bob=1/carol=1）支撑，与 CH defaultValue 同型的类比成立；
  - SZ1：冲突更新 EXCLUDED 生效断言 v==99（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:783-787）；SZ3：CASCADE 级联后子行 0 断言（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:924；2026-11-25 行号随 SZ5 测试 SQL 修正（e94f7ecc）漂移校准，原引 925）；SZ4：CTE 参数化查询 unwrap（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1021），M1 guard 报错文本与报告引用一致。
  - 定性链复核：报告 §三-B 的「简单协议通过 / 扩展协议 prepared 失败 + DROP TABLE 延迟可见性」根因拆分，其直接证据（psycopg2 裸客户端探针）**未在仓库留档**（P3-5）——探针脚本与输出无 file:line 可核，定性目前依赖报告转述；但与仓库内可核事实（SZ4 简单形态生成 SQL 为 WITH 前缀 + 参数前置断言、扩展协议路径 unwrap 失败）不矛盾，定性**有据但证据链最后一环在仓外**。
  - 复测节（§三-A）显示 SZ11/SZ3 已对上游 fd9c36e7 转绿、SZ1/SZ4 维持留档——红绿状态与上游修复进度对应关系自洽。
- **P2-2（skip-as-pass 环境条件性）**：本套件 try_pool 为 `connect(...).ok()`（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:23），服务不可达即整套装静默跳过算通过；默认 URL 指向 127.0.0.1:6543（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:16）。因此「19 passed / 4 failed」「21 passed / 2 failed」的留档状态**只在指定实例+指定二进制下可复现**；服务下线时套件全绿，可能被误读为「上游缺陷已消失」。缓解：测试均 `#[ignore]` 门控不入默认套件，报告已登记「复测须重建 HEAD 二进制」教训。同类模式见 MY 站 try_pool（packages/sz-orm-core/tests/integration_mysql_matrix.rs:86，env 未配置/不可达 → skip）与 KB 站 try_kb_pool（packages/sz-orm-core/tests/integration_kingbase.rs:284，SZ_ORM_KB_URL 未配置 → None）。
- 套件计数：5419724c 前后测试数 20→23（+SZ11~13），与「M1~M9 17 项 + SZ1~SZ5 + SZ11~13」的结构一致。

## 二、检查清单维度结论

| 维度 | 结论 |
|------|------|
| A 断言真实性 | 12/14 站抽查全为行为副作用断言（行数/值/错误码/快照/锁语义/回滚残留）；`let _ =` 丢弃**探针结果**导致断言缺位者仅 GA14 一处（P2-3）；无永真断言入册（DBC 块的 contains 字面量自证属登记型，报告已披露，见 P2-1）；无测试名与内容实质不符（GB13 命名夸大已披露，P3-2） |
| B 引擎事实真实性 | 抽核 8 项：SQLite RIGHT JOIN 3.39+（packages/sz-orm-core/tests/integration_sqlite_matrix.rs:716 真执行）、CH LEFT JOIN COUNT=1（packages/sz-orm-core/tests/integration_clickhouse.rs:588 断言）、KB lock_timeout 55P03（packages/sz-orm-core/tests/integration_kingbase.rs:848 精确码）、DM -6407（packages/sz-orm-core/tests/integration_dameng.rs:688）、GB 单语句锁即释（如实登记不可行）、szrsql LEFT JOIN COUNT=1（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1196 留档）、DB2 CLP autocommit 摧毁 savepoint（报告详录，仓库内无附档——P2-1）、DM 事务中途 DDL 摧毁 SAVEPOINT（ORA-01086 教训落在 OR16 注释与探针表前置结构）——7/8 有测试或结构佐证，1 项（DB2 CLP）仅报告内转述 |
| C szrsql 定性复核 | SZ1/SZ3/SZ4/SZ11 定性与代码证据一致，断言保持正确语义不迁就上游（禁止假绿纪律成立）；根因拆分（扩展协议参数替换 + DROP 延迟可见性）有据但探针证据未归档（P3-5） |
| D 覆盖完整性 | 13 站均有 6 个深度块（Oracle 以 2 嵌入 + 4 独立、Dameng 同型、DB2 为登记型、szrsql 3 新块 + 既有 M 块对应物），无谎报块数；套件**终态**计数全部与 git 考古一致；TiDB/Dameng 两报告的**基线**数字有误（P3-1），不影响终态可信度 |
| E 遗留风险 | 三类分型：① skip-as-pass（try_pool：MySQL/KB/szrsql）——env 缺失或实例不可达时空转算通过（P2-2）；② fail-hard（expect：PG/MariaDB/TiDB/CH/MSSQL/GA/DM/GB）——实例不可达时测试红（假红但可见，可接受）；③ 无实例依赖（SQLite 内存库）——无条件必跑。容器死亡/license 过期类风险已有守门探活/保活登记；未发现 skip 逻辑被滥用掩盖真实缺陷 |

## 三、发现清单

**P0（阻断）：0 项。**
**P1（严重）：0 项。**

**P2（应整改，附条件）：3 项**

- P2-1 DB2 站证据强度：DBC11~16 为登记型测试（断言同义反复，packages/sz-orm-core/tests/integration_db2.rs:262/:274），真库证据仅存于报告文本；补 CLP 实测输出附档归档（照 MZ 批先例）。
- P2-2 skip-as-pass 环境条件性：try_pool 模式（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:23、packages/sz-orm-core/tests/integration_mysql_matrix.rs:86、packages/sz-orm-core/tests/integration_kingbase.rs:284）下「全绿」与「未连实例」不可区分；引用该三套件结论时必须附 env/耗时证据，szrsql 留档红项尤其须注明复现二进制与端口。
- P2-3 openGauss GA14 断言缺位：`let _ = tx2_result;`（packages/sz-orm-core/tests/integration_gaussdb.rs:676）丢弃锁探针结果、42704 事实无测试锚（packages/sz-orm-core/tests/integration_gaussdb.rs:668 仅注释）；补分类断言或显式登记为注释级事实。

**P3（择机）：7 项**

- P3-1 TiDB/Dameng 报告套件基线数字有误（9→13 实为 7→13；9→12 实为 6→12），终态正确；勘误即可。
- P3-2 GBase 断言强度：GB11 近永真析取支（packages/sz-orm-core/tests/integration_gbase.rs:483）、GB13 同会话串行与测试名不符（packages/sz-orm-core/tests/integration_gbase.rs:563 已披露）、数值 contains 判断弱。
- P3-3 ClickHouse「裸 UNION 558 拒绝」事实无测试断言锚。
- P3-4 MY13 首读 r1 未断言（packages/sz-orm-core/tests/integration_mysql_matrix.rs:1817）。
- P3-5 SZ1/SZ4 根因探针（psycopg2 简单协议 vs 扩展协议）未在仓库归档，定性链最后一环不可机器复核。
- P3-6 本队列未同步登记入 AGENTS.md（「已发布」行最新仍为 2026-11-15 quote 批；CHANGELOG 已登记）——六环第 6 环「CHANGELOG/AGENTS 随本批条目更新」仅完成一半。
- P3-7 CK11 内引擎事实注释块重复两遍（packages/sz-orm-core/tests/integration_clickhouse.rs:570 与 :578），纯整洁问题。

## 四、放行结论

**条件放行（PASS with conditions）。**

- 13 站 + szrsql 补齐的深度块**全部真实存在且以真库/真容器执行**（DB2 为已披露的登记型例外），断言总体为行为副作用级，终态套件计数经 git 考古全部属实，无幻影测试、无假绿入册（szrsql 四项上游缺陷保持正确语义红）。队列的核心声称（每站 6 块深度差分、sz-orm 方言缺口 0 处、上游缺陷留档）**成立**。
- 放行条件（不阻断测试代码本身，均为证据归档/登记面，建议随下批收口）：完成 P2-1（DB2 CLP 证据附档）、P2-2（三套件结论引用附 env/耗时证据的纪律，报告已有先例可循）、P2-3（GA14 断言补强或事实降级登记）；P3 各项择机。
- 依据第 5 环红队纪律：本回执为独立复核意见，质量官（sz-orm-qa）拥有最终否决权；P0=P1=0，不构成阻断。
