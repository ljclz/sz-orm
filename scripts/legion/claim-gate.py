#!/usr/bin/env python3
"""claim-gate —— write-set 租约门禁（legion-zcode-kit v0.4）

> 登记头注（惠店云 v0.1.5 批，2026-12-07）：本文件原样复制自 legion-zcode-kit v0.4
> （legion-zcode-kit/scripts/legion/claim-gate.py），逻辑零改动（仅加本头注）；
> 门禁脚本自身改动须提交信息单独标记 [G31] 并人工审批（AGENTS 幻影防御条款）。

把 write-set 声明从"文本"升级为"可执行租约"，堵两类机器不可见的失约：
  ①声明过期——登记后、提交前，write-set 内文件被他人改动而本会话不知情；
  ②声明失约——提交内容根本不在本人活跃声明的 write-set 内。

两种用法：
  登记（--claim <claims路径> --base <commit> --add "路径1;路径2"）
      → 核销基线：对声明路径逐个查 `git log <base>..HEAD` —— 有人先改=拒绝登记并指认冲突 commit
  提交（pre-commit 钩子，无参数，读暂存区）
      → 对暂存的每个文件：必须落在本人活跃声明 write-set 内，越界=拒
        （本会话=最近登记且未收官的条目；无活跃声明且暂存非空=拒，附豁免出口）

write-set 语法：分号分隔；支持 glob（fnmatch）；支持 `!` 前缀负面清单（禁改）。
豁免：--no-verify 须在 CLAIMS 登记理由（三件套，收银台回执 §三.3）——本脚本不拦
no-verify，但 pre-commit 调用方应在 CLAIMS 里查三件套。

零依赖，仅标准库。红绿测试见同目录 test-claim-gate.py（12 案）。
"""
import argparse
import fnmatch
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

CLAIMS_DEFAULT = "CLAIMS.md"
# CLAIMS 条目解析（收银台 v0.3 格式：列表项 + 缩进字段行）
_ENTRY_HEAD = re.compile(r"^-\s+(\d{4}-\d{2}-\d{2}).*?会话(\S+?)[（(]", re.M)
_FIELD = re.compile(r"^\s+(write-set|base|轮末状态|status):\s*(.+)$", re.M)


def _git(*args: str, cwd: str = None) -> str:
    # v0.5 P1 修复（dbsyncer 试点实锤）：-c core.quotepath=false——非 ASCII 文件名
    # （中文仓/Windows 中文环境）被 git 转义加引号 → precommit 对全绿暂存假红
    r = subprocess.run(["git", "-c", "core.quotepath=false", *args], capture_output=True, timeout=15, cwd=cwd)
    if r.returncode != 0:
        raise RuntimeError(r.stderr.decode("utf-8", "replace").strip()[:200])
    return r.stdout.decode("utf-8", "replace")


def parse_claims(claims_path: str) -> list:
    """解析 CLAIMS.md → [{session, base, write_set[], done, raw}]（活跃区，新条目在前）。"""
    text = Path(claims_path).read_text(encoding="utf-8", errors="replace")
    if "## 历史声明" in text:
        text = text.split("## 历史声明")[0]  # 只取活跃区
    entries = []
    blocks = re.split(r"\n(?=-\s+\d{4}-\d{2}-\d{2})", text)
    for b in blocks:
        head = _ENTRY_HEAD.search(b)
        if not head:
            continue
        ws = re.search(r"^\s+write-set:\s*(.+?)(?=\n\s+\w+:|\n- |\Z)", b, re.M | re.S)
        base = re.search(r"^\s+base:\s*([0-9a-f]{7,40})", b, re.M)
        done = re.search(r"轮末状态[:：]\s*收官", b) or "✅" in b[:60]
        paths = []
        if ws:
            for seg in re.split(r"[;；\n]", ws.group(1)):
                seg = seg.strip()
                if seg and not seg.startswith(("（", "(")):
                    paths.append(seg)
        entries.append({
            "session": head.group(2),
            "base": base.group(1) if base else None,
            "write_set": paths,
            "done": bool(done),
            "raw": b[:200],
        })
    return entries


def match_path(path: str, patterns: list) -> bool:
    """路径是否命中 write-set 模式（支持 glob 与目录前缀）。"""
    path = path.replace("\\", "/")
    for pat in patterns:
        pat = pat.strip().strip('"').replace("\\", "/")
        if not pat:
            continue
        if pat in path or fnmatch.fnmatch(path, pat) or fnmatch.fnmatch(path, pat.rstrip("/") + "/*"):
            return True
        if path.startswith(pat.rstrip("/") + "/"):
            return True
    return False


def expand_globs(patterns: list, cwd: str) -> list:
    """把 glob/目录模式展开为实际文件清单（基线核销用）。

    F-2026-12-07 修法①配套（所有者裁决 2026-12-08，[G31]）：Path.glob('a/**') 不递归
    （只返回目录本身），基线核销对 '**' 形态整体空转——递归形态补 rglob 语义；
    glob 命中目录时纳入其下全部文件（核销按文件粒度）。
    """
    out = []
    for pat in patterns:
        pat = pat.strip().strip('"').replace("\\", "/")
        if any(ch in pat for ch in "*?["):
            root = Path(cwd)
            hits = []
            for p in root.glob(pat):
                if p.is_file():
                    hits.append(p.as_posix())
                elif p.is_dir():
                    hits.extend(q.as_posix() for q in p.rglob("*") if q.is_file())
            out.extend(hits)
        else:
            out.append(pat)
    return out


def cmd_claim(args) -> int:
    """登记核销：--base 以来 write-set 内有他人改动 → 拒。"""
    try:
        head = _git("rev-parse", "HEAD", cwd=args.cwd)[:12]
    except RuntimeError as e:
        print(f"CLAIM-GATE FAIL: 无法读 HEAD——{e}", file=sys.stderr)
        return 2
    base = args.base or "HEAD"
    conflicts = []
    for pat in expand_globs([p for p in args.add.split(";") if p.strip()], args.cwd):
        if pat.startswith("!"):
            continue  # 负面清单不核销
        try:
            log = _git("log", "--format=%h %s", f"{base}..{head}", "--", pat, cwd=args.cwd)
        except RuntimeError as e:
            print(f"CLAIM-GATE FAIL: git log 异常——{e}", file=sys.stderr)
            return 2
        if log.strip():
            conflicts.append((pat, log.strip().split("\n")[0]))
    if conflicts:
        print("CLAIM-GATE FAIL: write-set 内有他人先改（基线 %s..HEAD）——先读 CLAIMS/通信板，"
              "确认无冲突后把 base 前移到最新 commit 再登记：" % base, file=sys.stderr)
        for pat, c in conflicts:
            print(f"  冲突: {pat} ← {c}", file=sys.stderr)
        return 1
    print(f"CLAIM-GATE OK: 基线核销通过（{base}..{head} 内 write-set 零他人改动）")
    return 0


def cmd_precommit(args) -> int:
    """提交门禁：暂存文件必须落在本人活跃声明 write-set 内。"""
    try:
        staged = [f for f in _git("diff", "--cached", "--name-only", cwd=args.cwd).split("\n") if f.strip()]
    except RuntimeError as e:
        print(f"CLAIM-GATE FAIL: 无法读暂存区——{e}", file=sys.stderr)
        return 2
    if not staged:
        return 0
    entries = parse_claims(os.path.join(args.cwd, args.claims))
    active = [e for e in entries if not e["done"] and e["write_set"]]
    if not active:
        print("CLAIM-GATE FAIL: 暂存非空但 CLAIMS 无活跃 write-set 声明——先登记（含 write-set+base）再提交；"
              "或按三件套豁免（登记理由后 --no-verify）", file=sys.stderr)
        return 1
    me = active[0]  # 最近登记且未收官的条目
    patterns = me["write_set"]
    banned = [p for p in patterns if p.startswith("!")]
    allowed = [p for p in patterns if not p.startswith("!")]
    # 登记自指豁免：CLAIMS 文件自身（登记动作必然暂存它）不计越界
    claims_file = args.claims.replace("\\", "/")
    outside = [f for f in staged
               if not match_path(f, allowed) and f.replace("\\", "/") != claims_file]
    hit_banned = [f for f in staged if match_path(f, [b.lstrip("!") for b in banned])]
    if hit_banned:
        print(f"CLAIM-GATE FAIL: 暂存触碰禁改清单（会话{me['session']}）——{hit_banned[:5]}", file=sys.stderr)
        return 1
    if outside:
        print(f"CLAIM-GATE FAIL: 暂存文件不在会话{me['session']} write-set 内——{outside[:5]}；"
              f"write-set={allowed[:8]}。越界问题走发现清单，或更新声明（base 前移重登记）", file=sys.stderr)
        return 1
    # 基线核销（base 字段存在时）：登记后基线是否又前移了
    # F-2026-12-07 修法①（所有者裁决，[G31]）：基线核销对 CLAIMS.md 自指豁免——
    # 登记/收官动作必然触碰 CLAIMS.md，他线提交推进它不构成本会话的过期信号
    # （与 outside 判定的自指豁免对称；仓内文件名唯一，取 posix 名比对）。
    if me["base"]:
        try:
            head = _git("rev-parse", "HEAD", cwd=args.cwd)[:12]
            stale = []
            for pat in expand_globs(allowed, args.cwd):
                log = _git("log", "--format=%h", f"{me['base']}..{head}", "--", pat, cwd=args.cwd)
                if not log.strip():
                    continue
                if pat.replace("\\", "/") == claims_file:
                    continue  # 自指豁免：CLAIMS.md 自身被他线提交推进不算过期
                stale.append((pat, log.strip().split("\n")[0]))
            if stale:
                print(f"CLAIM-GATE FAIL: 声明基线过期——write-set 内 {stale[:3]} 在 base={me['base']} "
                      f"之后有他人提交，重读 CLAIMS 后把 base 前移重登记", file=sys.stderr)
                return 1
        except RuntimeError:
            pass  # 核销失败不拦提交（登记门已拦过）
    print(f"CLAIM-GATE OK: {len(staged)} 文件全在会话{me['session']} write-set 内，基线核销通过")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="write-set 租约门禁（kit v0.4）")
    sub = ap.add_subparsers(dest="mode", required=True)
    c = sub.add_parser("claim", help="登记核销：--base <commit> --add \"路径1;路径2\"（base 由调用方传，本模式不读 CLAIMS 文件）")
    c.add_argument("--base", default=None, help="基线 commit（缺省 HEAD，即只验此后新改动）")
    c.add_argument("--add", required=True, help="write-set 清单（分号分隔，支持 glob/!负面）")
    c.add_argument("--cwd", default=os.getcwd())
    p = sub.add_parser("precommit", help="提交门禁：暂存文件必须在本会话活跃 write-set 内")
    p.add_argument("--claims", default=CLAIMS_DEFAULT)
    p.add_argument("--cwd", default=os.getcwd())
    args = ap.parse_args()
    return cmd_claim(args) if args.mode == "claim" else cmd_precommit(args)


if __name__ == "__main__":
    sys.exit(main())
