# N5 文档一致性批 — README/示例 vs 实际 API 对照差异清单（2026-12-30）

- 窗口：sz-orm N5 受控单任务试跑窗（Owner 授权，阶段 3）
- session_id：`sess_f9919c50-b453-4cd8-b6b1-98786194723b`
- 范围：`README.md` / `README.zh.md` / `README.en.md` / `examples/src/bin/*` / `docs/sz-ormAPI参考.md` / `docs/sz-orm使用指南.md` / `docs/query_builder_selection_guide.md`
- 判据：README/示例代码与实际 API 对照差异清单落盘 + 可修差异修复 ≥3
- 方法：抽取 3 份 README 与 6 份核心文档全部 rust 代码块（`D:/tmp/n5audit/blocks.txt`，636 段）→ 逐符号对照 `packages/sz-orm-core`、`packages/sz-orm-query-builder` 源码签名 → `cargo check -p sz-orm-examples --bins` 全量编译验证 38 个示例。

## 一、基线（修复前）

| 项 | 结果 | 证据 |
|---|---|---|
| G25 文档代码可编译（静态） | 通过 | `python -I -X utf8 scripts/check-doc-code-compiles.py` EXIT=0；但 `DOC_FILES` 列表不含 `README.en.md`，该文件代码块处于门禁盲区 |
| G24 示例清单同步 | 通过 | `python -I -X utf8 scripts/check-examples-readme.py` EXIT=0（38 bins 全部登记） |
| examples 真编译 | 通过 | `cargo check -p sz-orm-examples --bins` EXIT=0（1m44s，38 bins 零错误） |
| G18 度量真实性 | **失败** | `scripts/check-metrics-real.py` EXIT=1：README 声称 21769 测试，实际 21820（7 处） |

## 二、差异清单

| # | 文件:行（编辑前） | 文档写法 | 实际 API（源码锚） | 判定 | 处置 |
|---|---|---|---|---|---|
| F1 | `README.en.md:202` | `.where_cond("status = 'active'")` | `where_cond` 已于 v5.0.0 移除（`query.rs:23`） | API 不存在 | 已修 |
| F2 | `README.en.md:286-287` | `.where_cond(...)` / `.or_where(...)` | 同上，均移除（`query.rs:23`；现为 `where_eq`/`or_where_eq`，`query.rs:949,1048`） | API 不存在 | 已修 |
| F3 | `README.en.md:201-205` | `.select(...)` 未解包即链式 `.where_cond(...)` | `select` 返回 `Result<Self, DbError>`（`query.rs:908`） | 编译期错误 | 已修 |
| F4 | `README.en.md:141,574` | `8 runnable examples` | 实际 38 个 bin（`ls examples/src/bin/*.rs` = 38；`README.md:986` 写 38） | 计数漂移 | 已修 |
| F5 | `README.en.md:143` | `14 documentation files` | `docs/*.md` 实际 60 份 | 计数漂移 | 已修（改描述性措辞，去脆计数） |
| F6 | `README.md:391,446,1108,1116`；`README.en.md:146` | `7 ignore items` / `7 ignored advisories` | `audit.toml` `ignore = [...]` 实际 8 条 RUSTSEC（:21,23,25,27,32,34,40,45） | 计数漂移 | 已修 |
| F7 | `README.en.md:159-164`；`README.md:467-469`；`README.zh.md:433-435` | 依赖 `sz-orm-core = "1.0"` / `"10.13"` | workspace 版本 11.0.0；crates.io 最新 11.0.0 | 版本漂移 | 已修（en 1.0→11.0；md/zh 10.13→11.0） |
| F8 | `docs/sz-ormAPI参考.md:55-57,67-70` | `select(Vec<&str>)`、`where_cond`/`or_where`、`build_* -> String` | `select -> Result<Self>`（`query.rs:908`）；`build_select/build_insert/build_update/build_delete -> (String, Vec<Value>)`（`query.rs:2117,2124,2164,2219`） | 签名错误 | 已修 |
| F9 | `docs/sz-ormAPI参考.md:914-915` | `FindWithRelated::new(...) -> Self`；`where_cond(cond)` | `new -> Result<Self, DbError>`（`find_with_related.rs:70`）；该类型无 `where` 方法（仅 order_by/order_desc/limit/offset/build，:101-138） | API 不存在 | 已修 |
| F10 | `docs/sz-ormAPI参考.md:1312` | `Db ... where_cond(col, op, v) / or_where` | `quick_query::Db` 为 `where_eq(col, Value)` / `or_where_eq`（`quick_query.rs:86,142`），无 `where_cond` | API 不存在 | 已修 |
| F11 | `docs/sz-orm使用指南.md:836-859` | `find_with_related_join(...).where_eq(...).build()`；subquery/eager 缺参 | join 返回 `Result`（:233）且无 `where_eq`；eager 5 参 + `Result<(String,String)>`（:268）；subquery 6 参 + `Result<String>`（:307） | 签名/方法错误 | 已修 |
| F12 | `docs/sz-orm使用指南.md:1150` | `build_dynamic_update(&**dialect, ...)` | 参数为 `&dyn Dialect`（`dirty_attributes.rs:238`），同文件 doc 示例用 `&*dialect` | 编译期错误 | 已修（`&**` → `&*`） |
| F13 | `docs/sz-orm使用指南.md:1960` | `User::query(&pool).where_eq("id", 1).find_one()` | `Model` trait 无 `query`（`model.rs:42-72`）；核心无 `find_one` | 门面已移除 | 已修（改 `QueryBuilder` 生成 SQL） |
| F14 | `docs/query_builder_selection_guide.md:86,135,181,217,237,259` | `User::query(&pool)...find_all()/find_one()/insert()/update()/delete()` | 门面 `Query` 11.0.0 已移除（本文档 §6.1 自述）；上述方法均不存在 | 门面已移除 | 已修（6 处全改 `QueryBuilder`/`*Query`） |
| F15 | `docs/query_builder_selection_guide.md:103-109,167-173,206-209,226-230,249-252` | `SelectQuery::columns(array)/join()/where_clause(3 参)/order_by(..., Order::Desc)/to_sql(MySql)`；`InsertQuery::into()`；`UpdateQuery::set(vec)`；`DeleteQuery::from()` | 实际为 `columns(&[&str])`（:297）、`inner_join`（:354）、`where_clause(&str)`（:597）/`where_gt(col,Value)`（:648）、`order_by(col,bool)`（:897）、`build(DbType)`（:1074）；`into_table`（:1703）、`build`（:1877）、`sets`（:1993）、`from_table`（:2304） | 签名错误 | 已修 |
| F16 | `examples/src/bin/*`（38 bins） | 示例与 API 是否漂移 | `cargo check -p sz-orm-examples --bins` EXIT=0 | 无漂移 | 无需修（实证） |
| F17 | `README.md:4,8,136`；`README.zh.md:4,8,102,991` | 声称 21769 测试 | 实测 21820（`check-metrics-real.py`） | 计数漂移 | 已修（`--fix` 自动修正 7 处，G18 转绿） |

## 三、修复明细（≥3，实为 15 类 30+ 处）

1. **README.en.md 代码块**（F1/F2/F3）：`.where_cond`/`.or_where` → `.where_eq(...)`/`.or_where_eq(...)`；`select(...)` → `select(...).expect("valid columns")`；依赖版本 `"1.0"` → `"11.0"`。与 `README.md:517-549` / `README.zh.md:466-498` 的参数化示例对齐。
2. **README.en.md 计数与元信息**（F4/F5/F6）：`8 runnable examples` ×2 → `38`；`14 documentation files` → 描述性「docs center (...)」；`7 ignored advisories` → `8`。
3. **README.md / README.zh.md**（F6/F7/F17）：audit ignore 7→8（4 处）；依赖 10.13→11.0；`check-metrics-real.py --fix` 将测试数 21769→21820（7 处）。
4. **docs/sz-ormAPI参考.md**（F8/F9/F10）：1.2 QueryBuilder 表补 `select -> Result`、`where_eq/or_where_eq`、四个 `build_* -> (String, Vec<Value>)`；2.17 FindWithRelated `new -> Result` 且删除不存在的 `where_cond` 行；2.22 Db 行 `where_cond/or_where` → `where_eq/or_where_eq`。
5. **docs/sz-orm使用指南.md**（F11/F12/F13）：`find_with_related_*` 三模式按真实签名重写（`Result` + 参数 arity + 移除不存在的 `where_eq`）；`&**dialect` → `&*dialect`；`User::query(...).find_one()` → `QueryBuilder::<User>::new(...).build_select_with_params()`。
6. **docs/query_builder_selection_guide.md**（F14/F15）：顶部加「已按现行 API 修订」说明；6 处已移除门面示例改为 `QueryBuilder<M>` 生成 SQL；5 组 `*Query` 示例改为真实签名（`build(DbType)`/`into_table`/`sets`/`from_table`/`where_gt` 等）；行为表「QueryBuilder 返回 Vec<M>」更正为 `(String, Vec<Value>)`。

## 四、验证

```
$ python -I -X utf8 scripts/check-doc-code-compiles.py
G25 文档代码可编译性检查: 通过
EXIT=0

$ python -I -X utf8 scripts/check-examples-readme.py
✅ 示例清单与 README 一致（38 个 bin 全部登记）
EXIT=0

$ python -I -X utf8 scripts/check-metrics-real.py
结果: ✅ 通过
EXIT=0

$ CARGO_TARGET_DIR=/d/cargo-target-n5-check cargo check -p sz-orm-examples --bins
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1m 44s
EXIT=0（38 bins 零错误）

$ python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py D:/www/test/鲜视达/rust/sz-orm
（见 N5 受控窗回执 §验收原文，EXIT=0）
```

## 五、未修 / 边界

- **G18 修复采用 `--fix`**：数字按门禁「禁止手写」纪律由脚本机器修正，非人工改写；修复后复跑 G18 EXIT=0。
- **`docs/query_builder_selection_guide.md` §2 能力对比表**：保留「`QueryBuilder<M>` 自动软删除/多租户/N+1」等能力性表述（属框架特性口径，非代码签名），本次仅修签名与已移除门面，未改能力表口径。
- **`docs/sz-orm与同类产品对比分析.md:279`** 仍写 `where_cond deprecated`，实为「已移除」；措辞级差异，非 API 示例，未纳入本次修复（登记备查）。
- **验收命令路径差异**：任务书命令路径 `D:/www/test/sz-orm` 本机不存在（真实仓根 `D:/www/test/鲜视达/rust/sz-orm`），按真实仓根执行同一脚本；如实登记，不改任务书。
- **examples 无漂移**：38 bins 编译全绿，示例面无需改动。

## 六、结论

差异清单落盘（本文）+ 可修差异修复 ≥3（实为 15 类、30+ 处，覆盖 README×3 / 示例 / API 参考 / 使用指南 / 选择指南）；G25/G24/G18 全绿，examples 38 bins 编译 EXIT=0。N5 判据成立。
