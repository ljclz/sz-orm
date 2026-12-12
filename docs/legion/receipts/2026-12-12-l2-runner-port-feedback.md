<!-- 反哺回执 · L2 runner 装备批（2026-12-12，sess_942ae8cc 总控续任批）——投递 Legion 母仓 legion-zcode-kit（配方源=链管家 scripts/ci/poll_runner.py + 存量项目Legion化章程.md §31 L2 runner 三条） -->

# L2 runner 移植反哺回执 · sz-orm（Rust workspace 适配点）

> **凭证**：装备三件全落地（scripts/ci/poll_runner.py + szorm-runner-task.bat + run_hidden.vbs + 计划任务 szorm-legion-l2-runner 5min 省燃）+ AGENTS.md 上岗行 + role-memory-总控 交接段。本回执 = Rust workspace 适配配方，供 kit 存量项目 Rust 化复用。

## 配方差异（相对链管家 PHP 版原装，6 点）

1. **远端口径**：`fetch origin main` 失败（无网窗口）退化为验本地 `HEAD`——Rust 仓本地先行开发模式常见，原版直接 `rev-parse origin/main` 会整轮空转。
2. **gate 接线**：Rust 仓用 `scripts/gate.sh` 全链（fmt/check/clippy/test/doc/契约/注入扫描/feature 组合/ADR-0001/文档一致性/审计验证）替代 `gate.sh`+`phpunit` 双段；判定单一段 EXIT。
3. **target 隔离**：`CARGO_TARGET_DIR` 指独立目录（本仓 `D:/cargo-target-l2`，可 `SZORM_L2_TARGET_DIR` 覆盖）——并行变异跑/门禁跑共享 target 会 link.exe 1104 互杀 + 磁盘挤占（sz-orm 仓 94G 主 target 教训）。
4. **os error 206 根因**：`cargo fmt --all -- --check` 在 70+ 包 workspace 触发 Windows CreateProcessW 命令行 32767 字符上限——gate 脚本必须逐包 fmt（`check-fmt-all.sh` 同源件）。**首件回执即抓到该假红**（e88abdeb FAIL），活体证据与根修同轮完成。
5. **python 版本钉死**：宿主默认 `python`=3.8 不支持 `int | None` 运行时求值（PEP 604），bat 内写死 `D:\BtSoft\python311\python.exe`；PATH 注入 cargo/git/python 绝对路径（lgj v0.1.15/v0.1.66 教训同源）。
6. **bat 编码铁律**：cmd 以 ANSI 代码页解析 .bat——含 CJK 的 UTF-8 bat 会被 mojibake 拆行炸成乱命令（`'r' 不是内部或外部命令` 实测）；修复=CJK 路径段用 GBK 字节编码 + CRLF 行尾 + 注释纯 ASCII（同磁盘清理记忆「含中文的 .ps1 会炸」家族坑）。

## 装备件清单（sz-orm 仓落点）

| 件 | 路径 | 说明 |
|---|---|---|
| 轮询器 | `scripts/ci/poll_runner.py` | 移植件：worktree 隔离 + 锁 + stale 接管 + RUN_TIMEOUT + 脏区清单 |
| 任务壳 | `scripts/ci/szorm-runner-task.bat` | GBK+CRLF+ASCII 注释；PATH/`CARGO_TARGET_DIR` 写死 |
| 无窗器 | `scripts/ci/run_hidden.vbs` | szrsql-patrol 同款模板 |
| 计划任务 | `szorm-legion-l2-runner` | 5min Repetition/IgnoreNew/72h limit/StartWhenAvailable |
| 回执面 | `ci/receipts/<sha>.md` + `ci/state.json` | gitignore 面（不入库） |

## 根修外溢

- `scripts/gate.sh` 关卡 1：`cargo fmt --all` → 逐包 `check-fmt-all.sh`（gate.ps1 已知同根因，bash 版此前漏改）——runner 首件回执实证后同轮根修，`gate.sh --fast` 3 关 898s 全绿验证。
