# 深度差分红队复核收口回执（BL-C1/C2 重派，2026-12-31）

> 会话：deepdiff-closure-r2（前句柄 API 限流死亡零产出，宿主重启复活序列按账本重派）。
> base：d86850ed。任务=深度差分红队复核（[2026-11-21-deep-differential-redteam-review.md](2026-11-21-deep-differential-redteam-review.md)）P2-1/P2-2/P2-3/P3-1 文档面收口。纯文档批，零代码改动。
> **前置事实**：58fe70a1（2026-11-21）已落地一轮 P2×3 整改 + P3 勘误（P2-1 附档归档/P2-2 szrsql 登记/P2-3 GA14 断言补强/行内勘误）；本批为按红队处置标准的**补齐与归拢**（头部勘误注、三套件结论处环境注归拢、附档复核注），并如实登记本机容器不可用导致的复跑阻塞。

## 五项逐条状态

### 1. P3-1 勘误（TiDB/Dameng 报告头部勘误注）——完成

- git 考古证据（本批复跑）：
  - TiDB：`git show be631c3f^:packages/sz-orm-core/tests/integration_tidb.rs` 计 `#[tokio::test]` = **7**（批后 13）——批前实为 7 项，「9→13」有误。
  - Dameng：`git show 3e9febc6^:packages/sz-orm-core/tests/integration_dameng.rs` 计 `#[ignore]` = **6**（真库项 DM1~DM3+Oracle 通道 3 项；批后 12；文件另含 6 项方言单测非 ignore 门控）——真库套件基线「9→12」实为 **6→12**。
  - 红队原文：[2026-11-21-deep-differential-redteam-review.md:170](2026-11-21-deep-differential-redteam-review.md#L170)。
- 落点：头部勘误注已加——[docs/assessment/2026-11-19-tidb-deep-differential.md:8](2026-11-19-tidb-deep-differential.md#L8)、[docs/assessment/2026-11-19-dameng-deep-differential.md:8](2026-11-19-dameng-deep-differential.md#L8)；**历史正文数字未改**（行内勘误 58fe70a1 已有，保留）。

### 2. P2-2 三套件结论复现环境注——完成

- szrsql（结论在 [docs/assessment/2026-11-20-szrsql-deep-differential.md:17](2026-11-20-szrsql-deep-differential.md#L17) 归拢注）：指定实例+二进制（ea040bc0 release @6544 trust，后续各轮端口/commit 链逐轮登记），try_pool skip-as-pass 锚 [packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:23](../../packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs#L23)；处置全录指向同报告 §三-C。
- MySQL（[docs/assessment/2026-11-18-mysql-deep-differential.md:72](2026-11-18-mysql-deep-differential.md#L72)）：env/耗时**报告内已有原始记录**（头部 :6 实例=宝塔 MySQL 8.0.29@127.0.0.1:8802；:70 耗时 1184.92s），归拢到结论处；try_pool 锚 [packages/sz-orm-core/tests/integration_mysql_matrix.rs:86](../../packages/sz-orm-core/tests/integration_mysql_matrix.rs#L86)。
- Kingbase（[docs/assessment/2026-11-20-kingbase-deep-differential.md:29](2026-11-20-kingbase-deep-differential.md#L29)）：实例=kb4 容器 V8R3 haloking @15435（头部 :6 已有）、耗时 101.4s（结果表已有）、env 字符串原文**历史报告未记录**（凭据不入库纪律，如实标注），复现路径=按 §三 坑位登记重建容器后按测试文件头部 env 契约注入；try_pool 锚 [packages/sz-orm-core/tests/integration_kingbase.rs:284](../../packages/sz-orm-core/tests/integration_kingbase.rs#L284)。
- **禁编造核对**：全部注仅复述报告内已有事实或如实标注缺失，无新增实测数字。

### 3. P2-1 DB2 CLP 附档——条件完成（附档已存在，复跑阻塞如实登记）

- 核对：附档已由 58fe70a1 归档于 [2026-11-19-db2-deep-differential-clp-evidence.md](2026-11-19-db2-deep-differential-clp-evidence.md)，覆盖红队点名 2 条探针主张（savepoint 栈 §1 + autocommit 摧毁 savepoint 陷阱 SQL0880N 3B001，见 [docs/assessment/2026-11-19-db2-deep-differential.md:32](2026-11-19-db2-deep-differential.md#L32)）。
- 复跑探测：`docker ps -a` / `docker images`——本机**无 DB2 镜像与容器**（db2-mz 已清理；现存镜像 15 项无 ibmcom/db2），供给需数 GB 拉取+初始化，超 20min 窗口——**2026-12-31 复跑探针阻塞**，未伪造任何输出。
- 落点：附档 §6 复核注（[docs/assessment/2026-11-19-db2-deep-differential-clp-evidence.md:71](2026-11-19-db2-deep-differential-clp-evidence.md#L72)），原实测记录零改动。

### 4. P2-3 GA14 断言补强——条件完成（代码面 58fe70a1 已补，本机复验阻塞如实登记）

- 代码面核实：`let _ = tx2_result` 已消除（`grep` 全文件 0 命中）；NOWAIT 锁真实性断言（55P03/40P01 形态）+ `SET lock_timeout` 42704 引擎事实断言锚已入 [packages/sz-orm-core/tests/integration_gaussdb.rs:647-700](../../packages/sz-orm-core/tests/integration_gaussdb.rs#L647)，处置轮 GA 套件 13/13 复验（7.89s）随 58fe70a1 附记录。
- 复跑探测：本机**无 openGauss 镜像与容器**——GA14 真库复验阻塞；报告侧登记注已加（[docs/assessment/2026-11-19-opengauss-deep-differential.md:13](2026-11-19-opengauss-deep-differential.md#L13)），不改实测数字。
- 本批零代码改动（禁改 packages/** 遵守）。

### 5. 回执与审计自证——完成

- 本回执即第 5 项；audit-verify 输出见下节。

## audit-verify 自证

```text
$ bash scripts/audit-verify.sh docs/assessment/2026-12-31-deepdiff-closure-回执.md
  ✅ 通过: 9
  ❌ 失败: 0
  ⚠️  警告: 3（弱语义校验/纯路径引用提示，非无效证据）
✅ 审计证据验证通过
```

## 阻塞登记汇总

| 项 | 阻塞面 | 原因 |
|----|--------|------|
| P2-1 复跑 | DB2 CLP 探针重放 | 本机无 DB2 镜像/容器；供给超窗口 |
| P2-3 复验 | GA14 真库复跑 | 本机无 openGauss 镜像/容器 |

两项均已按「如实登记阻塞，禁伪造」处置；代码/附档面在 58fe70a1 已闭环，本批登记不改变其状态。

## 轮末状态

收官（五项：2 完成+2 条件完成+回执；commit 待落库，不 push 归中央推）
