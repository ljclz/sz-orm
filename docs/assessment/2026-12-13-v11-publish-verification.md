# 2026-12-13 v11.0.0 发布恢复执行回执（E5-publish-resume·句柄 2）

> 执行者：E5-publish-resume 句柄 2（句柄 1 死于本地宿主 database is locked，crates.io 实证零上传）
> 时间窗：2026-12-13 15:42 ~ 16:21（基线扫描 15:42~15:50；发布 16:04~16:18）
> 租约 base：2e186e1c；write-set：本回执 + CLAIMS.md + docs/通信板.md

## 一、执行过程

1. **批序**：`python scripts/check-publish-matrix.py --batches` 取 12 拓扑批（批 1=26 包 … 批 12=cli）。
2. **基线扫描**（2026-12-13 15:42~15:50，crates.io API 逐包核实 70 包）：
   - sz-orm-adaptive / sz-orm-ai-designer = **11.0.0**（句柄 1 已发，already 跳过）
   - sz-orm-js / sz-orm-python = **0.1.0**（独立版本线，crates.io 已有 0.1.0 == 本地声明，跳过）
   - 其余 66 包 = 10.13.5（待发 11.0.0）
3. **根修实证**：本机 cargo 源被 tuna source-replacement，`cargo publish` 必须 `--registry crates-io`（句柄 1 死前发现被本线证实：无 flag 报 "crates-io is replaced with non-remote-registry source registry `tuna`"）。
4. **发布（批 1 内，`cargo publish -p <crate> --all-features --allow-dirty --registry crates-io`）**：
   - sz-orm-audit 16:04 发成功（人工首跑）；sz-orm-auth 16:06 发成功（ps1 批驱动）
   - sz-orm-crypto 首跑 [28] 上传超时失败 → 预案重试（sleep 45s）第 2 次成功 16:11
   - sz-orm-es 16:13 发成功（python 弹性驱动 `ci/state/e5-publisher.py`：API 预检 skip-already + 3 次重试 + 429/超时预案 + 逐包发布后 API 复核 + 逐批结果落盘）
   - **sz-orm-graph：3 次发布尝试全部 [28] Connection timed out（16:13~16:18）→ 触发红线「单包 3 次重试失败→停手登记清单等总控裁决不跳批」，16:18 停手**

## 二、核实表（crates.io API max_version，python json 解析，16:21 终态核实）

| 包 | 批序 | 发布动作 | 时间 | 结果 | API 核实（16:21） |
|----|------|----------|------|------|--------------------|
| sz-orm-adaptive | 1 | — | （句柄 1） | already=11.0.0 | 11.0.0 ✅ |
| sz-orm-ai-designer | 1 | — | （句柄 1） | already=11.0.0 | 11.0.0 ✅ |
| sz-orm-audit | 1 | cargo publish --registry crates-io | 16:04 | published | 11.0.0 ✅ |
| sz-orm-auth | 1 | 同上 | 16:06 | published | 11.0.0 ✅ |
| sz-orm-crypto | 1 | 同上（1 次超时重试后成功） | 16:11 | published | 11.0.0 ✅ |
| sz-orm-es | 1 | 同上 | 16:13 | published | 11.0.0 ✅ |
| sz-orm-graph | 1 | 3 次尝试均 [28] 超时 | 16:13~16:18 | **failed3x → 红线停手** | 10.13.5（未上传，发布面无污染） |
| sz-orm-lsp ~ sz-orm-websocket（批 1 余 20 包）及批 2~12（63 包） | — | 未执行（停手令） | — | 未发 | 基线 10.13.5 |

发布后逐包 API 复核由驱动在线执行：audit/auth/crypto/es 发布即时复核均为 11.0.0，终态复核 16:21 与之一致。

## 三、汇总

- 已发（句柄 1）：2（adaptive、ai-designer）
- 新发（本线）：**4**（audit、auth、crypto、es）
- 跳过：2（sz-orm-js、sz-orm-python——独立 0.1.0 版本线，crates.io 已有同名版本）
- 失败待总控裁决：**1**（sz-orm-graph，网络层 [28] 超时 ×3，非凭据/版本问题；API 证实零上传）
- 未执行（停手令波及）：63 包（批 1 余 20 + 批 2~12 全部）
- 宿主 "database is locked" 类错误：**未复现**（停手死因是 crates.io 上传通道网络超时，非本地宿主）

## 四、证据锚

- 发布日志：`ci/state/e5-publish-run.log`（驱动完整输出，含 ALREADY/published/failed3x 逐行 + verify 行）
- 驱动脚本：`ci/state/e5-publisher.py`（12 批拓扑 + 红线自动停手）
- 首两包人工日志：会话内 cargo publish 输出（Uploaded … Published … at registry crates-io）
- 基线扫描：`ci/state/publish-verify-baseline.json`（70 包 15:42~15:50 快照）

## 五、遗留

1. sz-orm-graph 及后续 63 包待网络恢复后由总控重派续发（驱动可从批 1 sz-orm-graph 断点续跑：`python ci/state/e5-publisher.py 1`，已发包自动 ALREADY 跳过）。
2. Cargo.lock 内 serde 1.0.229 等 4 包 yanked 警告（publish 校验期警告，未阻断上传），登记不动 deny.toml/版本号（红线）。
