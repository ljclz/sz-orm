@echo off
rem B3 typed_ast.rs mutation shard runner. ASCII-only file (cmd.exe parses as GBK; any non-ASCII bytes shred the script).
rem Usage: run-b3-shard.cmd <shard-N>. Run dir = %~dp0..\..\.mutb3 (inside main repo).
set PATH=D:\cargo-home\bin;%PATH%
set RUSTUP_HOME=D:\rustup-home
set CARGO_HOME=D:\cargo-home
for %%I in ("%~dp0..\..") do set REPODIR=%%~fI
set RUNDIR=%REPODIR%\.mutb3
set CARGO_TARGET_DIR=%RUNDIR%\target
cd /d D:\tmp\szorm-mut-b3
rem Force mtime bump via PowerShell (touch.exe not on cmd PATH; copy /b keeps mtime on identical content).
powershell -NoProfile -Command "(Get-Item 'D:\tmp\szorm-mut-b3\packages\sz-orm-core\src\typed_ast.rs').LastWriteTime = Get-Date" >nul 2>&1
if "%1"=="" exit /b 2
set N=%1
cargo mutants --file packages/sz-orm-core/src/typed_ast.rs --features typed-dsl --jobs 2 --no-shuffle -v --shard %N%/8 -o %RUNDIR%\out-%N% >> %RUNDIR%\shard-%N%.log 2>&1
echo EXIT=%ERRORLEVEL% >> %RUNDIR%\shard-%N%.log
copy /y %RUNDIR%\out-%N%\mutants.out\caught.txt %RUNDIR%\snap-%N%-caught.txt >nul 2>&1
copy /y %RUNDIR%\out-%N%\mutants.out\missed.txt %RUNDIR%\snap-%N%-missed.txt >nul 2>&1
copy /y %RUNDIR%\out-%N%\mutants.out\unviable.txt %RUNDIR%\snap-%N%-unviable.txt >nul 2>&1
copy /y %RUNDIR%\out-%N%\mutants.out\timeout.txt %RUNDIR%\snap-%N%-timeout.txt >nul 2>&1
copy /y %RUNDIR%\out-%N%\mutants.out\outcomes.json %RUNDIR%\snap-%N%-outcomes.json >nul 2>&1
