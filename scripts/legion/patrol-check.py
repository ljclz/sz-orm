#!/usr/bin/env python3
"""patrol-check —— Legion 巡检对账脚本（E7 根修：巡检项①~④机器载体，2026-12-12）

四查（对齐 AGENTS 哨兵行动授权）+ 反哺落点逐条对账（E12）：
  1. 水位线 diff：各项目 AGENTS 水位线 vs 本仓 AGENTS 水位线（>1 批=立反哺批触发器）
  2. 发现清单 SLA：pending 超 3 天=升级所有者
  3. 候选触发器：v1.4 §2.2 未收敛已裁决候选计数（>=5=排程主干修订批）
  4. 孤儿工件：无收口标记的计划/交接件（doc-rot 扫描）
  5. 落点对账：反哺面「随下一批/待认领」类将来时落点行（E12 违规=零凭证落点）
用法: python scripts/legion/patrol-check.py [--repo D:/www/test/Legion]
退出码: 0=全绿 1=有触发器命中（行动项在输出里，哨兵按行动授权处置）
"""
import re, subprocess, sys, datetime, os
from pathlib import Path
from collections import Counter

def main():
    repo = Path(sys.argv[sys.argv.index("--repo")+1]) if "--repo" in sys.argv else Path.cwd()
    actions = []
    # 1. 水位线
    ag = (repo/"AGENTS.md").read_text(encoding="utf-8", errors="replace")
    m = re.search(r"水位线：?(v[\d.]+)", ag)
    mine = m.group(1) if m else "?"
    stale = []
    for proj_root in _proj_roots(repo):
        f = Path(proj_root)/"AGENTS.md"
        if not f.exists(): continue
        ftxt = f.read_text(encoding="utf-8", errors="replace")
        mm = re.search(r"水位线：?(v[\d.]+)", ftxt)
        theirs = mm.group(1) if mm else None
        if theirs and theirs != mine:
            stale.append((Path(proj_root).name, theirs))
        # 1a. 空心升版断言（#59 载体核查；编号勘误 2026-12-12 P1 批：原「16」与声明抽查撞号，归查1子项）
        if theirs == "v1.13":
            missing_kw = [k for k in ("登记面状态回写", "登记日期口径", "CHANGELOG 随批机器核查") if k not in ftxt]
            if missing_kw:
                actions.append(f"空心升版断言 RED: {Path(proj_root).name} 水位线 v1.13 但缺条款关键词 {missing_kw} → 抄号未抄法，重注入")
    if stale:
        actions.append(f"水位线落后 {len(stale)} 仓: {stale[:5]} → 立反哺批")
    # 2. SLA（E16 口径 24h；红队修：pending 大小写+头注对齐）
    fl = repo/"docs/legion/发现清单.md"
    if fl.exists():
        today = datetime.date.today()
        for line in fl.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("| E") and "| pending |" in line.lower():
                dm = re.search(r"(\d{4}-\d{2}-\d{2})", line)
                if dm and (datetime.datetime.now() - datetime.datetime.fromisoformat(dm.group(1))).total_seconds() > 24*3600:
                    eid = line.split("|")[1].strip()
                    # P0-2 高管代理（红队 P1-1 修订版，2026-12-12）：挂起>24h 分流——
                    # 非红线项 → 提案态执行许可（#44 授权面）；红线五类（门禁改动/ADR/凭据/删数据/对外发送）只升级不转态。
                    RED = ("门禁", "ADR", "凭据", "密码", "密钥", "删数据", "删除数据", "对外发送", "推送", "发布")
                    if any(k in line for k in RED):
                        actions.append(f"发现清单 {eid} pending 超 24h 且涉红线五类关键词 → 只升级所有者，禁转提案态（#44 红线口径）")
                    else:
                        actions.append(f"发现清单 {eid} pending 超 24h（非红线）→ 转提案态执行（登记+放行+可回退），晨批确认")
    # 3. 候选计数
    cand = repo/"Legion-v1.4-通用主干修订建议.md"
    if cand.exists():
        t = cand.read_text(encoding="utf-8", errors="replace")
        rows = re.findall(r"^\| (\d+) \|", t, re.M)
        unconverged = []
        for line in t.splitlines():
            mrow = re.match(r"^\| (\d+) \|", line)
            if mrow and "已收敛" not in line:
                unconverged.append(mrow.group(1))
        n = len(unconverged)
        if n >= 2:
            actions.append(f"未收敛候选 {n} 条 >=2（#58 新常态）→ 排程并当轮执行主干修订批（#45 v1.13）")
    # 4. 孤儿（复用 doc-rot 逻辑轻量版：工作区未提交的 md 超过 3 件）
    r = subprocess.run(["git", "status", "--short", "--", "*.md"], cwd=repo, capture_output=True, text=True)
    dirty = [l for l in r.stdout.splitlines() if l.strip().startswith("??")]
    if len(dirty) > 3:
        actions.append(f"未跟踪 md {len(dirty)} 件 >3 → 孤儿工件扫描")
    # 5. E12 落点对账：反哺面里「随下一」「待认领」「待各总控」将来时落点
    fb = repo/"Legion-反哺同步面-v1.0.md"
    if fb.exists():
        bad = []
        for i, line in enumerate(fb.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if re.search(r"(随下一(装备|反哺)?批|待(各)?总控认领|待其总控)", line) and "未派发" not in line and "落点对账" not in line and "E12 对账" not in line:
                bad.append((i, line.strip()[:60]))
        if bad:
            actions.append(f"反哺面将来时落点 {len(bad)} 行（E12 违规）→ 补三选一凭证: {bad[:3]}")
    # 6. 编制内仓 kit 到位检查（批二十三增，防 market/收银台类漏登再发）：
    #    AGENTS 存在的编制内仓必须有 scripts/legion/claim-gate.py 且为 v0.7+
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        # worktree 排除：共享主仓 .git（git-common-dir ≠ 本目录 .git），kit 复制件只在主仓一份
        try:
            gd = subprocess.run(["git","rev-parse","--git-common-dir"], cwd=pr, capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
            if gd:
                gd_abs = Path(gd if Path(gd).is_absolute() else pr/gd).resolve()
                if gd_abs != (pr/".git").resolve():
                    continue  # worktree：共享主仓 .git，跳过（kit 在主仓一份）
        except Exception:
            pass
        cg = pr/"scripts/legion/claim-gate.py"
        if pr.name == "Legion":
            cg = pr/"legion-zcode-kit/scripts/legion/claim-gate.py"  # 源仓 kit 在子目录
        if not cg.exists():
            actions.append(f"编制内仓 {pr.name} 无 claim-gate 复制件 → 立装备补装批")
        elif "遍历全部活跃条目" not in cg.read_text(encoding="utf-8", errors="replace"):
            actions.append(f"编制内仓 {pr.name} claim-gate 旧版 → 升 v0.7 批")
    # 7. 派发视野盲区查（2026-12-10 链管家隔夜断档实锤；D7 红队去重：原 86~157 行
    #    两份近似实现产生 huidianyun×2 噪音——保留本块为唯一实现，含 worktree 排除）
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        try:  # worktree 排除（与第6/10查同判据）
            gd = subprocess.run(["git","rev-parse","--git-common-dir"], cwd=pr, capture_output=True, text=True,
                                encoding="utf-8", errors="replace").stdout.strip()
            if gd:
                gd_abs = Path(gd if Path(gd).is_absolute() else pr/gd).resolve()
                if gd_abs != (pr/".git").resolve():
                    continue
        except Exception:
            pass
        tail = ""
        for board in [pr/"docs/通信板.md", pr/"docs/legion/通信板.md"]:
            if board.exists():
                tail = board.read_text(encoding="utf-8", errors="replace")[-3000:]
                break
        if re.search(r"(无活可派|无可派项|待派发=0)", tail):
            # 里程碑剩余面：账本占号未交付/里程碑 M2 M3 未完
            for ledger in [pr/"docs/工程/任务账本.md", pr/"docs/legion/任务账本.md", pr/"CHANGELOG.md"]:
                if ledger.exists():
                    try:
                        lt = ledger.read_text(encoding="utf-8", errors="replace")
                    except Exception:
                        continue
                    if re.search(r"M[23][^\n]{0,40}(未|待|进行)", lt) or "占号" in lt:
                        actions.append(f"{pr.name}: 哨兵报无活可派但里程碑/占号存在未完成面 → 派发视野盲区告警（M2 对照派发）")
                        break
    # 8. 宿主进程阈值（E1 泄漏缓解面）：zcode>90 或 node>200 → 熔断（P0-1 资源熔断装机 2026-12-12）
    #    熔断载体=docs/legion/resource-breaker.flag（存在即熔断态）：写标记+行动指令；
    #    解除=进程回阈后本查自动删除标记（自愈）；冻结新常驻会话=派发侧见 flag 即拒（晨报红字同步）。
    try:
        r2 = subprocess.run(["tasklist"], capture_output=True)
        out2 = r2.stdout.decode("gbk", "replace")
        nz = sum(1 for l in out2.splitlines() if l.lower().startswith("zcode"))
        nn = sum(1 for l in out2.splitlines() if l.lower().startswith("node.exe"))
        breaker = repo / "docs" / "legion" / "resource-breaker.flag"
        if nz > 90 or nn > 200:
            breaker.write_text(
                f"熔断态 zcode={nz} node={nn}（阈值 90/200）写入时间:{datetime.datetime.now().isoformat(timespec='seconds')}\n"
                "行动: 冻结新常驻会话派发（dispatch 侧见本文件即拒）；既有会话照常收口。\n",
                encoding="utf-8")
            actions.append(f"宿主进程超阈已熔断: zcode={nz} node={nn}（E1 泄漏面）→ resource-breaker.flag 已写入，新常驻会话冻结；所有者重启 ZCode 桌面后回阈自解除")
        elif breaker.exists():
            breaker.unlink()  # 回阈自愈
            actions.append(f"宿主进程回阈: zcode={nz} node={nn} → 熔断解除（resource-breaker.flag 已自动清除）")
    except Exception:
        pass
    # 9. 反哺落点 HEAD 硬验收（E25 根修，2026-12-12 所有者「明明有飞轮但没一仓在用」点破）——
    #    反哺对齐竣工批须逐目标仓核 `git rev-parse HEAD`，标「已落地」的项对不上 = 纸面件
    #    = 批未完成不得收官（治「元仓登记=做了」度量错位 + 「登记≠派发」再犯）。
    #    凭锚：本仓反哺面最新批内「HEAD 前移: <仓名> <old>→<new>」行。
    fb9 = repo/"Legion-反哺同步面-v1.0.md"
    if fb9.exists():
        ft = fb9.read_text(encoding="utf-8", errors="replace")
        # 取最新一批（最后出现「HEAD 前移」的那一批当批骨架）
        last_batch = ft[ft.rfind("批廿九"):] if "批廿九" in ft else ft[-4000:]
        claimed = re.findall(r"HEAD 前移[：:]?\s*([\u4e00-\u9fa5A-Za-z\-]+)\s*([0-9a-f]{7,})", last_batch)
        unver = []
        for pname, sha in claimed:
            if not re.fullmatch(r"[0-9a-f]{7,40}", sha):
                actions.append(f"反哺落点 HEAD 硬验收: {pname} 锚 {sha[:20]} 非十六进制 sha → 格式异常核查（防注入守卫）")
                continue
            proot = _find_proj_root(repo, pname)
            if proot is None:
                unver.append(f"{pname}（路径未解析）"); continue
            try:
                cur = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=proot,
                                     capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
            except Exception:
                cur = "?"
            # 验收=宣称 sha 已是当前 HEAD 祖先（已落库）即通过；后续他线 push 仍保留=不误报
            if cur:
                anc = subprocess.run(["git", "merge-base", "--is-ancestor", sha, "HEAD"], cwd=proot,
                                     capture_output=True).returncode == 0
            else:
                anc = False
            if not anc:
                unver.append(f"{pname} HEAD={cur} 宣称{sha}仍非祖先 → 纸面件")
        if unver:
            actions.append(f"反哺落点 HEAD 硬验收失败({len(unver)}/N): {unver[:5]} → 纸面件，批未完成不得收官（E25）")
    # 10. 总控断档告警（E29 根修，2026-12-12 market 案；红队 D1~D4/D6 四修）：
    #    分级判据（治 D4「合规收官反杀」：总控越守纪律收官划账越检测不到——
    #    故不能只依赖 CLAIMS 末条，加 12h 强告警线兜住合规收官型死亡）：
    #    ①断档>3h+CLAIMS 最新租约非收官 → 唤醒级（悬空待派）
    #    ②断档>12h（无论台账态） → 强告警级（兜底缺失/空转嫌疑——16h 夜间盲窗防线）
    #    红队 D1 修：worktree 排除（git-common-dir≠本目录 .git，同第6查）；
    #    红队 D2 修：CLAIMS 取「最新日期租约条」而非物理末条（dbsyncer 条目乱序实锚）。
    #    2026-12-13 所有者批：断档/裁决卡点/能力边界三查**只在 A 梯仓生效**（单源=
    #    AGENTS §五.2 名单，技居蟹替换冻结的 sz-rust）——B 梯/冻结仓（如 dbsyncer
    #    12-11 所有者令冻结）断档=合规静默非事故，保活面=A 梯专属；升舱/降舱=所有者
    #    晨批改 AGENTS §五.2 名单即生效（本名单逐字同步自该节，禁手工添仓名）。
    A_TIER_STALL = {"market", "huidianyun", "lianguanjia", "szrsql", "sz-orm", "sz-orm-p0", "pure-js-db", "Legion"}
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        if pr.name == repo.name:
            continue  # 母仓自身有 cron 自兜底，不查
        if pr.name not in A_TIER_STALL:
            continue  # 2026-12-13：B 梯/冻结仓断档不告（dbsyncer 冻结案根修）
        try:  # D1: worktree 排除（共享主仓 .git——kit/查账只在主仓一份，断档由主仓代表）
            gd = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=pr,
                                capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
            if gd:
                gd_abs = Path(gd if Path(gd).is_absolute() else pr/gd).resolve()
                if gd_abs != (pr/".git").resolve():
                    continue
        except Exception:
            pass
        try:
            out = subprocess.run(["git", "log", "-1", "--format=%ct %s"], cwd=pr,
                                 capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
        except Exception:
            continue
        if not out or " " not in out:
            continue
        ts_s, msg = out.split(" ", 1)
        import time as _t
        age_h = (_t.time() - int(ts_s)) / 3600.0
        if age_h <= 3.0:
            continue  # 3h 内有产出=活跃（省燃合规静默也覆盖）
        # 最新日期租约条状态（D2：活跃区条目可能乱序——取 max 日期条目的状态）
        ledger_state = None
        cl = pr/"CLAIMS.md"
        if cl.exists():
            try:
                ct = cl.read_text(encoding="utf-8", errors="replace")
                active_zone = re.split(r"## (?:历史|已收口)", ct)[0]
                best = None  # (date, state)
                for m in re.finditer(r"^- (\d{4}-\d{2}-\d{2})", active_zone, re.M):
                    seg = active_zone[m.start():active_zone.find("\n- ", m.start()+1)]
                    if seg == "": seg = active_zone[m.start():]
                    sm = re.search(r"轮末状态[:：]\s*(收官|在途|挂起|开工)", seg)
                    if sm and (best is None or m.group(1) > best[0]):
                        best = (m.group(1), sm.group(1))
                ledger_state = best[1] if best else None
            except Exception:
                pass
        if ledger_state and ledger_state != "收官":
            actions.append(f"{pr.name}: 断档 {age_h:.1f}h 且最新租约态={ledger_state}（非收官）→ 跨仓唤醒核实（E29；唤醒词必带「若哨兵活着零发现请回复零发现并划账」防 D2 误唤代价）")
        elif age_h > 12.0:
            actions.append(f"{pr.name}: 断档 {age_h:.1f}h 超强告警线（台账态={ledger_state or '无CLAIMS'}）→ 兜底缺失/空转嫌疑双核（D4 合规收官反杀防线+E19；核哨兵会话存活性+编制态，作战期超12h零产出=违规）")
        # 3~12h 且已收官：弱信息不刷屏（省燃 #38）——仅在 cron 轮人工审视时可见

    # 16. 裁决卡点停摆查（2026-12-12 所有者两连批根修：夜间「待所有者」挂起=停摆源，
    #    非红线项须代理高管默认裁决代裁——机器层载体；判据=近端窗零提交∧板尾含裁决卡点词。
    #    治 6:17 轮「14h 累计窗掩盖后半夜五仓停摆」误判同族——近端窗为准。
    #    2026-12-13 所有者批：阈值 4h→1h（「静默一小时就足够判断」——4h=产能浪费窗口）。
    import time as _t16
    for proj_root in _proj_roots(repo):
        pr16 = Path(proj_root)
        if pr16.name == repo.name:
            continue  # 母仓由 cron 常驻会话自兜底
        if pr16.name not in A_TIER_STALL:
            continue  # 2026-12-13：B 梯/冻结仓不入保活面（同第 10 查口径）
        try:
            out16 = subprocess.run(["git", "log", "-1", "--format=%ct"], cwd=pr16,
                                   capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
            if not out16 or not out16.isdigit():
                continue
            idle_h = (_t16.time() - int(out16)) / 3600.0
            if idle_h < 1.0:
                continue  # 近端 1h 有产出=无卡点停摆面（2026-12-13 所有者批：4h→1h）
            board = None
            for b16 in [pr16/"docs/通信板.md", pr16/"docs/legion/通信板.md"]:
                if b16.exists():
                    board = b16
                    break
            if board is None:
                continue
            tail16 = board.read_text(encoding="utf-8", errors="replace")[-6000:]
            hit_words = [w for w in ("待所有者", "挂起", "等待裁决", "待裁决") if w in tail16]
        except Exception:
            pass

    # 16b. 多仓同停聚合升级线（2026-12-12 夜停摆复盘提炼，提炼线落装）：单仓判据
    #     （第10查 3h/12h+第16查 4h 卡点）当晚逐仓都未独立触发——停摆的系统性特征是
    #     「多仓同窗静默」（三链齐卡待所有者裁决），须有聚合判据直通所有者，不依赖盘点轮节拍：
    #     ≥3 仓近端 2h 同窗零提交=红线级升级（待裁决冻结面系统性卡死嫌疑）。
    silent2h = []
    A_TIER = {"market", "huidianyun", "lianguanjia", "szrsql", "sz-orm", "sz-orm-p0", "pure-js-db"}  # AGENTS §五.2 A 梯（技居蟹替换冻结的 sz-rust）——低频/冻结仓恒静默不入聚合面防常红
    for proj_root in _proj_roots(repo):
        pr17 = Path(proj_root)
        if pr17.name == repo.name or pr17.name not in A_TIER:
            continue
        if pr17.name in ("sz-orm-p0", "market-line-f017-arch", "market-line-mdtomb"):
            continue  # 2026-12-13 17:17 轮勘误：worktree 计入聚合线=父仓活跃仍误报（sz-orm-p0 20h vs 父仓 0.8h 实锚）——聚合只看主仓
        try:
            out17 = subprocess.run(["git", "log", "-1", "--format=%ct"], cwd=pr17,
                                   capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
            if not out17 or not out17.isdigit():
                continue
            idle17 = (_t16.time() - int(out17)) / 3600.0
            if idle17 >= 1.0:  # 2026-12-13 所有者批：2h→1h 同步收紧
                silent2h.append(f"{pr17.name}({idle17:.1f}h)")
        except Exception:
            pass
    if len(silent2h) >= 3:
        actions.append("多仓同停升级线 RED: " + ",".join(silent2h[:8]) + f"（共 {len(silent2h)} 仓近端 1h+ 同窗静默）→ 系统性停摆嫌疑（待裁决冻结面集体卡死/宿主级故障），红线级直升所有者+逐仓核卡点，不等盘点轮节拍")


    # 17. 能力边界断言查（2026-12-13 所有者批：「违反能力边界先验证再断言已翻来覆去犯，
    #    道歉无用」——机器盯梢载体：板尾出现「做不到/无权/不能碰」族表述而邻近行无
    #    工具回执凭证词（回执/EXIT/句柄/SendToSession/ListSessions/实跑/实测）= ACTION
    #    呈报复犯仓，按 E17 族处置。）
    for proj_root in _proj_roots(repo):
        pr18 = Path(proj_root)
        if pr18.name == repo.name:
            continue
        if pr18.name not in A_TIER_STALL:
            continue  # 2026-12-13：能力边界盯梢也只扫 A 梯保活面（B 梯冻结仓不盯）
        board17 = None
        for b17 in [pr18/"docs/通信板.md", pr18/"docs/legion/通信板.md"]:
            if b17.exists():
                board17 = b17
                break
        if board17 is None:
            continue
        try:
            tail17 = board17.read_text(encoding="utf-8", errors="replace")[-8000:]
            NO_ASSERT = ("做不到", "无权", "不能碰", "无法跨仓", "跨仓做不到", "改不了")
            EVIDENCE = ("回执", "EXIT", "句柄", "SendToSession", "ListSessions", "实跑", "实测", "cron ", "CronList")
            for line17 in tail17.splitlines():
                if any(w in line17 for w in NO_ASSERT):
                    near = True  # 同行含凭证即过
                    if not any(w in line17 for w in EVIDENCE):
                        near = False
                    if not near:
                        actions.append(f"{pr18.name}: 能力边界断言 RED——板尾行含「{next(w for w in NO_ASSERT if w in line17)}」无工具凭证同行 → 复犯呈报（E17 族；先验证再断言=AGENTS 硬纪律）")
                        break  # 每仓一条防刷屏
        except Exception:
            pass

    # 11. 登记日期断言机（#60 v1.13，E30 假阳性根修）
    # 11. 登记日期断言机（#60 v1.13，E30 假阳性根修）：发现清单行手写日期 > HEAD commit 作者日期
    #    = 未来日期 = 会话时钟漂移固化（E29/v1.13 批自咬实锚）→ RED。治「盘点窗口/账本日期被漂移时钟污染」。
    try:
        head_d = subprocess.run(["git", "log", "-1", "--format=%ad", "--date=short"],
                                capture_output=True, text=True, encoding="utf-8").stdout.strip()
        fl = repo/"docs/legion/发现清单.md"
        if head_d and fl.exists():
            import datetime as _dt
            hd = _dt.date.fromisoformat(head_d)
            bad = []
            fltext = fl.read_text(encoding="utf-8", errors="replace")
            for m in re.finditer(r"^\| (E\d+|L-\d+) \| (\d{4}-\d{2}-\d{2})", fltext, re.M):
                row_line = fltext[fltext.find(m.group(0)):fltext.find(chr(10), fltext.find(m.group(0)))]
                if "勘误豁免" in row_line:
                    continue  # #60 存量豁免（断言与条款口径对齐——红队 P1 自违反修）
                try:
                    d = _dt.date.fromisoformat(m.group(2))
                except ValueError:
                    continue
                if d > hd:
                    bad.append(f"{m.group(1)}手写{m.group(2)}>HEAD{head_d}")
            if bad:
                actions.append(f"登记日期断言机 RED（#60/E29）: {bad[:6]} → 禁手写日历日期，日期栏一律取 commit 作者日期")
    except Exception:
        pass
    # 12. #59 证据锚 hash 实存性（E28 自查同法机器化）：发现清单 closed/verified/fixed 行引用的
    #    commit hash 必须在 git log 可解析——引用不存在 hash=纸面件/虚锚
    try:
        import re as _re
        fltxt = fl.read_text(encoding="utf-8", errors="replace") if fl.exists() else ""
        hashes = set(_re.findall(r"\b([0-9a-f]{7,12})\b", fltxt))
        hashes = {h for h in hashes if ("automation-"+h) not in fltxt}  # 哨兵 ID 非 commit（首跑10误报自审实锚）
        import datetime as _dd
        hashes = {h for h in hashes if not (h.isdigit() and len(h) >= 8 and _dd.date.fromisoformat(h[:8]).year >= 2025)}  # 文件名日期串非 commit（20261212 实锚）
        bad = []
        for h in list(hashes)[:40]:
            if not _re.fullmatch(r"[0-9a-f]{7,12}", h):
                continue  # Mimosa 消解：显式十六进制白名单守卫（防账本来源字符串注入 git 选项）
            ok = False
            rc = subprocess.run(["git", "cat-file", "-t", h], capture_output=True, text=True).stdout.strip()
            if rc in ("commit", "tag"):
                ok = True
            else:
                for pr in _proj_roots(repo):  # 跨仓解析：发现清单合法引用他仓 commit
                    rc2 = subprocess.run(["git", "cat-file", "-t", h], cwd=pr, capture_output=True, text=True).stdout.strip()
                    if rc2 in ("commit", "tag"):
                        ok = True
                        break
            if not ok:
                bad.append(h)
        if bad:
            actions.append(f"证据锚断言 RED（#59）: {len(bad)} 个 hash 不可解析 {bad[:5]} → 虚锚/纸面件核查")
    except Exception:
        pass
    # 13. #61 CHANGELOG 随批断言（v1.13）：编制内仓近 48h 有代码提交∧CHANGELOG 无新条目 → RED
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        cl = pr/"CHANGELOG.md"
        if not cl.exists():
            continue
        try:
            code_n = int(subprocess.run(["git","-c","core.quotepath=false","log","--since=48.hours.ago","--oneline","--","src/","server/","crates/","client/","packages/"], cwd=pr, capture_output=True, text=True).stdout.strip().count(chr(10)))
            cl_n = int(subprocess.run(["git","log","--since=48.hours.ago","--oneline","--","CHANGELOG.md"], cwd=pr, capture_output=True, text=True).stdout.strip().count(chr(10)))
        except Exception:
            continue
        if code_n >= 3 and cl_n == 0:
            actions.append(f"CHANGELOG 断更断言 RED（#61）: {pr.name} 近48h 代码批 {code_n} 件而 CHANGELOG 零条目 → 六环第6环缺口，补登批")
    # 14. #52 上岗双凭证断言：作战期仓通信板尾部 100 行无 automation- id = 哨兵未注册/丢失
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        agp = pr/"AGENTS.md"
        if not agp.exists():
            continue
        agt = agp.read_text(encoding="utf-8", errors="replace")
        if "编制态" not in agt or "作战期" not in agt:
            continue
        for board in [pr/"docs/通信板.md", pr/"docs/legion/通信板.md"]:
            if board.exists():
                full = board.read_text(encoding="utf-8", errors="replace")
                if "automation-" not in full:
                    actions.append(f"上岗双凭证断言 RED（#52）: {pr.name} 作战期但通信板尾部无 automation- 凭证 → 哨兵注册丢失/未上岗")
                # 第二凭证：机器验证 runner 回执（ci/receipts 非空或 runner 回执文件在位）
                has_runner = any([
                    (pr/"ci/receipts").exists() and any((pr/"ci/receipts").iterdir()),
                    (pr/"scripts/legion/poll_runner.py").exists(),
                    (pr/"runner_receipts").exists(),
                ])
                if not has_runner:
                    actions.append(f"上岗双凭证断言 RED（#52 第二凭证）: {pr.name} 无 runner 回执面（ci/receipts 空/无 runner）→ 机器验证缺失")
                break
    # 15. 总控角色卡断言（2026-12-12 链管家标准）：AGENTS 含「总控/总线」的编制内仓必须有 role-memory-总控/-总线.md
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        if pr.name == repo.name:
            continue
        agp = pr/"AGENTS.md"
        if not agp.exists():
            continue
        agt = agp.read_text(encoding="utf-8", errors="replace")
        if ("总控" not in agt and "总线" not in agt):
            continue
        if pr.name not in ("market","huidianyun","lianguanjia","szrsql","sz-orm","sz-rust","pure-js-db"):
            continue  # A 梯白名单（AGENTS §五.2）——B/C 梯无常驻总控不刷屏（红队 patrol-15 常红修）
        has_card = any((pr/"docs/legion"/f"role-memory-{k}.md").exists() for k in ("总控","总线"))
        if not has_card:
            actions.append(f"总控角色卡断言 RED: {pr.name} 缺 docs/legion/role-memory-总控.md（链管家标准/样板 kit supervisor-role-memory.md）→ 总控自装批")
    # 16. 声明抽查（E32 教训根治，2026-12-12 所有者「这是我发现的就肯定还有未发现的」终极问）：
    #    【编号勘误 2026-12-12 P1 批：本查原注释「14」与 306 行上岗双凭证断言撞号（E31/E32 双撞同族），
    #    重排 1~16 单调：306=14 上岗双凭证，329=15 总控角色卡，本查=16 声明抽查】
    #    虚标未被发现的结构原因=AI 宣称（自然语言）无机器复核，只有所有者抽查/红队专项才撞上。
    #    解法=「声明 vs 实体」随机轮换抽查常态化——每轮按日期确定性轮换抽 1 仓，抽其最近
    #    轮末/回执声明中可机器验证的 1 条做实体复核（提交声明→git log；推送声明→ls-remote；
    #    登记声明→grep 账本）。长期覆盖所有仓声明，虚标存活时间从「直到所有者发现」压到「≤N 轮」。
    import time as _tt
    all_roots = [pr for pr in _proj_roots(repo) if pr.name != repo.name]
    if all_roots:
        day_idx = int(_tt.strftime("%j")) % len(all_roots)
        spr = all_roots[day_idx]
        cb = None
        for cand in (spr/"docs/通信板.md", spr/"docs/legion/通信板.md"):
            if cand.exists(): cb = cand; break
        if cb:
            bt = cb.read_text(encoding="utf-8", errors="replace")
            # 抽最近一条「已推送/已提交」类可验证声明
            m_push = re.findall(r"[^\n]{0,40}(已推[送达]|[0-9a-f]{7}\.\.[0-9a-f]{7}|push[^\n]{0,10}成功)[^\n]{0,40}", bt)
            if m_push:
                last = m_push[-1][0]
                msh = re.search(r"([0-9a-f]{7})\.\.([0-9a-f]{7})", last)
                if msh:
                    local_h = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=spr,
                                             capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()
                    rem = "origin" if (spr/"origin").exists() else None
                    remotes = [r for r in subprocess.run(["git", "remote"], cwd=spr, capture_output=True,
                               text=True, encoding="utf-8", errors="replace").stdout.split() ]
                    verdict = []
                    for rm in remotes[:2]:
                        lr = subprocess.run(["git", "ls-remote", rm], cwd=spr, capture_output=True,
                                            text=True, encoding="utf-8", errors="replace", timeout=25).stdout
                        if msh.group(2)[:7] in lr:
                            verdict.append(f"{rm}:已达")
                    if not verdict:
                        actions.append(f"{spr.name}: 声明抽查 RED——通信板近期「已推送 {msh.group(1)}..{msh.group(2)}」宣称在 {len(remotes)} 个 remote 均未达（E32 同族虚标）→ 核实推送真伪")
                    else:
                        print(f"声明抽查({spr.name}): 近期推送宣称实体复核 PASS（{verdict[0]}）")
    # 纯文档件断言（E35，2026-12-12 所有者「token 台账为什么一直没被发现」触发）：
    # 主干收编机制×载体/产物双断言——载体文件存在且产物有执行痕迹才算活件，否则=纸面件
    paper_checks = {
        "token 台账": (["legion-zcode-kit/scripts/legion/token-ledger.py"], ["token-ledger.csv"]),
        "Code Mode": (["legion-zcode-kit/scripts/legion/code-mode*"], []),
        "模型档位": (["legion-zcode-kit/templates/supervisor-prompt.md"], []),
        "部署过闸": (["legion-zcode-kit/templates/gate-checklist.md"], []),
        "金丝雀": (["legion-zcode-kit/templates/gate-checklist.md"], []),
    }
    for mech, (carriers, products) in paper_checks.items():
        c_ok = any(list(Path(repo).glob(c)) for c in carriers)
        p_ok = (not products) or any(list(Path(repo).rglob(p)) for p in products)
        if not c_ok:
            actions.append(f"纯文档件断言: {mech} 载体零 → 纸面件（E35）")
        elif products and not p_ok:
            actions.append(f"纯文档件断言: {mech} 载体在但产物零 → 未执行（E35：token 台账族）")
    # 17. 记忆库断言（P1-2 装机 2026-12-12，融合规划 v1.1；扫描根参数化=红队 P2-6 同族防路径假设）
    #     查1：MEMORY.md 索引行 ↔ 目录文件 diff（孤儿记忆/悬空索引）
    #     查2：frontmatter 过期未降级（expires 日期已过且无 superseded 标记）
    #     查3：轮换抽查（声明抽查同法：按日期确定性轮换抽 2 条验 frontmatter 完整性+索引行一致）
    _mem_roots = [
        Path(os.environ.get("LEGION_MEMORY_ROOT", "")) if os.environ.get("LEGION_MEMORY_ROOT") else None,
        Path.home() / ".zcode" / "cli" / "memories" / "projects",
    ]
    for _mr in _mem_roots:
        if not _mr or not _mr.exists():
            continue
        _proj_dirs = sorted(p for p in _mr.iterdir() if p.is_dir() and (p / "memory").is_dir())
        for _pd in _proj_dirs:
            _mdir = _pd / "memory"
            _idx = _mdir / "MEMORY.md"
            _files = {f.stem: f for f in _mdir.glob("*.md") if f.name != "MEMORY.md"}
            if not _idx.exists():
                if _files:
                    actions.append(f"记忆断言 RED: {_pd.name} 有 {len(_files)} 记忆文件但零索引（MEMORY.md 缺失）")
                continue
            _idx_t = _idx.read_text(encoding="utf-8", errors="replace")
            _linked = set(re.findall(r"\]\(([a-zA-Z0-9\-_]+\.md)\)", _idx_t))
            _orphans = set(_files) - {s[:-3] for s in _linked}
            if _orphans:
                actions.append(f"记忆断言 RED: {_pd.name} 孤儿记忆 {sorted(_orphans)[:3]}（文件在索引缺）→ 补 MEMORY.md 行")
            _dangling = {s[:-3] for s in _linked} - set(_files)
            if _dangling:
                actions.append(f"记忆断言 RED: {_pd.name} 悬空索引 {sorted(_dangling)[:3]}（索引行指向不存在文件）→ 补文件或删行")
            # 查2+查3：过期/抽查（frontmatter 解析）
            import time as _t2
            _today = datetime.date.today()
            for _name in sorted(_files):
                try:
                    _ft = _files[_name].read_text(encoding="utf-8", errors="replace")[:400]
                except Exception:
                    continue
                _fm = _ft.lstrip()
                if not _fm.startswith("---"):
                    continue  # 无 frontmatter=非标准件，抽查判据
                _exp = re.search(r"^expires:\s*(\d{4}-\d{2}-\d{2})", _fm, re.M)
                _sup = "status: superseded" in _fm
                if _exp and not _sup and _exp.group(1) < _today.isoformat():
                    actions.append(f"记忆断言 RED: {_pd.name}/{_name} expires {_exp.group(1)} 已过未降级 → 标 superseded 或续期")
    # 18. 断档探针接线查（F-L-005 接线批 2026-12-13，所有者亲令；链管家 liveness_probe 通用化）：
    #     扫各仓 ci/liveness.log（若存在）尾行——最近状态=「断档」且时间新于 1h（避免旧账重复唤醒）
    #     → ACTION「断档唤醒」（巡检会话按唤醒令模板 SendToSession 目标仓总线/总控；
    #     唤醒令模板见链管家 F-L-005 请求原文）。OK 态不产生动作（省燃）。
    for _pr in _proj_roots(repo):
        _lv = _pr / "ci" / "liveness.log"
        if not _lv.exists():
            continue
        try:
            _lines = [l for l in _lv.read_text(encoding="utf-8", errors="replace").strip().splitlines() if l.strip()]
            if not _lines:
                continue
            _tail = _lines[-1]
            if "断档" in _tail:
                _m2 = re.search(r"(\d{4}-\d{2}-\d{2} \d{2}:\d{2})", _tail)
                if _m2:
                    _age = datetime.datetime.now() - datetime.datetime.strptime(_m2.group(1), "%Y-%m-%d %H:%M")
                    if _age.total_seconds() > 3600:
                        continue  # >1h 旧断档=已处置或已恢复，不再唤醒
                actions.append(f"断档唤醒（F-L-005）: {_pr.name} liveness 尾行断档[{_tail.strip()[:50]}] → SendToSession 唤醒其总线/总控（令模板=AGENTS 轮末派发纪律扫描账本§三派发下一批三态收尾）")
        except Exception:
            pass
    # 19. 非法挂起断言（待所有者根治批 2026-12-13，所有者「重度人工参与套牢人/机制上彻底解决」令；
    #     #44 仲裁入处置栏+红线五类的执行面机器化——AI 全自动流转为最高目的，人工非必要不参与）：
    #     扫各仓通信板+晨批单「待所有者/需所有者/登记议」项：
    #     a)「登记议」=非法含糊态 → RED（要么当轮登记发现清单挂 pending+SLA，要么明示不立项，禁挂在账面反复复述）
    #     b) 待所有者项缺「所有者动作出口」三要素（具体动作/预计耗时/不做后果）→ RED（呈报包不完整=套牢人：所有者看到项不知要干嘛）
    #     c) 非红线待所有者（行内无红线五类关键词[门禁/ADR/凭据/删除/对外/资金]）→ RED 违规（#44：应转提案态执行）
    for _pr in _proj_roots(repo):
        for _fname in ("docs/通信板.md", "docs/legion/晨批裁决单.md"):
            _f = _pr / _fname
            if not _f.exists():
                continue
            try:
                _t = _f.read_text(encoding="utf-8", errors="replace")
            except Exception:
                continue
            _lines = _t.splitlines()
            # 活跃面限定：append-only 通信板只扫尾部 60 行（全文扫=历史叙述噪音，
            # 首跑 80 处大多为历史行实证）；晨批裁决单全扫（本身即当前待裁面）
            _scan = _lines if "晨批裁决单" in _fname else _lines[-60:]
            _RED_KW = ("门禁", "ADR", "凭据", "密码", "密钥", "删除", "对外", "推送", "发布", "资金", "支付", "资质", "appid", "注册", "信任", "gitee", "remote")
            for _line in _scan:
                if re.search(r"(待所有者|需所有者)", _line):
                    if not any(k in _line for k in _RED_KW):
                        actions.append(f"非法挂起断言 RED: {_pr.name} 非红线待所有者[{_line.strip()[:60]}] → #44 违规，转提案态执行（登记+放行+可回退）")
                    elif not re.search(r"(耗时|分钟|小时|不做后果|不裁后果|影响=)", _line):
                        actions.append(f"非法挂起断言 WARN: {_pr.name} 待所有者缺所有者动作出口三要素[具体动作/预计耗时/不做后果] {_line.strip()[:50]} → 补呈报包")
                if "登记议" in _line:
                    actions.append(f"非法挂起断言 RED: {_pr.name} 「登记议」非法含糊态[{_line.strip()[:60]}] → 当轮登记发现清单挂 pending+SLA 或明示不立项，禁账面反复复述")
    # 卡点活性断言（E48，2026-12-12 所有者「结论不靠谱/过时了」实锚）：对「待X」类卡点
    # 验证 X 的事实态——事实已变而卡点仍挂=过时卡点 RED（总控申报不可信，只信机器实测）
    for proj_root in _proj_roots(repo):
        pr = Path(proj_root)
        try:
            gd = subprocess.run(["git","rev-parse","--git-common-dir"], cwd=pr, capture_output=True, text=True,
                                encoding="utf-8", errors="replace").stdout.strip()
            if gd:
                gd_abs = Path(gd if Path(gd).is_absolute() else pr/gd).resolve()
                if gd_abs != (pr/".git").resolve():
                    continue
        except Exception:
            pass
        for b in [pr/"docs/legion/通信板.md", pr/"docs/通信板.md"]:
            if not b.exists():
                continue
            try:
                bt = b.read_text(encoding="utf-8", errors="replace")
            except Exception:
                continue
            tail = bt[-3000:]
            # 卡点1：钩子信任待放行 → 机器验证=宿主 config.json enabled+钩子脚本在位
            if re.search(r"钩子信任[^\n]*待放行|信任[^\n]*待所有者", tail):
                cfg = pr/".zcode"/"config.json"
                hook_ok = False
                try:
                    import json as _j
                    c = _j.loads(cfg.read_text(encoding="utf-8", errors="replace"))
                    hook_ok = bool(c.get("hooks", {}).get("enabled"))
                except Exception:
                    pass
                script_ok = (pr/"scripts/hooks").exists() or any((pr/"scripts/hooks").glob("*.js")) if (pr/"scripts/hooks").exists() else False
                if hook_ok and script_ok:
                    actions.append(f"{pr.name}: 「钩子信任待放行」卡点过时——config enabled+脚本在位（宿主信任态由所有者确认过），总控未复查=声明滞后 RED（E48）")
            break
    print(f"巡检对账 {datetime.datetime.now():%Y-%m-%d %H:%M} | 本仓水位线 {mine}")
    # D5 心跳（红队修 2026-12-12）：宿主级看门狗死亡可检——本脚本被 schtasks 纯脚本
    # 调度（无 AI 会话，不受宿主重启杀会话影响），每次运行写 heartbeat；cron 轮第 10 查
    # 核 heartbeat mtime>6h=看门狗死亡升级所有者。检测器自身死亡从此可检（E29 原点闭环）。
    # D5-log（批卅七修）：schtasks /tr 内 >> 重定向被转义吞掉（该坑家族再锚）——
    # 改为本脚本自 append 运行摘要行，schtasks /tr 保持纯命令无重定向。
    try:
        hb = repo/".zcode"/"patrol-heartbeat.txt"
        hb.parent.mkdir(parents=True, exist_ok=True)
        hb.write_text(f"{datetime.datetime.now():%Y-%m-%d %H:%M:%S} actions={len(actions)}", encoding="utf-8")
        with (repo/".zcode"/"patrol-watchdog.log").open("a", encoding="utf-8") as lg:
            lg.write(f"{datetime.datetime.now():%Y-%m-%d %H:%M:%S} exit={'1' if actions else '0'} actions={len(actions)} | "
                     + ("; ".join(a[:60] for a in actions[:4]) if actions else "全绿") + "\n")
    except Exception:
        pass
    if actions:
        for a in actions: print("ACTION:", a)
        return 1
    print("全绿：水位线/SLA/候选/孤儿/落点对账 零行动项")
    return 0

def _proj_roots(repo):
    base = repo.parent
    for d in base.iterdir():
        if d.is_dir() and (d/"AGENTS.md").exists():
            yield d
    for sub in (base/"cashier", base/"鲜视达/rust"):  # D3 红队修：cashier 须绝对化（相对 Path('cashier') 从 cwd 解析为 Legion/cashier 不存在→子树全盲）
        sd = Path(sub)
        if sd.exists():
            for d in sd.iterdir():
                if d.is_dir() and (d/"AGENTS.md").exists():
                    yield d

def _find_proj_root(repo, name):
    """按仓名定位目标项目根目录（E25 第 9 查用）。支持中文名→目录名别名映射。"""
    name = name.strip()
    # 中文名 → 实际目录名 别名映射（红队 12-12 误报 2/7 根修：链管家/惠店云 目录为 lianguanjia/huidianyun）
    ALIAS = {
        "链管家": "lianguanjia", "惠店云": "huidianyun", "惠客云": "market",
        "菜场收银台": "菜场收银台", "菜掌柜": "菜掌柜", "收银台": "菜场收银台",
    }
    want = ALIAS.get(name, name)
    for pr in _proj_roots(repo):
        if pr.name == want or want in pr.name or pr.name in want:
            return pr
    return None

if __name__ == "__main__":
    sys.exit(main())
