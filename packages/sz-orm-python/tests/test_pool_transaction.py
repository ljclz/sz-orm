# P0-F07（2026-11-30 生产就绪整改）：Python legacy 事务 API 收敛 + 真实事务 Drop/错误路径加固
#
# 修复前：begin/commit/rollback_transaction 每次重新 acquire 连接，无法保证
# 同一连接（破坏原子性）；commit/rollback 在命令执行前就 take() 连接，失败路径
# 状态不一致；Drop 不回滚，未提交数据可能随连接回池泄漏。
# 修复后：四个 legacy bool 入口统一失败并指向 Pool.create_transaction()；
# PyTransaction 提交/回滚失败保留连接与 active 状态；Drop 显式回滚并等待完成。
#
# 运行：pytest packages/sz-orm-python/tests/test_pool_transaction.py -v

import pytest

sz_orm = pytest.importorskip("sz_orm")


def fresh_pool() -> "sz_orm.Pool":
    pool = sz_orm.Pool("sqlite")
    pool.connect("sqlite::memory:")
    return pool


# ============================================================================
# legacy bool API 必须显式失败并指向真实事务 API
# ============================================================================

def test_legacy_transaction_api_fails_explicitly():
    pool = fresh_pool()
    with pytest.raises(RuntimeError, match="create_transaction"):
        pool.begin_transaction()


def test_legacy_commit_rollback_execute_also_fail_explicitly():
    pool = fresh_pool()
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    with pytest.raises(RuntimeError, match="create_transaction"):
        pool.commit_transaction()
    with pytest.raises(RuntimeError, match="create_transaction"):
        pool.rollback_transaction()
    with pytest.raises(RuntimeError, match="create_transaction"):
        pool.execute_transaction("INSERT INTO t (id) VALUES (1)")
    # legacy 入口拒绝后，不得有任何数据被写入
    assert pool.query("SELECT * FROM t").strip() == "[]"


# ============================================================================
# 真实事务 API（create_transaction）：单连接原子性
# ============================================================================

def test_transaction_is_atomic_on_single_connection():
    pool = fresh_pool()
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    tx = pool.create_transaction()
    tx.execute("INSERT INTO t (id) VALUES (1)")
    tx.rollback()
    assert pool.query("SELECT * FROM t").strip() == "[]"


def test_transaction_commit_persists():
    pool = fresh_pool()
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    tx = pool.create_transaction()
    tx.execute("INSERT INTO t (id) VALUES (1)")
    assert tx.commit()
    assert '"I64":1' in pool.query("SELECT COUNT(*) AS cnt FROM t")


# ============================================================================
# Drop 语义：未 commit/rollback 的对象被 GC 时必须显式回滚并等待完成
# ============================================================================

def test_drop_without_commit_rolls_back_and_hides_insert():
    pool = fresh_pool()
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    tx = pool.create_transaction()
    tx.execute("INSERT INTO t (id) VALUES (1)")
    del tx  # Drop 兜底：必须回滚并等待完成，随后立即可见性查询不得看到该行
    assert pool.query("SELECT * FROM t").strip() == "[]"


# ============================================================================
# 错误路径：commit 失败必须显式暴露，连接/状态不得静默丢失
# ============================================================================

def test_commit_failure_surfaces_and_state_stays_consistent():
    pool = fresh_pool()
    pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
    tx = pool.create_transaction()
    tx.execute("INSERT INTO t (id) VALUES (1)")
    tx.execute("COMMIT")  # 手动提交真实事务（模拟状态已推进）
    # 二次 COMMIT：sqlite "cannot commit - no transaction is active" → 必须报错
    with pytest.raises(Exception):
        tx.commit()
    # 错误显式暴露：无活动事务时 rollback 同样报错，不得静默返回成功
    with pytest.raises(Exception):
        tx.rollback()
    del tx  # Drop 兜底不得 panic
    # 已提交数据仍然可见
    assert '"I64":1' in pool.query("SELECT COUNT(*) AS cnt FROM t")
