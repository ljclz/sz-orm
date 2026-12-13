#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""派发记账钩子红绿测试（legion-zcode-kit v0.6，E54 契约漂移批）

载荷形状取自宿主源码（ZCode 4.2.0 zcode.cjs），不取自想象：
- stdin 形状=createCompatibleHookStdin：session_id / tool_name / tool_input / tool_response；
- Agent|Task 的 tool_response=handler 返回值 uri()：{status: async_launched|completed,
  isAsync, agentId, agentType, description, prompt, childSessionId, …}；
- SendMessage：{status: success|failed, messageId}，收件句柄在 tool_input.to；
- SendToSession 输出 gve：{requestId, admission: accepted|rejected|unknown,
  delivery: start_now|queued|none|unknown, reason?}。

跑法：python -I -X utf8 scripts/legion/test-dispatch-ledger.py [--hook <钩子路径>] [--json]
退出码：基线全过 ∧ 变异全被杀 = 0（--json 模式只跑基线，输出 {用例: 是否通过}）。
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
AG = "agent_f00245f5-2acf-4a58-8690-e199db24fde8"
SESS = "sess_test0000-0000-4000-8000-000000000000"
TARGET = "sess_020c2e3b-6b66-4249-b0bd-8f5c9e5cc0c5"
# 提示词正文故意带满失败词：①证明结构化路径不扫正文 ②证明正文不入账（预览泄密面）
PROMPT = "调查失败回执；若出现 error、denied、not found、timeout 则登记。LEAKMARK正文不得入账"


def default_hook() -> pathlib.Path:
    cands = [HERE.parent.parent / "hooks" / "posttooluse-dispatch-ledger.py",  # kit 布局
             HERE / "posttooluse-dispatch-ledger.py"]                           # 母仓布局
    for c in cands:
        if c.exists():
            return c
    raise SystemExit("找不到钩子脚本")


def p_agent(status, **over):
    resp = {"status": status, "isAsync": True, "agentId": AG, "agentType": "Explore",
            "description": "E54", "prompt": PROMPT, "childSessionId": "sess_child",
            "backgroundTaskId": AG, "outputFile": "C:/x/output.txt", "canReadOutputFile": True}
    resp.update(over)
    return {"session_id": SESS, "hook_event_name": "PostToolUse", "tool_name": "Agent",
            "tool_input": {"description": "E54", "prompt": PROMPT, "subagent_type": "Explore"},
            "tool_response": resp}


def p_sendmsg(status):
    return {"session_id": SESS, "hook_event_name": "PostToolUse", "tool_name": "SendMessage",
            "tool_input": {"to": AG, "summary": "s", "message": PROMPT},
            "tool_response": {"status": status, "messageId": "msg_1"}}


def p_sendto(admission, delivery, sid=TARGET):
    return {"session_id": SESS, "hook_event_name": "PostToolUse", "tool_name": "SendToSession",
            "tool_input": {"sessionId": sid, "prompt": PROMPT},
            "tool_response": {"requestId": "req_1", "session": {"sessionId": sid},
                              "operation": {"operationId": "op_1"},
                              "admission": admission, "delivery": delivery}}


# (用例号, 说明, 载荷, 期望记账, 期望句柄, 附加校验)
CASES = [
    ("A1", "Agent async_launched（宿主真形，提示词含失败词）", p_agent("async_launched"), True, AG,
     {"forbid": ["LEAKMARK", "失败回执"]}),
    ("A2", "Agent completed（同步完成，正文含失败词）",
     p_agent("completed", isAsync=False, content=[{"type": "text", "text": "执行 error：文件 not found"}]), True, AG, {}),
    ("A3", "Agent status=failed", p_agent("failed"), False, None, {}),
    ("A4", "Agent 成功态但无 agentId", p_agent("async_launched", agentId=None), False, None, {}),
    ("A5", "Agent 句柄形态不合法", p_agent("async_launched", agentId="not-an-agent"), False, None, {}),
    ("A6", "旧文本回执（v0.5 口径回归）",
     {"session_id": SESS, "tool_name": "Task",
      "tool_response": "Async agent launched successfully. agentId: %s (use SendMessage ...)" % AG}, True, AG, {}),
    ("A7", "旧文本失败回执（假账防线）",
     {"session_id": SESS, "tool_name": "Task",
      "tool_response": "Agent failed: timed out. agentId: %s" % AG}, False, None, {}),
    ("A8", "内容块列表响应",
     {"session_id": SESS, "tool_name": "Agent",
      "tool_response": [{"type": "text", "text": "Async agent launched successfully. agentId: %s" % AG}]}, True, AG, {}),
    ("A9", "显式 isError 字段", dict(p_agent("async_launched"), tool_response=dict(p_agent("async_launched")["tool_response"], isError=True)),
     False, None, {}),
    ("M1", "SendMessage status=success", p_sendmsg("success"), True, AG, {"forbid": ["LEAKMARK"]}),
    ("M2", "SendMessage status=failed", p_sendmsg("failed"), False, None, {}),
    ("S1", "SendToSession accepted+queued（跨仓投递真形）", p_sendto("accepted", "queued"), True, TARGET,
     {"request": "req_1", "forbid": ["LEAKMARK"]}),
    ("S2", "SendToSession accepted+start_now", p_sendto("accepted", "start_now"), True, TARGET, {"request": "req_1"}),
    ("S3", "SendToSession rejected", p_sendto("rejected", "none"), False, None, {}),
    ("S4", "SendToSession accepted 但 delivery=none", p_sendto("accepted", "none"), False, None, {}),
    ("S5", "SendToSession 目标句柄形态不合法", p_sendto("accepted", "queued", sid="abc"), False, None, {}),
    ("S6", "SendToSession 旧会话前缀 session_*", p_sendto("accepted", "queued", sid="session_legacy-1"), True,
     "session_legacy-1", {}),
    ("P1", "stdin 非 JSON", None, False, None, {"raw": b"this is not json"}),
    ("P2", "非派发工具", {"session_id": SESS, "tool_name": "Bash", "tool_response": "ok agentId: %s launched" % AG},
     False, None, {}),
]
# 正式账本防线单列（不设 env 重定向，走默认路径；须落在外部临时目录而非真账本）
FORMAL_CASES = [
    ("D1", "正式账本无 session_id", "drop_session", False),
    ("D2", "正式账本带 session_id", "keep", True),
]
# 统一打印视图：(用例号, 说明, 载荷, 期望记账, 期望句柄, 附加校验)
ALL = CASES + [(cid, desc, None, expect, AG if expect else None, {"formal": kind})
               for cid, desc, kind, expect in FORMAL_CASES]


def _rows(path: pathlib.Path):
    if not path.exists():
        return []
    return [l for l in path.read_text(encoding="utf-8", errors="replace").splitlines() if l.strip()]


def run_case(hook: pathlib.Path, cid: str, desc: str, payload, expect: bool, handle, extra: dict):
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="ledger-test-"))
    try:
        env = dict(os.environ)
        env.pop("LEGION_DISPATCH_LEDGER", None)
        cwd = tmp
        formal_kind = extra.get("formal")
        if formal_kind:
            ws = tmp / "ws"
            ws.mkdir()
            env["ZCODE_PROJECT_DIR"] = str(ws)
            cwd = ws
            ledger = ws / ".zcode" / "dispatch-ledger.jsonl"
            stdin = p_agent("async_launched")
            if formal_kind == "drop_session":
                stdin.pop("session_id", None)
        else:
            env["LEGION_DISPATCH_LEDGER"] = str(tmp / "dispatch-ledger.jsonl")
            ledger = tmp / "dispatch-ledger.jsonl"
            stdin = payload
        before = len(_rows(ledger))
        data = extra["raw"] if extra.get("raw") is not None else json.dumps(stdin, ensure_ascii=False).encode("utf-8")
        r = subprocess.run([sys.executable, "-I", "-X", "utf8", str(hook)], input=data,
                           capture_output=True, cwd=str(cwd), env=env, timeout=60)
        rows = _rows(ledger)
        why = ""
        if r.returncode != 0:
            why = "EXIT=%d %s" % (r.returncode, r.stderr.decode("utf-8", "replace")[-200:])
        elif expect:
            if len(rows) != before + 1:
                why = "应记 1 行，实增 %d" % (len(rows) - before)
            elif rows:
                row = json.loads(rows[-1])
                if row.get("handle") != handle:
                    why = "句柄错位 %r" % row.get("handle")
                else:
                    line = rows[-1]
                    for bad in extra.get("forbid", []):
                        if bad in line:
                            why = "账行含禁出内容 %r" % bad
                    if not why and "request" in extra and row.get("request") != extra["request"]:
                        why = "request 字段 %r" % row.get("request")
        elif len(rows) != before:
            why = "不应记账，实增 %d" % (len(rows) - before)
        return why == "", why
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def run_suite(hook: pathlib.Path):
    out = {}
    for cid, desc, payload, expect, handle, extra in CASES:
        out[cid] = run_case(hook, cid, desc, payload, expect, handle, extra)[0]
    for cid, desc, kind, expect in FORMAL_CASES:
        out[cid] = run_case(hook, cid, desc, None, expect, AG if expect else None, {"formal": kind})[0]
    return out


# (变异名, 原文锚, 变异体, 必须变红的用例)
MUTATIONS = [
    ("M1 去 SendToSession 派发面", '"SendMessage", "SendToSession"}', '"SendMessage"}', ["S1", "S2", "S6"]),
    ("M2 结构化成功态词漂移", '_AGENT_OK_STATUS = ("async_launched", "completed")',
     '_AGENT_OK_STATUS = ("async-launched", "completed")', ["A1"]),
    ("M3 投递受理判定反转", 'adm == "accepted" and dlv != "none"', 'adm != "accepted" and dlv != "none"',
     ["S1", "S2", "S6"]),
    ("M4 去 session_id 防线", 'and not payload.get("session_id")', "and False", ["D1"]),
    ("M5 去句柄形态校验", "    if not shape.match(handle):\n        return 0", "    if False:\n        return 0", ["A5", "S5"]),
    ("M6 结构化路径失效（dict 回退词面口径）", "    if isinstance(resp, dict):\n        if _flagged(resp):",
     "    if False:\n        if _flagged(resp):", ["A1", "M1", "S1"]),
    ("M7 删同步完成态", '_AGENT_OK_STATUS = ("async_launched", "completed")',
     '_AGENT_OK_STATUS = ("async_launched",)', ["A2"]),
]


def main() -> int:
    hook = default_hook()
    as_json = "--json" in sys.argv
    if "--hook" in sys.argv:
        hook = pathlib.Path(sys.argv[sys.argv.index("--hook") + 1])
    res = run_suite(hook)
    if as_json:
        print(json.dumps(res))
        return 0
    if "--expect-red" in sys.argv:
        # 红轨：对修复前的钩子跑同一套件，列出的用例必须变红（防套件空转）
        must = [c for c in sys.argv[sys.argv.index("--expect-red") + 1].split(",") if c]
        red = [c for c in must if res.get(c) is False]
        print("红轨 %s：期望 %s 变红，实得 %s" % (hook.name, ",".join(must), ",".join(red) or "无"))
        return 0 if len(red) == len(must) else 1
    bad = 0
    print("钩子：%s" % hook)
    for cid, desc, _p, expect, _h, _e in ALL:
        ok = res[cid]
        bad += 0 if ok else 1
        print("  [%s] %s %s（期望%s）" % ("PASS" if ok else "FAIL", cid, desc, "记账" if expect else "不记"))
    total = len(ALL)
    print("基线：%d/%d" % (total - bad, total))
    if "--quick" in sys.argv:  # 断言机活体调用：只跑基线（变异抽检属装备/升版批）
        return 0 if bad == 0 else 1
    src = hook.read_text(encoding="utf-8")
    survived = 0
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="ledger-mut-"))
    try:
        for name, old, new, must in MUTATIONS:
            if old not in src:
                print("  [ERR ] %s：变异锚不在钩子源码（源码已漂移，须更新变异定义）" % name)
                survived += 1
                continue
            mp = tmp / "mutated.py"
            mp.write_text(src.replace(old, new, 1), encoding="utf-8")
            r = subprocess.run([sys.executable, "-I", "-X", "utf8", __file__, "--hook", str(mp), "--json"],
                               capture_output=True, timeout=300)
            try:
                mres = json.loads(r.stdout.decode("utf-8", "replace").strip().splitlines()[-1])
            except Exception:
                print("  [ERR ] %s：变异套件无输出 %r" % (name, r.stderr[-200:]))
                survived += 1
                continue
            killed = [c for c in must if mres.get(c) is False]
            if len(killed) == len(must):
                print("  [KILL] %s（%s 变红）" % (name, ",".join(killed)))
            else:
                survived += 1
                print("  [LIVE] %s：期望 %s 变红，实得 %s" % (name, ",".join(must), ",".join(killed) or "无"))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print("变异：%d/%d 被杀" % (len(MUTATIONS) - survived, len(MUTATIONS)))
    return 0 if (bad == 0 and survived == 0) else 1


if __name__ == "__main__":
    sys.exit(main())
