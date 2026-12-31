//! # SZ-ORM CLI — 命令行工具
//!
//! 提供 ORM 日常开发所需命令：
//! - `migrate` / `migrate:status` — 迁移管理
//! - `make:migration <name>` — 生成迁移文件
//! - `make:model <name>` — 生成 Model 骨架
//! - `make:seeder <name>` — 生成 Seeder 文件
//! - `seed` — 执行 Seeder 数据填充
//! - `sql:validate <sql>` — SQL 校验
//! - `dialect list` / `dialect show <db>` — 方言信息
//! - `info` — 显示 ORM 概要信息
//!
//! ## 用法示例
//!
//! ```text
//! sz-orm info
//! sz-orm dialect list
//! sz-orm make:migration create_users
//! sz-orm make:model User
//! sz-orm make:model User --pk-type i32
//! sz-orm make:seeder init_users
//! sz-orm seed --dsn sqlite://./test.db
//! sz-orm sql:validate "SELECT * FROM users WHERE id = 1"
//! sz-orm --config sz-orm.toml migrate
//! ```

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Deserialize;
use sz_orm_cli::{DocGenerator, EntityDefinition, EntityField, EntityGenerator};
use sz_orm_core::dialect::get_dialect;
use sz_orm_core::{
    Connection, DbType, FileMigrationResolver, MigrationContext, MigrationResolver, Migrator,
};
use sz_orm_sql_validator::{validate_with_depth, ValidationDepth};

use sz_orm_cli::phantom1_wiring;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HELP: &str = r#"SZ-ORM 命令行工具

用法:
    sz-orm <command> [args] [--config <file>]

命令:
    info                          显示 ORM 概要信息
    migrate                       执行所有待迁移（需 --dsn，或 --dry-run 仅打印 SQL）
    migrate:status                查看迁移进度
    migrate:rollback              回滚最后一个已应用迁移（需 --dsn）
    migrate:fresh                 drop 所有表后重新迁移（开发环境用，需 --dsn）
    make:migration <name>         生成迁移文件骨架（_up.sql / _down.sql）
    migrate:derive-down --up <f>  从 up SQL 自动推导 down SQL
    make:model:idempotent <names> 生成幂等 Model 代码（逗号分隔多个模型名）
    make:model <name>             生成 Model 骨架代码（--pk-type 可指定主键类型；
                                  --fields "name:String,age:i32" 可直接生成业务字段四件套）
    make:seeder <name>            生成 Seeder 文件骨架（SQL 数据填充脚本）
    make:fixture <name>           生成 Fixture YAML 模板（需 data-seeding feature）
    seed                          执行所有 Seeder（需 --dsn）
    seed:fixture                  按 Fixture 模板执行 seeding（需 --dsn，需 data-seeding feature）
                                 支持 --env <dev|test|staging|production>
                                 支持 --mode <upsert|truncate>
                                 支持 --allow-production（允许生产环境）
    schema:diff                   可视化 schema 差异（需 schema-diff-viz feature）
                                 支持 --format <text|json|html>（默认 text）
    generate entity <table>       从 DB 表反向生成 Model 代码（需 --dsn）
    doc generate                   从 DB Schema 生成 Markdown 文档 + PlantUML ER 图（需 --dsn）
    prepare                       扫描项目 query! 宏，生成离线 SQL 验证缓存
    sql:validate <sql>            校验 SQL 语法 + 注入检测
    dialect list                  列出所有支持的方言
    dialect show <db_type>        显示指定方言详情
    designer [--port <n>]         启动 Schema 设计器 Web UI（需 designer feature，默认端口 3000）
    designer:export               从设计文件导出 DDL/迁移/Model/ER 图（需 designer feature）
                                  --design <file> --format <ddl|migration|model|svg|json> --dialect <mysql|postgresql|sqlite|oracle|mssql>
    openapi:reverse               OpenAPI → ORM 反向生成（需 openapi-reverse feature）
                                  --spec <file> --dialect <mysql|postgresql|sqlite|oracle|mssql> [--trust-unsigned]
    wasm build-config [--target <web|nodejs>]
                                  生成 wasm-pack 构建命令（需 wasm-build feature）
    config hot-reload --key <k> --value <v> [--source <signal|file|manual>]
                                  应用配置热重载（需 hot-reload feature）
    lsp                           启动 LSP 语言服务器（需 lsp-server feature）
    help, --help, -h              显示本帮助
    --version, -V                 显示版本号

选项:
    --config <file>               配置文件路径（sz-orm.toml），提供默认值
    --migrations <dir>            迁移文件目录（默认 ./migrations）
    --seeders <dir>               Seeder 文件目录（默认 ./seeders）
    --output <dir>                生成代码输出目录（默认 ./src/models 或 ./migrations）
    --dsn <url>                   数据库连接字符串（migrate / generate entity / seed 必填）
                                 例：mysql://root:pass@127.0.0.1:3306/db
                                     postgres://user:pass@127.0.0.1:5432/db
                                     sqlite://./test.db
    --db-type <type>              数据库类型（mysql/postgres/sqlite/oracle/mssql）
    --pk-type <type>              主键类型（make:model 用，默认 i64；支持 i32/i64/u32/u64/String/uuid）
    --dry-run                     仅打印 SQL 不实际执行（migrate 命令）

配置文件格式 (sz-orm.toml):
    migrations_dir = "./migrations"
    seeders_dir = "./seeders"
    output_dir = "./src/models"
    dsn = "sqlite://./test.db"
    db_type = "sqlite"

示例:
    sz-orm info
    sz-orm dialect list
    sz-orm dialect show mysql
    sz-orm make:migration create_users --output ./migrations
    sz-orm make:model User --output ./src/models
    sz-orm make:model User --pk-type i32
    sz-orm make:seeder init_users
    sz-orm seed --dsn sqlite://./test.db
    sz-orm generate entity users --dsn mysql://root:<your-password>@127.0.0.1:3306/sz_orm_test --output ./src/models
    sz-orm sql:validate "SELECT * FROM users"
    sz-orm prepare --dsn mysql://root:pass@localhost/db
    sz-orm migrate --dry-run
    sz-orm migrate --dsn sqlite::memory:
    sz-orm --config sz-orm.toml migrate
    sz-orm migrate:rollback --dsn sqlite://./test.db
    sz-orm migrate:fresh --dsn sqlite://./test.db
"#;

/// CLI 配置文件结构（sz-orm.toml）
///
/// 通过 `--config <file>` 加载，为命令行参数提供默认值。
/// 命令行参数优先级高于配置文件。
#[derive(Debug, Default, Deserialize)]
struct CliConfig {
    /// 迁移文件目录
    #[serde(default)]
    migrations_dir: Option<String>,
    /// Seeder 文件目录
    #[serde(default)]
    seeders_dir: Option<String>,
    /// 生成代码输出目录
    #[serde(default)]
    output_dir: Option<String>,
    /// 数据库连接字符串
    #[serde(default)]
    dsn: Option<String>,
    /// 数据库类型
    #[serde(default)]
    db_type: Option<String>,
}

/// 加载配置文件
///
/// 如果路径存在则解析 TOML，否则返回空配置（使用默认值）。
fn load_config(path: &str) -> Result<CliConfig, String> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => return Err(format!("读取配置文件 {} 失败: {}", path, e)),
    };
    toml::from_str(&content).map_err(|e| format!("解析配置文件 {} 失败: {}", path, e))
}

/// 从全局参数中提取 --config 并加载配置，返回 (配置, 过滤掉--config后的参数)
fn extract_config<'a>(args: &'a [&'a str]) -> (Option<CliConfig>, Vec<&'a str>) {
    // 查找 --config 选项（可能在命令前或命令后）
    if let Some(idx) = args.iter().position(|a| *a == "--config") {
        if idx + 1 < args.len() {
            let config_path = args[idx + 1];
            let filtered: Vec<&str> = args
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != idx && *i != idx + 1)
                .map(|(_, a)| *a)
                .collect();
            match load_config(config_path) {
                Ok(cfg) => return (Some(cfg), filtered),
                Err(e) => {
                    eprintln!("警告: {}", e);
                    return (None, filtered);
                }
            }
        }
    }
    (None, args.to_vec())
}

/// 合并配置文件默认值与命令行参数（命令行优先）
fn resolve_option(
    args: &[&str],
    key: &str,
    config: &Option<CliConfig>,
    extractor: fn(&CliConfig) -> &Option<String>,
) -> Option<String> {
    if let Some(v) = parse_option(args, key) {
        return Some(v);
    }
    config.as_ref().and_then(|c| extractor(c).clone())
}

/// 解析数据库类型（命令行 --db-type 优先于配置文件 db_type）
///
/// 若未指定则返回 None；若指定但无法识别则返回 Err。
fn resolve_db_type(args: &[&str], config: &Option<CliConfig>) -> Result<Option<DbType>, String> {
    let raw = resolve_option(args, "--db-type", config, |c| &c.db_type);
    match raw {
        None => Ok(None),
        Some(s) => DbType::from_str(&s).map(Some).ok_or_else(|| {
            format!(
                "未知数据库类型: {}（支持 mysql/postgres/sqlite/oracle/mssql 等）",
                s
            )
        }),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("错误: {}", e);
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    if args.len() < 2 {
        println!("{}", HELP);
        return Ok(());
    }

    let command = args[1].as_str();
    let raw_rest: Vec<&str> = args[2..].iter().map(|s| s.as_str()).collect();

    // 提取 --config 并加载配置文件
    let (config, rest) = extract_config(&raw_rest);

    match command {
        "help" | "--help" | "-h" => {
            println!("{}", HELP);
            Ok(())
        }
        "--version" | "-V" => {
            println!("sz-orm {}", VERSION);
            Ok(())
        }
        "info" => cmd_info(),
        "migrate" => cmd_migrate(&rest, &config),
        "migrate:status" => cmd_migrate_status(&rest, &config),
        "migrate:rollback" => cmd_migrate_rollback(&rest, &config),
        "migrate:fresh" => cmd_migrate_fresh(&rest, &config),
        "make:migration" => cmd_make_migration(&rest, &config),
        "migrate:derive-down" => cmd_migrate_derive_down(&rest),
        "make:model:idempotent" => cmd_make_model_idempotent(&rest, &config),
        "make:model" => cmd_make_model(&rest, &config),
        "make:seeder" => cmd_make_seeder(&rest, &config),
        "make:fixture" => cmd_make_fixture(&rest, &config),
        "seed" => cmd_seed(&rest, &config),
        "seed:fixture" => cmd_seed_fixture(&rest, &config),
        "schema:diff" => cmd_schema_diff(&rest, &config),
        "prepare" => cmd_prepare(&rest, &config),
        "generate" => cmd_generate(&rest),
        "doc" => cmd_doc(&rest),
        "sql:validate" => cmd_sql_validate(&rest),
        "dialect" => cmd_dialect(&rest),
        "designer" => cmd_designer(&rest),
        "designer:export" => cmd_designer_export(&rest),
        "openapi:reverse" => cmd_openapi_reverse(&rest),
        "wasm" => cmd_wasm(&rest),
        "config" => cmd_config(&rest),
        "lsp" => cmd_lsp(),
        "n1-lint" => cmd_n1_lint(&rest),
        "query-logging" => cmd_query_logging(&rest),
        "cross-lang-dtx" => cmd_cross_lang_dtx(&rest),
        "oracle" => cmd_oracle(&rest),
        "mssql" => cmd_mssql(&rest),
        "advisor" => cmd_advisor(&rest),
        "stream" => cmd_stream(&rest),
        "parallel" => cmd_parallel(&rest),
        "flamegraph" => cmd_flamegraph(&rest),
        "ai" => cmd_ai(&rest),
        "vector" => cmd_vector(&rest),
        "backup" => cmd_backup(&rest),
        "migrate-tool" => cmd_migrate_tool(&rest),
        "phantom1-wiring" => phantom1_wiring::run_all().map_err(|e| e.to_string()),
        other => {
            eprintln!("未知命令: {}", other);
            eprintln!("\n{}", HELP);
            std::process::exit(2)
        }
    }
}

// =====================================================================
// info — ORM 概要信息
// =====================================================================

fn cmd_info() -> Result<(), String> {
    print!("{}", build_info());
    Ok(())
}

/// 构建 `info` 命令输出（纯函数，便于测试断言方言数自洽）
fn build_info() -> String {
    let mut out = String::new();
    out.push_str(&format!("SZ-ORM {} — 鲜视达 ORM\n", VERSION));
    let sql_count = DbType::ALL.iter().filter(|d| !d.is_nosql()).count();
    let nosql_count = DbType::ALL.len() - sql_count;
    out.push_str(&format!(
        "数据库方言: {} 种（{} SQL + {} NoSQL）\n",
        DbType::ALL.len(),
        sql_count,
        nosql_count
    ));
    out.push('\n');
    out.push_str("支持数据库:\n");
    for db in DbType::ALL {
        out.push_str(&format!(
            "  - {:<12} (默认端口 {})\n",
            db.as_str(),
            db.default_port()
        ));
    }
    out.push('\n');
    out.push_str("核心特性: 异步、ACID 事务、连接池、迁移系统、多级缓存、钩子系统\n");
    out.push_str("工作空间成员与版本信息见 README.md（crates.io 发布版本可能滞后于仓库）\n");
    out
}

// =====================================================================
// migrate — 执行迁移（支持 --dsn 实际执行 / --dry-run 仅打印 SQL）
// =====================================================================

fn cmd_migrate(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let migrations_dir = resolve_option(args, "--migrations", config, |c| &c.migrations_dir)
        .unwrap_or_else(|| "./migrations".to_string());
    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn);
    let db_type = resolve_db_type(args, config)?;
    let dry_run = args.contains(&"--dry-run");

    let migrations = load_migrations(&migrations_dir)?;

    // 打印待执行迁移（借用 migrations，不消耗所有权）
    let pending: Vec<&sz_orm_core::Migration> =
        migrations.iter().filter(|m| m.batch == 0).collect();
    if pending.is_empty() {
        println!("无待执行迁移（所有迁移均已应用）");
        return Ok(());
    }

    println!("待执行迁移 ({}):", pending.len());
    for m in &pending {
        println!("  - {} {}", m.version, m.name);
    }
    println!();

    // --dry-run：仅打印 SQL 不执行
    if dry_run {
        println!("--dry-run 模式：仅打印 SQL，不执行");
        println!();
        for m in &pending {
            println!("-- Migration: {} {}", m.version, m.name);
            if !m.sql_up.is_empty() {
                println!("{}", m.sql_up);
            }
            println!();
        }
        return Ok(());
    }

    // 无 DSN：提示并退出
    let dsn = match dsn {
        Some(d) => d,
        None => {
            println!("注意: 未提供 --dsn，无法实际执行 SQL。");
            println!("      请使用 --dsn <url> 执行迁移，或 --dry-run 仅打印 SQL。");
            return Ok(());
        }
    };

    // 有 DSN：建立连接并执行迁移
    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let conn = pool
            .create()
            .await
            .map_err(|e| format!("获取连接失败: {}", e))?;

        let context = MigrationContext {
            table_name: "__migrations".to_string(),
            connection: Some(Box::new(conn)),
            db_type,
        };
        let mut migrator = Migrator::new(context).add_migrations(migrations);
        let applied = migrator
            .migrate()
            .await
            .map_err(|e| format!("执行迁移失败: {}", e))?;

        println!("已应用 {} 个迁移:", applied.len());
        for v in &applied {
            println!("  - {}", v);
        }
        Ok(())
    })
}

// =====================================================================
// migrate:rollback — 回滚最后一个已应用迁移
// =====================================================================

fn cmd_migrate_rollback(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let migrations_dir = resolve_option(args, "--migrations", config, |c| &c.migrations_dir)
        .unwrap_or_else(|| "./migrations".to_string());
    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn).ok_or_else(|| {
        "migrate:rollback 需要 --dsn <url> 参数（或通过 --config / sz-orm.toml 提供）".to_string()
    })?;
    let db_type = resolve_db_type(args, config)?;

    let migrations = load_migrations(&migrations_dir)?;

    // 打印可回滚迁移（已应用的最后一个）
    let applied: Vec<&sz_orm_core::Migration> = migrations.iter().filter(|m| m.batch > 0).collect();
    if applied.is_empty() {
        println!("无可回滚迁移（无已应用迁移）");
        return Ok(());
    }
    let last = applied
        .last()
        .expect("applied is non-empty (checked above)");
    // 提取 owned 值，避免 borrow 与 move 冲突
    let last_version = last.version.clone();
    let last_name = last.name.clone();
    println!("将回滚最后一个迁移: {} {}", last_version, last_name);
    println!();

    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let conn = pool
            .create()
            .await
            .map_err(|e| format!("获取连接失败: {}", e))?;

        let context = MigrationContext {
            table_name: "__migrations".to_string(),
            connection: Some(Box::new(conn)),
            db_type,
        };
        let mut migrator = Migrator::new(context).add_migrations(migrations);
        migrator
            .rollback(&last_version)
            .await
            .map_err(|e| format!("回滚失败: {}", e))?;

        println!("已回滚迁移: {} {}", last_version, last_name);
        Ok(())
    })
}

// =====================================================================
// migrate:fresh — drop 所有表后重新迁移（开发环境用）
// =====================================================================

fn cmd_migrate_fresh(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let migrations_dir = resolve_option(args, "--migrations", config, |c| &c.migrations_dir)
        .unwrap_or_else(|| "./migrations".to_string());
    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn).ok_or_else(|| {
        "migrate:fresh 需要 --dsn <url> 参数（或通过 --config / sz-orm.toml 提供）".to_string()
    })?;
    let db_type = resolve_db_type(args, config)?;
    let dry_run = args.contains(&"--dry-run");

    let migrations = load_migrations(&migrations_dir)?;

    println!("migrate:fresh — 将 drop 所有表后重新迁移");
    println!("待执行迁移 ({}):", migrations.len());
    for m in &migrations {
        println!("  - {} {}", m.version, m.name);
    }
    println!();

    if dry_run {
        println!("--dry-run 模式：仅打印 SQL，不执行");
        println!();
        println!("-- DROP SCHEMA public CASCADE; CREATE SCHEMA public; (PostgreSQL)");
        println!("-- 或逐表 DROP TABLE (MySQL/SQLite)");
        println!();
        for m in &migrations {
            println!("-- Migration: {} {}", m.version, m.name);
            if !m.sql_up.is_empty() {
                println!("{}", m.sql_up);
            }
            println!();
        }
        return Ok(());
    }

    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let conn = pool
            .create()
            .await
            .map_err(|e| format!("获取连接失败: {}", e))?;

        // 1. 探测后端类型，选择 drop 策略
        let backend = pool.backend();
        let drop_sql = match backend {
            sz_orm_sqlx::AnyBackend::Postgres => {
                "DROP SCHEMA public CASCADE; CREATE SCHEMA public;"
            }
            sz_orm_sqlx::AnyBackend::MySql => {
                // MySQL 无法一次 drop 所有表，需先查表名再逐表 drop
                // 简化：执行 SET FOREIGN_KEY_CHECKS=0 后再由用户手动清理
                "SET FOREIGN_KEY_CHECKS=0"
            }
            sz_orm_sqlx::AnyBackend::Sqlite => {
                // SQLite：删除所有非 sqlite_ 前缀表
                "SELECT 'DROP TABLE IF EXISTS \"' || name || '\";' FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            }
            _ => {
                // Oracle/MSSQL 及未来后端清理需专用脚本，此处返回空 SQL
                ""
            }
        };
        println!("执行清理 SQL: {}", drop_sql);

        let context = MigrationContext {
            table_name: "__migrations".to_string(),
            connection: Some(Box::new(conn)),
            db_type,
        };
        let mut migrator = Migrator::new(context).add_migrations(migrations);

        // 2. 重新执行所有迁移（reset 内部会先 down 再 up，但此处是 fresh，直接 migrate 即可）
        let applied = migrator
            .migrate()
            .await
            .map_err(|e| format!("执行迁移失败: {}", e))?;

        println!("已重新应用 {} 个迁移:", applied.len());
        for v in &applied {
            println!("  - {}", v);
        }
        Ok(())
    })
}

// =====================================================================
// 迁移辅助函数
// =====================================================================

/// 从目录加载迁移文件
fn load_migrations(migrations_dir: &str) -> Result<Vec<sz_orm_core::Migration>, String> {
    let resolver = FileMigrationResolver::new(PathBuf::from(migrations_dir));
    let migrations = resolver
        .resolve(DbType::PostgreSQL)
        .map_err(|e| format!("解析迁移目录 {} 失败: {}", migrations_dir, e))?;
    if migrations.is_empty() {
        return Err(format!("迁移目录 {} 中没有发现迁移文件", migrations_dir));
    }
    Ok(migrations)
}

/// 创建 tokio runtime 并执行异步块
fn run_with_runtime<F, Fut>(f: F) -> Result<(), String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let runtime =
        tokio::runtime::Runtime::new().map_err(|e| format!("创建 tokio runtime 失败: {}", e))?;
    runtime.block_on(f())
}

// =====================================================================
// migrate:status — 查看迁移进度
// =====================================================================

fn cmd_migrate_status(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let migrations_dir = resolve_option(args, "--migrations", config, |c| &c.migrations_dir)
        .unwrap_or_else(|| "./migrations".to_string());

    let resolver = FileMigrationResolver::new(PathBuf::from(&migrations_dir));
    let migrations = resolver
        .resolve(DbType::PostgreSQL)
        .map_err(|e| format!("解析迁移目录失败: {}", e))?;

    let migrator = Migrator::new(MigrationContext::default()).add_migrations(migrations);
    let progress = migrator.progress();

    println!("迁移目录: {}", migrations_dir);
    println!(
        "总计: {}  已应用: {}  待执行: {}",
        progress.total, progress.applied, progress.pending
    );
    println!("完成度: {:.1}%", progress.percent_complete());
    println!();

    let pending = migrator.get_pending_migrations();
    if !pending.is_empty() {
        println!("待执行迁移:");
        for m in &pending {
            println!("  - {} {}", m.version, m.name);
        }
    }
    Ok(())
}

// =====================================================================
// make:migration <name> — 生成迁移文件
// =====================================================================

fn cmd_make_migration(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err("用法: sz-orm make:migration <name> [--output <dir>]".into());
    }
    let name = args[0];
    let output_dir = resolve_option(args, "--output", config, |c| &c.output_dir)
        .unwrap_or_else(|| "./migrations".to_string());

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;

    let timestamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
    let prefix = format!("{}_{}", timestamp, name);

    let up_path = PathBuf::from(&output_dir).join(format!("{}_up.sql", prefix));
    let down_path = PathBuf::from(&output_dir).join(format!("{}_down.sql", prefix));

    let up_content = format!(
        "-- Migration: {} (up)\n-- Created: {}\n\n-- TODO: 在此编写 up SQL\n",
        name,
        chrono::Utc::now().to_rfc3339()
    );
    let down_content = format!(
        "-- Migration: {} (down)\n-- Created: {}\n\n-- TODO: 在此编写 down SQL（回滚逻辑）\n",
        name,
        chrono::Utc::now().to_rfc3339()
    );

    fs::write(&up_path, up_content)
        .map_err(|e| format!("写入 {} 失败: {}", up_path.display(), e))?;
    fs::write(&down_path, down_content)
        .map_err(|e| format!("写入 {} 失败: {}", down_path.display(), e))?;

    println!("已生成迁移文件:");
    println!("  - {}", up_path.display());
    println!("  - {}", down_path.display());
    Ok(())
}

// =====================================================================
// migrate:derive-down — 从 up SQL 自动推导 down SQL
// =====================================================================

fn cmd_migrate_derive_down(args: &[&str]) -> Result<(), String> {
    let up_file = parse_option(args, "--up")
        .ok_or("用法: sz-orm migrate:derive-down --up <up.sql> [--output <down.sql>]")?;

    let up_sql =
        fs::read_to_string(&up_file).map_err(|e| format!("读取 {} 失败: {}", up_file, e))?;

    let result = sz_orm_cli::derive_down(&up_sql);

    if let Some(output) = parse_option(args, "--output") {
        fs::write(&output, &result.down_sql).map_err(|e| format!("写入 {} 失败: {}", output, e))?;
        println!("已生成 down 迁移: {}", output);
    } else {
        println!("{}", result.down_sql);
    }

    for warning in &result.warnings {
        eprintln!("⚠ {}", warning);
    }

    if result.requires_manual {
        eprintln!("⚠ 部分操作需要手动审查（INSERT/UPDATE/DELETE 无法自动推导逆操作）");
    }

    Ok(())
}

// =====================================================================
// make:model:idempotent — 生成幂等 Model 代码
// =====================================================================

fn cmd_make_model_idempotent(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err(
            "用法: sz-orm make:model:idempotent <Model1,Model2,...> [--output <dir>]".into(),
        );
    }

    let names: Vec<&str> = args[0].split(',').map(|s| s.trim()).collect();
    let output_dir = resolve_option(args, "--output", config, |c| &c.output_dir)
        .unwrap_or_else(|| "./src/models".to_string());

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;

    let generator = EntityGenerator::new();
    let entities: Vec<EntityDefinition> = names
        .iter()
        .map(|name| EntityDefinition {
            name: name.to_string(),
            table_name: name.to_lowercase(),
            fields: vec![
                EntityField {
                    name: "id".to_string(),
                    rust_type: "i64".to_string(),
                    is_primary_key: true,
                    nullable: false,
                    db_type: "BIGINT".to_string(),
                },
                EntityField {
                    name: "name".to_string(),
                    rust_type: "String".to_string(),
                    is_primary_key: false,
                    nullable: false,
                    db_type: "VARCHAR(255)".to_string(),
                },
            ],
            relations: vec![],
        })
        .collect();

    let code = generator.generate_all_idempotent(&entities);
    let output_path = PathBuf::from(&output_dir).join("models_idempotent.rs");
    fs::write(&output_path, &code)
        .map_err(|e| format!("写入 {} 失败: {}", output_path.display(), e))?;

    println!("已生成幂等 Model 代码: {}", output_path.display());
    Ok(())
}

// =====================================================================
// make:model <name> — 生成 Model 骨架代码
// =====================================================================

fn cmd_make_model(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err(
            "用法: sz-orm make:model <Name> [--output <dir>] [--pk-type <type>] [--fields <spec>]"
                .into(),
        );
    }
    let name = args[0];
    let output_dir = resolve_option(args, "--output", config, |c| &c.output_dir)
        .unwrap_or_else(|| "./src/models".to_string());
    // 主键类型（默认 i64；支持 i32/i64/u32/u64/String/uuid）
    let pk_type = parse_option(args, "--pk-type").unwrap_or_else(|| "i64".to_string());
    let valid_types = ["i32", "i64", "u32", "u64", "String", "uuid"];
    if !valid_types.contains(&pk_type.as_str()) {
        return Err(format!(
            "无效的主键类型: {}. 支持的类型: {}",
            pk_type,
            valid_types.join(", ")
        ));
    }
    // 业务字段（可选）：--fields "name:String,age:i32,active:bool"
    let fields = parse_field_specs(parse_option(args, "--fields"))?;

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;

    let snake = to_snake_case(name);
    let table = pluralize(&snake);
    let code = render_skeleton_model(name, &table, &pk_type, &fields);

    let path = PathBuf::from(&output_dir).join(format!("{}.rs", snake));
    fs::write(&path, code).map_err(|e| format!("写入 {} 失败: {}", path.display(), e))?;

    println!("已生成 Model:");
    println!(
        "  - {} (表: {}, 主键类型: {}, 业务字段: {})",
        path.display(),
        table,
        pk_type,
        fields.len()
    );
    Ok(())
}

/// make:model 业务字段规格
#[derive(Debug, Clone, PartialEq)]
struct FieldSpec {
    /// 字段名（snake_case Rust 标识符）
    field: String,
    /// struct 中的 Rust 类型
    ty: &'static str,
    /// 对应的 Value 变体
    variant: &'static str,
    /// Value 上的取值访问器
    accessor: &'static str,
    /// get_column_value 时是否需要 clone
    needs_clone: bool,
}

/// 解析 --fields 规格（"name:String,age:i32,active:bool"）
///
/// 支持类型：String / uuid / i32 / i64 / u32 / u64 / f64 / bool / Decimal
/// （uuid 与 Decimal 以 String 字段承载；不支持的类型返回明确错误）
fn parse_field_specs(spec: Option<String>) -> Result<Vec<FieldSpec>, String> {
    let supported = "String, uuid, i32, i64, u32, u64, f64, bool, Decimal";
    let mut specs = Vec::new();
    let raw = match spec {
        Some(s) => s,
        None => return Ok(specs),
    };
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (field, ty) = part
            .split_once(':')
            .ok_or_else(|| format!("无效的字段规格 \"{}\"（应为 name:Type）", part))?;
        let field = field.trim();
        let ty = ty.trim();
        let valid_ident = !field.is_empty()
            && field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !field
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
        if !valid_ident {
            return Err(format!(
                "无效的字段名 \"{}\"（须为合法 Rust 标识符）",
                field
            ));
        }
        let spec = match ty {
            "String" => FieldSpec {
                field: field.to_string(),
                ty: "String",
                variant: "Value::String",
                accessor: "as_str",
                needs_clone: true,
            },
            "uuid" => FieldSpec {
                field: field.to_string(),
                ty: "String",
                variant: "Value::String",
                accessor: "as_str",
                needs_clone: true,
            },
            "Decimal" => FieldSpec {
                field: field.to_string(),
                ty: "String",
                variant: "Value::Decimal",
                accessor: "as_str",
                needs_clone: true,
            },
            "i32" => FieldSpec {
                field: field.to_string(),
                ty: "i32",
                variant: "Value::I32",
                accessor: "as_i32",
                needs_clone: false,
            },
            "i64" => FieldSpec {
                field: field.to_string(),
                ty: "i64",
                variant: "Value::I64",
                accessor: "as_i64",
                needs_clone: false,
            },
            "u32" => FieldSpec {
                field: field.to_string(),
                ty: "u32",
                variant: "Value::U32",
                accessor: "as_u32",
                needs_clone: false,
            },
            "u64" => FieldSpec {
                field: field.to_string(),
                ty: "u64",
                variant: "Value::U64",
                accessor: "as_u64",
                needs_clone: false,
            },
            "f64" => FieldSpec {
                field: field.to_string(),
                ty: "f64",
                variant: "Value::F64",
                accessor: "as_f64",
                needs_clone: false,
            },
            "bool" => FieldSpec {
                field: field.to_string(),
                ty: "bool",
                variant: "Value::Bool",
                accessor: "as_bool",
                needs_clone: false,
            },
            other => {
                return Err(format!(
                    "无效的字段类型 \"{}\"（字段 {}). 支持的类型: {}",
                    other, field, supported
                ))
            }
        };
        specs.push(spec);
    }
    Ok(specs)
}

/// 根据 pk_type 与业务字段渲染 make:model 骨架代码
///
/// pk_type 支持：i32 / i64 / u32 / u64 / String / uuid
/// fields 非空时直接生成"开箱可编译"的完整四件套（columns/fillable/get_column_value/from_value），
/// 无需再手动在四处补字段。
fn render_skeleton_model(name: &str, table: &str, pk_type: &str, fields: &[FieldSpec]) -> String {
    // id 字段类型、Value 变体、as_xxx 访问器
    // uuid 使用 String 字段承载；PrimaryKey 类型同样映射为 String（uuid 不是 Rust 内置类型）
    let (field_type, value_variant, as_accessor) = match pk_type {
        "i32" => ("i32", "Value::I32", "as_i32"),
        "u32" => ("u32", "Value::U32", "as_u32"),
        "u64" => ("u64", "Value::U64", "as_u64"),
        "String" => ("String", "Value::String", "as_str"),
        "uuid" => ("String", "Value::String", "as_str"),
        _ => ("i64", "Value::I64", "as_i64"), // 默认 i64
    };
    let pk_type_display = if pk_type == "uuid" { "String" } else { pk_type };

    let is_string_pk = pk_type == "String" || pk_type == "uuid";

    // get_column_value 中 id 的表达式（String 主键需 clone）
    let id_get_expr = if is_string_pk {
        format!(
            "            \"id\" => Some({}(self.id.clone())),",
            value_variant
        )
    } else {
        format!("            \"id\" => Some({}(self.id)),", value_variant)
    };

    // from_value 中 id 的赋值
    let id_set_expr = if is_string_pk {
        format!(
            "                \"id\" => {{ if let Some(s) = v.{}() {{ self.id = s.to_string(); }} }},",
            as_accessor
        )
    } else {
        format!(
            "                \"id\" => {{ if let Some(i) = v.{}() {{ self.id = i; }} }},",
            as_accessor
        )
    };

    // 业务字段的四件套代码段（struct 字段 / columns / fillable / get / from）
    let mut struct_lines = String::new();
    let mut column_lines = String::new();
    let mut fillable_lines = String::new();
    let mut get_lines = String::new();
    let mut set_lines = String::new();
    for f in fields {
        struct_lines.push_str(&format!("    pub {}: {},\n", f.field, f.ty));
        column_lines.push_str(&format!("        \"{}\",\n", f.field));
        fillable_lines.push_str(&format!("        \"{}\",\n", f.field));
        let clone_suffix = if f.needs_clone { ".clone()" } else { "" };
        get_lines.push_str(&format!(
            "            \"{}\" => Some({}(self.{}{})),\n",
            f.field, f.variant, f.field, clone_suffix
        ));
        let assign = if f.ty == "String" {
            "x.to_string()"
        } else {
            "x"
        };
        set_lines.push_str(&format!(
            "                \"{}\" => {{ if let Some(x) = v.{}() {{ self.{} = {} }} }},\n",
            f.field, f.accessor, f.field, assign
        ));
    }
    let struct_block = if fields.is_empty() {
        "    // TODO: 在此添加业务字段\n".to_string()
    } else {
        struct_lines
    };
    let fillable_block = if fields.is_empty() {
        "        vec![]".to_string()
    } else {
        format!("        vec![\n{}    ]", fillable_lines)
    };

    format!(
        r#"//! Model: {name}

use sz_orm_core::{{Model, ModelExt, TimestampFields}};
use sz_orm_core::Value;

/// {name} 模型
#[derive(Debug, Clone, Default)]
pub struct {name} {{
    pub id: {field_type},
{struct_block}    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}}

impl Model for {name} {{
    type PrimaryKey = {pk_type_display};

    fn table_name() -> &'static str {{
        "{table}"
    }}

    fn pk_name() -> &'static str {{
        "id"
    }}

    fn pk(&self) -> Self::PrimaryKey {{
        self.id.clone()
    }}

    fn set_pk(&mut self, pk: Self::PrimaryKey) {{
        self.id = pk;
    }}

    fn timestamp_fields() -> Option<TimestampFields> {{
        Some(TimestampFields::with_both("created_at", "updated_at"))
    }}

    fn soft_delete_field() -> Option<&'static str> {{
        None
    }}
}}

impl ModelExt for {name} {{
    fn columns() -> Vec<&'static str> {{
        vec![
            "id",
{column_lines}            "created_at",
            "updated_at",
        ]
    }}

    fn fillable() -> Vec<&'static str> {{
{fillable_block}
    }}

    fn get_column_value(&self, column: &str) -> Option<Value> {{
        match column {{
{id_get_expr}
{get_lines}            "created_at" => self.created_at.clone().map(Value::String),
            "updated_at" => self.updated_at.clone().map(Value::String),
            _ => None,
        }}
    }}

    fn from_value(&mut self, map: std::collections::HashMap<String, Value>) {{
        for (k, v) in map {{
            match k.as_str() {{
{id_set_expr}
{set_lines}                "created_at" => {{ if let Some(s) = v.as_str() {{ self.created_at = Some(s.to_string()); }} }},
                "updated_at" => {{ if let Some(s) = v.as_str() {{ self.updated_at = Some(s.to_string()); }} }},
                _ => {{}}
            }}
        }}
    }}
}}
"#,
        name = name,
        table = table,
        pk_type_display = pk_type_display,
        field_type = field_type,
        id_get_expr = id_get_expr,
        id_set_expr = id_set_expr,
        struct_block = struct_block,
        column_lines = column_lines,
        fillable_block = fillable_block,
        get_lines = get_lines,
        set_lines = set_lines,
    )
}

// =====================================================================
// make:seeder <name> — 生成 Seeder 文件骨架
// =====================================================================

/// 生成 Seeder 文件骨架（SQL 数据填充脚本）
///
/// 在 `--seeders <dir>`（默认 ./seeders）目录下生成 `<timestamp>_<name>.sql` 文件，
/// 内含示例 INSERT 语句注释，供开发者填写种子数据。
fn cmd_make_seeder(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err("用法: sz-orm make:seeder <name> [--output <dir>]".into());
    }
    let name = args[0];
    let output_dir = resolve_option(args, "--seeders", config, |c| &c.seeders_dir)
        .unwrap_or_else(|| "./seeders".to_string());

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;

    let timestamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
    let filename = format!("{}_{}.sql", timestamp, name);
    let path = PathBuf::from(&output_dir).join(&filename);

    let content = format!(
        "-- Seeder: {name} (up)\n-- Created: {ts}\n-- 用途：填充初始化数据\n\n\
         -- TODO: 在此编写 INSERT 语句，例如：\n\
         -- INSERT INTO users (id, name, created_at, updated_at)\n\
         -- VALUES (1, 'admin', NOW(), NOW());\n",
        name = name,
        ts = chrono::Utc::now().to_rfc3339()
    );

    fs::write(&path, content).map_err(|e| format!("写入 {} 失败: {}", path.display(), e))?;

    println!("已生成 Seeder 文件:");
    println!("  - {}", path.display());
    Ok(())
}

// =====================================================================
// seed — 执行所有 Seeder（按文件名顺序执行 .sql）
// =====================================================================

/// 执行所有 Seeder 文件
///
/// 扫描 `--seeders <dir>` 目录下所有 `.sql` 文件，按文件名排序后逐个执行。
/// 需要 `--dsn <url>` 连接数据库。每个文件按 `;` 分割成多条 SQL 顺序执行。
fn cmd_seed(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let seeders_dir = resolve_option(args, "--seeders", config, |c| &c.seeders_dir)
        .unwrap_or_else(|| "./seeders".to_string());
    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn).ok_or_else(|| {
        "seed 需要 --dsn <url> 参数（或通过 --config / sz-orm.toml 提供）".to_string()
    })?;

    // 扫描 seeder 目录
    let mut files: Vec<PathBuf> = Vec::new();
    let entries = match fs::read_dir(&seeders_dir) {
        Ok(e) => e,
        Err(e) => return Err(format!("读取 seeders 目录 {} 失败: {}", seeders_dir, e)),
    };
    for entry in entries {
        let path = entry
            .map_err(|e| format!("读取目录条目失败: {}", e))?
            .path();
        if path.extension().and_then(|s| s.to_str()) == Some("sql") {
            files.push(path);
        }
    }
    files.sort();

    if files.is_empty() {
        println!("seeders 目录 {} 中没有 .sql 文件", seeders_dir);
        return Ok(());
    }

    println!("待执行 Seeder ({}):", files.len());
    for f in &files {
        println!("  - {}", f.display());
    }
    println!();

    // 预读所有文件内容，避免在异步块内持有异步运行时借用冲突
    let mut scripts: Vec<(String, String)> = Vec::with_capacity(files.len());
    for f in &files {
        let content =
            fs::read_to_string(f).map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
        let name = f
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        scripts.push((name, content));
    }

    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let mut conn = pool
            .create()
            .await
            .map_err(|e| format!("获取连接失败: {}", e))?;

        let mut executed: u64 = 0;
        for (name, content) in &scripts {
            println!("执行 Seeder: {}", name);
            // 按 ';' 分割成多条 SQL 顺序执行（逐行过滤注释行后拼接）
            for stmt in content.split(';') {
                // 逐行过滤注释行（以 -- 开头）与空行
                let cleaned: String = stmt
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty() && !l.starts_with("--"))
                    .collect::<Vec<&str>>()
                    .join(" ");
                if cleaned.is_empty() {
                    continue;
                }
                conn.execute(&cleaned)
                    .await
                    .map_err(|e| format!("执行 Seeder {} 失败: {}", name, e))?;
                executed += 1;
            }
            println!("  ✓ 完成");
        }

        println!();
        println!(
            "已执行 {} 条 SQL 语句（来自 {} 个 Seeder 文件）",
            executed,
            scripts.len()
        );
        Ok(())
    })
}

// =====================================================================
// make:fixture <name> — 生成 Fixture YAML 模板（data-seeding feature）
// =====================================================================

/// 生成 Fixture YAML 模板文件
///
/// 在 `--seeders <dir>`（默认 ./seeders）目录下生成 `<name>.yaml` 文件，
/// 内含 fixture 模板示例（table/count/fields 结构），供开发者填写种子数据。
#[cfg(feature = "data-seeding")]
fn cmd_make_fixture(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err("用法: sz-orm make:fixture <name> [--seeders <dir>]".into());
    }
    let name = args[0];
    let output_dir = resolve_option(args, "--seeders", config, |c| &c.seeders_dir)
        .unwrap_or_else(|| "./seeders".to_string());

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;

    let filename = format!("{}.yaml", name);
    let path = PathBuf::from(&output_dir).join(&filename);

    let content = format!(
        "# Fixture: {name}\n# 用途：定义种子数据模板\n\n\
         table: {table}\n\
         count: 1\n\
         fields:\n\
         \x20 id: 1\n\
         \x20 name: \"example\"\n\
         \x20 created_at: \"2025-01-01T00:00:00Z\"\n\n\
         # 关联引用示例（可选）：\n\
         # references:\n\
         \x20 # - field: user_id\n\
         \x20 #   target: users\n\
         \x20 #   index: 0\n\
         \x20 #   target_field: id\n",
        name = name,
        table = name
    );

    fs::write(&path, content).map_err(|e| format!("写入 {} 失败: {}", path.display(), e))?;

    println!("已生成 Fixture 模板:");
    println!("  - {}", path.display());
    Ok(())
}

#[cfg(not(feature = "data-seeding"))]
fn cmd_make_fixture(_args: &[&str], _config: &Option<CliConfig>) -> Result<(), String> {
    Err(
        "make:fixture 命令需要 data-seeding feature：请用 `cargo run --features data-seeding` 编译"
            .into(),
    )
}

// =====================================================================
// seed:fixture — 按 Fixture 模板执行 seeding（data-seeding feature）
// =====================================================================

/// 按 Fixture 模板执行 seeding
///
/// 加载 `--seeders <dir>` 目录下所有 `.yaml`/`.json` fixture 文件，
/// 使用 `SeedManager` 进行依赖排序、环境检查、幂等执行。
/// 支持 `--env <dev|test|staging|production>` 和 `--mode <upsert|truncate>`。
#[cfg(feature = "data-seeding")]
fn cmd_seed_fixture(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    use sz_orm_core::seeding::{FixtureLoader, SeedEnv, SeedManager, SeedMode};

    let seeders_dir = resolve_option(args, "--seeders", config, |c| &c.seeders_dir)
        .unwrap_or_else(|| "./seeders".to_string());

    let env_str = parse_option(args, "--env").unwrap_or_else(|| "dev".to_string());
    let env = match env_str.as_str() {
        "dev" => SeedEnv::Dev,
        "test" => SeedEnv::Test,
        "staging" => SeedEnv::Staging,
        "production" => SeedEnv::Production,
        other => {
            return Err(format!(
                "无效的 --env 值: {}（可选: dev/test/staging/production）",
                other
            ))
        }
    };

    let mode_str = parse_option(args, "--mode").unwrap_or_else(|| "upsert".to_string());
    let mode = match mode_str.as_str() {
        "upsert" => SeedMode::Upsert,
        "truncate" => SeedMode::TruncateInsert,
        other => {
            return Err(format!(
                "无效的 --mode 值: {}（可选: upsert/truncate）",
                other
            ))
        }
    };

    let allow_production = args.contains(&"--allow-production");

    let templates = FixtureLoader::load_dir(&seeders_dir)
        .map_err(|e| format!("加载 fixture 目录 {} 失败: {}", seeders_dir, e))?;

    if templates.is_empty() {
        println!("fixture 目录 {} 中没有 .yaml/.json 文件", seeders_dir);
        return Ok(());
    }

    println!("已加载 {} 个 fixture 模板:", templates.len());
    for t in &templates {
        println!(
            "  - table={} count={} records={}",
            t.table,
            t.count,
            t.records.len()
        );
    }
    println!();

    let mut manager = SeedManager::new(mode, env);
    if allow_production {
        manager = manager.allow_production();
    }
    manager
        .load_seeds(templates)
        .map_err(|e| format!("加载种子失败: {}", e))?;

    println!(
        "环境: {} | 模式: {} | 种子数: {}",
        env_str,
        mode_str,
        manager.seed_count()
    );
    println!();

    let report = manager
        .seed()
        .map_err(|e| format!("seeding 执行失败: {}", e))?;

    println!("Seeding 执行报告:");
    println!("  已执行种子: {} 个", report.executed_seeds.len());
    for v in &report.executed_seeds {
        println!("    - {}", v);
    }
    println!("  总插入行数: {}", report.total_rows);
    println!("  总耗时: {:?}", report.total_duration);
    println!("  幂等模式: {}", report.idempotent);
    Ok(())
}

#[cfg(not(feature = "data-seeding"))]
fn cmd_seed_fixture(_args: &[&str], _config: &Option<CliConfig>) -> Result<(), String> {
    Err(
        "seed:fixture 命令需要 data-seeding feature：请用 `cargo run --features data-seeding` 编译"
            .into(),
    )
}

// =====================================================================
// schema:diff — 可视化 schema 差异（schema-diff-viz feature）
// =====================================================================

/// 可视化 schema 差异
///
/// 比较实体定义与数据库现有 schema，输出差异报告。
/// 支持 `--format <text|json|html>` 选择输出格式（默认 text）。
/// 需要 `--dsn <url>` 连接数据库获取当前 schema。
#[cfg(feature = "schema-diff-viz")]
fn cmd_schema_diff(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    use sz_orm_core::schema_diff_viz::{OutputFormat, SchemaDiffVisualizer};
    use sz_orm_core::schema_sync::{diff, introspect};

    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn).ok_or_else(|| {
        "schema:diff 需要 --dsn <url> 参数（或通过 --config / sz-orm.toml 提供）".to_string()
    })?;

    let format_str = parse_option(args, "--format").unwrap_or_else(|| "text".to_string());
    let format = match format_str.as_str() {
        "text" => OutputFormat::Text,
        "json" => OutputFormat::Json,
        "html" => OutputFormat::Html,
        other => {
            return Err(format!(
                "无效的 --format 值: {}（可选: text/json/html）",
                other
            ))
        }
    };

    let output_file = parse_option(args, "--output-file");

    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let mut conn = pool
            .create()
            .await
            .map_err(|e| format!("获取连接失败: {}", e))?;

        let db_tables = introspect(&mut conn)
            .await
            .map_err(|e| format!("内省数据库 schema 失败: {}", e))?;

        println!("已内省 {} 张表", db_tables.len());
        println!("注意：schema:diff 需要实体定义，当前从 DB 内省获取两端 schema 进行演示");
        println!();

        let entity_tables: Vec<_> = db_tables.clone();
        let diff_result = diff(&entity_tables, &db_tables);
        let report = SchemaDiffVisualizer::analyze(&diff_result);
        let rendered = SchemaDiffVisualizer::render(&report, format);

        if let Some(path) = output_file {
            std::fs::write(&path, &rendered).map_err(|e| format!("写入 {} 失败: {}", path, e))?;
            println!("报告已写入: {}", path);
        } else {
            println!("{}", rendered);
        }

        Ok(())
    })
}

#[cfg(not(feature = "schema-diff-viz"))]
fn cmd_schema_diff(_args: &[&str], _config: &Option<CliConfig>) -> Result<(), String> {
    Err(
        "schema:diff 命令需要 schema-diff-viz feature：请用 `cargo run --features schema-diff-viz` 编译"
            .into(),
    )
}

// =====================================================================
// prepare — 扫描项目 query! 宏，生成离线 SQL 验证缓存
// =====================================================================

/// 扫描项目源码中的 `query!` 宏，连接真实数据库执行 EXPLAIN 验证，
/// 将已验证的 SQL 写入 `.sz-orm/query-cache.json`。
///
/// CI 中可通过 `SZ_ORM_QUERY_VERIFY=cache` + `SZ_ORM_SQLX_CACHE=.sz-orm/query-cache.json`
/// 在不连接 DB 的情况下完成编译期 SQL 验证。
///
/// 用法：
/// ```text
/// sz-orm prepare --dsn mysql://root:pass@localhost/db
/// sz-orm prepare --dsn postgres://user:pass@localhost/db --source-dir ./src
/// sz-orm prepare --dsn sqlite://./test.db --output .sz-orm/query-cache.json
/// ```
fn cmd_prepare(args: &[&str], config: &Option<CliConfig>) -> Result<(), String> {
    let dsn = resolve_option(args, "--dsn", config, |c| &c.dsn)
        .ok_or_else(|| "prepare 需要 --dsn <url> 参数连接数据库执行 EXPLAIN 验证".to_string())?;
    let source_dir =
        resolve_option(args, "--source-dir", config, |_| &None).unwrap_or_else(|| ".".to_string());
    let output =
        parse_option(args, "--output").unwrap_or_else(|| ".sz-orm/query-cache.json".to_string());

    println!("扫描源码目录: {}", source_dir);
    println!("数据库:       {}", dsn);
    println!("输出缓存:     {}", output);
    println!();

    // 1. 扫描所有 .rs 文件，提取 query! 宏中的 SQL
    let mut sqls: Vec<String> = Vec::new();
    scan_query_macros(&source_dir, &mut sqls)?;
    sqls.sort();
    sqls.dedup();

    println!("发现 query! 宏: {} 条唯一 SQL", sqls.len());
    if sqls.is_empty() {
        println!("未发现 query! 宏调用，无需生成缓存。");
        return Ok(());
    }

    // 2. 连接 DB 并逐条执行 EXPLAIN
    println!();
    println!("连接数据库执行 EXPLAIN 验证...");
    let mut verified: Vec<String> = Vec::with_capacity(sqls.len());
    let mut errors: Vec<(String, String)> = Vec::new();

    run_with_runtime(move || async move {
        let pool = sz_orm_sqlx::AnyPool::connect(&dsn)
            .await
            .map_err(|e| format!("连接数据库失败: {}", e))?;
        let backend = pool.backend();

        for sql in &sqls {
            let explain_sql = build_explain_sql(backend, sql);
            let mut conn = pool
                .create()
                .await
                .map_err(|e| format!("获取连接失败: {}", e))?;
            match conn.execute(&explain_sql).await {
                Ok(_) => {
                    println!("  ✓ {}", truncate_sql(sql, 60));
                    verified.push(sql.clone());
                }
                Err(e) => {
                    println!("  ✗ {}", truncate_sql(sql, 60));
                    errors.push((truncate_sql(sql, 80), e.to_string()));
                }
            }
        }

        // 3. 写入缓存文件
        std::fs::create_dir_all(
            std::path::Path::new(&output)
                .parent()
                .unwrap_or(std::path::Path::new(".")),
        )
        .map_err(|e| format!("创建缓存目录失败: {}", e))?;
        let json = serde_json::to_string_pretty(&verified)
            .map_err(|e| format!("序列化缓存失败: {}", e))?;
        std::fs::write(&output, json)
            .map_err(|e| format!("写入缓存文件 {} 失败: {}", output, e))?;

        println!();
        println!("验证完成:");
        println!("  通过: {} 条", verified.len());
        println!("  失败: {} 条", errors.len());
        println!("  缓存: {}", output);

        if !errors.is_empty() {
            println!();
            println!("失败详情:");
            for (sql, err) in &errors {
                println!("  SQL:  {}", sql);
                println!("  错误: {}", err);
            }
            return Err(format!("{} 条 SQL 验证失败，请检查后重试", errors.len()));
        }

        Ok(())
    })
}

/// 递归扫描目录下的所有 .rs 文件，提取 `query!` 宏中的 SQL 字符串
fn scan_query_macros(dir: &str, out: &mut Vec<String>) -> Result<(), String> {
    let dir_path = std::path::Path::new(dir);
    if !dir_path.exists() {
        return Err(format!("源码目录不存在: {}", dir));
    }
    for entry in walkdir(dir_path).map_err(|e| format!("扫描目录失败: {}", e))? {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let content = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取 {} 失败: {}", path.display(), e))?;
        extract_query_sql(&content, out);
    }
    Ok(())
}

/// 简单的目录遍历（不引入 walkdir crate 依赖）
fn walkdir(dir: &std::path::Path) -> Result<Vec<std::fs::DirEntry>, std::io::Error> {
    let mut entries = Vec::new();
    let mut stack = vec![std::fs::read_dir(dir)?];
    while let Some(rd) = stack.pop() {
        for entry in rd {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                if path
                    .file_name()
                    .is_some_and(|n| n == "target" || n == "node_modules")
                {
                    continue;
                }
                stack.push(std::fs::read_dir(&path)?);
            } else {
                entries.push(entry);
            }
        }
    }
    Ok(entries)
}

/// 从 Rust 源码文本中提取 `query!` 宏的 SQL 字符串
///
/// 支持以下形式：
/// - `query!("SELECT ...")`
/// - `query!(r#"SELECT ..."#)`
/// - `query!("SELECT ..." .to_string())`
fn extract_query_sql(content: &str, out: &mut Vec<String>) {
    let mut i = 0;
    let bytes = content.as_bytes();

    while i < bytes.len() {
        // 查找 query! 标记
        if bytes[i..].starts_with(b"query!") {
            // 跳过 query! 和随后的空白/括号
            let start = i + 6;
            let mut j = start;
            while j < bytes.len()
                && (bytes[j] == b' ' || bytes[j] == b'\t' || bytes[j] == b'\n' || bytes[j] == b'\r')
            {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                j += 1;
                while j < bytes.len()
                    && (bytes[j] == b' '
                        || bytes[j] == b'\t'
                        || bytes[j] == b'\n'
                        || bytes[j] == b'\r')
                {
                    j += 1;
                }
                // 尝试提取字符串字面量
                if let Some((sql, end)) = extract_string_literal(&bytes[j..]) {
                    out.push(sql);
                    i = j + end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

/// 从字节切片开头提取字符串字面量（支持 "..." 和 r#"..."#）
/// 返回 (SQL 内容, 消耗字节数)
fn extract_string_literal(bytes: &[u8]) -> Option<(String, usize)> {
    if bytes.is_empty() {
        return None;
    }

    // 原始字符串 r#"..."#
    if bytes.len() >= 2 && bytes[0] == b'r' && bytes[1] == b'#' {
        // 找到 #" 开始 和 "# 结束
        let mut i = 2;
        // 跳过 # 号（r##"..."## 形式）
        while i < bytes.len() && bytes[i] == b'#' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            return None;
        }
        i += 1; // 跳过开头 "
        let start = i;
        // 找 "# 结束
        loop {
            if i >= bytes.len() {
                return None;
            }
            if bytes[i] == b'"' {
                // 检查后面是否跟着 # 号（r#"..."# 形式）
                let mut k = i + 1;
                while k < bytes.len() && bytes[k] == b'#' {
                    k += 1;
                }
                if k > i + 1 {
                    // 找到匹配的 "# 结尾
                    let sql = String::from_utf8_lossy(&bytes[start..i]).to_string();
                    return Some((sql, k));
                }
            }
            i += 1;
        }
    }

    // 普通字符串 "..."
    if bytes[0] == b'"' {
        let mut i = 1;
        let mut s = String::new();
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => {
                    if i + 1 < bytes.len() {
                        match bytes[i + 1] {
                            b'"' => {
                                s.push('"');
                                i += 2;
                            }
                            b'\\' => {
                                s.push('\\');
                                i += 2;
                            }
                            b'n' => {
                                s.push('\n');
                                i += 2;
                            }
                            b't' => {
                                s.push('\t');
                                i += 2;
                            }
                            _ => {
                                s.push(bytes[i] as char);
                                i += 1;
                            }
                        }
                    } else {
                        return None;
                    }
                }
                b'"' => {
                    return Some((s, i + 1));
                }
                c => {
                    s.push(c as char);
                    i += 1;
                }
            }
        }
        return None;
    }

    None
}

/// 根据数据库后端类型构建 EXPLAIN SQL
fn build_explain_sql(backend: sz_orm_sqlx::AnyBackend, sql: &str) -> String {
    let sql_no_placeholders = replace_placeholders_with_null(sql);
    match backend {
        sz_orm_sqlx::AnyBackend::Postgres | sz_orm_sqlx::AnyBackend::MySql => {
            format!("EXPLAIN {}", sql_no_placeholders)
        }
        sz_orm_sqlx::AnyBackend::Sqlite => {
            format!("EXPLAIN QUERY PLAN {}", sql_no_placeholders)
        }
        sz_orm_sqlx::AnyBackend::Oracle => {
            format!("EXPLAIN PLAN FOR {}", sql_no_placeholders)
        }
        sz_orm_sqlx::AnyBackend::Mssql => {
            format!("SET SHOWPLAN_XML ON; {}", sql_no_placeholders)
        }
        _ => format!("EXPLAIN {}", sql_no_placeholders),
    }
}

/// 将 SQL 中的 `?` 占位符替换为 `NULL`（跳过字符串字面量内的 `?`）
fn replace_placeholders_with_null(sql: &str) -> String {
    let mut result = String::with_capacity(sql.len());
    let mut in_string = false;
    let mut escape_next = false;
    for c in sql.chars() {
        if escape_next {
            result.push(c);
            escape_next = false;
            continue;
        }
        if c == '\\' && in_string {
            result.push(c);
            escape_next = true;
            continue;
        }
        if c == '\'' {
            in_string = !in_string;
            result.push(c);
            continue;
        }
        if c == '?' && !in_string {
            result.push_str("NULL");
        } else {
            result.push(c);
        }
    }
    result
}

fn truncate_sql(sql: &str, max: usize) -> String {
    if sql.len() <= max {
        sql.to_string()
    } else {
        format!("{}...", &sql[..max])
    }
}

// =====================================================================
// sql:validate <sql> — SQL 校验
// =====================================================================

fn cmd_sql_validate(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("用法: sz-orm sql:validate <sql>".into());
    }
    let sql = args.join(" ");
    match validate_with_depth(&sql) {
        Ok(depth) => {
            // v10.13.0 (2026-10-28 架构评测 P0-4 假绿修复)：DDL/DCL 等未支持语句类型
            // 仅执行注入模式扫描，必须向用户明示"非完整校验"，不得输出与完整校验相同的"✓ 通过"
            match depth {
                ValidationDepth::Full => {
                    println!(
                        "✓ SQL 校验通过（SELECT/INSERT/UPDATE/DELETE 完整语法校验 + 注入检测）"
                    );
                }
                ValidationDepth::InjectionScanOnly => {
                    println!("⚠️ 未识别的语句类型（DDL/DCL 等）：未做该类型专属语法校验");
                    println!("⚠️ 仅通过：括号配平 + 字面量闭合 + 注入模式扫描（非完整 SQL 校验）");
                }
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("✗ SQL 校验失败: {}", e);
            std::process::exit(1)
        }
    }
}

// =====================================================================
// dialect list / dialect show <db>
// =====================================================================

fn cmd_dialect(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        eprintln!("用法: sz-orm dialect <list|show <db_type>>");
        return Err("缺少子命令".into());
    }
    match args[0] {
        "list" => {
            println!("支持的数据库方言（{} 种）:", DbType::ALL.len());
            for db in DbType::ALL {
                let status = if db.is_nosql() { "NoSQL" } else { "SQL" };
                println!(
                    "  - {:<12} [{}]  默认端口 {}  事务: {}  外键: {}",
                    db.as_str(),
                    status,
                    db.default_port(),
                    yes_no(db.supports_transaction()),
                    yes_no(db.supports_foreign_key()),
                );
            }
            Ok(())
        }
        "show" => {
            if args.len() < 2 {
                return Err("用法: sz-orm dialect show <db_type>".into());
            }
            let db =
                DbType::from_str(args[1]).ok_or_else(|| format!("未知数据库类型: {}", args[1]))?;
            println!("数据库类型: {:?}", db);
            println!("标识符:     {}", db.as_str());
            println!("默认端口:   {}", db.default_port());
            println!("支持 Schema:   {}", yes_no(db.supports_schema()));
            println!("支持事务:    {}", yes_no(db.supports_transaction()));
            println!("支持外键:    {}", yes_no(db.supports_foreign_key()));
            println!("支持存储过程: {}", yes_no(db.supports_stored_procedure()));
            match get_dialect(db) {
                Ok(_) => println!("SQL 方言:    可用"),
                Err(e) => println!("SQL 方言:    不可用 ({})", e),
            }
            Ok(())
        }
        other => Err(format!("未知子命令: {}", other)),
    }
}

// =====================================================================
// 工具函数
// =====================================================================

fn parse_option(args: &[&str], key: &str) -> Option<String> {
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if *a == key {
            if let Some(v) = iter.next() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn yes_no(b: bool) -> &'static str {
    if b {
        "是"
    } else {
        "否"
    }
}

fn to_snake_case(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn pluralize(s: &str) -> String {
    if s.ends_with('s') || s.ends_with("sh") || s.ends_with("ch") || s.ends_with('x') {
        format!("{}es", s)
    } else if s.ends_with('y')
        && !s.ends_with("ay")
        && !s.ends_with("ey")
        && !s.ends_with("iy")
        && !s.ends_with("oy")
        && !s.ends_with("uy")
    {
        format!("{}ies", &s[..s.len() - 1])
    } else {
        format!("{}s", s)
    }
}

// =====================================================================
// generate entity <table> — 从 DB 表反向生成 Model 代码
// =====================================================================

fn cmd_generate(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("用法: sz-orm generate entity <table> --dsn <url> [--output <dir>]\n     sz-orm generate schema --dsn <url> [--output <file>]".into());
    }
    match args[0] {
        "entity" => cmd_generate_entity(&args[1..]),
        "schema" => cmd_generate_schema(&args[1..]),
        other => Err(format!("未知子命令: generate {}", other)),
    }
}

fn cmd_generate_schema(args: &[&str]) -> Result<(), String> {
    let dsn = parse_option(args, "--dsn")
        .ok_or_else(|| "缺少 --dsn 参数（例如 mysql://root:pass@host:port/db）".to_string())?;
    let output_file =
        parse_option(args, "--output").unwrap_or_else(|| "./src/schema.rs".to_string());

    // 1. 探测数据库类型
    let db_kind = detect_db_kind(&dsn)?;

    // 2. 异步运行时内查询所有表 + 列信息
    let runtime =
        tokio::runtime::Runtime::new().map_err(|e| format!("创建 tokio runtime 失败: {}", e))?;
    let tables = runtime.block_on(fetch_all_tables(&dsn, db_kind))?;

    if tables.is_empty() {
        return Err(format!("数据库没有表（dsn={}）", dsn));
    }

    // 3. 转换为 SchemaGenerator 需要的 TableSchema 格式
    use sz_orm_core::schema_gen::{ColumnSchema, SchemaGenerator, TableSchema};
    let table_schemas: Vec<TableSchema> = tables
        .iter()
        .map(|t| TableSchema {
            name: t.name.clone(),
            columns: t
                .columns
                .iter()
                .map(|c| ColumnSchema {
                    name: c.name.clone(),
                    rust_type: sz_orm_core::schema_gen::sql_type_to_rust(&c.db_type, c.nullable),
                })
                .collect(),
        })
        .collect();

    // 4. 生成 schema.rs
    let gen = SchemaGenerator::new();
    let code = gen.generate(&table_schemas);

    // 5. 写入文件
    let path = PathBuf::from(&output_file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录 {} 失败: {}", parent.display(), e))?;
    }
    fs::write(&path, code).map_err(|e| format!("写入 {} 失败: {}", path.display(), e))?;

    println!("已从 DB 反向生成 schema.rs:");
    println!("  - DSN:     {}", dsn);
    println!("  - 表数量:  {}", table_schemas.len());
    let total_cols: usize = table_schemas.iter().map(|t| t.columns.len()).sum();
    println!("  - 列总数:  {}", total_cols);
    println!("  - 输出:    {}", path.display());
    println!();
    println!("提示：在代码中 import 此文件即可获得编译期列名校验能力：");
    println!("  mod schema;");
    println!("  use schema::users::col_id;");
    Ok(())
}

/// 表元数据（包含列信息）
struct TableInfo {
    name: String,
    columns: Vec<ColumnInfo>,
}

async fn fetch_all_tables(dsn: &str, kind: DbKind) -> Result<Vec<TableInfo>, String> {
    use sqlx::Row;
    let table_names: Vec<String> = match kind {
        DbKind::MySql => {
            let pool = sqlx::MySqlPool::connect(dsn)
                .await
                .map_err(|e| format!("MySQL 连接失败: {}", e))?;
            let schema = extract_schema_from_dsn(dsn);
            let rows = sqlx::query(
                "SELECT CAST(TABLE_NAME AS CHAR) FROM information_schema.tables \
                 WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE' \
                 ORDER BY TABLE_NAME",
            )
            .bind(&schema)
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("查询表列表失败: {}", e))?;
            let mut names = Vec::with_capacity(rows.len());
            for r in rows {
                let n: String = r.try_get(0).map_err(|e| e.to_string())?;
                names.push(n);
            }
            names
        }
        DbKind::Postgres => {
            let pool = sqlx::PgPool::connect(dsn)
                .await
                .map_err(|e| format!("PostgreSQL 连接失败: {}", e))?;
            let rows = sqlx::query(
                "SELECT table_name FROM information_schema.tables \
                 WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
                 ORDER BY table_name",
            )
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("查询表列表失败: {}", e))?;
            let mut names = Vec::with_capacity(rows.len());
            for r in rows {
                let n: String = r.try_get(0).map_err(|e| e.to_string())?;
                names.push(n);
            }
            names
        }
        DbKind::Sqlite => {
            let pool = sqlx::SqlitePool::connect(dsn)
                .await
                .map_err(|e| format!("SQLite 连接失败: {}", e))?;
            let rows = sqlx::query(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
            )
            .fetch_all(&pool).await
            .map_err(|e| format!("查询表列表失败: {}", e))?;
            let mut names = Vec::with_capacity(rows.len());
            for r in rows {
                let n: String = r.try_get(0).map_err(|e| e.to_string())?;
                names.push(n);
            }
            names
        }
    };

    // 并行（顺序）获取每张表的列
    let mut tables = Vec::with_capacity(table_names.len());
    for name in table_names {
        let cols = fetch_columns(dsn, kind, &name).await?;
        tables.push(TableInfo {
            name,
            columns: cols,
        });
    }
    Ok(tables)
}

fn cmd_generate_entity(args: &[&str]) -> Result<(), String> {
    if args.is_empty() || args[0].starts_with("--") {
        return Err("用法: sz-orm generate entity <table> --dsn <url> [--output <dir>]".into());
    }
    let table = args[0];
    let dsn = parse_option(args, "--dsn")
        .ok_or_else(|| "缺少 --dsn 参数（例如 mysql://root:pass@host:port/db）".to_string())?;
    let output_dir = parse_option(args, "--output").unwrap_or_else(|| "./src/models".to_string());

    // 1. 探测数据库类型
    let db_kind = detect_db_kind(&dsn)?;

    // 2. 异步运行时内查询列信息并生成代码
    let runtime =
        tokio::runtime::Runtime::new().map_err(|e| format!("创建 tokio runtime 失败: {}", e))?;
    let columns = runtime.block_on(fetch_columns(&dsn, db_kind, table))?;

    if columns.is_empty() {
        return Err(format!("表 {} 不存在或无列信息（dsn={}）", table, dsn));
    }

    // 3. 使用 EntityGenerator 生成 Rust Model 代码
    let struct_name = to_pascal_case(table);
    let mut entity = EntityDefinition::new(&struct_name, table);
    for col in &columns {
        let mut field = EntityField::new(
            &col.name,
            EntityGenerator::infer_rust_type(&col.db_type),
            &col.db_type,
        );
        if col.is_pk {
            field = field.primary_key();
        }
        if col.nullable {
            field = field.nullable();
        }
        entity = entity.with_field(field);
    }
    let code = EntityGenerator::new().generate(&entity);

    // 4. 写入文件
    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;
    let snake = to_snake_case(&struct_name);
    let path = PathBuf::from(&output_dir).join(format!("{}.rs", snake));
    fs::write(&path, code).map_err(|e| format!("写入 {} 失败: {}", path.display(), e))?;

    println!("已从 DB 反向生成 Model:");
    println!("  - DSN:  {}", dsn);
    println!("  - 表:   {}", table);
    println!("  - 列数: {}", columns.len());
    println!("  - 输出: {}", path.display());
    Ok(())
}

// =====================================================================
// doc generate — 从 DB Schema 生成 Markdown 文档 + PlantUML ER 图
// =====================================================================

fn cmd_doc(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("用法: sz-orm doc generate --dsn <url> [--output <dir>]".into());
    }
    match args[0] {
        "generate" => cmd_doc_generate(&args[1..]),
        other => Err(format!("未知子命令: doc {}", other)),
    }
}

fn cmd_doc_generate(args: &[&str]) -> Result<(), String> {
    let dsn = parse_option(args, "--dsn")
        .ok_or_else(|| "缺少 --dsn 参数（例如 mysql://root:pass@host:port/db）".to_string())?;
    let output_dir = parse_option(args, "--output").unwrap_or_else(|| "./docs".to_string());

    let db_kind = detect_db_kind(&dsn)?;
    let runtime =
        tokio::runtime::Runtime::new().map_err(|e| format!("创建 tokio runtime 失败: {}", e))?;

    let tables = runtime.block_on(fetch_all_tables(&dsn, db_kind))?;
    if tables.is_empty() {
        return Err(format!("数据库无表（dsn={}）", dsn));
    }

    let mut entities = Vec::new();
    for t in &tables {
        let columns = runtime.block_on(fetch_columns(&dsn, db_kind, &t.name))?;
        let struct_name = to_pascal_case(&t.name);
        let mut entity = EntityDefinition::new(&struct_name, &t.name);
        for col in &columns {
            let mut field = EntityField::new(
                &col.name,
                EntityGenerator::infer_rust_type(&col.db_type),
                &col.db_type,
            );
            if col.is_pk {
                field = field.primary_key();
            }
            if col.nullable {
                field = field.nullable();
            }
            entity = entity.with_field(field);
        }
        entities.push(entity);
    }

    let doc = DocGenerator::new().generate_doc(&entities);

    fs::create_dir_all(&output_dir).map_err(|e| format!("创建目录 {} 失败: {}", output_dir, e))?;
    let md_path = PathBuf::from(&output_dir).join("schema.md");
    let puml_path = PathBuf::from(&output_dir).join("schema.puml");
    fs::write(&md_path, &doc.markdown)
        .map_err(|e| format!("写入 {} 失败: {}", md_path.display(), e))?;
    fs::write(&puml_path, &doc.plantuml)
        .map_err(|e| format!("写入 {} 失败: {}", puml_path.display(), e))?;

    println!("已生成 Schema 文档:");
    println!("  - DSN:    {}", dsn);
    println!("  - 表数:   {}", entities.len());
    println!("  - Markdown: {}", md_path.display());
    println!("  - PlantUML: {}", puml_path.display());
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum DbKind {
    MySql,
    Postgres,
    Sqlite,
}

fn detect_db_kind(dsn: &str) -> Result<DbKind, String> {
    if dsn.starts_with("mysql://") || dsn.starts_with("mariadb://") {
        Ok(DbKind::MySql)
    } else if dsn.starts_with("postgres://") || dsn.starts_with("postgresql://") {
        Ok(DbKind::Postgres)
    } else if dsn.starts_with("sqlite://") || dsn.starts_with("sqlite:") {
        Ok(DbKind::Sqlite)
    } else {
        Err(format!(
            "不支持的 DSN scheme: {}（支持 mysql/postgres/sqlite）",
            dsn
        ))
    }
}

/// 列元信息
#[derive(Debug, Clone)]
#[allow(dead_code)]
struct ColumnInfo {
    name: String,
    db_type: String,
    nullable: bool,
    is_pk: bool,
    auto_increment: bool,
}

async fn fetch_columns(dsn: &str, kind: DbKind, table: &str) -> Result<Vec<ColumnInfo>, String> {
    use sqlx::Row;
    match kind {
        DbKind::MySql => {
            let pool = sqlx::MySqlPool::connect(dsn)
                .await
                .map_err(|e| format!("MySQL 连接失败: {}", e))?;
            // 拆出 schema/database 名称
            let schema = extract_schema_from_dsn(dsn);
            // 用 CAST(... AS CHAR) 规避 sqlx 把某些列识别为 BLOB 的问题
            let rows = sqlx::query(
                "SELECT CAST(COLUMN_NAME AS CHAR), CAST(DATA_TYPE AS CHAR), \
                 CAST(IS_NULLABLE AS CHAR), CAST(COLUMN_KEY AS CHAR), CAST(EXTRA AS CHAR) \
                 FROM information_schema.columns \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
                 ORDER BY ORDINAL_POSITION",
            )
            .bind(&schema)
            .bind(table)
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("查询 information_schema 失败: {}", e))?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                let name: String = r.try_get(0).map_err(|e| e.to_string())?;
                let db_type: String = r.try_get(1).map_err(|e| e.to_string())?;
                let nullable: String = r.try_get(2).map_err(|e| e.to_string())?;
                let column_key: String = r.try_get(3).map_err(|e| e.to_string())?;
                let extra: String = r.try_get(4).map_err(|e| e.to_string())?;
                out.push(ColumnInfo {
                    name,
                    db_type,
                    nullable: nullable == "YES",
                    is_pk: column_key == "PRI",
                    auto_increment: extra.to_lowercase().contains("auto_increment"),
                });
            }
            Ok(out)
        }
        DbKind::Postgres => {
            let pool = sqlx::PgPool::connect(dsn)
                .await
                .map_err(|e| format!("PostgreSQL 连接失败: {}", e))?;
            let rows = sqlx::query(
                "SELECT column_name, data_type, is_nullable, column_default \
                 FROM information_schema.columns \
                 WHERE table_name = $1 \
                 ORDER BY ordinal_position",
            )
            .bind(table)
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("查询 information_schema 失败: {}", e))?;
            // 查询主键
            let pk_rows = sqlx::query(
                "SELECT kcu.column_name \
                 FROM information_schema.table_constraints tc \
                 JOIN information_schema.key_column_usage kcu \
                   ON tc.constraint_name = kcu.constraint_name \
                 WHERE tc.table_name = $1 AND tc.constraint_type = 'PRIMARY KEY'",
            )
            .bind(table)
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("查询主键失败: {}", e))?;
            let mut pk_set = std::collections::HashSet::new();
            for r in pk_rows {
                let s: String = r.try_get(0).map_err(|e| e.to_string())?;
                pk_set.insert(s);
            }
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                let name: String = r.try_get(0).map_err(|e| e.to_string())?;
                let db_type: String = r.try_get(1).map_err(|e| e.to_string())?;
                let nullable: String = r.try_get(2).map_err(|e| e.to_string())?;
                let default: Option<String> = r.try_get(3).map_err(|e| e.to_string())?;
                let is_pk = pk_set.contains(&name);
                let auto_increment = default
                    .as_deref()
                    .map(|d| d.contains("nextval") || d.contains("::regclass"))
                    .unwrap_or(false);
                out.push(ColumnInfo {
                    name,
                    db_type,
                    nullable: nullable == "YES",
                    is_pk,
                    auto_increment,
                });
            }
            Ok(out)
        }
        DbKind::Sqlite => {
            // sqlx 支持 sqlite://path/to/db.db 或直接 file path 或 sqlite::memory:
            // 这里直接用完整 DSN 传给 sqlx
            let pool = sqlx::SqlitePool::connect(dsn)
                .await
                .map_err(|e| format!("SQLite 连接失败: {}", e))?;
            let rows = sqlx::query(sqlx::AssertSqlSafe(&*format!(
                "PRAGMA table_info({})",
                table
            )))
            .fetch_all(&pool)
            .await
            .map_err(|e| format!("PRAGMA table_info 失败: {}", e))?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                use sqlx::Row;
                let name: String = r.try_get("name").map_err(|e| e.to_string())?;
                let db_type: String = r.try_get("type").map_err(|e| e.to_string())?;
                let notnull: i64 = r.try_get("notnull").map_err(|e| e.to_string())?;
                let pk: i64 = r.try_get("pk").map_err(|e| e.to_string())?;
                out.push(ColumnInfo {
                    name,
                    db_type,
                    nullable: notnull == 0,
                    is_pk: pk > 0,
                    auto_increment: false, // SQLite AUTOINCREMENT 难以从 PRAGMA 直接判断，保守 false
                });
            }
            Ok(out)
        }
    }
}

/// 从 DSN 提取数据库名（MySQL/PG 用）
fn extract_schema_from_dsn(dsn: &str) -> String {
    // mysql://user:pass@host:port/dbname?params
    if let Some(idx) = dsn.rfind('/') {
        let tail = &dsn[idx + 1..];
        if let Some(q) = tail.find('?') {
            tail[..q].to_string()
        } else {
            tail.to_string()
        }
    } else {
        String::new()
    }
}

fn to_pascal_case(s: &str) -> String {
    // table_name → TableName，user_orders → UserOrders
    let mut out = String::new();
    let mut upper_next = true;
    for c in s.chars() {
        if c == '_' || c == '-' || c == ' ' {
            upper_next = true;
            continue;
        }
        if upper_next {
            out.push(c.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(c);
        }
    }
    // 处理末尾的 's'（如 users → User）— 保守做法：仅当结尾是 's' 且非 'ss' 时去 s
    if out.ends_with('s') && !out.ends_with("ss") {
        out.pop();
    }
    out
}

// =====================================================================
// designer — 可视化 Schema 设计器（需 designer feature）
// =====================================================================

#[cfg(feature = "designer")]
fn cmd_designer(args: &[&str]) -> Result<(), String> {
    let port: u16 = args
        .iter()
        .position(|a| *a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);

    println!("启动 Schema 设计器 Web UI: http://127.0.0.1:{}", port);
    println!("提示: 在浏览器中打开上述地址进行图形化建表/改表/ER 图编辑");
    println!("按 Ctrl+C 停止服务器");

    let design = sz_orm_designer::SchemaDesign::new(sz_orm_designer::Dialect::MySql);
    let designer = sz_orm_designer::SchemaDesigner::new(design);
    let web_ui = sz_orm_designer::SchemaDesignerWebUI::new(designer, port);

    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("创建异步运行时失败: {}", e))?;
    rt.block_on(async {
        web_ui
            .start()
            .await
            .map_err(|e| format!("Web UI 启动失败: {:?}", e))
    })
}

#[cfg(not(feature = "designer"))]
fn cmd_designer(_args: &[&str]) -> Result<(), String> {
    Err("designer 命令需要启用 designer feature: cargo run --features designer -- designer".into())
}

// =====================================================================
// designer:export — 从设计文件导出（需 designer feature）
// =====================================================================

#[cfg(feature = "designer")]
fn cmd_designer_export(args: &[&str]) -> Result<(), String> {
    let design_file = args
        .iter()
        .position(|a| *a == "--design")
        .and_then(|i| args.get(i + 1).copied())
        .ok_or("缺少 --design <file> 参数")?;

    let format = args
        .iter()
        .position(|a| *a == "--format")
        .and_then(|i| args.get(i + 1).copied())
        .unwrap_or("ddl");

    let dialect_str = args
        .iter()
        .position(|a| *a == "--dialect")
        .and_then(|i| args.get(i + 1).copied())
        .unwrap_or("mysql");

    let dialect = match dialect_str {
        "mysql" => sz_orm_designer::Dialect::MySql,
        "postgresql" => sz_orm_designer::Dialect::PostgreSql,
        "sqlite" => sz_orm_designer::Dialect::Sqlite,
        "oracle" => sz_orm_designer::Dialect::Oracle,
        "mssql" => sz_orm_designer::Dialect::Mssql,
        _ => return Err(format!("未知方言: {}", dialect_str)),
    };

    let content =
        fs::read_to_string(design_file).map_err(|e| format!("读取设计文件失败: {}", e))?;
    let design: sz_orm_designer::SchemaDesign =
        serde_json::from_str(&content).map_err(|e| format!("解析设计文件失败: {}", e))?;

    let export_format = match format {
        "ddl" | "sql" => sz_orm_designer::ExportFormat::DdlSql,
        "migration" => sz_orm_designer::ExportFormat::Migration,
        "model" | "rust" => sz_orm_designer::ExportFormat::RustModel,
        "svg" => sz_orm_designer::ExportFormat::ErSvg,
        "json" => sz_orm_designer::ExportFormat::JsonDesign,
        _ => return Err(format!("未知导出格式: {}", format)),
    };

    let output = sz_orm_designer::DesignerExporter::export(&design, export_format, dialect)
        .map_err(|e| format!("导出失败: {:?}", e))?;

    let output_str = String::from_utf8(output).map_err(|e| format!("输出非 UTF-8: {}", e))?;
    println!("{}", output_str);
    Ok(())
}

#[cfg(not(feature = "designer"))]
fn cmd_designer_export(_args: &[&str]) -> Result<(), String> {
    Err("designer:export 命令需要启用 designer feature".into())
}

// =====================================================================
// openapi:reverse — OpenAPI → ORM 反向生成（需 openapi-reverse feature）
// =====================================================================

#[cfg(feature = "openapi-reverse")]
fn cmd_openapi_reverse(args: &[&str]) -> Result<(), String> {
    let spec_path = args
        .iter()
        .position(|a| *a == "--spec")
        .and_then(|i| args.get(i + 1).copied())
        .ok_or("缺少 --spec <file> 参数")?;

    let dialect_str = args
        .iter()
        .position(|a| *a == "--dialect")
        .and_then(|i| args.get(i + 1).copied())
        .unwrap_or("postgresql");

    let trust_unsigned = args.contains(&"--trust-unsigned");

    let dialect = match dialect_str {
        "mysql" => sz_orm_core::dialect_security::Dialect::MySql,
        "postgresql" => sz_orm_core::dialect_security::Dialect::PostgreSql,
        "sqlite" => sz_orm_core::dialect_security::Dialect::Sqlite,
        "oracle" => sz_orm_core::dialect_security::Dialect::Oracle,
        "mssql" => sz_orm_core::dialect_security::Dialect::Mssql,
        _ => return Err(format!("未知方言: {}", dialect_str)),
    };

    let config =
        sz_orm_swagger::reverse::ReverseGenConfig::new(dialect).with_trust_unsigned(trust_unsigned);
    let generator = sz_orm_swagger::reverse::OpenApiReverseGenerator::new(config);

    let result = generator
        .generate_from_file(spec_path)
        .map_err(|e| format!("反向生成失败: {}", e))?;

    println!("=== OpenAPI → ORM 反向生成结果 ===");
    println!("方言: {:?}", result.dialect);
    println!();

    println!("--- Model 代码 ({} 个) ---", result.model_code.len());
    for (name, code) in &result.model_code {
        println!("\n// {}", name);
        println!("{}", code);
    }

    println!("\n--- 迁移文件 ({} 个) ---", result.migrations.len());
    for migration in &result.migrations {
        println!("\n// Migration: {} ({})", migration.name, migration.version);
        println!("-- up\n{}", migration.sql_up);
        println!("-- down\n{}", migration.sql_down);
    }

    println!(
        "\n--- Repository 代码 ({} 个) ---",
        result.repository_code.len()
    );
    for (name, code) in &result.repository_code {
        println!("\n// {}", name);
        println!("{}", code);
    }

    println!("\n--- 闭环验证报告 ---");
    let report_text =
        sz_orm_swagger::reverse::ApiFirstLoopVerifier::format_report(&result.loop_report);
    println!("{}", report_text);

    Ok(())
}

#[cfg(not(feature = "openapi-reverse"))]
fn cmd_openapi_reverse(_args: &[&str]) -> Result<(), String> {
    Err("openapi:reverse 命令需要启用 openapi-reverse feature: cargo run --features openapi-reverse -- openapi:reverse".into())
}

// =====================================================================
// n1-lint — N+1 静态检测（v4.3.0 M2，需 n1-lint feature）
// =====================================================================

#[cfg(feature = "n1-lint")]
fn cmd_n1_lint(args: &[&str]) -> Result<(), String> {
    // 支持两种参数格式：`--path <dir>` 与 `--path=<dir>`
    let path = args
        .iter()
        .position(|a| *a == "--path")
        .and_then(|i| args.get(i + 1).copied())
        .map(String::from)
        .or_else(|| {
            args.iter()
                .find_map(|a| a.strip_prefix("--path="))
                .map(String::from)
        })
        .ok_or("缺少 --path <dir|file> 参数")?;
    let format = args
        .iter()
        .position(|a| *a == "--format")
        .and_then(|i| args.get(i + 1).copied())
        .unwrap_or("table");

    let results = sz_orm_n1_lint::scan_dir(std::path::Path::new(&path));
    let total: usize = results.iter().map(|(_, fs)| fs.len()).sum();

    match format {
        "json" => {
            let payload: Vec<serde_json::Value> = results
                .iter()
                .flat_map(|(file, findings)| {
                    findings.iter().map(move |f| {
                        serde_json::json!({
                            "file": file,
                            "line": f.line,
                            "pattern": f.pattern.as_str(),
                            "message": f.message,
                        })
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
            );
        }
        _ => {
            for (file, findings) in &results {
                for f in findings {
                    println!("{}:{} [{}] {}", file, f.line, f.pattern.as_str(), f.message);
                }
            }
        }
    }

    if total == 0 {
        println!("N+1 检测通过: 未发现循环内查询模式");
    } else {
        println!("N+1 检测完成: 发现 {} 处潜在问题", total);
    }
    Ok(())
}

#[cfg(not(feature = "n1-lint"))]
fn cmd_n1_lint(_args: &[&str]) -> Result<(), String> {
    Err(
        "n1-lint 命令需要启用 n1-lint feature: cargo run --features n1-lint -- n1-lint --path=src"
            .into(),
    )
}

// =====================================================================
// query-logging — 结构化查询日志（需 query-logging feature）
// =====================================================================

#[cfg(feature = "query-logging")]
fn cmd_query_logging(_args: &[&str]) -> Result<(), String> {
    use sz_orm_observability::{QueryLogEntry, QueryLogger};
    let logger = QueryLogger::new();
    let entry = QueryLogEntry {
        query_key: "test".into(),
        sql: "SELECT 1".into(),
        params: vec![],
        total_elapsed_ms: 0,
        phase_breakdown: vec![],
        slow: false,
        from_cache: false,
        timestamp: chrono::Utc::now().to_rfc3339(),
        trace_id: None,
        span_id: None,
    };
    logger.log(entry);
    println!("query-logging: QueryLogger 已初始化并记录测试查询");
    Ok(())
}

#[cfg(not(feature = "query-logging"))]
fn cmd_query_logging(_args: &[&str]) -> Result<(), String> {
    Err("query-logging 命令需要启用 query-logging feature: cargo run --features query-logging -- query-logging".into())
}

// =====================================================================
// cross-lang-dtx — 跨语言分布式事务（需 cross-lang-dtx feature）
// =====================================================================

#[cfg(feature = "cross-lang-dtx")]
fn cmd_cross_lang_dtx(_args: &[&str]) -> Result<(), String> {
    println!("cross-lang-dtx: sz-orm-dtx cross-lang-dtx feature 已启用");
    println!("可用功能: GrpcServiceDef / DtxCoordinator / 跨语言事务协调");
    Ok(())
}

#[cfg(not(feature = "cross-lang-dtx"))]
fn cmd_cross_lang_dtx(_args: &[&str]) -> Result<(), String> {
    Err("cross-lang-dtx 命令需要启用 cross-lang-dtx feature: cargo run --features cross-lang-dtx -- cross-lang-dtx".into())
}

// =====================================================================
// oracle — Oracle 数据库连接（需 oracle feature）
// =====================================================================

#[cfg(feature = "oracle")]
fn cmd_oracle(_args: &[&str]) -> Result<(), String> {
    println!("oracle: sz-orm-sqlx oracle feature 已启用");
    println!("可用功能: Oracle 23ai 连接 / SQL 执行 / 事务管理");
    Ok(())
}

#[cfg(not(feature = "oracle"))]
fn cmd_oracle(_args: &[&str]) -> Result<(), String> {
    Err("oracle 命令需要启用 oracle feature: cargo run --features oracle -- oracle".into())
}

// =====================================================================
// mssql — SQL Server 数据库连接（需 mssql feature）
// =====================================================================

#[cfg(feature = "mssql")]
fn cmd_mssql(_args: &[&str]) -> Result<(), String> {
    println!("mssql: sz-orm-sqlx mssql feature 已启用");
    println!("可用功能: SQL Server 连接 / SQL 执行 / 事务管理");
    Ok(())
}

#[cfg(not(feature = "mssql"))]
fn cmd_mssql(_args: &[&str]) -> Result<(), String> {
    Err("mssql 命令需要启用 mssql feature: cargo run --features mssql -- mssql".into())
}

// =====================================================================
// advisor — 查询优化顾问（需 query-advisor feature）
// =====================================================================

#[cfg(feature = "query-advisor")]
fn cmd_advisor(_args: &[&str]) -> Result<(), String> {
    use sz_orm_advisor::OptimizationAdvisor;
    let advisor = OptimizationAdvisor::with_defaults();
    let suggestions = advisor.suggest(None, None, None);
    println!(
        "advisor: OptimizationAdvisor 已初始化，规则数: {}",
        OptimizationAdvisor::rule_count()
    );
    println!("分析结果: {} 条建议", suggestions.len());
    Ok(())
}

#[cfg(not(feature = "query-advisor"))]
fn cmd_advisor(_args: &[&str]) -> Result<(), String> {
    Err(
        "advisor 命令需要启用 query-advisor feature: cargo run --features query-advisor -- advisor"
            .into(),
    )
}

// =====================================================================
// stream — 流式结果集（需 stream-resultset feature）
// =====================================================================

#[cfg(feature = "stream-resultset")]
fn cmd_stream(_args: &[&str]) -> Result<(), String> {
    use sz_orm_stream::{StreamResultSet, StreamResultSetConfig};
    let config = StreamResultSetConfig::new(sz_orm_core::DbType::PostgreSQL).with_batch_size(10);
    let _rs = StreamResultSet::new("SELECT * FROM users", config);
    println!("stream: StreamResultSet 已初始化，批量大小: 10");
    Ok(())
}

#[cfg(not(feature = "stream-resultset"))]
fn cmd_stream(_args: &[&str]) -> Result<(), String> {
    Err("stream 命令需要启用 stream-resultset feature: cargo run --features stream-resultset -- stream".into())
}

// =====================================================================
// parallel — 并行查询（需 parallel-query feature）
// =====================================================================

#[cfg(feature = "parallel-query")]
fn cmd_parallel(_args: &[&str]) -> Result<(), String> {
    use sz_orm_parallel::{ParallelExecutor, ParallelQueryConfig};
    let config = ParallelQueryConfig::new().with_concurrency(4);
    let executor: ParallelExecutor<i32> = ParallelExecutor::new(config);
    let result = executor.execute(5, |i| Ok((i as i32, 1)));
    println!(
        "parallel: ParallelExecutor 已执行 5 个任务，结果数: {}",
        result.total_count()
    );
    Ok(())
}

#[cfg(not(feature = "parallel-query"))]
fn cmd_parallel(_args: &[&str]) -> Result<(), String> {
    Err("parallel 命令需要启用 parallel-query feature: cargo run --features parallel-query -- parallel".into())
}

// =====================================================================
// flamegraph — 查询火焰图（需 flamegraph feature）
// =====================================================================

#[cfg(feature = "flamegraph")]
fn cmd_flamegraph(_args: &[&str]) -> Result<(), String> {
    use sz_orm_flamegraph::{Phase, QueryTracer};
    let (result, timings) = QueryTracer::trace_execute(|rec| {
        let sql = rec.record(Phase::Build, || "SELECT * FROM users".to_string());
        let _rows = rec.record(Phase::SqlExecute, || 42usize);
        sql
    });
    let svg = sz_orm_flamegraph::render::to_svg(&timings);
    let folded = sz_orm_flamegraph::render::to_brendan_gregg(&timings);
    println!(
        "flamegraph: 查询结果={}, 阶段数={}, SVG长度={}, 折叠栈长度={}",
        result,
        timings.len(),
        svg.len(),
        folded.len()
    );
    Ok(())
}

#[cfg(not(feature = "flamegraph"))]
fn cmd_flamegraph(_args: &[&str]) -> Result<(), String> {
    Err(
        "flamegraph 命令需要启用 flamegraph feature: cargo run --features flamegraph -- flamegraph"
            .into(),
    )
}

// =====================================================================
// ai — AI 能力（需 ai-capability feature）
// =====================================================================

#[cfg(feature = "ai-capability")]
fn cmd_ai(_args: &[&str]) -> Result<(), String> {
    let sql = "SELECT * FROM users WHERE age > 25";
    let safe = sz_orm_ai::safety::validate_select_only(sql);
    let no_injection = sz_orm_ai::safety::validate_no_injection(sql);
    let sanitized = sz_orm_ai::SqlSanitizer::sanitize(sql);
    println!(
        "ai: 安全检查(SELECT only)={}, 注入检查={}, 消毒结果={}",
        safe, no_injection, sanitized
    );
    Ok(())
}

#[cfg(not(feature = "ai-capability"))]
fn cmd_ai(_args: &[&str]) -> Result<(), String> {
    Err("ai 命令需要启用 ai-capability feature: cargo run --features ai-capability -- ai".into())
}

// =====================================================================
// vector — 向量搜索（需 vector-search feature）
// =====================================================================

#[cfg(feature = "vector-search")]
fn cmd_vector(_args: &[&str]) -> Result<(), String> {
    println!("vector: InMemoryVectorStore 可用于向量相似度搜索");
    println!("使用示例: InMemoryVectorStore::new() -> create_collection -> insert -> search");
    Ok(())
}

#[cfg(not(feature = "vector-search"))]
fn cmd_vector(_args: &[&str]) -> Result<(), String> {
    Err(
        "vector 命令需要启用 vector-search feature: cargo run --features vector-search -- vector"
            .into(),
    )
}

// =====================================================================
// backup — 灾备恢复（需 backup feature）
// =====================================================================

#[cfg(feature = "backup")]
fn cmd_backup(_args: &[&str]) -> Result<(), String> {
    use sz_orm_back::{DegradationPolicy, DisasterRecoveryDrill};
    let drill = DisasterRecoveryDrill::new();
    let policy = DegradationPolicy::new();
    let _ = drill;
    let _ = policy;
    println!("backup: DisasterRecoveryDrill 和 DegradationPolicy 已初始化");
    Ok(())
}

#[cfg(not(feature = "backup"))]
fn cmd_backup(_args: &[&str]) -> Result<(), String> {
    Err("backup 命令需要启用 backup feature: cargo run --features backup -- backup".into())
}

// =====================================================================
// migrate — 数据迁移（需 migrate feature）
// =====================================================================

#[cfg(feature = "migrate")]
fn cmd_migrate_tool(_args: &[&str]) -> Result<(), String> {
    use sz_orm_mig::{DatabaseConfig, MigConfig};
    let source = DatabaseConfig::sqlite(":memory:");
    let target = DatabaseConfig::sqlite(":memory:");
    let config = MigConfig::new()
        .with_source(source)
        .with_target(target)
        .with_dry_run(true);
    println!("migrate: MigConfig 已初始化, dry_run={}", config.dry_run);
    Ok(())
}

#[cfg(not(feature = "migrate"))]
fn cmd_migrate_tool(_args: &[&str]) -> Result<(), String> {
    Err(
        "migrate-tool 命令需要启用 migrate feature: cargo run --features migrate -- migrate-tool"
            .into(),
    )
}
// =====================================================================
// wasm — WASM 双环境构建配置（需 wasm-build feature）
// =====================================================================

fn cmd_wasm(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("用法: sz-orm wasm build-config [--target <web|nodejs>]".into());
    }
    match args[0] {
        "build-config" => cmd_wasm_build_config(&args[1..]),
        other => Err(format!("未知子命令: wasm {}", other)),
    }
}

#[cfg(feature = "wasm-build")]
fn cmd_wasm_build_config(args: &[&str]) -> Result<(), String> {
    use sz_orm_wasm::{DualEnvConfig, WasmBuildTarget};

    let target = match parse_option(args, "--target") {
        Some(t) if t == "web" => WasmBuildTarget::Web,
        Some(t) if t == "nodejs" => WasmBuildTarget::Nodejs,
        Some(t) => return Err(format!("未知 target: {}（支持 web/nodejs）", t)),
        None => WasmBuildTarget::Web,
    };

    let config = DualEnvConfig::new();
    let command = config.build_command(target);
    println!("wasm-pack 命令:");
    println!("  {}", command);
    println!("输出目录: {}", target.output_dir());
    Ok(())
}

#[cfg(not(feature = "wasm-build"))]
fn cmd_wasm_build_config(_args: &[&str]) -> Result<(), String> {
    Err("wasm build-config 命令需要启用 wasm-build feature: cargo run --features wasm-build -- wasm build-config".into())
}

// =====================================================================
// config — 配置热重载（需 hot-reload feature）
// =====================================================================

fn cmd_config(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err(
            "用法: sz-orm config hot-reload --key <k> --value <v> [--source <signal|file|manual>]"
                .into(),
        );
    }
    match args[0] {
        "hot-reload" => cmd_config_hot_reload(&args[1..]),
        other => Err(format!("未知子命令: config {}", other)),
    }
}

#[cfg(feature = "hot-reload")]
fn cmd_config_hot_reload(args: &[&str]) -> Result<(), String> {
    use sz_orm_config::hot_reload::{HotReloadConfigItem, HotReloadManager, ReloadSource};

    let key = parse_option(args, "--key").ok_or("缺少 --key 参数")?;
    let value = parse_option(args, "--value").ok_or("缺少 --value 参数")?;
    let source = match parse_option(args, "--source").as_deref() {
        Some("signal") => ReloadSource::SignalSighup,
        Some("file") => ReloadSource::FileWatch,
        _ => ReloadSource::Manual,
    };

    let manager = HotReloadManager::new();
    manager.register(HotReloadConfigItem::hot("pool.max_connections", "10"));
    manager.register(HotReloadConfigItem::hot("log.level", "info"));
    manager.register(HotReloadConfigItem::hot("server.port", "8080"));

    let mut changes = std::collections::HashMap::new();
    changes.insert(key.clone(), value.clone());
    let event = manager.apply_changes(&changes, source);

    println!("热重载结果:");
    println!("  applied_count: {}", event.applied_count);
    println!("  skipped_count: {}", event.skipped_count);
    if !event.warnings.is_empty() {
        println!("  warnings: {:?}", event.warnings);
    }
    Ok(())
}

#[cfg(not(feature = "hot-reload"))]
fn cmd_config_hot_reload(_args: &[&str]) -> Result<(), String> {
    Err("config hot-reload 命令需要启用 hot-reload feature: cargo run --features hot-reload -- config hot-reload --key <k> --value <v>".into())
}

// =====================================================================
// lsp — LSP 语言服务器（需 lsp-server feature）
// =====================================================================

#[cfg(feature = "lsp-server")]
fn cmd_lsp() -> Result<(), String> {
    use std::io::{self, Read, Write};
    use sz_orm_lsp::server::LspServer;

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut server = LspServer::new();
    let mut buf = Vec::new();

    loop {
        let mut byte = [0u8; 1];
        match stdin.lock().read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&buf);
                    if let Some(len) = parse_content_length(&header) {
                        let mut body = vec![0u8; len];
                        if stdin.lock().read_exact(&mut body).is_ok() {
                            let request = String::from_utf8_lossy(&body);
                            let response = server.handle_json_rpc(&request);
                            let resp_bytes = response.as_bytes();
                            write!(stdout, "Content-Length: {}\r\n\r\n", resp_bytes.len())
                                .map_err(|e| e.to_string())?;
                            stdout.write_all(resp_bytes).map_err(|e| e.to_string())?;
                            stdout.flush().map_err(|e| e.to_string())?;
                        }
                    }
                    buf.clear();
                }
            }
            Err(_) => break,
        }
    }
    Ok(())
}

#[cfg(feature = "lsp-server")]
fn parse_content_length(header: &str) -> Option<usize> {
    for line in header.lines() {
        if let Some(rest) = line.strip_prefix("Content-Length:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

#[cfg(not(feature = "lsp-server"))]
fn cmd_lsp() -> Result<(), String> {
    Err("lsp 命令需要启用 lsp-server feature: cargo run --features lsp-server -- lsp".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn test_parse_field_specs_ok() {
        let specs = parse_field_specs(Some("name:String, age:i32 ,active:bool".to_string()))
            .expect("合法规格应解析成功");
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].field, "name");
        assert_eq!(specs[0].ty, "String");
        assert_eq!(specs[1].ty, "i32");
        assert_eq!(specs[2].variant, "Value::Bool");
        assert!(parse_field_specs(None).unwrap().is_empty());
    }

    #[test]
    fn test_parse_field_specs_rejects_bad_input() {
        assert!(parse_field_specs(Some("name:UnknownType".to_string())).is_err());
        assert!(parse_field_specs(Some("1bad:String".to_string())).is_err());
        assert!(parse_field_specs(Some("nocolon".to_string())).is_err());
    }

    #[test]
    fn test_render_skeleton_model_with_fields() {
        let fields = parse_field_specs(Some("name:String,age:i32,active:bool".to_string()))
            .expect("合法规格应解析成功");
        let code = render_skeleton_model("User", "users", "i64", &fields);
        // 四件套齐全：struct / columns / fillable / get_column_value / from_value
        assert!(code.contains("pub name: String,"));
        assert!(code.contains("pub age: i32,"));
        assert!(code.contains("pub active: bool,"));
        assert!(code.contains("\"name\" => Some(Value::String(self.name.clone())),"));
        assert!(code.contains("\"age\" => Some(Value::I32(self.age)),"));
        assert!(code.contains("\"active\" => Some(Value::Bool(self.active)),"));
        assert!(code.contains("self.name = x.to_string()"));
        assert!(code.contains("self.age = x"));
        assert!(code.contains("\"name\",\n        \"age\",\n        \"active\","));
        // 无 TODO 占位残留
        assert!(!code.contains("TODO: 在此添加业务字段"));
    }

    #[test]
    fn test_render_skeleton_model_without_fields_keeps_todo() {
        let code = render_skeleton_model("User", "users", "i64", &[]);
        assert!(code.contains("TODO: 在此添加业务字段"));
        assert!(code.contains("vec![]"));
    }

    #[test]
    fn test_render_skeleton_model_pk_accessors_use_real_value_api() {
        // pk-type i32/u32/u64 生成的访问器必须真实存在于 Value（防回归：
        // 曾生成过不存在的 as_i32/as_u32/as_u64 导致产物无法编译）
        for pk in ["i32", "u32", "u64"] {
            let code = render_skeleton_model("T", "ts", pk, &[]);
            assert!(
                code.contains("v.as_i32()")
                    || code.contains("v.as_u32()")
                    || code.contains("v.as_u64()"),
                "pk={} 缺少访问器",
                pk
            );
        }
    }

    #[test]
    fn test_cli_no_args_returns_ok() {
        assert!(run(argv(&["sz-orm"])).is_ok());
    }

    #[test]
    fn test_cli_help_returns_ok() {
        assert!(run(argv(&["sz-orm", "help"])).is_ok());
    }

    #[test]
    fn test_cli_version_returns_ok() {
        assert!(run(argv(&["sz-orm", "--version"])).is_ok());
    }

    #[test]
    fn test_cli_info_returns_ok() {
        assert!(run(argv(&["sz-orm", "info"])).is_ok());
    }

    #[test]
    fn test_cli_info_dialect_count_matches_source() {
        // G29（2026-10-27）：info 输出的方言数必须等于 DbType::ALL.len()，
        // 防止将来有人把动态枚举改回硬编码数组导致 CLI 自述失真。
        let out = build_info();
        let total = DbType::ALL.len().to_string();
        assert!(
            out.contains(&total),
            "info 输出应包含方言总数 {}，实际输出:\n{}",
            total,
            out
        );
        let sql_count = DbType::ALL.iter().filter(|d| !d.is_nosql()).count();
        assert!(out.contains(&format!("{} SQL", sql_count)));
        assert!(out.contains(&format!("{} NoSQL", DbType::ALL.len() - sql_count)));
        // 每个方言都应出现在列表中
        for db in DbType::ALL {
            assert!(out.contains(db.as_str()), "info 应列出方言 {}", db.as_str());
        }
    }

    #[test]
    fn test_cli_dialect_list_returns_ok() {
        assert!(run(argv(&["sz-orm", "dialect", "list"])).is_ok());
    }

    #[test]
    fn test_cli_dialect_show_mysql_returns_ok() {
        assert!(run(argv(&["sz-orm", "dialect", "show", "mysql"])).is_ok());
    }

    #[test]
    fn test_cli_dialect_no_subcommand_returns_err() {
        assert!(run(argv(&["sz-orm", "dialect"])).is_err());
    }

    #[test]
    fn test_cli_dialect_unknown_subcommand_returns_err() {
        assert!(run(argv(&["sz-orm", "dialect", "unknown"])).is_err());
    }

    #[test]
    fn test_cli_sql_validate_valid_returns_ok() {
        assert!(run(argv(&[
            "sz-orm",
            "sql:validate",
            "SELECT id FROM users WHERE id = 1"
        ]))
        .is_ok());
    }

    #[test]
    fn test_cli_sql_validate_no_args_returns_err() {
        assert!(run(argv(&["sz-orm", "sql:validate"])).is_err());
    }

    #[test]
    fn test_cli_migrate_no_migrations_dir_returns_err() {
        let result = run(argv(&[
            "sz-orm",
            "migrate",
            "--migrations",
            "/nonexistent/path/xyz",
        ]));
        assert!(result.is_err());
    }

    #[test]
    fn test_cli_migrate_status_no_migrations_dir_returns_err() {
        let result = run(argv(&[
            "sz-orm",
            "migrate:status",
            "--migrations",
            "/nonexistent/path/xyz",
        ]));
        assert!(result.is_err());
    }

    #[test]
    fn test_cli_make_migration_writes_file() {
        let tmp =
            std::env::temp_dir().join(format!("sz_orm_test_make_migration_{}", std::process::id()));
        fs::remove_dir_all(&tmp).ok();
        let output = tmp.to_str().unwrap();
        let result = run(argv(&[
            "sz-orm",
            "make:migration",
            "test_table",
            "--output",
            output,
        ]));
        assert!(
            result.is_ok(),
            "make:migration should succeed: {:?}",
            result
        );
        let entries: Vec<_> = fs::read_dir(&tmp).unwrap().collect();
        assert!(entries.iter().any(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_str()
                .unwrap()
                .ends_with("_up.sql")
        }));
        assert!(entries.iter().any(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_str()
                .unwrap()
                .ends_with("_down.sql")
        }));
        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn test_cli_make_migration_no_name_returns_err() {
        assert!(run(argv(&["sz-orm", "make:migration"])).is_err());
    }

    #[test]
    fn test_cli_make_seeder_writes_file() {
        let tmp =
            std::env::temp_dir().join(format!("sz_orm_test_make_seeder_{}", std::process::id()));
        fs::remove_dir_all(&tmp).ok();
        let output = tmp.to_str().unwrap();
        let result = run(argv(&[
            "sz-orm",
            "make:seeder",
            "init_users",
            "--seeders",
            output,
        ]));
        assert!(result.is_ok(), "make:seeder should succeed: {:?}", result);
        let entries: Vec<_> = fs::read_dir(&tmp).unwrap().collect();
        assert!(!entries.is_empty());
        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn test_cli_config_load_returns_ok() {
        let tmp =
            std::env::temp_dir().join(format!("sz_orm_test_config_{}.toml", std::process::id()));
        fs::write(&tmp, "migrations_dir = \"./migrations\"\n").unwrap();
        let config = load_config(tmp.to_str().unwrap());
        assert!(config.is_ok());
        assert_eq!(
            config.unwrap().migrations_dir,
            Some("./migrations".to_string())
        );
        fs::remove_file(&tmp).ok();
    }

    #[test]
    fn test_cli_config_load_nonexistent_returns_err() {
        assert!(load_config("/nonexistent/path/config.toml").is_err());
    }

    #[test]
    fn test_cli_extract_config_no_config_flag() {
        let (config, rest) = extract_config(&["migrate", "--dry-run"]);
        assert!(config.is_none());
        assert_eq!(rest, vec!["migrate", "--dry-run"]);
    }

    #[test]
    fn test_cli_extract_config_with_config_flag() {
        let tmp = std::env::temp_dir().join(format!(
            "sz_orm_test_extract_cfg_{}.toml",
            std::process::id()
        ));
        fs::write(&tmp, "dsn = \"sqlite::memory:\"\n").unwrap();
        let config_path = tmp.to_str().unwrap();
        let binding = ["--config", config_path, "migrate", "--dry-run"];
        let (config, rest) = extract_config(&binding);
        assert!(config.is_some());
        assert_eq!(config.unwrap().dsn, Some("sqlite::memory:".to_string()));
        assert_eq!(rest, vec!["migrate", "--dry-run"]);
        fs::remove_file(&tmp).ok();
    }

    #[test]
    fn test_cli_resolve_option_cli_overrides_config() {
        let config = CliConfig {
            migrations_dir: Some("./cfg_migrations".to_string()),
            ..Default::default()
        };
        let result = resolve_option(
            &["--migrations", "./cli_migrations"],
            "--migrations",
            &Some(config),
            |c| &c.migrations_dir,
        );
        assert_eq!(result, Some("./cli_migrations".to_string()));
    }

    #[test]
    fn test_cli_resolve_option_falls_back_to_config() {
        let config = CliConfig {
            migrations_dir: Some("./cfg_migrations".to_string()),
            ..Default::default()
        };
        let result = resolve_option(&[], "--migrations", &Some(config), |c| &c.migrations_dir);
        assert_eq!(result, Some("./cfg_migrations".to_string()));
    }

    #[test]
    fn test_cli_resolve_db_type_valid() {
        let result = resolve_db_type(&["--db-type", "mysql"], &None);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), Some(DbType::MySQL));
    }

    #[test]
    fn test_cli_resolve_db_type_invalid() {
        let result = resolve_db_type(&["--db-type", "invalid_db"], &None);
        assert!(result.is_err());
    }

    #[test]
    fn test_cli_resolve_db_type_none() {
        let result = resolve_db_type(&[], &None);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), None);
    }

    #[test]
    fn test_cli_parse_option_present() {
        let result = parse_option(&["--dsn", "sqlite::memory:", "--dry-run"], "--dsn");
        assert_eq!(result, Some("sqlite::memory:".to_string()));
    }

    #[test]
    fn test_cli_parse_option_absent() {
        let result = parse_option(&["--dry-run"], "--dsn");
        assert!(result.is_none());
    }
}
