#!/usr/bin/env python3
"""Stop 钩子：轮末三态检查（legion-zcode-kit v0.1）

判定口径（对齐 v1.5 规则一：说了不算，句柄才算）：
  本轮新增派发 = 派发账当前行数 − 上次轮末快照（.state 文件），不是账总量——
  历史派发不能替本轮的将来时承诺背书（红测试 T8 的教训）。
规则：
  有三态状态行 → 放行并同步快照；
  命中将来时/静默承诺 ∧ 本轮零新增 → continue:true 拦截纠正；
  无承诺、账 ≥2 行的成熟派发方零新增收尾而无状态行 → 只提醒补状态行（明示不得为此造批）；
  其余 → 放行并同步快照。
启用前置见同目录 README.md（注入红测试/换人复核/变异验证/并发复跑四件缺一不放行）。
"""
import json
import os
import re
import sys
from pathlib import Path

LEDGER = Path(os.environ.get("LEGION_DISPATCH_LEDGER", ".zcode/dispatch-ledger.jsonl"))
STATE = LEDGER.with_suffix(".state")
# 意图词表是兜底不是防线：同义改写（红测试 T11 类）只能覆盖高频形态，换措辞绕过属已知边界
FUTURE = re.compile(r"(继续派发|接下来派发|将派发|马上派发|即将派|准备派|将于[^。]{0,12}派|下一[轮步][^。]{0,6}派)")
SILENT = re.compile(r"(无需回复|不用回复|无须回复|无需指示|无须指示|不必回复|到.{0,6}(再汇报|再报)|稍后汇报|稍后再报)")
STATES = re.compile(r"轮末状态[:：]\s*(在途|挂起|收官)")
# 四问③机器化（2026-12-09 三例复犯实锤后立）：轮末必含「可认领项判定表」或「逐项理由链」——
# 判定表=「| 项 | 可派？|」表头形态；理由链=「其余 N 项因…不可派」显式逐项句。
# 缺两者∧本轮有派发或声明派满 → 提醒补判定表（明示不得为此造批）。
# 已知边界：判定表可被抄例应付（写了表但判定偷懒）——表是显式化逼出理由链，终防线仍是 AGENTS 纪律+换线复犯追责。
SCAN_TABLE = re.compile(r"\|\s*项\s*\|\s*可派[？?]\s*\|")
REASON_CHAIN = re.compile(r"其余\s*\d+\s*项因.{2,60}不可派")


def ledger_count() -> int:
    if not LEDGER.exists():
        return 0
    return sum(1 for line in open(LEDGER, encoding="utf-8", errors="replace") if line.strip())


def last_seen() -> int:
    try:
        return int(json.loads(STATE.read_text(encoding="utf-8"))["last_seen"])
    except Exception:
        return 0


def sync(count: int) -> None:
    STATE.parent.mkdir(parents=True, exist_ok=True)
    STATE.write_text(json.dumps({"last_seen": count}), encoding="utf-8")


def block(context: str) -> None:
    print(json.dumps({"continue": True, "additionalContext": context}, ensure_ascii=False))


def main() -> int:
    try:
        payload = json.load(sys.stdin)
    except Exception:
        return 0
    if payload.get("stop_hook_active"):  # 防续跑循环（宿主续跑上限 3 次，此处双保险）
        return 0
    text = payload.get("last_assistant_message") or ""
    if not text:
        return 0
    current = ledger_count()
    new = max(0, current - last_seen())
    if STATES.search(text) and not FUTURE.search(text):
        # 自检格式纪律机器化（2026-12-09 所有者「你怎么管别人」批评后立，Legion 本仓首装）：
        # 轮末回复须含 ①②③④ 编号显式四问——散文式自检=未自检
        # 行首编号判定（2026-12-09 二次升级：全文含字符可被散文贴边——须每问独立成行）
        lines = text.split(chr(10))
        heads = [chr(0x2460), chr(0x2461), chr(0x2462), chr(0x2463)]
        starts = {h: any(l.strip().startswith(h) for l in lines) for h in heads}
        if current >= 2 and not all(starts.values()):
            block("轮末自检格式检查：最后回复缺 ①②③④ 编号显式四问（散文式总结=未自检——AGENTS 自检格式纪律）。"
                  "请按编号逐项作答后重写状态行。禁止为补格式而派发或造批。")
            return 0
        # 四问③机器化检查（有状态行且无将来时=轮末已声明，查判定表/理由链）
        if current >= 2 and not (SCAN_TABLE.search(text) or REASON_CHAIN.search(text)):
            block("轮末四问③检查（2026-12-09 三例单飞复犯后立）：轮末回复缺「可认领项判定表」（| 项 | 可派？| 理由 |"
                  "）或「其余 N 项因…不可派」逐项理由链——账本全扫不能是走过场（lianguanjia/huidianyun/sz-orm 三例实锤："
                  "有扫描动作却把不相交待办压成单飞）。请补判定表或逐项理由链；若账本真为零请写「账本 open 项=0（扫描时刻）」。"
                  "禁止为补表而派发或造批。")
            return 0
        sync(current)  # 三态声明=合法轮末，快照前移
        return 0
    future = bool(FUTURE.search(text))
    silent = bool(SILENT.search(text))
    if not future and not silent:
        if current >= 2 and new == 0:
            # 成熟派发方（账 ≥2 行）零新增收尾而无状态行：只提醒补状态行，明示不得为此派发
            block("轮末提醒：本轮零新增派发且无轮末状态行。请补一行 `轮末状态：在途（句柄 N）／挂起（…）／收官（待派发=0）`；"
                  "若无活可派请显式收官——禁止为补状态行而派发或造小批（范围蔓延入口）。")
            return 0
        sync(current)
        return 0
    if new == 0:
        if future:
            block("轮末检查：本回复声明了派发（将来时），但派发账本轮零新增——说了不算，句柄才算（Legion v1.5 规则一）。"
                  "现在发起派发调用并登记句柄，或改写为「未派发——原因+由谁+何时」并登记挂起/收官。")
        else:
            block("轮末检查：本回复含「无需回复/稍后汇报」类静默承诺，但本轮零新增派发且无轮末状态行——在途为零时写它，"
                  "等于替所有者关掉唯一的报警器（v1.5 事故 F1/F5）。若仍有待派项，现在派发并登记句柄；"
                  "若无活可派，请显式收官（待派发=0）或登记挂起（等待对象+对方唤醒动作）。禁止为续链造小批。")
        return 0  # 拦截时不同步快照：续跑后真实派发会计入新增
    sync(current)  # 本轮有真实派发，承诺兑现
    return 0


if __name__ == "__main__":
    sys.exit(main())
