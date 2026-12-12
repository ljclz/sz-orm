@echo off
rem SZ-ORM L2 runner launcher (Windows scheduled task szorm-legion-l2-runner, every 5 min)
rem Absolute python path: scheduled-task PATH has no user PATH (lgj v0.1.15 lesson)
rem PATH inject: minimal task PATH degraded gate.sh detectors (lgj v0.1.66 lesson)
rem ASCII-only: cmd parses .bat in ANSI codepage; CJK comment in UTF-8 caused mojibake line-split
set "PATH=D:\BtSoft\python311;D:\BtSoft\python311\Scripts;D:\Git\cmd;D:\Git\usr\bin;C:\Users\Administrator\.cargo\bin;%PATH%"
set "CARGO_TARGET_DIR=D:\cargo-target-l2"
cd /d "D:\www\test\ÏÊÊÓ´ï\rust\sz-orm"
echo [%date% %time%] round start >> ci\runner.log
"D:\BtSoft\python311\python.exe" scripts\ci\poll_runner.py --once >> ci\runner.log 2>&1
echo [%date% %time%] round end rc=%errorlevel% >> ci\runner.log
