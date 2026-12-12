# ForgeStore Unix socket v1

Qt 和独立客户端使用同一个每用户 ForgeStore 服务。服务加载与验证签名目录、检查安装后端、管理 SQLite 队列并执行作业。客户端读取快照和提交动作。 [Rust 契约](../crates/forge-store-core/src/service_api.rs) · [Rust 客户端](../crates/forge-store-core/src/store_client.rs)

## 路径与授权

Linux 产品入口是 `${XDG_RUNTIME_DIR}/forge-store/store.sock`，其中 `XDG_RUNTIME_DIR` 是绝对路径。服务目录权限为 `0700`，socket 权限为 `0600`。每条连接先以 Linux `SO_PEERCRED` 检查实际对端 UID，只有与服务有效 UID 相同的进程可以读取或写入。文件权限拒绝发生在连接阶段。能连接但 UID 不同的对端会在读取请求前被关闭，客户端收到 EOF 或连接错误。独立 Rust 客户端还检查服务端的 UID 与自身一致。服务以状态目录上的锁保护单一写入进程。

授权粒度是运行该服务的本地账户。该账户下的 Qt、CLI 和其他集成进程享有相同的目录、状态和作业操作。服务决定应用、配方、制品、安装路径和平台后端。请求可传应用 ID、作业 ID 和枚举动作。

## 请求与响应

每条连接发送一行 UTF-8 JSON，以 LF 结尾。服务回复一行后关闭。请求上限为 4096 字节，响应上限为 1 MiB，均含 LF。`schemaVersion` 是整数 `1`。`requestId` 与 `jobId` 含 1–64 个 ASCII 字母、数字、下划线、点或连字符。`appId` 含 1–64 个 ASCII 小写字母、数字、点或连字符。顶层及操作负载使用封闭字段，重复字段、未知动作和非对象负载会被拒绝。成功响应回显 `requestId`。

| `operation` | `payload` | `result` |
| --- | --- | --- |
| `snapshot` | `{}` | `StoreSnapshot`，包含签名目录和当前状态 |
| `enqueue` | `{"appId":"ipc-fixture","action":"install"}` | `{"jobId":"<新 ID>"}` |
| `cancel` | `{"jobId":"<现有 ID>"}` | `{"jobId":"<现有 ID>"}` |
| `retry` | `{"jobId":"<原 ID>"}` | `{"jobId":"<新 ID>"}` |

下面是一条入队请求及其回执。

```json
{"schemaVersion":1,"requestId":"client-7","operation":"enqueue","payload":{"appId":"ipc-fixture","action":"install"}}
{"schemaVersion":1,"requestId":"client-7","ok":true,"result":{"jobId":"d305e8c0-2426-45ce-b847-615510dafca2"}}
```

`StoreSnapshot` 的字段如下。

| 字段 | 类型与含义 |
| --- | --- |
| `catalogue` | `Catalog`，含 `schemaVersion: 1` 和 `entries`。条目沿用已签名目录的数据类型。 [目录结构](../crates/forge-store-core/src/catalogue.rs) |
| `jobs` | 作业数组。元素有 `id`、`appId`、`backend`、`action`、`state`、`detail`。`detail` 可为 `null`，服务限制为 512 UTF-8 字节。保留全部活动作业，空余位置补近期历史至 64 条，最终按入队顺序显示。 |
| `jobsHasMore` | 布尔值，表示仍有较早的终态历史。旧 v1 响应省略此字段时按 `false` 读取。 |
| `installed` | 安装记录数组。元素有 `appId`、`backend`、`version`、`canRollback`。 |
| `backends` | 以 `compatforge`、`flatpak`、`forgePackage` 为键。每项有布尔值 `available` 和字符串 `reason`。作业及安装记录的原生包后端枚举拼写为 `forge-package`。 |

动作有 `install`、`update`、`uninstall`、`rollback`。Flatpak 不提供回滚，ForgeOS 原生包不提供卸载。排队中的作业可直接取消，运行中的可取消作业先转为 `cancelling`。运行中的 ForgeOS 原生包事务拒绝取消。其他终态为 `succeeded`、`failed`、`cancelled`、`interrupted`。`retry` 适用于 `failed`、`cancelled` 或 `interrupted`，旧 ID 和历史保留。每个应用同时只有一个活动作业。

写操作回执表示服务接受操作。客户端继续读取 `snapshot` 确认终态。`requestId` 用于响应关联。遇到连接中断或超时时，先重连读取快照核对结果，再决定是否发起写操作。

错误响应含 `ok:false` 和 `error`。下面的响应对应一次可关联的未知版本请求。

```json
{"schemaVersion":1,"requestId":"client-7","ok":false,"error":{"code":"unsupported-version","message":"Store supports schemaVersion 1"}}
```

| 错误代码 | 含义 |
| --- | --- |
| `unsupported-version` | 可关联的请求使用了其他版本，未进入业务操作。 |
| `invalid-request` | 帧、字段或操作无效，响应 `requestId` 为 `invalid`。 |
| `not-found` | 入队的应用不在签名目录，或取消的作业 ID 不存在。 |
| `conflict` | 应用已有活动作业，或作业当前状态拒绝取消、重试。 |
| `unsupported` | 后端拒绝该类动作，或原生包事务已开始。 |
| `storage`、`internal` | 获取状态或处理作业时存储不可用。 |
| `snapshot-too-large` | 响应超过 v1 的帧上限。 |

## 独立客户端

构建同一工作区中的服务与 CLI。已有服务运行时可以直接读取目录和状态。

```sh
cargo build --locked -p forge-store-core --bin forge-store-service --bin forge-store-ctl
target/debug/forge-store-ctl catalogue
target/debug/forge-store-ctl snapshot
```

CLI 的 `catalogue` 从同一次 `snapshot` 投影出目录。写操作分别为 `enqueue APP_ID ACTION`、`cancel JOB_ID`、`retry JOB_ID`。`--socket /absolute/path/to/store.sock` 可指定同一用户的隔离服务。成功结果输出为 JSON。协议、服务或连接失败输出到 stderr，进程以非零状态退出。

Linux 无桌面验收通过以下脚本运行。`--foreign-peer` 使用当前环境中可用的 `sudo -n -u nobody`，先核对 socket 文件权限，再在临时夹具的 socket 上验证不同 UID 的读写被内核对端检查拒绝。`--test-root` 固定从临时根下的 `bin/compatforge-cli` 读取合成供应方，目录、缓存与队列也放在该根下。

```sh
python3 tests/verify_store_ipc.py --bin-dir target/debug --foreign-peer
```

现有 Qt 继续使用 v1。其他 Rust 同机消费者可直接使用 `StoreClient`。R-SDK 的 `providers/check-correlation` 是现有供应方协议能力，后续队列集成使用此本机 socket 契约以及产品自己的 UID 授权。 [现有供应方合同](../docs/provider-preflight-v1.md)
