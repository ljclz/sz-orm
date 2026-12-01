@echo off
rem B3 typed_ast.rs mutation shard runner (recreated 2026-12-01, second rebuild after external wipes)
rem Usage: run-b3-shard.cmd <shard-N>
set PATH=D:\cargo-home\bin;%PATH%
set RUSTUP_HOME=D:\rustup-home
set CARGO_HOME=D:\cargo-home
set CARGO_TARGET_DIR=D:\mutb3\target
cd /d D:\tmp\szorm-mut-b3
if "%1"=="" exit /b 2
set N=%1
cargo mutants --file packages/sz-orm-core/src/typed_ast.rs --features typed-dsl --jobs 2 --no-shuffle -v --shard %N%/8 -o D:\mutb3\out-%N% >> D:\mutb3\shard-%N%.log 2>&1
echo EXIT=%ERRORLEVEL% >> D:\mutb3\shard-%N%.log
copy /y D:\mutb3\out-%N%\mutants.out\caught.txt D:\mutb3\snap-%N%-caught.txt >nul 2>&1
copy /y D:\mutb3\out-%N%\mutants.out\missed.txt D:\mutb3\snap-%N%-missed.txt >nul 2>&1
copy /y D:\mutb3\out-%N%\mutants.out\unviable.txt D:\mutb3\snap-%N%-unviable.txt >nul 2>&1
copy /y D:\mutb3\out-%N%\mutants.out\timeout.txt D:\mutb3\snap-%N%-timeout.txt >nul 2>&1
copy /y D:\mutb3\out-%N%\mutants.out\outcomes.json D:\mutb3\snap-%N%-outcomes.json >nul 2>&1
