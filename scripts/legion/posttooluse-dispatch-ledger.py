#!/usr/bin/env python3
"""PostToolUse(Agent|Task|SendMessage) 钩子：派发记账（legion-zcode-kit v0.4）

【v0.3→v0.4（2026-12-07，收银台启用批环⑤换人复核红队回喂）】
红队 47 案实测推翻 v0.3 的词面成功判定（FAIL：P0 假账面 F-1/F-2 + P1 句柄错位 F-3）：
- F-1：仅词面成功词不行（失败回执含句柄引用仍假账，7 反例）；仅绑定也不行
  （失败回执同样引用 agentId:）→ **双锁**：词面成功词（中英）+ agentId: 绑定
  同时成立才记；扩展失败词表（timed out/not found/expired/rejected/crashed/中文）。
- F-2：payload 显式错误标志位（is_error/isError）→ 一律不记。
- F-3：句柄仅从 agentId: 绑定提取（删宽匹配），路径/上下文 agent_ 串不再抢占。
- dict 响应：显式 ok/error 字段优先于词面判定。
口径不变：宁可漏记（审计对账调用日志可补），不可记假账。
红绿 21 案 + 变异 10 全杀 + 并发 16/16（收银台启用批 final_suite 13/13 PASS）。
【v0.4→v0.5（2026-12-07，收银台会话O 任务A 接线实证 #10/#11 回喂）】
- #11：ZCode 宿主真实成功回执措辞="Async agent launched successfully"——launched
  不在 v0.4 词面成功词表（dispatched/spawned/started），锁1 不成立即漏记（真实派发
  三连 0 账实锤）。修法=补词表（launched 入 _SUCCESS_WORDS），不动双锁骨架。
- #10（候选①③合流）：正式账本（未设 LEGION_DISPATCH_LEDGER）只认带 session_id 的
  宿主派发——手工探针三连误触（M/N/O 会话）共同特征=无 session_id。env 重定向的
  测试账本不受此限（套件案可无 session）。
- 宿主接线配套：config timeoutMs 5000→15000（首次真实派发钩子 5622ms 超时被杀
  实锤，脚本热态仅 0.31s，冷启动+宿主开销需余量）。
"""
import io
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

# v0.3 P1②修复：stdin 一律从 buffer 读 bytes 后显式 UTF-8 replace 解码——
# GBK 代码页（cp936）下 sys.stdin 文本层的 surrogateescape 会产生代理字符，
# json.dumps(ensure_ascii=False) 写账时抛 UnicodeEncodeError → exit 1 且**该次
# 成功派发不落账**（收银台试点红队 P1②，本机确定性复现）。stdout 同步 UTF-8 兜底
# （szrsql 回执 §三.2）。
if sys.stdout.encoding and sys.stdout.encoding.lower() not in ("utf-8", "utf8"):
    sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

DISPATCH_TOOLS = {"Agent", "Task", "SendMessage"}
# v0.3 P2 修复：句柄长度上限（防病态超长串）
HANDLE_MAX = 120

# payload 显式错误标志位（F-2，红队回执）：命中任一即不记
_ERROR_FLAGS = ("is_error", "isError")


def _repo_root() -> Path:
    """账本锚定项目根（v0.3 P1③）：git rev-parse 优先；非 git 环境用宿主的
    ZCODE_PROJECT_DIR（v1.5 宿主事实：钩子路径即取自该变量）；再退 cwd。"""
    try:
        out = subprocess.run(["git", "rev-parse", "--show-toplevel"],
                             capture_output=True, check=True, timeout=5).stdout
        return Path(out.decode("utf-8", "replace").strip())
    except Exception:
        zpd = os.environ.get("ZCODE_PROJECT_DIR")
        if zpd:
            return Path(zpd)
        return Path.cwd()


_LEDGER_ENV = os.environ.get("LEGION_DISPATCH_LEDGER", "")
LEDGER = Path(_LEDGER_ENV) if _LEDGER_ENV else _repo_root() / ".zcode" / "dispatch-ledger.jsonl"

# 成功信号（启用批 F-1 双锁版）：绑定与词面**同时成立**才记——
# 红队 F-1 七反例证明"仅绑定"不成立（失败回执同样引用句柄），"仅词面"也不成立
# （v0.2 假账案）。双锁各堵一半：
#  锁1 词面成功词（中英）：失败回执（中英）均无成功词；
#  锁2 绑定 agentId:：纯查询句/无关上下文无绑定。
_SUCCESS_WORDS = re.compile(
    r"\b(?:dispatched|dispatch ok|spawned|started|launched)\b"
    r"|已启动|派发成功|启动成功|成功启动|已派发|已派生", re.I)
_BINDING_MARK = re.compile(r"agentId\"?\s*:")
# 扩展失败词表（F-1 堵已知失败形态；词表永远追不全，方向=漏记可审计补）：
_FAIL_WORDS = re.compile(
    r"\b(?:failed|failure|error|denied|refused|unable|cannot|invalid|timeout|"
    r"timed out|not found|expired|rejected|crashed|not found|dead)\b"
    r"|失败|无法|已过期|已拒绝|崩溃|不存在", re.I)
# 句柄提取（F-3 收窄）：仅从 agentId: 绑定取；dict 形态 "agentId": "agent_x"
# 的引号间距由 \s*:?\s* 与 [^:] 类宽容——引号在 agentId 与冒号之间时由 DICT_OK 兜底
_HANDLE_RE = re.compile(r"agentId\"?\s*:?\s*\"?(agent_[A-Za-z0-9_-]+)")


def main() -> int:
    try:
        raw = sys.stdin.buffer.read()
        payload = json.loads(raw.decode("utf-8", "replace"))
    except Exception:
        return 0  # 载荷异常不阻塞工具流
    if payload.get("tool_name") not in DISPATCH_TOOLS:
        return 0
    # #10 防线（v0.5）：正式账本只认带 session_id 的宿主派发——手工探针三连误触
    # （M/N/O 会话）共同特征=无 session_id。env 重定向的测试账本不受此限。
    if not _LEDGER_ENV and not payload.get("session_id"):
        return 0
    # F-2：宿主显式错误标志 → 不记（正文词面不可信，标志位优先）
    if any(payload.get(k) not in (None, False, 0, "") for k in _ERROR_FLAGS):
        return 0
    resp = payload.get("tool_response")
    # 结构化响应优先看显式字段（红队 F-4 c28：dict 含 ok/error 字段）
    if isinstance(resp, dict):
        if resp.get("error") not in (None, "", False, 0):
            return 0  # 显式 error 字段=失败
        if resp.get("ok") is True or resp.get("success") is True or resp.get("status") == "ok":
            dict_ok = True
        else:
            dict_ok = False
        text = json.dumps(resp, ensure_ascii=False)
    else:
        text = resp if isinstance(resp, str) else (json.dumps(resp, ensure_ascii=False) if resp is not None else "")
        dict_ok = False
    # F-1 双锁判定（dict 显式 ok/error 字段已单独判定，词面 F 只对非 dict 文本生效）：
    # 失败词命中（非 dict-ok）→ 不记；无绑定 → 不记；无词面成功词且非 dict-ok → 不记
    if not dict_ok and _FAIL_WORDS.search(text):
        return 0
    if not _BINDING_MARK.search(text):
        return 0
    if not dict_ok and not _SUCCESS_WORDS.search(text):
        return 0
    handle_m = _HANDLE_RE.search(text)
    if not handle_m:
        return 0  # 绑定存在但无合法句柄=不记
    handle = handle_m.group(1)[:HANDLE_MAX]
    row = {
        "ts": time.strftime("%Y-%m-%d %H:%M:%S"),
        "session": payload.get("session_id", ""),
        "tool": payload.get("tool_name"),
        "handle": handle,
        "preview": text[:120],
    }
    try:
        LEDGER.parent.mkdir(parents=True, exist_ok=True)
        # 单行原子追加；并发由 OS append 原子性兜底（POSIX < PIPE_BUF；Windows 以 O_APPEND 打开）
        with open(LEDGER, "a", encoding="utf-8", errors="replace") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    except OSError:
        return 0  # 落账失败不阻塞工具流（账本可由审计对账补录）
    return 0


if __name__ == "__main__":
    sys.exit(main())
