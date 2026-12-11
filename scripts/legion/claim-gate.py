#!/usr/bin/env python3
"""claim-gate —— write-set 租约门禁（legion-zcode-kit v0.7）

把 write-set 声明从"文本"升级为"可执行租约"，堵两类机器不可见的失约：
  ①声明过期——登记后、提交前，write-set 内文件被他人改动而本会话不知情；
  ②声明失约——提交内容根本不在本人活跃声明的 write-set 内。

两种用法：
  登记（claim --base <commit> --add "路径1;路径2" [--claims CLAIMS.md]）
      → 核销基线：对声明路径逐个查 `git log <base>..HEAD` —— 有人先改=拒绝登记并指认冲突 commit
      → #34 登记即预检（v0.6，主干 v1.10 收敛，所有者开工令 2026-12-10）：--claims 提供时
        原子读 CLAIMS 活跃区，与各活跃租约机械相交检测，相交=拒并列出相交文件——
        登记与预检同一时点（弃预检凭证形态：TOCTOU+可伪造，环⑤裁决）
  提交（pre-commit 钩子，无参数，读暂存区）
      → 对暂存的每个文件：必须落在本人活跃声明 write-set 内，越界=拒
        （本会话=最近登记且未收官的条目；无活跃声明且暂存非空=拒，附豁免出口）
      → K1（v0.7，2026-12-10 kit 立项批）：判定从 active[0] 单条目改为遍历全部活跃条目——
        暂存文件被任一活跃租约覆盖即合法（治多线「各交各的」连坐误拒+收官态连坐，
        惠店云 10+ 次同根因 + [G31]）；基线核销对命中条目逐个执行。

write-set 语法：分号分隔；支持 glob（fnmatch）；支持 `!` 前缀负面清单（禁改）。
豁免：--no-verify 须在 CLAIMS 登记理由（三件套，收银台回执 §三.3）——本脚本不拦
no-verify，但 pre-commit 调用方应在 CLAIMS 里查三件套。

零依赖，仅标准库。红绿测试见同目录 test-claim-gate.py（22 案）。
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
    # E37 根修（2026-12-12 P1 批）：切区锚点扩为「历史声明|已收口」——
    # 本仓 CLAIMS 区头为「## 已收口」，旧逻辑只切「## 历史声明」→ 已收口区条目
    # 全被当活跃解析（无收官状态行的旧条目误判活跃，逼日常提交走 --no-verify 豁免）。
    text = re.split(r"^## (?:历史声明|已收口)", text, flags=re.M)[0]  # 只取活跃区
    entries = []
    blocks = re.split(r"\n(?=-\s+\d{4}-\d{2}-\d{2})", text)
    for b in blocks:
        head = _ENTRY_HEAD.search(b)
        if not head:
            continue
        # F-30（2026-12-12 回灌批实测修，huidianyun 实锚）：write-set 值=首行+2 空格缩进
        # 续行。原 re.S 跨行匹配会把块内无缩进注释行（如「复核裁决：…」）吞进
        # write-set 值，split(';') 后中文段被当 glob 模式 → 新版 fail-closed 误拒
        # 合法提交（huidianyun frontwire 复核裁决行实锚）。缩进续行仍支持多行 write-set。
        # E37 同批第二修（write-set 吞行根因）：lookahead「\w+:」只认半角冒号——
        # 「轮末状态：在途」用全角冒号 → 字段行不被识别为值终止 → 引擎吞行至块尾（\Z 兜底），
        # split 后轮末状态行混入 write-set 或整体匹配失败（ws=[]）。冒号类扩 [：:]。
        ws = re.search(r"^\s+write-set:\s*([^\n]+?(?:\n  [^\n]+)*?)(?=\n\s+\w+[：:]|\n- |\n(?!\s)|\Z)", b, re.M)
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


def _path_hidden(p) -> bool:
    """F-13（v0.7 增量，句柄20 2026-12-09）：路径任一组件以 . 开头=隐藏树成员。
    pathlib.glob/rglob 不剪点目录（.tmp/.mimosa 27 万条目放大挂起根因），全展开
    产物统一过滤——隐藏树永不进入核销范围。"""
    return any(part.startswith(".") for part in p.parts)


def expand_globs(patterns: list, cwd: str) -> list:
    """把 glob/目录模式展开为实际文件清单（基线核销用）。"""
    out = []
    seen = set()  # F-13 修法①（v0.7 增量，句柄20 2026-12-09）：跨模式 Set 去重
    for pat in patterns:
        pat = pat.strip().strip('"').replace("\\", "/")
        if any(ch in pat for ch in "*?["):
            root = Path(cwd)
            # F-10 修法（v0.7 回归修复，句柄20 2026-12-09）：Path.glob 对
            # `foo/**（中文注记）` 形态抛 ValueError（'**' can only be an entire
            # path component）——v0.7 回喂时丢失本修复致崩溃栈裸奔复活。现补回：
            # stderr 指认模式后按 fail-closed 上抛，main 顶层兜底 → 一行摘要+exit 2。
            try:
                matches = list(root.glob(pat))
            except ValueError as e:
                print(f"CLAIM-GATE FAIL: write-set 模式无法展开（fail-closed 拒绝）"
                      f"——模式={pat!r}，原因={e}", file=sys.stderr)
                raise
            # F-2026-12-07 修法①配套（所有者裁决 2026-12-08，惠店云 v0.1.16 回喂）：
            # Path.glob('a/**') 不递归（只返回目录本身），基线核销对 '**' 形态整体空转——
            # 递归形态补 rglob 语义；glob 命中目录时纳入其下全部文件（核销按文件粒度）。
            # F-13 修法②（v0.7 增量，句柄20 2026-12-09）：目录展开改手动栈递归——
            # ①名字以 . 开头的目录不进入（.tmp/.mimosa 隐藏树 27 万条目放大挂起根因）；
            # ②配 seen 去重（原 glob 命中目录+逐目录 rglob 叠加，22K 实体文件放大 12.6 倍）。
            for p in matches:
                if _path_hidden(p):
                    continue  # glob 直接命中的隐藏路径也剪枝（pathlib 不剪点目录）
                if p.is_file():
                    key = p.as_posix()
                    if key not in seen:
                        seen.add(key)
                        out.append(key)
                elif p.is_dir():
                    stack = [p]
                    while stack:
                        try:
                            children = list(stack.pop().iterdir())
                        except OSError:
                            continue
                        for q in children:
                            if q.is_dir():
                                if q.name.startswith("."):
                                    continue  # 隐藏目录整棵剪枝
                                stack.append(q)
                            elif q.is_file():
                                key = q.as_posix()
                                if key not in seen:
                                    seen.add(key)
                                    out.append(key)
        else:
            key = pat
            if key not in seen:
                seen.add(key)
                out.append(key)
    return out


def intersect(pat_a: str, pats_b: list) -> bool:
    """模式 a 是否与模式集 b 相交（保守判定：双向 match 任一命中即相交）。"""
    pat_a = pat_a.strip().strip('"').replace("\\", "/")
    for b in pats_b:
        b = b.strip().strip('"').replace("\\", "/")
        if not b:
            continue
        if pat_a == b or match_path(pat_a, [b]) or match_path(b, [pat_a]):
            return True
    return False


def _check_evidence(path: str, cwd: str) -> tuple:
    """#53 活体证据校验：装备类产出件登记时必须附机器可查的运行证据。
    证据文件须非空且含可检的成功标记（LastTaskResult=0 / EXIT=0 / result: 0 / rc=0 等）。
    返回 (ok, 摘要)。"""
    full = os.path.join(cwd, path)
    if not os.path.exists(full):
        return False, f"证据文件不存在: {path}"
    try:
        txt = open(full, encoding="utf-8", errors="replace").read()
    except OSError as e:
        return False, f"证据文件不可读: {e}"
    if not txt.strip():
        return False, "证据文件为空"
    import re as _re
    ok_pat = _re.compile(
        r"LastTaskResult[:=]\s*0\b|EXIT[=:]\s*0\b|result[:=]\s*0\b|rc[=:]\s*0\b|success",
        _re.IGNORECASE)
    m = ok_pat.search(txt)
    if not m:
        return False, "证据文件未含成功标记（LastTaskResult=0/EXIT=0/result: 0/rc=0/success）"
    return True, f"证据锚「...{m.group(0)}...」@{path}（{len(txt)}B）"


def cmd_claim(args) -> int:
    """登记核销：--base 以来 write-set 内有他人改动 → 拒。
    #34 登记即预检（v0.6，主干 v1.10 收敛）：--claims 提供时原子读 CLAIMS 活跃区，
    对拟议 write-set 与各活跃租约做机械相交检测——相交=拒并列出相交文件，
    要求声明「轮流写/只读引用」或调整领地；登记与预检同一时点，TOCTOU 归零。
    """
    new_pats = [p for p in args.add.split(";") if p.strip()]
    # ── #34 登记即预检：与活跃租约相交检测（先于基线核销，同一次调用内完成） ──
    if args.claims:
        claims_full = os.path.join(args.cwd, args.claims)
        if os.path.exists(claims_full):
            for e in parse_claims(claims_full):
                if e["done"]:
                    continue
                hits = [p for p in new_pats if intersect(p, e["write_set"])]
                if hits:
                    print(f"CLAIM-GATE FAIL: 拟议 write-set 与活跃租约相交（会话{e['session']}）——{hits[:5]}；"
                          f"对方 write-set={e['write_set'][:8]}。处置：调整领地避让 / 声明「轮流写/只读引用」"
                          f"（写入 CLAIMS 条目）/ 与对方线协调后重登记（#34 登记即预检，主干 v1.10）",
                          file=sys.stderr)
                    return 1
            print("CLAIM-GATE OK(#34): 与 CLAIMS 活跃租约零相交")
    # ── #53 活体证据（v0.6，主干 v1.10 收敛）：装备类产出件登记须附运行证据 ──
    if getattr(args, "evidence", None):
        ok, msg = _check_evidence(args.evidence, args.cwd)
        if not ok:
            print(f"CLAIM-GATE FAIL(#53): 活体证据不合格——{msg}。装备类登记（计划任务/钩子/门禁）"
                  f"须先手动触发一次并留存成功输出（LastTaskResult=0/EXIT=0），"
                  f"「回执说已注册」≠能跑。", file=sys.stderr)
            return 1
        print(f"CLAIM-GATE OK(#53): 活体证据通过——{msg}")
    try:
        head = _git("rev-parse", "HEAD", cwd=args.cwd)[:12]
    except RuntimeError as e:
        print(f"CLAIM-GATE FAIL: 无法读 HEAD——{e}", file=sys.stderr)
        return 2
    base = args.base or "HEAD"
    conflicts = []
    for pat in expand_globs(new_pats, args.cwd):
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
    """提交门禁：暂存文件必须落在本人活跃声明 write-set 内。
    K1（惠店云 F-2026-12-08 十次同根因 + [G31] 收官态连坐，kit v0.7 修复）：
    旧逻辑只取 active[0]（最近一条活跃条目）做唯一判定——多线并行时
    「各线各交各的」被按他人租约误拒（连坐），且本会话条目一旦带任何
    轮末状态字样即被判 done 退出 active，其收官批文件被按活跃[0]判越界。
    修法：遍历全部活跃条目，暂存文件被任一活跃租约覆盖即合法；
    基线核销对每个被命中条目逐个执行（任一命中条目基线过期=拒）。"""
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
    claims_file = args.claims.replace("\\", "/")
    # F-10 配套预检（v0.7 回归修复，句柄20 2026-12-09）：活跃租约 glob 模式可展开性
    # 轻量预检（只 glob 不递归不 git log）。K1 把 CLAIMS.md 自指豁免改为 covered=(f,None)
    # 后，仅暂存 CLAIMS.md 时基线核销不再触达 expand_globs，坏模式（如
    # `foo/**（中文注记）`）会静默漏网 exit 0——红10 复现。在此 fail-closed 拒绝。
    # 只验形态不验基线 → 不重引 K1 已治的跨租约连坐。
    for e in active:
        for pat in e["write_set"]:
            if not any(ch in pat for ch in "*?["):
                continue
            try:
                list(Path(args.cwd).glob(pat.lstrip("!").strip().strip('"').replace("\\", "/")))
            except ValueError as ex:
                print(f"CLAIM-GATE FAIL: 活跃租约 write-set 模式无法展开（fail-closed 拒绝）"
                      f"——会话{e['session']}，模式={pat!r}，原因={ex}", file=sys.stderr)
                return 2
    # K1：逐文件找覆盖它的活跃租约（登录自指豁免：CLAIMS 自身不判越界）
    outside, covered = [], []  # covered=[(file, entry)]
    for f in staged:
        f_norm = f.replace("\\", "/")
        if f_norm == claims_file:
            covered.append((f, None))
            continue
        hit = next((e for e in active if match_path(f_norm, [p for p in e["write_set"] if not p.startswith("!")])), None)
        (covered if hit else outside).append((f, hit))
    if outside:
        print(f"CLAIM-GATE FAIL: 暂存文件不在任何活跃 write-set 内——{[f for f, _ in outside][:5]}；"
              f"活跃租约={[(e['session'], e['write_set'][:6]) for e in active][:3]}。"
              f"越界问题走发现清单，或以本会话身份重登记（base 前移）", file=sys.stderr)
        return 1
    # 禁改清单：任一活跃条目的负面清单命中暂存即拒（负面清单=条目所有者的禁改声明）
    for e in active:
        banned = [p for p in e["write_set"] if p.startswith("!")]
        hit_banned = [f for f in staged if match_path(f.replace("\\", "/"), [b.lstrip("!") for b in banned])]
        if hit_banned:
            print(f"CLAIM-GATE FAIL: 暂存触碰禁改清单（会话{e['session']}）——{hit_banned[:5]}", file=sys.stderr)
            return 1
    # 基线核销（K1：对每个命中条目逐个核销；同一文件多租约命中时全核销）
    try:
        head = _git("rev-parse", "HEAD", cwd=args.cwd)[:12]
    except RuntimeError:
        head = None
    for e in {id(x): x for _, x in covered if x}.values():
        if not e["base"] or head is None:
            continue
        allowed = [p for p in e["write_set"] if not p.startswith("!")]
        stale = []
        for pat in expand_globs(allowed, args.cwd):
            try:
                log = _git("log", "--format=%h", f"{e['base']}..{head}", "--", pat, cwd=args.cwd)
            except RuntimeError:
                continue  # 核销失败不拦提交（登记门已拦过）
            if not log.strip():
                continue
            # F-2026-12-07 修法①：CLAIMS.md 自指豁免（登记/收官动作必然触碰它）
            if pat.replace("\\", "/") == claims_file:
                continue
            stale.append((pat, log.strip().split("\n")[0]))
        if stale:
            print(f"CLAIM-GATE FAIL: 会话{e['session']}声明基线过期——write-set 内 {stale[:3]} 在 "
                  f"base={e['base']} 之后有他人提交，重读 CLAIMS 后把 base 前移重登记", file=sys.stderr)
            return 1
    print(f"CLAIM-GATE OK: {len(staged)} 文件全被活跃租约覆盖（命中 {len({id(x) for _, x in covered if x})} 条），基线核销通过")
    return 0


def cmd_release(args) -> int:
    """P1-1② 收官划账脚本化（E2/E17 悬空租约 5 例的机器根治，2026-12-12）：
    把 CLAIMS 中指定批的「轮末状态：在途」改写为收官行——收官动作由门禁自己执行，
    不再依赖收官批手改状态行（收官批自指缺陷 #66 的机器侧补丁：状态行改写不经 commit）。
    用法: claim-gate.py release --match <批名关键词> --note "<收官说明>" [--claims CLAIMS.md]
    """
    p = Path(args.cwd) / args.claims
    text = p.read_text(encoding="utf-8", errors="replace")
    m = re.search(rf"^(- \d{{4}}-\d{{2}}-\d{{2}}[^\n]*{re.escape(args.match)}[^\n]*\n"
                  rf"(?:  [^\n]*\n)*?  轮末状态：)在途[^\n]*$", text, re.M)
    if not m:
        print(f"CLAIM-GATE FAIL: release 未命中——活跃区找不到「{args.match}」的在途条目"
              f"（已收官/不存在/状态行非在途）", file=sys.stderr)
        return 1
    note = args.note or "收官（release 子命令划账）"
    new = m.group(1) + f"收官（{note}）"
    p.write_text(text[:m.start()] + new + text[m.end():], encoding="utf-8")
    print(f"CLAIM-GATE OK: release 完成——「{args.match}」→ 收官（{note}）；"
          f"该状态行随本会话下批 commit 入库（#66 自指豁免同路径）")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="write-set 租约门禁（kit v0.4）")
    sub = ap.add_subparsers(dest="mode", required=True)
    c = sub.add_parser("claim", help="登记核销：--base <commit> --add \"路径1;路径2\"（base 由调用方传，本模式不读 CLAIMS 文件）；--claims 启用 #34 登记即预检（与活跃租约相交检测）")
    c.add_argument("--base", default=None, help="基线 commit（缺省 HEAD，即只验此后新改动）")
    c.add_argument("--add", required=True, help="write-set 清单（分号分隔，支持 glob/!负面）")
    c.add_argument("--claims", default=None, help="#34 登记即预检：CLAIMS 路径（提供时与活跃租约做相交检测，缺省跳过）")
    c.add_argument("--evidence", default=None, help="#53 活体证据：装备类产出件（计划任务/钩子/门禁注册）登记时附运行证据文件路径（须含 LastTaskResult=0/EXIT=0 等成功标记）")
    c.add_argument("--cwd", default=os.getcwd())
    p = sub.add_parser("precommit", help="提交门禁：暂存文件必须在本会话活跃 write-set 内")
    p.add_argument("--claims", default=CLAIMS_DEFAULT)
    p.add_argument("--cwd", default=os.getcwd())
    r = sub.add_parser("release", help="P1-1② 收官划账脚本化：--match <批名关键词> --note \"<收官说明>\"——在途状态行改写为收官")
    r.add_argument("--match", required=True)
    r.add_argument("--note", default=None)
    r.add_argument("--claims", default=CLAIMS_DEFAULT)
    r.add_argument("--cwd", default=os.getcwd())
    args = ap.parse_args()
    if args.mode == "claim":
        return cmd_claim(args)
    if args.mode == "release":
        return cmd_release(args)
    return cmd_precommit(args)


if __name__ == "__main__":
    # F-10 修法（v0.7 回归修复，句柄20 2026-12-09）：顶层异常兜底——门禁内部任何
    # 未捕获异常一律 fail-closed：stderr 一行摘要（无崩溃栈裸奔）+ exit 2，绝不 exit 0。
    try:
        sys.exit(main())
    except SystemExit:
        raise
    except BaseException as e:  # noqa: BLE001——门禁语义：内部异常=拒绝而非放行
        print(f"CLAIM-GATE FAIL: 门禁内部异常（fail-closed 拒绝）——{type(e).__name__}: {e}",
              file=sys.stderr)
        sys.exit(2)
