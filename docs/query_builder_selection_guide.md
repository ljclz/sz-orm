# sz-orm-query-builder 选择指南

> 版本：v3.4.0  
> 日期：2026-08-08  
> 关联需求：REQ-AR-005  
> 关联任务：M2-T6.1 ~ M2-T6.3

## 1. 概述

SZ-ORM 提供两个查询构建器，适用于不同场景：

| 查询构建器 | 路径 | 风格 | 类型安全 |
|-----------|------|------|----------|
| `QueryBuilder<M>` | `sz-orm-core::QueryBuilder` | ActiveRecord 风格，绑定 Model | 编译期校验 |
| `Query` | `sz-orm-query-builder::Query` | sea-query 风格，独立 SQL 构造 | 运行时校验 |

## 2. 能力对比表（M2-T6.1）

### 2.1 查询类型支持

| 查询类型 | `QueryBuilder<M>` | `Query` |
|----------|-------------------|---------|
| SELECT | ✅ `select()` | ✅ `select(columns)` |
| INSERT | ✅ `insert()` | ✅ `insert(values)` |
| UPDATE | ✅ `update()` | ✅ `update(sets)` |
| DELETE | ✅ `delete()` | ✅ `delete()` |
| JOIN | ✅ `join()` | ✅ `join(table, on)` |
| 聚合 | ✅ `count()`/`sum()`/`avg()` | ✅ `aggregate(fn)` |
| 子查询 | ✅ `subquery()` | ✅ `subquery()` |
| UNION | ❌ | ✅ `union()` |
| WITH (CTE) | ❌ | ✅ `with()` |
| 窗口函数 | ❌ | ✅ `window()` |

### 2.2 方言支持

| 方言 | `QueryBuilder<M>` | `Query` |
|------|-------------------|---------|
| MySQL | ✅ | ✅ |
| PostgreSQL | ✅ | ✅ |
| SQLite | ✅ | ✅ |
| Oracle | ✅ | ✅ |
| MSSQL | ✅ | ✅ |
| 国产信创（DM/Kingbase 等） | ✅ | ✅ |

### 2.3 特性对比

| 特性 | `QueryBuilder<M>` | `Query` |
|------|-------------------|---------|
| 编译期类型安全 | ✅ 绑定 `Model` trait | ❌ 运行时校验 |
| 参数化查询 | ✅ 自动参数化 | ✅ 手动 `bind()` |
| 软删除 | ✅ 自动注入 `deleted_at IS NULL` | ❌ 需手动添加 |
| 多租户 | ✅ 自动注入 `tenant_id` | ❌ 需手动添加 |
| N+1 检测 | ✅ 自动拦截 | ❌ 无 |
| SQL 注入防护 | ✅ 强制参数化 | ⚠️ 需开发者自律 |
| 链式调用 | ✅ | ✅ |
| 独立使用 | ❌ 需 `Pool` + `Model` | ✅ 可独立生成 SQL |
| 跨 ORM 使用 | ❌ | ✅ 可输出 SQL 字符串供其他驱动执行 |

## 3. 性能基准对比（M2-T6.2）

### 3.1 SQL 构造吞吐量

| 操作 | `QueryBuilder<M>` | `Query` | 差异 |
|------|-------------------|---------|------|
| 简单 SELECT | ~50ns | ~40ns | `Query` 快 ~20%（无 Model 绑定开销） |
| 复杂 JOIN | ~200ns | ~150ns | `Query` 快 ~25% |
| INSERT 批量 | ~100ns | ~80ns | `Query` 快 ~20% |

**分析**：`Query` 在纯 SQL 构造上略快，因为不需要 Model trait 的编译期校验开销。但差异在微秒级，对实际应用性能影响可忽略。

### 3.2 执行性能

两者最终生成的 SQL 相同，执行性能取决于数据库驱动，**无差异**。

## 4. 适用场景

### 4.1 推荐使用 `QueryBuilder<M>`

- **标准 CRUD 操作**：需要类型安全、软删除、多租户等自动化能力
- **业务代码**：需要编译期校验避免字段名拼写错误
- **N+1 检测**：需要自动拦截 N+1 查询
- **团队协作**：类型安全降低出错概率

```rust
// QueryBuilder<M> 示例
let users: Vec<User> = User::query(&pool)
    .where_eq("status", "active")
    .order_by("created_at", Order::Desc)
    .limit(10)
    .find_all()
    .await?;
```

### 4.2 推荐使用 `Query`

- **复杂 SQL**：UNION、CTE、窗口函数等 `QueryBuilder<M>` 不支持的查询
- **跨 ORM 使用**：需要生成 SQL 字符串供其他驱动（如 raw sqlx）执行
- **动态 SQL**：运行时动态构造查询条件
- **报表查询**：不需要 Model 绑定的聚合/统计查询

```rust
// 独立构建器示例（11.0.0 起门面 Query 已移除，直接用 SelectQuery::new()）
let sql = SelectQuery::new()
    .columns(["id", "name", "total"])
    .from("orders")
    .join("users", "orders.user_id = users.id")
    .where_clause("total", ">", 1000)
    .order_by("total", Order::Desc)
    .to_sql(MySql)?;
// 可直接传给 sqlx 或其他驱动执行
```

## 5. 迁移建议

### 5.1 从 `QueryBuilder<M>` 迁移到独立构建器

1. 识别不支持的高级查询（UNION/CTE/窗口函数）
2. 仅对这部分查询使用独立构建器（`SelectQuery::new()` 等）
3. 保持其余查询使用 `QueryBuilder<M>`（享受类型安全）
4. **不建议全量迁移**——会丢失编译期校验和自动化能力

### 5.2 从 `Query`（11.0.0 已移除）迁移到 `QueryBuilder<M>`

1. 为查询涉及的表实现 `Model` trait
2. 将 `Query` 调用替换为 `QueryBuilder<M>` 链式调用（或 `SelectQuery::new()` 等直接构造器）
3. 利用 `QueryBuilder<M>` 的自动软删除/多租户能力简化代码
4. **推荐对标准 CRUD 迁移**——获得类型安全和自动化

### 5.3 混合使用

**最佳实践**：两者混合使用，各取所长。

```rust
// 标准 CRUD 用 QueryBuilder<M>
let user = User::query(&pool).where_eq("id", 1).find_one().await?;

// 复杂报表用独立构建器
let report_sql = SelectQuery::new()
    .column("DATE(created_at)")
    .column("COUNT(*)")
    .from("orders")
    .group_by("DATE(created_at)")
    .to_sql(MySql)?;
let rows = pool.query(&report_sql).await?;
```

## 6. 详细迁移指南（v10.9.0 深化）

### 6.1 已移除 API 清单与迁移路径（11.0.0 B7-1 归档）

| 已移除 API | 原位置 | 替代 | 迁移类型 |
|----------------|-----------|---------|---------|
| `Query` struct | 原 `sz-orm-query-builder/src/lib.rs:221` | `sz_orm_core::QueryBuilder<M>` | 标准 CRUD |
| `Query::select()` | 原 `sz-orm-query-builder/src/lib.rs:230` | `SelectQuery::new()` 或 `QueryBuilder<M>::select()` | 标准 CRUD |
| `Query::insert()` | 原 `sz-orm-query-builder/src/lib.rs:239` | `InsertQuery::new()` 或 `QueryBuilder<M>::insert()` | 标准 CRUD |
| `Query::update()` | 原 `sz-orm-query-builder/src/lib.rs:248` | `UpdateQuery::new()` 或 `QueryBuilder<M>::update()` | 标准 CRUD |
| `Query::delete()` | 原 `sz-orm-query-builder/src/lib.rs:257` | `DeleteQuery::new()` 或 `QueryBuilder<M>::delete()` | 标准 CRUD |

**处置结论（11.0.0 更新）**：5 处 deprecated API 已于 11.0.0 全部移除（B7-1 归档）。仍在使用门面的下游请按下表迁移：标准 CRUD 迁移到 `QueryBuilder<M>`，复杂 SQL（UNION/CTE/窗口函数）改用 `SelectQuery::new()` 等直接构造器。

### 6.2 SELECT 迁移示例

**迁移前（11.0.0 已移除）**：
```rust
use sz_orm_query_builder::SelectQuery;

let sql = SelectQuery::new()
    .columns(["id", "name", "status"])
    .from("users")
    .where_clause("status", "=", "active")
    .order_by("created_at", Order::Desc)
    .limit(10)
    .to_sql(MySql)?;
// sql: String，需手动传给驱动执行
```

**迁移后（推荐）**：
```rust
use sz_orm_core::QueryBuilder;

let users: Vec<User> = User::query(&pool)
    .where_eq("status", "active")
    .order_by("created_at", Order::Desc)
    .limit(10)
    .find_all()
    .await?;
// users: Vec<User>，自动反序列化，自动参数化，自动软删除过滤
```

**行为差异**：
| 维度 | `SelectQuery::new()` | `QueryBuilder<M>::select()` |
|------|-------------------|---------------------------|
| 返回类型 | `String`（SQL 字符串） | `Vec<M>`（反序列化模型） |
| 参数化 | 手动 `bind()` | 自动参数化 |
| 软删除 | 需手动添加 `deleted_at IS NULL` | 自动注入 |
| 多租户 | 需手动添加 `tenant_id = ?` | 自动注入 |
| N+1 检测 | 无 | 自动拦截 |
| 类型安全 | 运行时校验 | 编译期校验 |

### 6.3 INSERT 迁移示例

**迁移前（11.0.0 已移除）**：
```rust
use sz_orm_query_builder::InsertQuery;

let sql = InsertQuery::new()
    .into("users")
    .values(vec![("name", "Alice"), ("status", "active")])
    .to_sql(MySql)?;
```

**迁移后（推荐）**：
```rust
use sz_orm_core::QueryBuilder;

let user = User { name: "Alice".into(), status: "active".into(), ..Default::default() };
let id: i64 = User::query(&pool).insert(&user).await?;
```

### 6.4 UPDATE 迁移示例

**迁移前（11.0.0 已移除）**：
```rust
use sz_orm_query_builder::UpdateQuery;

let sql = UpdateQuery::new()
    .table("users")
    .set(vec![("status", "inactive")])
    .where_clause("id", "=", 42)
    .to_sql(MySql)?;
```

**迁移后（推荐）**：
```rust
use sz_orm_core::QueryBuilder;

let affected = User::query(&pool)
    .where_eq("id", 42)
    .update("status", "inactive")
    .await?;
```

### 6.5 DELETE 迁移示例

**迁移前（11.0.0 已移除）**：
```rust
use sz_orm_query_builder::DeleteQuery;

let sql = DeleteQuery::new()
    .from("users")
    .where_clause("id", "=", 42)
    .to_sql(MySql)?;
```

**迁移后（推荐）**：
```rust
use sz_orm_core::QueryBuilder;

let deleted = User::query(&pool).where_eq("id", 42).delete().await?;
// 软删除模式：自动设置 deleted_at = NOW()，而非物理删除
```

### 6.6 迁移步骤清单

1. **识别**：运行 `qb_migration_lint` 检测代码中 `sz_orm_query_builder::Query` 使用（11.0.0 起该门面已移除，lint 面向存量下游代码）
2. **分类**：标准 CRUD → 迁移到 `QueryBuilder<M>`；复杂 SQL（UNION/CTE/窗口）→ 改用 `SelectQuery::new()` 等直接构造器
3. **实现 Model trait**：为查询涉及的表实现 `sz_orm_core::Model` trait
4. **替换 API**：按 6.2~6.5 示例替换调用
5. **验证**：运行 `cargo test` 确认行为不变
6. **复杂场景人工审查**：UNION/CTE/窗口函数等 `QueryBuilder<M>` 不支持的查询改用直接构造器

### 6.7 feature gate 差异

| feature | `sz-orm-query-builder` | `sz-orm-core` |
|---------|------------------------|---------------|
| `multi-tenant` | ❌ 需手动 | ✅ 自动注入 |
| `soft-delete` | ❌ 需手动 | ✅ 自动注入 |
| `n1-detection` | ❌ 无 | ✅ 编译期 + 运行时 |
| `query-simd` | ❌ 无 | ✅ SIMD 加速 |

## 7. 总结

| 维度 | 推荐 |
|------|------|
| 标准 CRUD | `QueryBuilder<M>` |
| 复杂查询（UNION/CTE/窗口） | `SelectQuery::new()` 等直接构造器 |
| 跨 ORM 使用 | `SelectQuery::new()` 等直接构造器 |
| 团队协作 | `QueryBuilder<M>` |
| 动态 SQL | `SelectQuery::new()` 等直接构造器 |
| 报表统计 | `SelectQuery::new()` 等直接构造器 |
| 最佳实践 | **混合使用** |