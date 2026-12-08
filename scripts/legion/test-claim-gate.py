#!/usr/bin/env python3
"""claim-gate 红绿测试（12 案）——先于启用运行；改门禁逻辑后必须全部重跑。

> 登记头注（惠店云 v0.1.5 批，2026-12-07）：本文件原样复制自 legion-zcode-kit v0.4
> （legion-zcode-kit/scripts/legion/test-claim-gate.py），逻辑零改动（仅加本头注）。

运行：python scripts/legion/test-claim-gate.py
每案建临时 git 仓 + 临时 CLAIMS，exit 码即断言（红样本必须拒、绿样本必须过）。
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

print("=== claim-gate 红绿:", "PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
