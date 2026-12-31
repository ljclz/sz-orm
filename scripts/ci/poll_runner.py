#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
L2 轮询 runner（sz-orm 仓移植件，源=链管家 scripts/ci/poll_runner.py 469 回执实战件）：
轮询远端新提交 → 隔离 worktree → 跑本仓 gate.sh 门禁链 → 回执落盘。

用法：
  python scripts/ci/poll_runner.py --once          # 单轮（计划任务/调试）
  python scripts/ci/poll_runner.py --interval 300  # 前台轮询（秒）

回执：ci/receipts/<sha>.md —— EXIT 码 + 各门禁结果 + 失败摘要（AI 自述的完成以此为准）。
状态：ci/state.json 记录已验证 sha（gitignore 面，不入库）。

依赖：git（绝对路径内嵌）；Rust 工具链（gate.sh 全链）；python3（部分门禁脚本）。
常驻部署（本仓）：
  计划任务 szorm-legion-l2-runner：每 5 分钟（省燃协议，lgj-runner 同款 1min→5min 裁决）
  经无窗 vbs 启动 bat → python scripts/ci/poll_runner.py --once。

Rust workspace 适配点（相对链管家原版的差异，反哺回执入 kit 配方）：
  1. 远端口径：先 fetch origin，验 origin/main；fetch 失败退化为验本地 HEAD
     （本地先行开发模式兼容——origin/main rev-parse 在无网窗口不再整轮空转）。
  2. 门禁接线：scripts/gate.sh（13 关链：fmt/check/clippy/test/doc/契约/注入扫描/
     feature 组合/ADR-0001/文档一致性/审计验证）——AI 自述完成以此为准。
  3. 测试域隔离：CARGO_TARGET_DIR 指独立目录（并行变异/门禁跑共享 target 会
     link.exe 1104 互杀+磁盘挤占教训），可用 SZORM_L2_TARGET_DIR 覆盖。
  4. 凭据下发：ci/keys.env（gitignore，KEY=value 每行一条）显式下发 SZ_ORM_MYSQL_URL
     等测试凭据——禁硬编码红线；缺文件=警告不阻断（真库门控用例自行 SKIP）。
  5. 超时守卫：verify() 外层硬时限 RUN_TIMEOUT，防 gate.sh 单关挂死占锁。
  6. 实例互斥：ci/state.lock 文件锁（O_CREAT|O_EXCL）+ stale 接管（O57b 同源）+
     release 只删自持锁。
  7. G4 工作区级门禁互斥：gate.sh 部分关为工作区级扫描，撞他线 src 脏区（在途
     半成品）会假红（r429 教训：推送窗口与 src 写作互斥）——runner 回执对 FAIL 轮
     附「工作区脏区清单」段，供总控区分 runner 假红 vs 真缺陷。
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
ROOT = Path(__file__).resolve().parents[2]
STATE = ROOT / "ci" / "state.json"
RECEIPTS = ROOT / "ci" / "receipts"
LOCK = ROOT / "ci" / "state.lock"
LOCK_STALE_SECONDS = 600  # gate.sh 全链 ~21-40min，锁 stale 阈值放宽到 10min
RUN_TIMEOUT = 9000        # verify() 外层硬时限（BL-H4 实测：仅 check --all-features 一步即 3320s（回执 49ea152a），5400s 会在负载下把慢构建误判为失败——放宽到 2.5h 保底）

# 计划任务最小 PATH：python/git/cargo 全部写死绝对路径（v0.1.15 教训：任务 PATH 无用户 PATH）
GIT = r"D:\Git\cmd\git.exe"


def _bash() -> str:
    """Git Bash 绝对路径解析（System32 WSL bash stub 劫持教训，链管家 v0.1.15 同源）。"""
    for cand in (r"D:\git\bin\bash.exe", r"D:\git\usr\bin\bash.exe",
                 r"C:\Program Files\Git\bin\bash.exe", r"C:\Program Files\Git\usr\bin\bash.exe"):
        if Path(cand).exists():
            return cand
    found = shutil.which("bash")
    if found and "system32" not in found.lower():
        return found
    return "bash"


def _runner_env() -> dict:
    """runner 子进程环境显式构造：绝对路径 PATH 注入 + ci/keys.env 凭据下发。

    计划任务环境 PATH 极小（无用户 PATH），gate.sh 内 cargo/python3/bash 探测全部
    依赖 PATH——注链管家 v0.1.66 教训：最小 PATH 会让门禁探测器降级假红。
    """
    env = dict(os.environ)
    prepend = [
        r"D:\BtSoft\python311",
        r"D:\BtSoft\python311\Scripts",
        r"D:\Git\cmd",
        r"D:\Git\usr\bin",
        r"C:\Users\Administrator\.cargo\bin",
    ]
    env["PATH"] = os.pathsep.join(prepend) + os.pathsep + env.get("PATH", "")
    # 测试域隔离：独立 target 目录（与主树/变异跑/其他门禁轮物理隔离）
    target_dir = env.get("SZORM_L2_TARGET_DIR") or r"D:\cargo-target-l2"
    env["CARGO_TARGET_DIR"] = target_dir
    # 凭据文件（gitignore）：KEY=value 每行一条；缺文件=警告不阻断
    keyfile = ROOT / "ci" / "keys.env"
    if keyfile.exists():
        for line in keyfile.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            env[k.strip()] = v.strip()
    else:
        print("[runner] ci/keys.env 不存在——真库门控用例将自行 SKIP（非缺陷）")
    return env


def _read_lock_pid() -> int | None:
    """读锁文件持有者 PID；内容损坏按无 PID 处理（交给 mtime stale 判定）。"""
    try:
        return int(LOCK.read_text(encoding="utf-8").strip().split()[0])
    except Exception:
        return None


def _pid_alive(pid: int) -> bool:
    """跨平台 PID 存活探测（Windows: OpenProcess；POSIX: kill 0）。"""
    if pid <= 0:
        return False
    if os.name == "nt":
        try:
            import ctypes
            PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
            STILL_ACTIVE = 259
            k32 = ctypes.windll.kernel32  # type: ignore[attr-defined]
            h = k32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
            if not h:
                return False
            try:
                code = ctypes.c_ulong()
                k32.GetExitCodeProcess(h, ctypes.byref(code))
                return code.value == STILL_ACTIVE
            finally:
                k32.CloseHandle(h)
        except Exception:
            return True  # 探测失败保守视为存活（不误抢）
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    except OSError:
        return True


def acquire_lock() -> str | None:
    """实例互斥：ci/state.lock 文件锁（O_CREAT|O_EXCL 原子语义）+ stale 接管。

    根因面（O57 同源归因）：计划任务轮（每 5 分钟）与手动 --once 双实例互踩
    ci/worktree——worktree add/remove 竞态互删、回执互覆。修法：verify() 全程持锁；
    非阻塞获取失败 → "another instance running, skip" exit 0（计划任务轮静默避让
    手动轮）；锁 stale（mtime 超阈值或持有者 PID 已死）→ 覆盖接管并留痕。
    返回接管说明（stale 接管留痕）或 None（正常获取）；获取失败返回 None 且已打印
    skip（调用方以 SKIP 标记区分）。
    """
    LOCK.parent.mkdir(parents=True, exist_ok=True)
    takeover_note = None
    while True:
        try:
            fd = os.open(str(LOCK), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            os.write(fd, f"{os.getpid()} {time.strftime('%Y-%m-%d %H:%M:%S')}\n".encode())
            os.close(fd)
            return takeover_note
        except FileExistsError:
            stale = False
            reason = ""
            try:
                age = time.time() - LOCK.stat().st_mtime
                if age > LOCK_STALE_SECONDS:
                    stale, reason = True, f"lock age {int(age)}s > {LOCK_STALE_SECONDS}s"
            except FileNotFoundError:
                continue  # 恰被释放，重试
            if not stale:
                pid = _read_lock_pid()
                if pid is not None and not _pid_alive(pid):
                    stale, reason = True, f"lock holder pid {pid} not alive"
            if stale:
                takeover_note = f"stale lock takeover: {reason}"
                print(f"[runner] {takeover_note}（覆盖接管留痕）")
                try:
                    LOCK.unlink()
                except FileNotFoundError:
                    pass
                continue  # 抢占重试
            print("another instance running, skip")
            return None


def release_lock() -> None:
    try:
        # 只释放自己持有的锁：内容 PID 与当前进程一致才删（防误删接管者的锁）
        pid = _read_lock_pid()
        if pid == os.getpid():
            LOCK.unlink()
    except FileNotFoundError:
        pass
    except Exception as e:
        print(f"[runner] 锁释放异常（不阻断）: {e}")


def run(cmd: list[str], cwd: Path | None = None, env: dict | None = None,
        timeout: int | None = None) -> tuple[int, str]:
    """subprocess 加固：bash 显式绝对路径 + utf-8 容错解码。"""
    resolved = list(cmd)
    if resolved and resolved[0] == "bash":
        resolved[0] = _bash()
    try:
        r = subprocess.run(resolved, cwd=cwd or ROOT, capture_output=True, text=True,
                           encoding="utf-8", errors="replace", env=env, timeout=timeout)
        return r.returncode, (r.stdout or "") + (r.stderr or "")
    except subprocess.TimeoutExpired as e:
        partial = e.stdout or ""
        if isinstance(partial, bytes):
            partial = partial.decode("utf-8", errors="replace")
        # BL-H4/F11 教训：超时回执曾只留 500 字符，等于把「哪一关/哪个测试卡住」的证据丢掉
        return 124, f"[runner] TIMEOUT({timeout}s): {partial[-4000:]}"


# BL-H4/F11：回执只留 gate.sh 输出尾部 3000 字符，失败断言/用例名常已被截掉
# （19 份历史回执只有 1 份能看出失败测试名）——从完整输出里额外抽取失败行落回执。
_FAILURE_MARKERS = (
    "FAILED",
    "failures:",
    "panicked at",
    "test result: FAILED",
    "error[E",
    "error: could not compile",
    "error: test failed",
    "[FAIL]",
    "TIMEOUT(",
)


def _failure_digest(text: str, max_lines: int = 80) -> str:
    """从 gate.sh 完整输出中抽取失败相关行（去重相邻重复、每行截 400 字符）。"""
    seen: list[str] = []
    prev = None
    for ln in text.splitlines():
        if any(m in ln for m in _FAILURE_MARKERS):
            item = ln.rstrip()[:400]
            if item != prev:
                seen.append(item)
                prev = item
    if len(seen) > max_lines:
        half = max_lines // 2
        seen = seen[:half] + [f"... （省略 {len(seen) - max_lines} 行）..."] + seen[-half:]
    return "\n".join(seen)


def load_state() -> dict:
    if STATE.exists():
        try:
            return json.loads(STATE.read_text(encoding="utf-8"))
        except Exception:
            pass
    return {"verified_sha": ""}


def save_state(d: dict) -> None:
    STATE.parent.mkdir(parents=True, exist_ok=True)
    STATE.write_text(json.dumps(d, ensure_ascii=False, indent=2), encoding="utf-8")


def _dirty_paths() -> list[str]:
    """工作区脏区清单（G4 互斥判读用）：modified/untracked 路径列表。"""
    rc, out = run([GIT, "status", "--porcelain"])
    if rc != 0:
        return []
    return [ln[3:].strip('"') for ln in out.splitlines() if ln.strip()]


def remote_head() -> str | None:
    """远端口径：fetch origin 后验 origin/main；fetch 失败退化验本地 HEAD。

    （Rust workspace 适配点 1：链管家原版直接 rev-parse origin/main，无网窗口整轮
    空转且远端名不同；本仓 origin=Gitee，fetch 失败=本地先行，验 HEAD 不漏验证。）
    """
    rc, _ = run([GIT, "fetch", "origin", "main"])
    if rc == 0:
        rc2, out2 = run([GIT, "rev-parse", "origin/main"])
        if rc2 == 0:
            return out2.strip()
    rc3, out3 = run([GIT, "rev-parse", "HEAD"])
    return out3.strip() if rc3 == 0 else None


def verify(sha: str, env: dict) -> None:
    """隔离 worktree 内跑 gate.sh 全链，回执落 ci/receipts/<sha>.md。"""
    worktree = ROOT / "ci" / "worktree"
    if worktree.exists():
        rc_rm, _ = run([GIT, "worktree", "remove", str(worktree), "--force"])
        if rc_rm != 0 and worktree.exists():
            # 孤儿目录自愈（2026-12-13 实证：宿主重启杀在 remove 中的轮次，残留
            # 未注册目录——worktree remove 报 "not a working tree" 但目录还在，
            # 后续 worktree add 永远 "already exists"，runner 卡死无回执）
            run(["cmd", "/c", "rmdir", "/s", "/q", str(worktree)])
    rc, out = run([GIT, "worktree", "add", str(worktree), sha])
    if rc != 0:
        print(f"[runner] worktree add 失败: {out[:200]}")
        return
    RECEIPTS.mkdir(parents=True, exist_ok=True)
    lines = [f"# CI 回执 {sha[:12]}", "",
             f"| 时间 | {time.strftime('%Y-%m-%d %H:%M:%S')} |",
             "| 门禁 | 结果 |", "|---|---|"]
    # 1) gate.sh（13 关门禁总入口；--skip-tests 不用——test 关是 L2 价值主体）
    rc_gate, out_gate = run(["bash", "scripts/gate.sh"], cwd=worktree, env=env,
                            timeout=RUN_TIMEOUT)
    lines += [f"| gate.sh | EXIT={rc_gate} |", "", "```", out_gate[-3000:], "```"]
    verdict = "PASS" if rc_gate == 0 else "FAIL"
    if rc_gate != 0:
        digest = _failure_digest(out_gate)
        if digest:
            lines += ["", "## 失败摘要（自动抽取：FAILED / failures / panicked / error 行）",
                      "", "```", digest, "```"]
        # G4 互斥判读：FAIL 轮附工作区脏区清单（主树脏区≠worktree 内容，但
        # 工作区级扫描类门禁可能受在途他线半成品污染——供总控区分假红/真缺陷）
        dirty = _dirty_paths()
        lines += ["", "## 工作区脏区清单（FAIL 判读辅助）", ""]
        if dirty:
            lines += [f"- {p}" for p in dirty[:50]]
        else:
            lines += ["- （净树——FAIL 为 worktree 内容真缺陷）"]
    lines = [f"# CI 回执 {sha[:12]} —— **{verdict}**"] + lines[1:]
    (RECEIPTS / f"{sha}.md").write_text("\n".join(lines), encoding="utf-8")
    print(f"[runner] {sha[:12]} -> {verdict} (回执 ci/receipts/{sha}.md)")
    run([GIT, "worktree", "remove", str(worktree), "--force"])
    st = load_state()
    st["verified_sha"] = sha
    st["last_verdict"] = verdict
    st["last_run_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
    save_state(st)


def once() -> int:
    sha = remote_head()
    if not sha:
        print("[runner] 无可验证提交")
        return 0
    st = load_state()
    if sha == st.get("verified_sha"):
        return 0  # 已验证，空转轮（省燃协议：5min 间隔下多数轮为空转）
    takeover = acquire_lock()
    if takeover is None:
        return 0  # 另一实例在跑，计划任务轮静默避让
    try:
        verify(sha, _runner_env())
    finally:
        release_lock()
    st = load_state()
    return 0 if st.get("last_verdict") == "PASS" else 1


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--interval", type=int, default=0, help="轮询间隔秒；0=单轮")
    ap.add_argument("--once", action="store_true", help="单轮验证（等价 interval=0）")
    args = ap.parse_args()
    if args.interval > 0:
        while True:
            try:
                once()
            except Exception as e:
                print(f"[runner] 轮次异常（不中断常驻）: {e}")
            time.sleep(args.interval)
    return once()


if __name__ == "__main__":
    sys.exit(main())
