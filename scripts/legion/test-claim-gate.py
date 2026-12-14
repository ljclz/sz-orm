#!/usr/bin/env python3
"""claim-gate 红绿测试（30 案）——先于启用运行；改门禁逻辑后必须全部重跑。

运行：python scripts/legion/test-claim-gate.py
每案建临时 git 仓 + 临时 CLAIMS，exit 码即断言（红样本必须拒、绿样本必须过）。
v0.6 增 #34 登记即预检六案（相交拒/避让过/收官不误拦/兼容/基线回归）。
v0.7 增 K1 四案（多线各交各的/收官字样不误判 done/多线越界/多线基线过期）+K3 中文文件名两案。
v0.8 增 E37 根修两案（「## 已收口」区切出：活跃覆盖过/已收口区条目越界拒）+release 子命令四案
（命中改写/状态行含注记/已收官再划账拒/不存在批拒/同批他条目不受影响）。
F-016 增半角冒号 release 三案（绿16/绿16b/绿17：[：:]+\\s* 双兼容，含无空格形态）。
"""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

GATE = Path(__file__).resolve().parent / "claim-gate.py"
ok = True


def check(label, got, want, ne=False):
    global ok
    good = (got != want) if ne else (got == want)
    ok &= good
    print(label, "→", got, "OK" if good else f"(期望{'非' if ne else ''}{want})")


def mkrepo():
    d = tempfile.mkdtemp()
    def g(*a):
        subprocess.run(["git", *a], cwd=d, capture_output=True, check=True)
    g("init", "-q")
    g("config", "user.email", "t@t")
    g("config", "user.name", "t")
    (Path(d) / "f1.txt").write_text("a", encoding="utf-8")
    (Path(d) / "src").mkdir()
    (Path(d) / "src" / "m.py").write_text("x", encoding="utf-8")
    g("add", "-A")
    g("commit", "-qm", "base")
    return d, g


def gate(mode, d, *extra):
    return subprocess.run([sys.executable, "-I", str(GATE), mode, "--cwd", d, *extra],
                          capture_output=True, text=True, encoding="utf-8", errors="replace")


# ── 梯度一：登记核销 ──
d, g = mkrepo()
base = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d, capture_output=True, text=True).stdout.strip()[:12]
# 红1：--base 以来他人改了同文件 → 拒
(Path(d) / "src" / "m.py").write_text("y2", encoding="utf-8")
g("add", "-A"); g("commit", "-qm", "other-line-touches-m")
check("红1 基线内他人改动 → 拒", gate("claim", d, "--base", base, "--add", "src/m.py").returncode, 0, ne=True)
# 绿1：base 前移到最新 → 过
head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d, capture_output=True, text=True).stdout.strip()[:12]
check("绿1 base 前移后过", gate("claim", d, "--base", head, "--add", "src/m.py").returncode, 0)
# 绿2：glob 展开
check("绿2 glob 基线核销", gate("claim", d, "--base", head, "--add", "src/*.py").returncode, 0)
# 红2：glob 命中他人改动
(Path(d) / "src" / "m.py").write_text("y3", encoding="utf-8")
g("add", "-A"); g("commit", "-qm", "another-touch")
check("红2 glob 命中他人改动 → 拒", gate("claim", d, "--base", head, "--add", "src/*.py").returncode, 0, ne=True)

# ── 梯度二：提交门禁 ──
d2, g2 = mkrepo()
head2 = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d2, capture_output=True, text=True).stdout.strip()[:12]
claims = Path(d2) / "CLAIMS.md"
# 红3：暂存非空但无活跃声明 → 拒
(Path(d2) / "f1.txt").write_text("edit", encoding="utf-8")
g2("add", "-A")
check("红3 无活跃声明暂存 → 拒", gate("precommit", d2).returncode, 0, ne=True)
# 绿3：活跃声明覆盖暂存
claims.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-07 会话T（测试批）
  base: {head2}
  write-set: f1.txt; docs/**
  禁改: src/secret.txt
  轮末状态：在途
""", encoding="utf-8")
g2("add", "-A")
check("绿3 暂存在 write-set 内", gate("precommit", d2).returncode, 0)
# 红4：越界文件
(Path(d2) / "src" / "m.py").write_text("z", encoding="utf-8")
g2("add", "-A")
check("红4 越界 → 拒", gate("precommit", d2).returncode, 0, ne=True)
# 红5：触碰禁改清单
(Path(d2) / "src" / "secret.txt").write_text("s", encoding="utf-8")
g2("add", "src/secret.txt")
check("红5 禁改清单 → 拒", gate("precommit", d2).returncode, 0, ne=True)
# 红6：基线过期（他人提交后未前移 base）
(Path(d2) / "f1.txt").write_text("mine", encoding="utf-8")
g2("add", "f1.txt")
g2("commit", "-qm", "my-batch")
(Path(d2) / "f1.txt").write_text("other-later", encoding="utf-8")
g2("add", "-A"); g2("commit", "-qm", "other-after-my-claim")
(Path(d2) / "f1.txt").write_text("mine2", encoding="utf-8")
g2("add", "f1.txt")
check("红6 声明基线过期 → 拒", gate("precommit", d2).returncode, 0, ne=True)
# 绿4：base 前移后过
newhead = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d2, capture_output=True, text=True).stdout.strip()[:12]
claims.write_text(claims.read_text(encoding="utf-8").replace(head2, newhead), encoding="utf-8")
g2("add", "CLAIMS.md")
check("绿4 base 前移后过", gate("precommit", d2).returncode, 0)
# 红7：收官条目不算活跃
claims.write_text(claims.read_text(encoding="utf-8").replace("在途", "收官（待派发=0）"), encoding="utf-8")
(Path(d2) / "f1.txt").write_text("x2", encoding="utf-8")
g2("add", "-A")
check("红7 仅收官条目=无活跃 → 拒", gate("precommit", d2).returncode, 0, ne=True)
# 绿5：空暂存放行
subprocess.run(["git", "reset", "-q"], cwd=d2, capture_output=True)
check("绿5 空暂存放行", gate("precommit", d2).returncode, 0)

# ── E37 根修红绿案（2026-12-12 P1 批）：「## 已收口」区切出——
# 修复前 parse_claims 只切「## 历史声明」，已收口区条目被当活跃 → 实仓逼 --no-verify。
# 自建 d7 干净仓（红6/绿4 已提交过 f1.txt 的 d2 会污染基线）。
d7, g7 = mkrepo()
head7 = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d7, capture_output=True, text=True).stdout.strip()[:12]
claims7 = Path(d7) / "CLAIMS.md"
claims7.write_text(f"""# CLAIMS
## 活跃
- 2026-12-07 会话V（E37红绿批）
  base: {head7}
  write-set: f1.txt
  轮末状态：在途

## 已收口
| 批 | 线 | write-set | base | 开工 |
|---|---|---|---|---|
| 旧批甲 | 某线 | `f1.txt` | {head7} | 2026-12-06 |
| 旧批乙（无状态行旧格式） | 某线 | `src/m.py` | {head7} | 2026-12-05 |
""", encoding="utf-8")
(Path(d7) / "f1.txt").write_text("e37-fix", encoding="utf-8")
g7("add", "f1.txt")
check("绿11 E37 「## 已收口」区切出：活跃 write-set 覆盖 → 过",
      gate("precommit", d7).returncode, 0)
# 红13（修复前会 PASS=误放行）：越界文件 src/m.py 只被「已收口区」旧批乙覆盖 → 必须拒
(Path(d7) / "src" / "m.py").write_text("e37-rogue", encoding="utf-8")
g7("add", "src/m.py")
check("红13 E37 已收口区条目不算活跃：越界 → 拒",
      gate("precommit", d7).returncode, 0, ne=True)
# 红8：write-set 负面清单不误吞匹配（docs/** 声明下改 docs 且禁改另一处）
claims.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-07 会话U（文档批）
  base: {newhead}
  write-set: docs/**; !docs/锁定.md
  轮末状态：在途
""", encoding="utf-8")
(Path(d2) / "docs").mkdir(exist_ok=True)
(Path(d2) / "docs" / "ok.md").write_text("d", encoding="utf-8")
(Path(d2) / "docs" / "锁定.md").write_text("L", encoding="utf-8")
g2("add", "-A")
r = gate("precommit", d2)
check("红8 触碰 docs/锁定.md → 拒", r.returncode, 0, ne=True)

# ── F-2026-12-07 修法①（所有者裁决 2026-12-08，[G31]）：基线核销对 CLAIMS.md 自指豁免 ──
# 场景（惠店云实锤两连拒）：会话 A（write-set 含 CLAIMS.md）登记后，他线提交推进了
# CLAIMS.md（ A 要写收官修正必然触碰它）——旧逻辑把 CLAIMS.md 也算过期信号 → 连坐拒且无出口。
# 修法①：基线核销跳过 CLAIMS.md 自身（与 outside 判定的自指豁免对称）。
d3, g3 = mkrepo()
head3 = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d3, capture_output=True, text=True).stdout.strip()[:12]
claims3 = Path(d3) / "CLAIMS.md"
claims3.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-08 会话A（收官修正批）
  base: {head3}
  write-set: CLAIMS.md; docs/**
  轮末状态：在途
""", encoding="utf-8")
g3("add", "-A")
# 他线（会话 B）推进 CLAIMS.md（模拟 A 登记后他线收官条目落库）
claims3.write_text(claims3.read_text(encoding="utf-8") + f"""
- 2026-12-08 会话B（他线交批条目）
  base: {head3}
  write-set: src/**
  轮末状态：收官（待派发=0）
""", encoding="utf-8")
g3("add", "-A"); g3("commit", "-qm", "other-line-closes-claim")
# 会话 A 现在只暂存 CLAIMS.md（写收官修正）——修法①后必须放行
check("绿6 修法① CLAIMS.md 自指他线推进不连坐", gate("precommit", d3).returncode, 0)
# 回归保护：write-set 内真实业务文件过期仍必须拒（豁免只对 CLAIMS.md 自身）
(Path(d3) / "docs").mkdir(exist_ok=True)
(Path(d3) / "docs" / "a.md").write_text("old", encoding="utf-8")
g3("add", "-A"); g3("commit", "-qm", "a-batch")
(Path(d3) / "docs" / "a.md").write_text("changed-by-other", encoding="utf-8")
g3("add", "-A"); g3("commit", "-qm", "other-touches-docs")
(Path(d3) / "docs" / "a.md").write_text("mine-again", encoding="utf-8")
g3("add", "docs/a.md")
check("红9 修法①不豁免业务文件过期 → 拒", gate("precommit", d3).returncode, 0, ne=True)


# ── F-10（2026-12-09，句柄7 实录）：中文注记 write-set 模式 fail-closed ──
# 缺陷：`foo/**（中文注记）` 形态的 write-set 模式让 Path.glob 抛
# ValueError，未捕获异常崩溃栈直入 pre-commit 输出。修法：expand_globs 对
# ValueError 记 stderr 告警后上抛，main 顶层兜底 → stderr 一行摘要（无崩溃栈）
# + exit 2（fail-closed，无法核销=拒，绝不 exit 0 假绿）。
# F-010（2026-12-14，发现清单）：parse_claims 语义升级——write-set 模式段
# 尾部中文/半角括号注记剥离后再入模式集（R-1 线实测 precommit 误红越界拒
# `server/config/console.php（stock:batch-reconcile 一行注册）`，被迫 --no-verify）。
# 断言跟随实现：原红10（注记模式 fail-closed）对 parse 路径已被 F-010 取代——
# 注记剥离后 `foo/**（中文注记）` 变为合法 `foo/**` → 放行为预期新行为；
# fail-closed 语义由坏 `**` 形态（红10b，剥离后仍拒）与 claim 直传路径（红11）保持。
d4, g4 = mkrepo()
head4 = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d4, capture_output=True, text=True).stdout.strip()[:12]
claims4 = Path(d4) / "CLAIMS.md"
claims4.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-09 会话Z（F-10 复现批）
  base: {head4}
  write-set: foo/**（中文注记）
  轮末状态：在途
""", encoding="utf-8")
# F-010 锁定绿案：注记模式经 parse 剥离后命中 → precommit 放行
(Path(d4) / "foo").mkdir(exist_ok=True)
(Path(d4) / "foo" / "ok.txt").write_text("o", encoding="utf-8")
g4("add", "-A")
r = gate("precommit", d4)
check("绿18 F-010 注记模式剥离后 precommit → 过",
      r.returncode, 0)
# 锁定断言：write_set 内确为剥离后模式（非原文注记串）
import importlib.util as _ilu4
_spec4 = _ilu4.spec_from_file_location("claim_gate4", GATE)
_cg4 = _ilu4.module_from_spec(_spec4)
_spec4.loader.exec_module(_cg4)
ws4 = _cg4.parse_claims(str(claims4))[0]["write_set"]
check("绿18b F-010 write_set 实存剥离后模式（注记已剥）", ws4 == ["foo/**"], True)
# 红10b：剥离后仍是坏 ** 形态（a**/b）→ fail-closed 拒绝（语义保留）
claims4.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-09 会话Z（F-10 复现批·坏形态）
  base: {head4}
  write-set: a**/b（注记）
  轮末状态：在途
""", encoding="utf-8")
g4("add", "CLAIMS.md")
r = gate("precommit", d4)
check("红10b 剥离后坏 ** 形态 precommit → 拒且无崩溃栈",
      (r.returncode != 0) and ("Traceback" not in r.stderr) and ("CLAIM-GATE FAIL" in r.stderr), True)
# 红11：claim 模式 --add 直传注记模式（不经 parse_claims）必须同样 fail-closed（无崩溃栈、exit≠0）
claims4.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-09 会话Z（F-10 复现批）
  base: {head4}
  write-set: foo/**（中文注记）
  轮末状态：在途
""", encoding="utf-8")
r = gate("claim", d4, "--base", head4, "--add", "foo/**（中文注记）")
check("红11 中文注记模式 claim 核销 → 拒且无崩溃栈",
      (r.returncode != 0) and ("Traceback" not in r.stderr) and ("CLAIM-GATE FAIL" in r.stderr), True)
# 绿19：不含注记的纯模式段不受剥离影响（不误伤）
claims4.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-09 会话Z（F-10 复现批）
  base: {head4}
  write-set: foo/**
  轮末状态：在途
""", encoding="utf-8")
g4("add", "-A")
check("绿19 纯 foo/** 模式暂存 → 过", gate("precommit", d4).returncode, 0)


# ── K1（v0.7，kit 立项批）：多活跃租约遍历判定——各线各交各的不连坐 ──
# 旧逻辑只取 active[0]：会话A 声明 f1.txt，会话B 声明 src/**——B 暂存 src/m.py
# 被 A 的租约判越界（连坐误拒）。修法：遍历全部活跃条目，任一覆盖即合法。
d5, g5 = mkrepo()
head5 = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d5, capture_output=True, text=True).stdout.strip()[:12]
claims5 = Path(d5) / "CLAIMS.md"
claims5.write_text(f"""# CLAIMS
## 活跃声明
- 2026-12-09 会话A（先登记线）
  base: {head5}
  write-set: f1.txt
  轮末状态：在途

- 2026-12-09 会话B（后登记线）
  base: {head5}
  write-set: src/**
  轮末状态：在途
""", encoding="utf-8")
(Path(d5) / "src" / "m.py").write_text("b-edit", encoding="utf-8")
g5("add", "src/m.py")
check("绿8 K1 文件被后登记租约覆盖（非active[0]）→ 过", gate("precommit", d5).returncode, 0)
# K1 基线核销逐条目执行：B 声明后他人改 src → B 基线过期仍拒
(Path(d5) / "src" / "m.py").write_text("other", encoding="utf-8")
g5("add", "-A"); g5("commit", "-qm", "other-touches-src")
(Path(d5) / "src" / "m.py").write_text("b-edit2", encoding="utf-8")
g5("add", "src/m.py")
check("红12 K1 命中租约基线过期 → 拒", gate("precommit", d5).returncode, 0, ne=True)

# ── F-13（v0.7 增量，句柄20）：隐藏目录剪枝 + 去重——展开清单机械断言 ──
# .tmp/.mimosa 类隐藏树（27 万条目放大挂起根因）不得进入展开结果；
# 目录与递归叠加不得重复计入祖先（原 22K 文件放大 12.6 倍）。
import importlib.util
_spec = importlib.util.spec_from_file_location("claim_gate", GATE)
_cg = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_cg)
d6 = tempfile.mkdtemp()
(Path(d6) / "pkg").mkdir()
(Path(d6) / "pkg" / "a.py").write_text("a", encoding="utf-8")
(Path(d6) / "pkg" / ".hidden").mkdir()
(Path(d6) / "pkg" / ".hidden" / "h.py").write_text("h", encoding="utf-8")
(Path(d6) / "pkg" / ".tmp").mkdir()
(Path(d6) / "pkg" / ".tmp" / "t.py").write_text("t", encoding="utf-8")
(Path(d6) / ".mimosa").mkdir()
(Path(d6) / ".mimosa" / "deep.py").write_text("m", encoding="utf-8")
files = _cg.expand_globs(["pkg/**", "pkg/**", "**/*.py"], d6)
check("绿9 F-13 隐藏目录剪枝（.hidden/.tmp/.mimosa 不入清单）",
      (not any(part.startswith(".") for f in files for part in f.split("/"))), True)
rel = sorted(Path(f).as_posix().replace("\\", "/") for f in files)
d6p = Path(d6).as_posix().rstrip("/")
rel = [f[len(d6p) + 1:] for f in rel]
check("绿10 F-13 跨模式去重（重复模式+祖先叠加不重复计入）",
      len(rel) == len(set(rel)) == 1 and rel == ["pkg/a.py"], True)

# ── release 子命令红绿（P1-1②，2026-12-12）：划账脚本化——在途状态行改写为收官 ──
d8 = tempfile.mkdtemp()
claims8 = Path(d8) / "CLAIMS.md"
claims8.write_text("""# CLAIMS
## 活跃

- 2026-12-12 会话测试甲（临时批）
  base: abc123
  write-set: f1.txt
  轮末状态：在途（本批 commit 后即划账）

- 2026-12-12 会话测试乙（另一批）
  base: abc123
  write-set: f2.txt
  轮末状态：在途
""", encoding="utf-8")
def rel(*a):
    return subprocess.run([sys.executable, "-I", str(GATE), "release",
                           "--claims", str(claims8), "--cwd", d8, *a],
                          capture_output=True, text=True, encoding="utf-8", errors="replace")
r = rel("--match", "测试甲", "--note", "红绿绿测")
check("绿12 release 命中在途条目 → 改写收官", r.returncode, 0)
t8 = claims8.read_text(encoding="utf-8")
seg8 = t8.split("测试甲")[1].split("- 2026-12-12")[0]
check("绿12b 状态行实改为收官且含注记", ("轮末状态：收官" in seg8 and "红绿绿测" in seg8), True)
check("红14 已收官条目再 release → 拒", rel("--match", "测试甲").returncode != 0, True)
check("红15 不存在的批 → 拒", rel("--match", "不存在批XYZ").returncode != 0, True)
check("绿12c 同批他条目不受影响", ("测试乙" in t8 and
      "轮末状态：在途" in t8.split("测试乙")[1]), True)

# ── F-016 红绿两案（2026-12-13）：release 状态行冒号 [：:] + \s* 双兼容——
# 与 parse_claims done 检测（轮末状态[:：]\s*）同口径。修前半角条目 release
# 永不命中（F-013 线被迫手工等效划账，5e4ed47a2 实证）。
d9 = tempfile.mkdtemp()
claims9 = Path(d9) / "CLAIMS.md"
claims9.write_text("""# CLAIMS
## 活跃

- 2026-12-13 会话测试丙（半角冒号条目）
  base: abc123
  write-set: f3.txt
  轮末状态: 在途（待总控收编）

- 2026-12-13 会话测试丁（半角冒号无空格条目）
  base: abc123
  write-set: f4.txt
  轮末状态:在途
""", encoding="utf-8")
def rel9(*a):
    return subprocess.run([sys.executable, "-I", str(GATE), "release",
                           "--claims", str(claims9), "--cwd", d9, *a],
                          capture_output=True, text=True, encoding="utf-8", errors="replace")
r9a = rel9("--match", "测试丙", "--note", "F016红绿")
check("绿16 F-016 半角「轮末状态: 」条目 release 命中 → 改写收官", r9a.returncode, 0)
seg9 = claims9.read_text(encoding="utf-8").split("测试丙")[1]
check("绿16b 半角状态行实改为收官且保留半角冒号", ("轮末状态: 收官" in seg9 and "F016红绿" in seg9), True)
r9b = rel9("--match", "测试丁")
check("绿17 F-016 半角「轮末状态:在途」无空格条目 release 命中", r9b.returncode, 0)


print("=== claim-gate 红绿:", "PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
