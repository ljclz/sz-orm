# run8 阻塞扫描口径（2026-15 06:3x~06:5x）

干净 CARGO_HOME=/tmp/cargo-home-r8（仅 [registries.crates-io] protocol=sparse + credentials.toml）。
命令形态：cargo publish -p <crate> --allow-dirty --registry crates-io [--no-verify]（退出码均 101）。

直接依赖 core 11.0.0（14 包，全部报 `sz-orm-core = "^11.0.0"` 解析失败）：
sz-orm-actix, sz-orm-ai, sz-orm-ai-migration, sz-orm-axum, sz-orm-parallel, sz-orm-stream,
sz-orm-nl-query, sz-orm-wasm, sz-orm-agent, sz-orm-fusion, sz-orm-dtx, sz-orm-governance,
sz-orm-batch, sz-orm-cli（cli 另依赖 advisor/batch/observability/sqlx）

级联（20 包，首 blocker 实测）：
- sz-orm-designer  -> sz-orm-core（optional 声明，publish 核验仍解析）
- sz-orm-mssql     -> sz-orm-core
- sz-orm-observability -> sz-orm-core
- sz-orm-oracle    -> sz-orm-core
- sz-orm-query-builder -> sz-orm-core
- sz-orm-sqlx      -> sz-orm-core
- sz-orm-swagger   -> sz-orm-core
- sz-orm-diagnosis -> sz-orm-ai（ai->core）
- sz-orm-vector    -> sz-orm-ai
- sz-orm-model-ops -> sz-orm-ai
- sz-orm-advisor   -> sz-orm-ai
- sz-orm-multimodal-> sz-orm-ai
- sz-orm-lc        -> sz-orm-designer
- sz-orm-mig       -> sz-orm-dtx（dtx->fusion->core）
- sz-orm-mcp       -> sz-orm-nl-query
- sz-orm-bench     -> sz-orm-observability（observability->core）
- sz-orm-cabi      -> sz-orm-core
- sz-orm-cpp/go/java -> sz-orm-cabi

结论：零包可发；core 11.0.0 上架是批 7~12 的唯一前置（cargo 发布依赖核验硬要求）。
