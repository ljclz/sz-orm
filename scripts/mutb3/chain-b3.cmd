@echo off
rem B3 typed_ast.rs shard chain. Shards are 0-based: k/8 for k=0..7. Shard 1 already done (snap exists).
rem ASCII-only (GBK parse trap). Run dir = repo .mutb3.
for %%I in ("%~dp0..\..") do set REPODIR=%%~fI
set RUNDIR=%REPODIR%\.mutb3
if not exist %RUNDIR% mkdir %RUNDIR%
set PATH=D:\cargo-home\bin;%PATH%
for %%N in (0 2 3 4 5 6 7) do (
  if not exist %RUNDIR%\snap-%%N-outcomes.json (
    echo [chain] %DATE% %TIME% starting shard %%N/8 >> %RUNDIR%\chain.log
    call %~dp0run-b3-shard.cmd %%N
    echo [chain] %DATE% %TIME% shard %%N done, EXIT in shard-%%N.log >> %RUNDIR%\chain.log
  ) else (
    echo [chain] %DATE% %TIME% shard %%N snapshot exists, skip >> %RUNDIR%\chain.log
  )
)
echo [chain] %DATE% %TIME% ALL SHARDS DONE >> %RUNDIR%\chain.log