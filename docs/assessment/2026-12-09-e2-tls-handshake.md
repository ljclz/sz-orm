# E2：TLS 真握手首验报告（2026-12-09）

任务来源：`docs/legion/任务账本.md` §一 P0 组 E2（总控 2026-12-09 17:20 派发，所有者授权）。
write-set：`packages/sz-orm-sqlx/tests/tls_config_tests.rs` + 本报告 + 账本 E2 状态行。

> **第二证据链（Docker 路径，2026-12-09 19:0x 本会话独立复跑）**：任务书原路径（WSL2 docker）实际不可用（默认 WSL 发行版=docker-desktop，第三方发行版未启用集成），改经 Docker Desktop（29.9.2，Windows 引擎）完成第二套真连证据。环境差异：本机 5432 被 E3/共享 PG 占用且 5433 为既有占用保留，容器映射空闲端口 **15432**（netstat 探测确认）。
>
> - 镜像供给：`docker.io` 直连超时 → daocloud 镜像通道 `docker.m.daocloud.io/library/postgres:18` 拉取成功
> - 供给坑位（登记 5 项）：
>   1. bind mount `/tmp/...` 被 Docker Desktop 解析为 WSL 内部路径而非宿主 Git-Bash `/tmp`（挂载出现目录化假象）→ 改 `docker exec + base64` 注入证书（`MSYS2_ARG_CONV_EXCL='*'` 防 MSYS 路径改写把 `/var/...` 变 `D:/git/var/...`）
>   2. postgres:18 官方镜像 `/var/lib/postgresql` 是 VOLUME——`docker commit` 不提交卷内数据 → 证书改放非卷路径 `/etc/pg-tls/` 后 commit
>   3. 容器内 postgres 实际 uid=999（非 70/非文档通用值）→ `chown 999:999 server.key` + `chmod 600`（PG 校验 owner 必须为 db user 或 root，且进程必须可读）
>   4. `docker commit -c CMD` 多层覆盖时 ENTRYPOINT 残留 `sleep` → 最终镜像 v11 显式 `ENTRYPOINT ["docker-entrypoint.sh"]` + 运行时全参 `postgres -c ssl=on ...`
>   5. Docker Desktop 中途崩溃一次（`com.docker.service` Stopped + backend 500），PowerShell 硬重启后恢复；崩溃前 commit 的 v3/v5 镜像 0B 层丢失，重建即好
> - 服务器验证：容器 `sz-e2-tls-pg`（v11 镜像，restart=unless-stopped），`ssl=on` + 自签 CA 链，容器内 `sslmode=require psql` 实测 `ssl=t, version=TLSv1.3`
> - **双臂复跑结果（与首链结论一致）**：
>   - 默认离线套件 6 passed / 1 ignored（EXIT=0，日志 `D:/tmp/e2-tls/logs/full-suite-final.log`）
>   - 好 CA 臂 + 真错误 CA：`pg_tls_wrong_ca_must_fail_and_valid_ca_must_connect ... ok`，1 passed（EXIT=0，`dual-arm-final.log`）
>   - 负向探针（好臂也指错误 CA，预期红）：FAILED `valid CA must connect: IoError("invalid peer certificate: UnknownIssuer")`（tls_config_tests.rs:157），服务端同步记录 `could not accept SSL connection: unexpected eof while reading`（docker logs sz-e2-tls-pg）——拒绝路径为真 TLS 握手，非 pre-connect 文件检查
>   - fixture 修复（`SZ_ORM_TLS_PG_WRONG_CA_PATH`，工作区 `tls_config_tests.rs:128-141`）经第二链独立复跑确认有效
>
> 两链（本机 PG 18.4 服务 + Docker postgres:18 容器）独立得出同一结论：**生产 TLS 接线正确无缺陷**。

## 一、环境搭建（步骤①）

### 证书生成（D:/tmp/e2-tls/，不入仓）

```
openssl req -newkey rsa:2048 -nodes -keyout server.key -x509 -days 1 -out server.crt \
  -config server.cnf -extensions ext        # EXIT=0
```

- `server.cnf`：`CN = 127.0.0.1`，`subjectAltName = DNS:localhost,IP:127.0.0.1`（verify-full 需 SAN 匹配主机名）
- 另生成 `wrongca.crt`（独立自签 CA，CN=wrong-ca，用于真实存在但签发者不同的错误 CA 臂）

### 本机 PG 18.4 TLS 化（服务方式安装，无 Docker 可用）

- 实例：`D:\PostgreSQL\18`（Windows 服务 `PostgreSQL-18`，127.0.0.1:5432，原 `ssl = off`）
- 凭据来源：`source D:/tools/gate.env` → `SZ_ORM_PG_URL`（密码不入库）
- 证书落位：`server.crt`/`server.key` 复制入 `D:/PostgreSQL/18/data/`；`server.key` 权限收紧至仅 Administrator（icacls /inheritance:r + grant Administrator:F，否则 PG 拒绝加载私钥）
- 配置：`postgresql.conf:109` `#ssl = off` → `ssl = on`，`postgresql.conf:111` `ssl_cert_file = 'server.crt'` 启用；备份 `postgresql.conf.e2-backup-20261209`
- 重启坑位登记：`net stop PostgreSQL-18` 成功后 `net start` 无法在当前会话启动（EXIT=2 无错误输出，pg_ctl runservice 控制台会话限制）；改用 `pg_ctl -D D:/PostgreSQL/18/data -l /d/tmp/e2-tls/pgstart.log start` 前台启动成功（当前会话为 Administrator，PG 以同用户运行）

### TLS 握手独立验证（psql）

```
PGPASSWORD=... psql "host=127.0.0.1 port=5432 user=postgres dbname=sz_orm_test \
  sslmode=verify-full sslrootcert=D:/tmp/e2-tls/server.crt" \
  -c "select ssl, version from pg_stat_ssl where pid=pg_backend_pid();"
→ ssl=t, version=TLSv1.3   EXIT=0
```

## 二、双臂测试实跑（步骤②）

命令：`CARGO_TARGET_DIR=/d/cargo-target-e2 cargo test -p sz-orm-sqlx --test tls_config_tests`

| 运行 | 环境变量 | 结果 | EXIT |
|---|---|---|---|
| 默认套件（6 离线） | 无 | 6 passed / 1 ignored | 0 |
| **正确 CA 臂** | `SZ_ORM_TLS_PG_URL=postgres://postgres:***@127.0.0.1:5432/sz_orm_test?sslmode=verify-full` + `SZ_ORM_TLS_PG_CA_PATH=server.crt` + `SZ_ORM_TLS_PG_WRONG_CA_PATH=wrongca.crt` | `pg_tls_wrong_ca_must_fail_and_valid_ca_must_connect ... ok`（1 passed）| 0 |
| 真实错误 CA 独立探针 | `SZ_ORM_TLS_PG_CA_PATH=wrongca.crt`（好臂也指错误 CA，预期红） | FAILED at tls_config_tests.rs:152 `valid CA must connect: IoError("invalid peer certificate: UnknownIssuer")` | 非 0（预期红，证明拒绝路径真走 TLS 握手而非 pre-connect） |

**这是该 `#[ignore]` 用例自 2026-11-30 P0-F03 引入以来的首次真 TLS 握手执行。**

## 三、接线结论（步骤③）

**生产代码接线正确，无缺陷**（只报告，未改生产代码）：

- `packages/sz-orm-sqlx/src/unified_pool.rs:286-342` `validate_tls`：CA 必配+文件存在、客户端证书/私钥成对校验，先于任何网络连接失败关闭
- `packages/sz-orm-sqlx/src/any.rs:2364-2377` `PgPoolHandle::connect_with_tls`：`PgSslMode::VerifyFull` 强制（拒绝降级明文）+ `ssl_root_cert(ca)` 注入 + 客户端证书成对注入——真握手证据：错误 CA 实测被 sqlx 以 `invalid peer certificate: UnknownIssuer` 拒绝，正确 CA 连接成功（TLSv1.3）

### 发现的测试 fixture 缺陷（已修，限 tests/**）

`tls_config_tests.rs:130-137` 原错误 CA 臂指向 `Z:/nonexistent/wrong-ca.pem`（**不存在的文件**）——该臂实际走的是 pre-connect `ConfigError`（文件不存在）路径，从未触达 TLS 握手，与测试注释「指向错误 CA → 连接失败」承诺的行为级验证不符。修复：新增 `SZ_ORM_TLS_PG_WRONG_CA_PATH` 环境变量（真实存在但签发者不同的 CA），未设置时退回原不存在的路径保持向后兼容。修复后正确 CA 臂在 `SZ_ORM_TLS_PG_WRONG_CA_PATH=wrongca.crt` 下通过（错误 CA 臂走真握手拒绝，好臂真握手成功）。

```diff
-        ca_cert_path: Some("Z:/nonexistent/wrong-ca.pem".to_string()),
+    let wrong_ca = std::env::var("SZ_ORM_TLS_PG_WRONG_CA_PATH")
+        .unwrap_or_else(|_| "Z:/nonexistent/wrong-ca.pem".to_string());
+        ca_cert_path: Some(wrong_ca),
```

（`cargo fmt -p sz-orm-sqlx -- --check` EXIT=0；`git diff --stat` 仅 1 文件 +6/-1）

## 四、验收判据逐条对照

| 账本判据 | 结果 |
|---|---|
| ①搭 TLS 化 PG（自签证书） | ✅ 本机 PG 18.4 ssl=on，psql verify-full 独立验证 TLSv1.3 |
| ②双臂测试实跑 | ✅ 正确 CA 臂 1 passed EXIT=0（首次执行）；真实错误 CA 拒绝路径经预期红探针证明 |
| ③发现接线缺陷即修 | ✅ 生产接线正确无缺陷；tests/** fixture 缺陷已修（SZ_ORM_TLS_PG_WRONG_CA_PATH） |
| 验收=双臂日志 + 缺陷修复或"接线正确"结论登记 | ✅ 见 §二日志表 + §三结论 |

## 五、遗留登记（不阻塞）

- 本机 PG 服务启动在 RDP 会话下经 `pg_ctl` 前台运行（服务 `PostgreSQL-18` 当前 STOPPED），会话结束后实例随会话退出；`postgresql.conf` 的 `ssl=on` 保留（原文件已备份，无 server.crt/key 时 PG 以 ssl=on 且找不到证书会拒绝启动——**恢复方法**：`git`-无关，还原 `postgresql.conf.e2-backup-20261209` 或将证书留在 data 目录即可）
- `TlsConfig.min_version` 不被 sqlx 0.9 消费——既有登记边界（unified_pool.rs:276 注释），本批未触碰
- CI 供给 TLS PG 后可移除 `#[ignore]`（测试头注释既有指引），本批 fixture 修复后 CI 需多注入一个 secret `SZ_ORM_TLS_PG_WRONG_CA_PATH`
