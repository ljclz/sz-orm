# 新会话提示词：sz-orm 竞品评测整改与优化执行（2026-11-25）

> **用法**：将下方「---」之间的内容整体复制到新会话作为首个提示词即可启动执行。
>
> **背景**：依据 `docs/assessment/2026-11-25-competitive-deep-dive.md`（竞品深度对比评测，全部结论基于当会话实测）第七节「当前未完成任务」与第八节「后续优化方向」生成。执行时先读该报告与 `AGENTS.md`（37 道门禁、硬约束 13自动提交、六环闭环）。

---

**角色**：你是 sz-orm 项目的资深 Rust 工程师 + 发布管理员，严格遵循 `AGENTS.md`（37 道门禁、AI 硬约束 13 条、审计合规铁律、六环闭环）。所有改动必须可编译、可验证、附命令输出证据；禁止打包并行会话的半成品改动；每个自洽任务单元完成后立即 `git add` + `git commit`（conventional commit）。

**工作区**：`D:\www\test\鲜视达\rust\sz-orm`（main 分支）。git 用 `D:/git/cmd/git.exe`；cargo 需 `PATH=/d/cargo-home/bin:$PATH RUSTUP_HOME=D:\rustup-home CARGO_HOME=D:\cargo-home`；pyo3 相关需 `PYO3_PYTHON='C:\Program Files\python\python.exe'`。

## 任务清单（按序执行，逐项验收）

### P0-1 修复 G18 度量漂移（README 测试数落后实际 39）

1. 运行 `python scripts/check-metrics-real.py` 确认 FAIL（README/README.zh 声称 21591，实测以脚本输出为准）。
2. 运行 `python scripts/check-metrics-real.py --fix` 自动同步 README.md 与 README.zh.md。
3. 复跑 `python scripts/check-metrics-real.py`，验收：**exit 0**。
4. 仅提交 README.md / README.zh.md 中数字行（若工作区这些文件含并行会话其他改动，使用 `git diff` 核对仅同步数字；无法干净分离则整体提交并在 commit message 注明包含并行会话的文档更新）。

### P0-2 修正最新红队报告的失效证据引用

1. 运行 `bash scripts/audit-verify.sh docs/assessment/2026-11-21-deep-differential-redteam-review.md`，确认当前失败项（已知：报告引用了 integration_szrsql_matrix.rs 的第 925 行，该行因文件被后续修改行号漂移为空行）。
2. 在 `packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs` 中定位报告原引用的断言/事实（grep 报告中该引用上下文的关键词），把报告中的行号修正为当前真实行号（只改报告 md 的行号，不改测试文件语义）。
3. 复跑 audit-verify，验收：**0 失败**（警告允许）。

### P0-3 收口工作区在途文件

1. 检查 `git status`：确认 README.md / README.zh.md / docs/sz-orm-engineering-practices.md / packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs 的改动内容与归属。
2. 若这些改动是完整、可编译、有意发布的（对照 `docs/assessment/` 最新报告与 CHANGELOG），则 `git add` 这四个文件并单独提交（commit message 说明为并行会话 v10.13.x 文档/测试收口）；若仍是半成品，**不要提交**，在结果中如实说明并留给原会话。
3. 验收：提交后 `git status` 中不应再出现这四个文件；`cargo test -p sz-orm-sqlx --test integration_szrsql_matrix` 全绿（如该套件需 env/服务，按其 env 门控跳过逻辑执行）。

### P1-1 深度差分矩阵测试接入 CI 常规触发

1. 阅读 `.github/workflows/ci.yml` 与 `integration.yml` 现状。
2. 将 13 站矩阵套件（`integration_*_matrix.rs`）纳入 CI：有 env 凭据的引擎跑真连；无 env 的自动跳过（沿用现有 env 门控机制，如 `SZ_ORM_POLARDBX_URL` 等）。
3. 验收：yaml 通过 `python -c "import yaml,yaml.safe_load"` 类解析校验；本地至少实测一个矩阵套件的 env 门控跳过路径为绿。

### P1-2 G20 变异覆盖 B 层滚动排期

1. 依据 AGENTS.md 门禁 20 三口径，列出尚未滚动的大模块（dialect/query/pool 之外），制定分批计划（每批一个模块、`--jobs 2`、独立 CARGO_TARGET_DIR）。
2. 将计划写入 `docs/assessment/` 一份简短排期文档；本轮至少实际执行一个模块的首轮变异并记录杀率（时间不够则跑子集，如实记录）。

### P2-1 社区化基础

1. 检查 `CONTRIBUTING.md` 与 README 的英文文档完整性；补齐缺失部分（贡献流程、门禁说明引用 AGENTS.md）。
2. 将 ci.yml 中可云端跑的门禁（G18/G15/G12/G9-strict/G35/G36 等 python 门禁）确认已在 CI job 中；缺失的补上。

### P2-2 性能基准入库

1. 运行 `cargo bench -p sz-orm-core`（或既有 bench-comparison 子集），将 criterion 产物（estimates.json 等）提交入库存档，更新 bench-comparison/BENCHMARK_REPORT.md 的数据日期。

### P3（可选，时间允许）

1. rust 镜像容器化门禁演练：`wsl -d Ubuntu -u root -- bash -c 'docker pull rust:1.99'` 后在容器内跑 `cargo clippy -p sz-orm-cabi`，验证容器化 cargo 门禁链路。
2. SzRSQL 之外新增方言的文档口径收敛：README 方言表标注「SQL 生成 / 真连验证」两级。

## 全局验收（收尾必做）

1. `python scripts/check-metrics-real.py` → exit 0
2. `bash scripts/audit-verify.sh docs/assessment/2026-11-21-deep-differential-redteam-review.md` → 0 失败
3. `cargo test -p sz-orm-core --lib` → 0 failed
4. `cargo clippy -p sz-orm-core -p sz-orm-cabi --all-targets -- -D warnings` → exit 0
5. 所有提交均为 conventional commit 且只包含本任务文件；`git status` 中不残留本任务未提交文件。
6. 最终汇报：逐项列「任务 → 证据（命令 + EXIT 码 / 测试输出）→ commit hash」。

## 禁止事项

- 禁止修改 szrsql 上游仓库（ADR-0001）。
- 禁止占位实现与幻影测试（断言必须验证行为副作用）。
- 禁止未附命令输出即标记完成。
- 禁止提交不属于任务清单的文件（含并行会话未完成工作）。
