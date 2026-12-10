#!/usr/bin/env python3
"""posttooluse-leak-scan —— 工具输出凭据泄漏扫描钩子（kit v0.5 件 B，LEGION 输入登记 #1 实施）

问题：凭据进入对话日志的第二条路=工具输出的原文（cat/解析脚本忘脱敏/API 响应带 token）。
本钩子在 PostToolUse 对 tool_response 扫凭据形态，命中→记泄漏台账+上下文警告。

台账：.mimosa/leak-ledger.jsonl（append-only；时间/会话/工具/命中规则/掩码后片段）。
输出：{"additionalContext": "..."} 提醒会话当轮处置（宿主按上下文注入；不阻塞）。
自身异常=静默放行。

正则口径（credential-file-reading-rule 教训：16 位密码曾两次漏）：
- password/secret/token/key 赋值：值长 4~200（下限压到 4，宁误报不漏报）
- 通用 token 形态：sk-/ghp_/github_pat_/xox-/AKIA/Bearer 等
- 私钥块、连接串密码段（://user:pass@）
"""
import json
import os
import re
import sys
import time
from pathlib import Path

# 值长下限 4（16 位密码教训：下限高必漏）；上限 200 防整段文档误中
# 值字符类含反斜杠+引号（tool_response JSON 转义形态 \" 不截断——红4 实锤）
ASSIGN_RE = re.compile(
    r'''(?:password|passwd|pwd|secret|token|api_key|apikey|access_key|private_key|auth)["']?\s*[:=]\s*["']?((?:[^"'{}\\]|\\["\\/bfnrt]){4,200})''',
    re.I)
TOKEN_RE = re.compile(r'\b(sk-|ghp_|gho_|github_pat_|xox[baprs]-|AKIA|AIza)[A-Za-z0-9_\-]{8,}')
KEYBLOCK_RE = re.compile(r'-----BEGIN [A-Z ]*PRIVATE KEY-----')
CONNSTR_RE = re.compile(r'[a-zA-Z][\w+]*://[^/\s:]+:([^\s/@]{4,200})@')


def mask(s: str, keep: int = 2) -> str:
    s = s.strip("\"' ")
    if len(s) <= keep * 2:
        return "*" * len(s)
    return s[:keep] + "*" * (len(s) - keep * 2) + s[-keep:]


def find_root(start: Path) -> Path:
    p = start
    while True:
        if (p / ".git").exists():
            return p
        if p == p.parent:
            return start
        p = p.parent


def main() -> int:
    try:
        data = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace"))
    except Exception:
        return 0

    resp = data.get("tool_response")
    if resp is None:
        return 0
    blob = json.dumps(resp, ensure_ascii=False) if not isinstance(resp, str) else resp
    if len(blob) > 400_000:  # 超大输出只扫前段（防钩子超时）
        blob = blob[:400_000]

    hits = []
    for m in ASSIGN_RE.finditer(blob):
        hits.append(("assign", m.group(0)[:80], mask(m.group(1))))
    for m in TOKEN_RE.finditer(blob):
        hits.append(("token", m.group(0)[:40], mask(m.group(0), 4)))
    if KEYBLOCK_RE.search(blob):
        hits.append(("private_key_block", "-----BEGIN ... PRIVATE KEY-----", "***"))
    for m in CONNSTR_RE.finditer(blob):
        hits.append(("connstr", m.group(0)[:80], mask(m.group(1))))

    if not hits:
        return 0

    # 误报降噪：明显测试样例（password=***、<password>、your_*、example）
    # ——对命中原文（h[1]）判断，不对掩码结果（h[2]）判断：掩码本身是星号串，会被 *** 规则误杀
    hits = [h for h in hits if not re.search(
        r'(?i)(\*\*\*|xxxxx|your[_-]|example|placeholder|test[_-]?password|<[^>]+>)', h[1])]
    if not hits:
        return 0

    try:
        cwd = data.get("cwd") or os.getcwd()
        root = find_root(Path(cwd))
        led = root / ".mimosa" / "leak-ledger.jsonl"
        led.parent.mkdir(parents=True, exist_ok=True)
        rec = {
            "time": time.strftime("%Y-%m-%dT%H:%M:%S"),
            "session": data.get("session_id") or data.get("sessionId"),
            "tool": data.get("tool_name"),
            "hits": [{"rule": r, "masked": m} for _, _, m, r in
                     [(h[0], h[1], h[2], h[0]) for h in hits[:20]]],
        }
        with open(led, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
    except Exception:
        pass  # 台账失败不阻塞

    print(json.dumps({
        "additionalContext": (
            f"[leak-scan] ⚠️ 工具输出命中 {len(hits)} 处凭据形态（{','.join(sorted({h[0] for h in hits}))}）。"
            "已记泄漏台账（.mimosa/leak-ledger.jsonl）。请当轮处置：①本回复及后续引用改用掩码形态；"
            "②若为真凭据，提示所有者轮换；③确认为测试样例/占位符可忽略（台账可审计核对）。"
        )
    }, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
