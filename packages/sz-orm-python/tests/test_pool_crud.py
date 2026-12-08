# P0-F01（2026-11-30 生产就绪整改）：Python 便捷 CRUD 参数绑定与标识符校验
#
# 修复前：insert/update/delete/find 直接把表名/JSON 键/where_clause 拼进 SQL，
# 且 insert/update 只生成 ? 占位符却不传参数（execute 无参数通道）。
# 修复后：
# - 表名/列名先做标识符校验，再按方言 quote；拒绝引号/分号/注释符等
#   可改变 SQL 结构的输入（注入面关闭）；
# - update/delete 的 where 参数改为 where_json 对象，逐字段生成绑定条件；
# - 值经 sz_orm_core::Value 绑定执行（不再裸拼）。
#
# 运行：pytest packages/sz-orm-python/tests/test_pool_crud.py -v

import pytest

sz_orm = pytest.importorskip("sz_orm")


def fresh_pool() -> "sz_orm.Pool":
    pool = sz_orm.Pool("sqlite")
    pool.connect("sqlite::memory:")
    return pool


# ============================================================================
# 值绑定 + 标识符 quote 行为级验证
# ============================================================================

def test_insert_binds_values_and_quotes_identifiers():
    pool = fresh_pool()
    pool.execute('CREATE TABLE "odd table" ("select" INTEGER NOT NULL)')
    assert pool.insert("odd table", '{"select": 42}') == 1
    rows = pool.query('SELECT "select" FROM "odd table"')
    assert "42" in rows


def test_update_binds_values_and_where_json():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, role TEXT)")
    assert pool.insert("users", '{"id": 1, "name": "alice", "role": "guest"}') == 1
    assert pool.insert("users", '{"id": 2, "name": "bob", "role": "guest"}') == 1
    # where_json 对象：逐字段绑定，不再接收 SQL 片段
    changed = pool.update("users", '{"role": "admin"}', '{"id": 1}')
    assert changed == 1
    rows = pool.query("SELECT name, role FROM users WHERE id = 1")
    assert "admin" in rows


def test_delete_binds_where_values_and_rejects_raw_sql():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)")
    pool.insert("users", '{"id": 1}')
    assert pool.delete("users", '{"id": 1}') == 1
    assert pool.query("SELECT id FROM users").strip() == "[]"
    # 旧 API 的裸 SQL 片段必须被拒绝（where 参数只能是 JSON 对象）
    with pytest.raises(Exception):
        pool.delete("users", "id = 1 OR 1 = 1")


def test_find_binds_where_json():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)")
    pool.insert("users", '{"id": 1, "name": "alice"}')
    rows = pool.find("users", '{"id": 1}')
    assert "alice" in rows
    # 裸 SQL 片段同样被拒绝
    with pytest.raises(Exception):
        pool.find("users", "1 = 1")


# ============================================================================
# 注入回归：恶意标识符必须被拒绝，而不是拼进 SQL
# ============================================================================

def test_insert_rejects_malicious_identifier():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)")
    with pytest.raises(Exception):
        pool.insert('users; DROP TABLE users; --', '{"id": 1}')
    # 表仍然存在（DROP 未被执行）
    assert pool.table_exists("users")


def test_update_rejects_malicious_identifier():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)")
    with pytest.raises(Exception):
        pool.update('users" ; DROP TABLE users; --', '{"id": 1}', '{"id": 1}')
    assert pool.table_exists("users")


def test_insert_rejects_injection_via_column_name():
    pool = fresh_pool()
    pool.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)")
    with pytest.raises(Exception):
        pool.insert("users", '{"id) VALUES (1); DROP TABLE users; --": 1}')
    assert pool.table_exists("users")
