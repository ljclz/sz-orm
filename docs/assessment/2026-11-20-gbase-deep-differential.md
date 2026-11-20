# 深度差分推进队列——GBase 8s 第十站/二波收官（GB11~GB16，2026-11-20）

> 深度差分推进队列第十站、二波收官站（Kingbase 第九站已完成）。
> 前序：GB1~GB3 方言矩阵（[2026-11-14-wave2-three-vendor-matrix.md](2026-11-14-wave2-three-vendor-matrix.md)）。
> 测试载体：[packages/sz-orm-core/tests/integration_gbase.rs(packages/sz-orm-core/tests/integration_gbase.rs) 追加 GB11~GB16 + stdin 直通 helper（+约 300 行）。
> 实例：GBase 8s V8.8 AEE 3.5.0 社区镜像容器 gb8s@19088（liaosnet；Informix 协议，无 Rust 驱动——断言经容器内 dbaccess CLI）。

## 一、新增载荷块（与 MY/OR/PG 同载荷——「能力块→8s 对应物」映射）

- GB11：JOIN 全族（INNER=3 / LEFT carol COUNT=0 / RIGHT=4 孤儿 NULL；字符串字面量经 CHR() 拼接绕过 CLI 单引号层）——packages/sz-orm-core/tests/integration_gbase.rs:434 ✅
- GB12：子查询家族（标量/EXISTS/UNION=2/UNION ALL=6）——packages/sz-orm-core/tests/integration_gbase.rs:495 ✅
- GB13：SET ISOLATION REPEATABLE READ（**须在 BEGIN WORK 事务内**，探针实测）读一致形态——packages/sz-orm-core/tests/integration_gbase.rs:544 ✅
- GB14：锁行为——FOR UPDATE + **SET LOCK MODE TO WAIT n/NOT WAIT**（8s 锁等待语句级对应物）生效；**跨会话锁争用行为级在 dbaccess CLI 通道不可行**（实测两轮：单语句执行完即释放行锁——与 DB2 CLP 站 autocommit 同型通道限制，登记非缺陷）——packages/sz-orm-core/tests/integration_gbase.rs:575 ✅
- GB15：批量 500 行——dbaccess 单会话多语句（500 条 INSERT 一次 stdin 喂入；8s 无多行 VALUES/INSERT ALL）——packages/sz-orm-core/tests/integration_gbase.rs:618 ✅
- GB16：savepoint 栈（SAVEPOINT/ROLLBACK TO SAVEPOINT + **-268 唯一冲突后事务可继续提交**——无 aborted 态，同 Oracle/DM 族）——packages/sz-orm-core/tests/integration_gbase.rs:643 ✅

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| GB11~GB16 | **全部通过** | `cargo test -p sz-orm-core --test integration_gbase -- --ignored --test-threads=1` **11 passed 0 failed**（20.4s，fmt 后复验 11/11） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；失败均为 CLI 通道/环境坑位认知修正，非方言缺陷）。

### 套件终态与门禁

- `integration_gbase`：**11/11 passed**（5→11，+6 深度块；GB2 顺手迁移 stdin 直通 helper）。
- 门禁：fmt ✅（已格式化后复验）/ clippy -D warnings ✅（bool_comparison 修正）/ G9 --strict **46/46 Safe** ✅ / G37 **0 命中** ✅。

## 三、引擎事实与环境坑位登记（本批实测）

1. **dbaccess stdin 直通 helper**（run_gb8s_script）：SQL 经 stdin 穿透 wsl→docker exec→bash→su→dbaccess 全链，无引号转义层（旧 run_gb8s_sql 四层嵌套禁止单引号、套件内时序下 insert 静默失败）——GB2 顺手迁移。
2. **SET ISOLATION / SET LOCK MODE 须在 BEGIN WORK 事务内**（dbaccess 自动提交单语句下报 255 Not in transaction）。
3. **dbaccess 的 system 语句在 8s 报 201**（不可用作会话内延时）；**单条 SELECT FOR UPDATE 行锁语句结束即释放**（游标即开即关）——跨会话锁争用 CLI 通道不可行（登记）。
4. **-268 唯一冲突后事务可继续执行并提交**（无 aborted 态，同 Oracle/DM 族）；8s 输出 "N row(s) retrieved." 的 N 是结果行数（恒 1），不能当计数值断言。
5. **gb8s 容器死亡循环**（exit 255，~3min 周期；log 无错误仅 On-Line Mode 后消失）——环境级保活守护（每 10s 探 Running 不在则 docker start，脚本存档 D:\tmp\gb_keeper.sh）覆盖测试窗口。
6. 字符串字面量经 CHR(97)||... 拼接构造（绕过 CLI 单引号层）；szorm_test 库跨容器重启持久化存活。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示（Kingbase 后队列收官站 GBase），记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: GB11~GB16，+约 300 行，纯测试增量）。
4. 复评：测试锚点 GB11 packages/sz-orm-core/tests/integration_gbase.rs:434 ~ GB16 packages/sz-orm-core/tests/integration_gbase.rs:643，断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 11/11 → fmt → clippy → G9 → G37）；与前九站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、队列终态

- ✅ MySQL ✅ PG ✅ SQLite ✅ MSSQL ✅ MariaDB ✅ TiDB ✅ ClickHouse ✅ DB2 ✅ openGauss ✅ Oracle ✅ Dameng ✅ Kingbase ✅ **GBase 8s（本批，11/11）**
- **深度差分推进队列全部收官**（十站，13 引擎；szrsql M1~M9 模板全引擎镜像完成）。
