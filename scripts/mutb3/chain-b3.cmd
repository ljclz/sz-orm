@echo off
rem B3 typed_ast.rs 8-shard sequential chain (recreated 2026-12-01)
set PATH=D:\cargo-home\bin;%PATH%
for %%N in (1 2 3 4 5 6 7 8) do (
  if not exist D:\mutb3\snap-%%N-outcomes.json (
    echo [chain] %DATE% %TIME% starting shard %%N >> D:\mutb3\chain.log
    call D:\mutb3\run-b3-shard.cmd %%N
    echo [chain] %DATE% %TIME% shard %%N done, EXIT logged in shard-%%N.log >> D:\mutb3\chain.log
  ) else (
    echo [chain] %DATE% %TIME% shard %%N already has snapshot, skip >> D:\mutb3\chain.log
  )
)
echo [chain] %DATE% %TIME% ALL SHARDS DONE >> D:\mutb3\chain.log
