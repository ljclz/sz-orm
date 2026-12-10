#!/usr/bin/env python3
"""pretooluse-credential-deny —— 凭据文件拒读钩子（kit v0.5 件 A，LEGION 输入登记 #1 实施）

问题：提炼线多会话重复泄露凭据（读凭据类文件时 Read/Bash 直接吐原文进对话日志，
脱敏正则漏形态——16 位密码两次入日志）。

机制：项目在 `.zcode/credential-denylist.json` 声明凭据文件清单（glob 列表），
本钩子对 PreToolUse(Read|Bash) 的输入命中清单即拒，并附脱敏读取的出口指引
（脚本解析 + --masked 模式：只出结构不出值）。

配置（项目根 .zcode/credential-denylist.json）：
{
  "denylist": ["docs/服务器信息.md", "**/.env", "**/*.pem", "**/*密钥*"],
  "allow_globs": ["**/*.example.env"],   # 可选白名单，优先于 denylist
  "bash_deny_patterns": ["cat .*服务器信息", "type .*\\.env"]  # 可选 Bash 命令黑名单
}

判定输出（ZCode PreToolUse 契约）：
  拒: {"permissionDecision":"deny","permissionDecisionReason":"..."}
  放: {"permissionDecision":"allow"}
自身异常=静默放行（取证/门禁不变成新断点）。
"""
import fnmatch
import json
import os
import sys
from pathlib import Path

CONFIG = ".zcode/credential-denylist.json"
READ_TOOLS = {"Read", "read"}
DENIED_TOOLS = {"Read", "Bash", "read", "bash"}


def load_config(root: Path) -> dict:
    p = root / CONFIG
    if not p.exists():
        return {}
    return json.loads(p.read_text(encoding="utf-8"))


def find_root(start: Path) -> Path:
    """仓库根回退链：cwd 向上找 .git。"""
    p = start
    while True:
        if (p / ".git").exists():
            return p
        if p == p.parent:
            return start
        p = p.parent


def match_path(rel, cfg):
    """返回命中的 deny glob（allow 优先）；无命中返回 None。"""
    rel = rel.replace("\\", "/")
    for g in cfg.get("allow_globs", []):
        if fnmatch.fnmatch(rel, g):
            return None
    for g in cfg.get("denylist", []):
        if fnmatch.fnmatch(rel, g) or fnmatch.fnmatch("/" + rel, "/" + g):
            return g
        # 雷1 修复（排雷A 2026-12-10）：fnmatch 的 ** 不跨零层——**/x 同时匹配裸名 x（根目录文件）
        if g.startswith("**/"):
            bare = g[3:]
            if fnmatch.fnmatch(rel, bare):
                return g
        # 目录前缀形态：denylist 写 "docs" 时 docs/ 下全拒
        if not g.endswith(("*", "?", "]")) and (rel == g or rel.startswith(g.rstrip("/") + "/")):
            return g
    return None


def main() -> int:
    out_allow = {"permissionDecision": "allow"}
    try:
        data = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace"))
    except Exception:
        print(json.dumps(out_allow))
        return 0

    tool = str(data.get("tool_name", ""))
    if tool not in DENIED_TOOLS:
        print(json.dumps(out_allow))
        return 0

    toolin = data.get("tool_input") or {}
    cwd = data.get("cwd") or os.getcwd()
    root = find_root(Path(cwd))
    try:
        cfg = load_config(root)
    except Exception as e:
        # 雷2 修复（排雷A 2026-12-10）：坏配置不再静默全放行——deny-with-reason 逼人修配置
        print(json.dumps({
            "permissionDecision": "deny",
            "permissionDecisionReason": f"[credential-denylist] 配置文件解析失败（{e}）——凭据门禁处于失效态，请修复 .zcode/credential-denylist.json 后重试（静默放行=门禁形同虚设）。",
        }, ensure_ascii=False))
        return 0
    if not cfg:
        print(json.dumps(out_allow))
        return 0

    target = ""
    if tool in READ_TOOLS:
        target = str(toolin.get("file_path") or toolin.get("filePath") or "")
    elif tool in ("Bash", "bash"):
        cmd = str(toolin.get("command") or "")
        # Bash 命令黑名单优先（cat/type 指名道姓的）
        for pat in cfg.get("bash_deny_patterns", []):
            try:
                import re
                if re.search(pat, cmd):
                    print(json.dumps({
                        "permissionDecision": "deny",
                        "permissionDecisionReason": (
                            f"[credential-denylist] Bash 命令命中凭据文件黑名单（/{pat}/）。"
                            "禁止直接读凭据文件——用脚本解析+脱敏输出（--masked 模式：只出结构不出值）。"
                            "此为项目凭据纪律的机器闸门（Legion 凭据文件读取规则）。"
                        ),
                    }, ensure_ascii=False))
                    return 0
            except re.error:
                continue

    if target:
        rel = os.path.relpath(target, root).replace("\\", "/") if not os.path.isabs(target) or target.startswith(str(root)) else target.replace("\\", "/")
        hit = match_path(rel, cfg)
        if hit:
            print(json.dumps({
                "permissionDecision": "deny",
                "permissionDecisionReason": (
                    f"[credential-denylist] 目标命中凭据文件清单（{hit}）：{rel}。"
                    "禁止直接 Read——改用脚本解析+脱敏输出（--masked 模式：只出结构不出值）；"
                    "确需明文值时向所有者申请临时豁免并登记。"
                    "此为项目凭据纪律的机器闸门（Legion 凭据文件读取规则，16 位密码两次入日志后立）。"
                ),
            }, ensure_ascii=False))
            return 0

    print(json.dumps(out_allow))
    return 0


if __name__ == "__main__":
    sys.exit(main())
