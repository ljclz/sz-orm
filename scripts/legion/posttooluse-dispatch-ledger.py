#!/usr/bin/env python3
"""PostToolUse(Agent|Task|SendMessage|SendToSession) 钩子：派发记账（legion-zcode-kit v0.6）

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
【v0.5→v0.6（2026-12-13，E54 全仓零生效根因批——宿主契约漂移）】
实锚：kit 装机以来派发账在全部实装仓零真实行（6 个 A 梯仓账本文件不存在、母仓仅
1 行测试数据）。按 ZCode 4.2.0 宿主源码（zcode.cjs）静态核实三条契约，旧实现全踩：
- 契约①：PostToolUse 的 tool_response 是工具 handler 的**结构化返回值**（非渲染
  文本）——Agent/Task = {status: "async_launched"|"completed", agentId, prompt, …}。
  旧实现把整份 dict 转文本后找词边界版 launched（"async_launched" 永不命中），还拿
  含 prompt 的转储文本扫失败词（提示词里出现 failed/error/denied 即整条丢账）。
- 契约②：跨会话投递工具名=SendToSession（宿主别名表只有 Agent↔Task），旧 matcher
  `Agent|Task|SendMessage` 对其不触发 → 跨仓投递永不入账。返回值 =
  {requestId, admission: accepted|rejected|unknown, delivery: start_now|queued|none|unknown}。
- 契约③：SendMessage（续聊子代理）返回 {status: success|failed, messageId}，收件
  句柄在 tool_input.to。
修法=结构化优先：dict 响应只信显式状态字段（不扫转储文本），句柄取显式字段或
tool_input；字符串/内容块响应保留 v0.4/v0.5 双锁词面口径；preview 只记状态摘要，
不记提示词正文。
**启用前置**：config.json 的 matcher 须同步为 `Agent|Task|SendMessage|SendToSession`；
脚本与配置任一变更都使宿主信任失效（workspace_hook_declaration_changed），须所有者
在「工作区钩子审查」重新信任并重开会话——验收只认派发账出现 session=sess_* 的真实行。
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

DISPATCH_TOOLS = {"Agent", "Task", "SendMessage", "SendToSession"}
# v0.3 P2 修复：句柄长度上限（防病态超长串）
HANDLE_MAX = 120

# payload 显式错误标志位（F-2，红队回执）：命中任一即不记
_ERROR_FLAGS = ("is_error", "isError")
# v0.6 结构化契约（ZCode 4.2.0 宿主源码核实）：Agent/Task handler 返回值 status 词
_AGENT_OK_STATUS = ("async_launched", "completed")
_AGENT_HANDLE = re.compile(r"^agent_[A-Za-z0-9_-]+$")
_SESSION_HANDLE = re.compile(r"^(?:sess|session)_[A-Za-z0-9._-]+$")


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

# 词面口径（v0.4 双锁；v0.6 起只用于字符串/内容块响应，dict 响应走 _classify_structured）：
#  锁1 词面成功词（中英）：失败回执（中英）均无成功词；
#  锁2 绑定 agentId:：纯查询句/无关上下文无绑定。
_SUCCESS_WORDS = re.compile(
    r"\b(?:dispatched|dispatch ok|spawned|started|launched|accepted|queued|applied|sent|delivered)\b"
    r"|已启动|派发成功|启动成功|成功启动|已派发|已派生|已送达|已受理|投递成功|已投递", re.I)
_BINDING_MARK = re.compile(r"agentId\"?\s*:")
# 扩展失败词表（F-1 堵已知失败形态；词表永远追不全，方向=漏记可审计补）：
_FAIL_WORDS = re.compile(
    r"\b(?:failed|failure|error|denied|refused|unable|cannot|invalid|timeout|"
    r"timed out|not found|expired|rejected|crashed|not found|dead)\b"
    r"|失败|无法|已过期|已拒绝|崩溃|不存在", re.I)
# 句柄提取（F-3 收窄）：仅从 agentId: 绑定取
_HANDLE_RE = re.compile(r"agentId\"?\s*:?\s*\"?(agent_[A-Za-z0-9_-]+)")


def _text_of(resp) -> str:
    """字符串/内容块列表 → 文本（词面口径的输入）。"""
    if isinstance(resp, str):
        return resp
    if isinstance(resp, list):
        parts = [b.get("text") for b in resp
                 if isinstance(b, dict) and isinstance(b.get("text"), str)]
        if parts:
            return "\n".join(parts)
    if resp is None:
        return ""
    return json.dumps(resp, ensure_ascii=False)


def _flagged(d) -> bool:
    """dict 层显式错误标志（F-2 同口径）。"""
    if d.get("error") not in (None, "", False, 0):
        return True
    return any(d.get(k) not in (None, False, 0, "") for k in _ERROR_FLAGS)


def _classify_structured(tool, resp, tool_input):
    """v0.6：dict 响应只信显式字段。返回 (是否成功, 候选句柄, 状态摘要)。"""
    st = resp.get("status")
    st = st if isinstance(st, str) else ""
    low = st.lower()
    generic_ok = resp.get("ok") is True or resp.get("success") is True or low == "ok"
    if tool in ("Agent", "Task"):
        return (low in _AGENT_OK_STATUS or generic_ok), resp.get("agentId"), "status=" + (st or "?")
    if tool == "SendMessage":
        return (low == "success" or generic_ok), tool_input.get("to"), "status=" + (st or "?")
    if tool == "SendToSession":
        adm = resp.get("admission")
        dlv = resp.get("delivery")
        note = "admission=%s delivery=%s" % (adm, dlv)
        return (adm == "accepted" and dlv != "none"), tool_input.get("sessionId"), note
    return generic_ok, resp.get("agentId"), "status=" + (st or "?")


def _classify(tool, resp, tool_input):
    """返回 (是否记账, 句柄, 摘要或原文)。宁可漏记，不可记假账。"""
    if isinstance(resp, dict):
        if _flagged(resp):
            return False, None, ""
        ok, handle, note = _classify_structured(
            tool, resp, tool_input if isinstance(tool_input, dict) else {})
        return ok, (handle if isinstance(handle, str) else None), "%s %s" % (tool, note)
    text = _text_of(resp)
    if _FAIL_WORDS.search(text):
        return False, None, ""
    if not _BINDING_MARK.search(text):
        return False, None, ""
    if not _SUCCESS_WORDS.search(text):
        return False, None, ""
    m = _HANDLE_RE.search(text)
    return (True, m.group(1), text) if m else (False, None, "")


def main() -> int:
    try:
        raw = sys.stdin.buffer.read()
        payload = json.loads(raw.decode("utf-8", "replace"))
    except Exception:
        return 0  # 载荷异常不阻塞工具流
    if not isinstance(payload, dict):
        return 0
    tool = payload.get("tool_name")
    if tool not in DISPATCH_TOOLS:
        return 0
    # #10 防线（v0.5）：正式账本只认带 session_id 的宿主派发——手工探针三连误触
    # （M/N/O 会话）共同特征=无 session_id。env 重定向的测试账本不受此限。
    if not _LEDGER_ENV and not payload.get("session_id"):
        return 0
    # F-2：宿主显式错误标志 → 不记（正文词面不可信，标志位优先）
    if any(payload.get(k) not in (None, False, 0, "") for k in _ERROR_FLAGS):
        return 0
    resp = payload.get("tool_response")
    ok, handle, note = _classify(tool, resp, payload.get("tool_input"))
    if not ok or not handle:
        return 0
    handle = handle[:HANDLE_MAX]
    # v0.6：句柄形态按工具校验（子代理=agent_*，跨会话投递=sess_*/session_*）
    shape = _SESSION_HANDLE if tool == "SendToSession" else _AGENT_HANDLE
    if not shape.match(handle):
        return 0
    preview = note if isinstance(resp, dict) else note[:120]
    row = {
        "ts": time.strftime("%Y-%m-%d %H:%M:%S"),
        "session": payload.get("session_id", ""),
        "tool": tool,
        "handle": handle,
        "preview": preview[:120],
    }
    if tool == "SendToSession" and isinstance(resp, dict):
        req = resp.get("requestId")
        if isinstance(req, str) and req:
            row["request"] = req[:HANDLE_MAX]
    # #119（v0.7，2026-12-13 Orca/Multica 深研批）：attempt 维+outcome 分离——
    # 每行=一次尝试（attempt），同一 handle 重派产生新 attempt 行，E52 类重启后
    # 按 attempt 账机器重派而非人工重对账。outcome 语义对齐 Orca Orchestration：
    # launched=已派发未决（记账时点唯一可知态）；succeeded/failed 由会话回执
    # （批回执/通信板）闭环，本钩子不猜终态——宁可漏记，不可记假账。
    import uuid
    row["attempt"] = uuid.uuid4().hex[:12]
    row["outcome"] = "launched"
    # A2 意图四元组（v0.8，2026-12-13 提炼线收敛批；ASI03 intent binding——
    # 每条直派声明「代表谁、对谁、干什么、哪个会话」，决策分级宪法 L1+ 派发留痕面）：
    # subject=发起会话（=session 字段，显式重申）；audience=目标（=handle）；
    # purpose=提示词/请求首段截断（prompt 或 tool_input 摘要，120 字）；
    # session=宿主会话 id（payload.session_id 同源）。四元组缺源时记 null 不阻塞。
    ti = payload.get("tool_input") if isinstance(payload.get("tool_input"), dict) else {}
    purpose_src = ""
    if isinstance(resp, dict):
        purpose_src = str(resp.get("prompt") or resp.get("promptPreview") or "")
    if not purpose_src:
        purpose_src = str(ti.get("prompt") or ti.get("promptPreview") or ti.get("summary") or "")
    row["intent"] = {
        "subject": payload.get("session_id", "") or None,
        "audience": handle,
        "purpose": purpose_src[:120] or None,
        "session": payload.get("session_id", "") or None,
    }
    # #122 成本维预留位：钩子时点无 token 数据，恒 null——由 token-ledger 对账回填
    # （不回填不影响记账，字段缺省即可区分「未对账」与「零成本」）。
    row["cost"] = None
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
