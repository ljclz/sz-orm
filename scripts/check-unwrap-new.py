#!/usr/bin/env python3
"""unwrap 增量为零防线（E14-unwrap-guard，账本批 2026-12-12）。

本脚本只做防线，不治理存量。三条判定路径：

1. **CI diff 判定（新增为零，硬门禁）**：``--diff-ref <ref>``
   对 diff 范围内新增（added）行中的 unwrap()/expect("/panic!/todo!/
   unimplemented!/unreachable! 逐处计数；生产代码（非测试文件）新增
   非零 → exit 1（红）。测试文件新增默认降为警告（--strict 可收紧为红），
   与 unwrap_audit.py 的 MEDIUM 降级口径一致。

2. **基线不增长检查**：``--check``
   全仓扫描（复用 unwrap_audit.py 的扫描器与口径），逐等级与
   scripts/unwrap-baseline.json 比较；任一等级现值 > 基线 → exit 1。
   基线允许非零（存量待治理），但不得增长。

3. **基线刷新**：``--update-baseline``
   重新全仓扫描并把各等级计数写回 scripts/unwrap-baseline.json。
   仅在存量治理批次下降基线数字时使用；增长性刷新视为违规。

验收口径（账本 E14 行）：防线脚本落地 + 对 HEAD 跑一遍 exit 0（无新增）
+ 基线文件可重跑 + --self-test 至少 1 红 1 绿用例。

用法：
    python scripts/check-unwrap-new.py --diff-ref HEAD        # diff 门禁
    python scripts/check-unwrap-new.py --check                # 基线不增长
    python scripts/check-unwrap-new.py --update-baseline      # 刷基线
    python scripts/check-unwrap-new.py --self-test            # 自测（1红1绿）
"""

from __future__ import annotations


import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

# 复用 unwrap_audit.py 的扫描器与等级口径（同目录导入）
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import unwrap_audit  # noqa: E402

BASELINE_PATH = os.path.join(
    os.path.dirname(os.path.abspath(__file__)), "unwrap-baseline.json"
)

# 危险调用家族（与 unwrap_audit.PATTERNS 同源；expect 只认 expect(" 形态，
# 避免 Vec::expect 之类同名词误报口径漂移）
GUARD_PATTERNS = [
    ("panic!", re.compile(r"\bpanic\s*!\s*\(")),
    ("unreachable!", re.compile(r"\bunreachable\s*!\s*\(")),
    ("unimplemented!", re.compile(r"\bunimplemented\s*!\s*\(")),
    ("todo!", re.compile(r"\btodo\s*!\s*\(")),
    ("unwrap()", re.compile(r"\bunwrap\s*\(\)")),
    ('expect("', re.compile(r'\bexpect\s*\(\s*"')),
]

# 新增即红的等级（CRITICAL + HIGH 家族）；测试文件降级为警告
SEV_OF = {
    "panic!": "CRITICAL",
    "unreachable!": "CRITICAL",
    "unimplemented!": "CRITICAL",
    "todo!": "CRITICAL",
    "unwrap()": "HIGH",
    'expect("': "HIGH",
}

_GIT_CACHE: str | None = None


def _git_exe() -> str:
    """定位 git：PATH 优先，回退本机已知路径（git 不在 PATH 的环境）。"""
    global _GIT_CACHE
    if _GIT_CACHE:
        return _GIT_CACHE
    found = shutil.which("git")
    if not found:
        for cand in (r"D:\Git\cmd\git.exe", r"C:\Program Files\Git\cmd\git.exe"):
            if os.path.isfile(cand):
                found = cand
                break
    if not found:
        raise RuntimeError("git 可执行文件未找到（PATH 与已知路径均无）")
    _GIT_CACHE = found
    return found


def count_added_in_line(line: str) -> list[tuple[str, int]]:
    """统计一行新增代码中的危险调用，返回 [(pattern, col)]。

    col 为 1-based 列号；注释/字符串中的匹配不计（与 unwrap_audit
    的 is_comment_or_string 同一判定函数，保证两脚本口径一致）。
    """
    hits: list[tuple[str, int]] = []
    for name, pat in GUARD_PATTERNS:
        for m in pat.finditer(line):
            if unwrap_audit.is_comment_or_string(line, m.start()):
                continue
            hits.append((name, m.start() + 1))
    return hits


def is_test_path(path: str) -> bool:
    """测试文件判定（与 unwrap_audit.is_test_file 同口径）。"""
    return unwrap_audit.is_test_file(path.replace("\\", "/"))


def iter_diff_added_lines(diff_text: str):
    """解析 unified diff，产出 (path, new_line_no, added_line)。

    只看 '+' 行（排除 '+++' 文件头）；new_line_no 由 hunk 头推算。
    """
    path = None
    new_line = 0
    for raw in diff_text.splitlines():
        if raw.startswith("+++ b/"):
            path = raw[6:]
            continue
        if raw.startswith("@@"):
            m = re.match(r"@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@", raw)
            if m:
                new_line = int(m.group(1))
            continue
        if path is None:
            continue
        if raw.startswith("+"):
            yield path, new_line, raw[1:]
            new_line += 1
        elif raw.startswith("-"):
            continue
        else:
            # 上下文行也推进新文件行号
            new_line += 1


def run_diff_mode(ref: str, cwd: str, strict: bool = False) -> int:
    """CI diff 判定：新增（生产代码）非零 = exit 1。"""
    cmd = [_git_exe(), "diff", "--no-color", "-U0", ref]
    proc = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0:
        print(f"CHECK-UNWRAP-NEW FAIL: git diff {ref} 失败——{proc.stderr.strip()}", file=sys.stderr)
        return 2

    prod_hits: list[tuple[str, int, str, int]] = []
    test_hits: list[tuple[str, int, str, int]] = []
    for path, line_no, text in iter_diff_added_lines(proc.stdout):
        for name, col in count_added_in_line(text):
            rec = (path, line_no, name, col)
            if is_test_path(path):
                test_hits.append(rec)
            else:
                prod_hits.append(rec)

    print(f"[diff-ref {ref}] 新增危险调用：生产代码 {len(prod_hits)} 处，测试代码 {len(test_hits)} 处")
    for path, line_no, name, col in prod_hits:
        print(f"  RED {path}:{line_no}:{col} [{SEV_OF[name]}] {name}")
    if test_hits and not strict:
        print("  （测试文件新增按 unwrap_audit 口径降级为警告，不阻断；--strict 可收紧）")
    for path, line_no, name, col in test_hits:
        tag = "RED" if strict else "WARN"
        print(f"  {tag} {path}:{line_no}:{col} [MEDIUM] {name}")

    blocked = len(prod_hits) > 0 or (strict and len(test_hits) > 0)
    if blocked:
        print("CHECK-UNWRAP-NEW FAIL: diff 范围内新增 unwrap 家族调用非零（新增为零防线）")
        return 1
    print("CHECK-UNWRAP-NEW PASS: 新增为零")
    return 0


def scan_counts(cwd: str) -> dict[str, int]:
    """全仓扫描（packages/），复用 unwrap_audit 口径，返回逐等级计数。"""
    findings = unwrap_audit.scan_directory(cwd)
    counts: dict[str, int] = {}
    for f in findings:
        sev = f.severity.value
        counts[sev] = counts.get(sev, 0) + 1
    return counts


def load_baseline() -> dict:
    with open(BASELINE_PATH, "r", encoding="utf-8") as fh:
        return json.load(fh)


def run_check_mode(cwd: str) -> int:
    """基线不增长检查：任一等级现值 > 基线 = exit 1。"""
    baseline = load_baseline()
    base_counts = baseline.get("counts", {})
    current = scan_counts(cwd)

    fail = False
    print("[check] 基线不增长（基线允许非零，不得增长）：")
    for sev in ("CRITICAL", "HIGH", "MEDIUM", "LOW", "INFO"):
        base = base_counts.get(sev, 0)
        cur = current.get(sev, 0)
        verdict = "PASS" if cur <= base else "RED"
        if cur > base:
            fail = True
        print(f"  {sev}: 基线 {base} / 现值 {cur} -> {verdict}")
    if fail:
        print("CHECK-UNWRAP-NEW FAIL: 现值超出基线（存量不得增长）")
        return 1
    print("CHECK-UNWRAP-NEW PASS: 各等级均未超出基线")
    return 0


def run_update_baseline(cwd: str, allow_growth: bool = False) -> int:
    """刷新基线 JSON。默认拒绝增长性刷新（防「刷基线洗白增量」）。"""
    old = None
    if os.path.isfile(BASELINE_PATH):
        try:
            old = load_baseline()
        except Exception:
            old = None

    current = scan_counts(cwd)
    if old is not None and not allow_growth:
        for sev, cur in current.items():
            prev = old.get("counts", {}).get(sev, 0)
            if cur > prev:
                print(
                    f"CHECK-UNWRAP-NEW FAIL: 刷新被拒——{sev} {prev} -> {cur} 属增长性刷新"
                    "（防线只许下降，增长须走 diff 门禁拦截）；确需重设请 --allow-growth",
                    file=sys.stderr,
                )
                return 1

    try:
        head = subprocess.run(
            [_git_exe(), "rev-parse", "HEAD"], cwd=cwd, capture_output=True, text=True
        ).stdout.strip()
    except Exception:
        head = "unknown"

    payload = {
        "schema": 1,
        "generated_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "git_head": head,
        "counts": current,
        "note": "E14-unwrap-guard 存量基线（CRITICAL/HIGH 允许非零但不得增长）；刷新工具 scripts/check-unwrap-new.py --update-baseline",
    }
    with open(BASELINE_PATH, "w", encoding="utf-8") as fh:
        json.dump(payload, fh, ensure_ascii=False, indent=2)
        fh.write("\n")
    print(f"基线已写入 {BASELINE_PATH}")
    print(json.dumps(current, ensure_ascii=False))
    return 0


# ---------------------------------------------------------------------------
# --self-test：至少 1 红 1 绿用例（临时文件，不触碰仓库内容）
# ---------------------------------------------------------------------------

def _self_test() -> int:
    failures = []

    # 绿用例 1：干净代码行，零命中
    clean_lines = [
        "let v = x.ok_or_else(|| Error::Missing)?;",
        "let w = match opt { Some(v) => v, None => return Err(e) };",
        "let s = format!(\"unwrap 期望注释里提到不算\");",
        "// 注释里的 unwrap() 不算新增",
    ]
    got = [h for ln in clean_lines for h in count_added_in_line(ln)]
    if got:
        failures.append(f"绿用例1(干净行零命中)失败: {got}")
    else:
        print("self-test PASS(绿): 干净代码行零命中")

    # 绿用例 2：diff 解析 + 基线不增长路径（构造现值=基线）
    diff_text = (
        "diff --git a/src/a.rs b/src/a.rs\n"
        "--- a/src/a.rs\n"
        "+++ b/src/a.rs\n"
        "@@ -10,0 +11,2 @@\n"
        "+let ok = x.ok_or(e)?;\n"
        "+let fine = y.ok_or(e)?;\n"
    )
    added = list(iter_diff_added_lines(diff_text))
    if len(added) == 2 and added[0][1] == 11 and added[1][0] == "src/a.rs":
        print("self-test PASS(绿): diff added 行解析（路径/行号/内容）")
    else:
        failures.append(f"绿用例2(diff added 行解析)失败: {added}")

    # 红用例 1：新增 unwrap()/expect(" 逐处计数
    red_lines = [
        "let v = something.unwrap();",
        'let w = res.expect("must exist");',
        "let t = arr.get(0).unwrap().todo_ok;",
    ]
    got = [h for ln in red_lines for h in count_added_in_line(ln)]
    # 第 3 行含 todo_ok（非 todo!( 不命中），预期命中 unwrap()×2 + expect("×1
    if len(got) == 3 and got[0][0] == "unwrap()" and got[1][0] == 'expect("':
        print("self-test PASS(红): 新增 unwrap()/expect(\" 逐处计数命中 3 处")
    else:
        failures.append(f"红用例1(新增计数)失败: {got}")

    # 红用例 2：diff 模式端到端（临时 git 仓，生产文件新增 unwrap → exit 1）
    with tempfile.TemporaryDirectory() as td:
        repo = Path(td)
        def git(*args: str) -> subprocess.CompletedProcess:
            return subprocess.run([_git_exe(), *args], cwd=str(repo),
                                  capture_output=True, text=True, encoding="utf-8", errors="replace")
        git("init", "-q")
        git("config", "user.email", "guard@test.local")
        git("config", "user.name", "guard")
        (repo / "src").mkdir()
        (repo / "src" / "clean.rs").write_text("let a = x.ok_or(e)?;\n", encoding="utf-8")
        git("add", ".")
        git("commit", "-q", "-m", "base")
        # HEAD 提交后工作区追加新增 unwrap 的行 → diff-ref HEAD 应红
        (repo / "src" / "clean.rs").write_text(
            "let a = x.ok_or(e)?;\nlet b = y.unwrap();\n", encoding="utf-8"
        )
        rc_red = run_diff_mode("HEAD", str(repo))
        if rc_red == 1:
            print("self-test PASS(红): diff 端到端——生产代码新增 unwrap exit 1")
        else:
            failures.append(f"红用例2(diff 端到端应红)失败: rc={rc_red}")
        # 回退为干净内容 → 应绿
        (repo / "src" / "clean.rs").write_text("let a = x.ok_or(e)?;\n", encoding="utf-8")
        rc_green = run_diff_mode("HEAD", str(repo))
        if rc_green == 0:
            print("self-test PASS(绿): diff 端到端——无新增 exit 0")
        else:
            failures.append(f"绿用例3(diff 端到端应绿)失败: rc={rc_green}")

    if failures:
        for f in failures:
            print(f"self-test FAIL: {f}")
        return 1
    print("self-test 全部通过（含红用例 2 条 + 绿用例 3 条）")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="unwrap 新增为零防线（E14）")
    ap.add_argument("--diff-ref", metavar="REF",
                    help="CI diff 判定：对 git diff <REF> 新增行计数，生产代码新增非零 exit 1")
    ap.add_argument("--check", action="store_true",
                    help="基线不增长检查（默认无参时执行本模式）")
    ap.add_argument("--update-baseline", action="store_true",
                    help="全仓扫描刷新 scripts/unwrap-baseline.json（拒绝增长性刷新）")
    ap.add_argument("--allow-growth", action="store_true",
                    help="--update-baseline 时显式允许增长（防误用，须留痕说明）")
    ap.add_argument("--strict", action="store_true",
                    help="diff 模式下测试文件新增也判红（默认仅警告）")
    ap.add_argument("--self-test", action="store_true", help="运行自测（红绿用例）")
    args = ap.parse_args()

    cwd = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

    if args.self_test:
        return _self_test()
    if args.diff_ref:
        return run_diff_mode(args.diff_ref, cwd, strict=args.strict)
    if args.update_baseline:
        return run_update_baseline(cwd, allow_growth=args.allow_growth)
    # 无参默认：基线不增长检查
    return run_check_mode(cwd)


if __name__ == "__main__":
    sys.exit(main())
