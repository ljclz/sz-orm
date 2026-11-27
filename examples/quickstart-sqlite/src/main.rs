//! SZ-ORM 最小可运行示例：SQLite 内存库，无需安装任何数据库。
//!
//! 运行：`cargo run -p quickstart-sqlite`

use std::sync::Arc;

use sz_orm_core::{Pool, PoolConfigBuilder};
use sz_orm_sqlx::{SqlitePoolHandle, SqlxSqliteConnectionFactory};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. 连接池（SQLite 内存库，进程退出即销毁）
    let handle = SqlitePoolHandle::connect("sqlite::memory:").await?;
    let factory = Arc::new(SqlxSqliteConnectionFactory::new(Arc::new(handle)));
    let config = PoolConfigBuilder::new().max_size(5).build()?;
    let pool = Pool::new(config, factory)?;

    // 2. 建表并写入
    {
        let mut conn = pool.acquire().await?;
        conn.execute(
            "CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL)",
        )
        .await?;
        conn.execute("INSERT INTO users (name) VALUES ('Alice'), ('Bob')")
            .await?;
    }

    // 3. 查询并打印
    {
        let mut conn = pool.acquire().await?;
        let rows = conn.query("SELECT id, name FROM users ORDER BY id").await?;
        for (i, row) in rows.iter().enumerate() {
            println!("[{i}] id={:?} name={:?}", row.get("id"), row.get("name"));
        }
    }

    Ok(())
}
