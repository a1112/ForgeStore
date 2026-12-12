# ForgeStore 全量本地审计

2026-12-02，`feature/store-core`，起点 `d538a77`。起点工作树只有前一轮的 WinMerge 核查记录。分支比较使用本机已缓存的引用。新验证使用本地签名元数据、合成数据和隔离临时目录，涉及虚拟机的结论均注明历史来源。 [WinMerge 核查](windows-rolling-adaptation.md#2026-12-01-p3-轻量核查)

## 工作树、子工程与用户入口

| 范围 | 核查结果与入口 |
| --- | --- |
| Rust | 根 Cargo 工作区有 `forge-store-core` 和独立版本的 `forge-provider-contract`。Core 提供后台服务、目录与缓存、SQLite 作业和三个安装后端。 [工作区](../Cargo.toml#L1) · [服务入口](../crates/forge-store-core/src/bin/forge-store-service.rs#L7) · [合同 crate](../crates/forge-provider-contract/Cargo.toml#L1) |
| 桌面 | `ui/` 是独立 Qt 6/CMake 工程。桌面项启动 `forge-store-ui`，发现页、详情、已安装、队列和诊断通过用户 socket 读取与提交状态。 [桌面入口](../ui/assets/forge-store.desktop) · [UI 启动](../ui/src/main.cpp#L9) · [构建与运行说明](../ui/README.md) |
| 工具与数据 | `scripts/` 是打包、镜像离线安装、候选生成和签名发布入口，`tools/` 是跨仓组合检查，`packaging/` 启动用户服务。检查了 Git 子模块和可见目录清单。证据区含 CopyQ、Doxygen、LMMS、Notepad Next、Clementine、Cppcheck、Qmmp、TreeSheets 八组第三方 CMake 源码快照，分别随对应应用验收保存。当前检出的三个工程清单均已由 Git 跟踪。 [离线包](../scripts/build_bundle.py#L113) · [组合检查](../tools/verify_provider_composition.py#L231) · [systemd 单元](../packaging/forge-store.service) |
| 后续分支 | `origin/codex/provider-contract-v1` 已在当前历史。`origin/feature/ubuntu-app-support` 独有 6 个提交，含 `native_backends.rs`、Ubuntu 专用 systemd 单元和专用测试。`origin/chore/version-management-20261012` 独有版本检查脚本和 CI，另三个窗口分支含 Qt 几何、转屏、macOS 无边框工程文件。它们仍是各自引用中的候选。 |

## 本轮已修复并复测

| 问题 | 本地复现与验证结果 |
| --- | --- |
| 安装错误会留下已覆盖的旧服务文件 | 在临时 rootfs 分别放入冲突的 systemd 单元目录、OSTree 状态文件和服务启用文件。旧代码三例都报错且已替换旧二进制。现在先检查整个目标布局，再写文件，三例均保留旧文件内容和目录树。 [安装预检](../scripts/install_bundle.py#L134) · [回归](../tests/test_bundle_install.py#L84) |
| 打包会接受缺失的 TUF 输入或 OSTree 仓库 | 缺主 TUF 目录时旧脚本仍写出归档。现在两份 TUF 输入都需有可信根、timestamp 和目录目标文件，两份 OSTree 仓库都需有 `config`。负例均在生成归档前退出，完整合成布局通过。 [打包检查](../scripts/build_bundle.py#L39) · [回归](../tests/test_bundle_install.py#L114) |
| 签名发布遗漏所引用的 Windows 验收收据 | 本地替身提供签名 targets 元数据。旧脚本只写目录目标，收据缺失或摘要不符也会生成公开目录。现在复制目录引用的 `*.acceptance.json` 原始字节，核对长度及摘要后从临时目录发布。CRLF 收据字节保持一致，摘要异常使公开输出缺席，合成安装包只在私有输入中。 [签名发布脚本](../scripts/sign_candidate_catalog.py#L16) · [回归](../tests/test_candidate_sign.py#L49) |
| 队列截断时界面无提示 | 合成快照 `jobsHasMore=true` 时原队列无提示。现有 Qt 运行器验证中英文提示和 `false` 时自动隐藏。 [队列界面](../ui/qml/Main.qml#L353) · [回归](../ui/tests/tst_queue_and_details.qml#L20) |
| 详情直接显示兼容状态枚举 | 打开合成 `tested` 应用时简中详情显示 `tested`。现在使用现有译文。离屏复测覆盖“已验证”、切英文后的 `Verified` 及 `Limited`。 [详情界面](../ui/qml/Main.qml#L494) · [回归](../ui/tests/tst_queue_and_details.qml#L38) |
| 滚动流程首页计数停在 5/1000 | 已把该段明确为 9 月首批，并以账本作为后续进度入口。收据发布步骤已同步为当前工具行为。 [适配流程](windows-rolling-adaptation.md#L3) |

定向验证命令从仓库根运行。

```sh
PYTHONDONTWRITEBYTECODE=1 GIT_OPTIONAL_LOCKS=0 python3 -m unittest discover -s tests -v
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software qmltestrunner -input ui/tests/tst_queue_and_details.qml
sh -n packaging/provision-flatpak-fixture
git diff --check
```

Python 共 15 项，14 项通过，Linux 专用 ForgeOS 包工具用例跳过。Qt 6.11.1 的两个离屏行为用例通过。额外使用本地 ForgeOS 历史 Git 对象 `f92f08f` 的包工具，在临时目录生成并校验两个 1,605 字节的合成 `.forgepkg`，版本、长度及摘要分别匹配 `candidate-v1` 和 `candidate-v2`。该对象的服务解析器也接受 `list`、`status`、`install`、`activate`、`rollback` 的合成请求，验证终点是解析器。 [合成包入口](../scripts/build_fixture_packages.py#L15) · [Store 原生包合同](../crates/forge-store-core/src/backends.rs#L601) · [历史镜像身份](evidence/2026-09-29-store-v12-acceptance.md#reproducible-inputs)

初次审计的 Rust 离线解析缺 `tough` 0.24.0 与 `serde_json` 1.0.143。队列补验时已按原锁文件补齐依赖，并在 macOS 完成下列 Rust 与 Unix socket 验证。 [依赖声明](../crates/forge-store-core/Cargo.toml) · [锁文件](../Cargo.lock)

## 队列服务补验

- **活动作业可见。** 旧 SQL 按最近 64 条取快照，能漏掉更早开始的运行作业。新快照保留全部 `queued`、`running`、`cancelling` 作业，再以近期历史填满 64 条，并按入队顺序返回。活动作业超过 64 条时全部返回，`jobsHasMore` 仅在有历史省略时为真。Rust 回归和 Unix socket 验证覆盖 65 条活动作业。 [查询规则](../crates/forge-store-core/src/queue.rs#L206) · [Unix socket 回归](../crates/forge-store-core/src/bin/forge-store-service.rs#L844)
- **并发终态。** 旧流程在读取 `running` 后遇到并发取消，最后的更新不匹配 `cancelling`。Worker 现在以单条 SQLite 更新处理两种活动状态。后端成功保留 `succeeded`，后端失败保留失败原因，后端确认且已有取消请求时才落 `cancelled`。正在执行的 ForgeOS 包事务从 SQL 层拒绝取消。双连接回归并发尝试 24 次，覆盖后端成功、失败与取消三种结果。 [终态 SQL](../crates/forge-store-core/src/queue.rs#L264) · [双连接回归](../crates/forge-store-core/tests/queue.rs#L179)
- **重启。** SQLite 重开后已确认终态及详情仍在，排队作业保持排队，未确认的 `running` 和 `cancelling` 转 `interrupted`，重试获得新作业 ID。另在 macOS 上用临时 `--test-root` 和仓内签名测试夹具启动服务两次，通过 Unix socket 核对实际 Worker 派发、重试和重启后 7 条作业回读一致。 [重启回归](../crates/forge-store-core/tests/queue.rs#L227) · [本地测试入口](../crates/forge-store-core/src/bin/forge-store-service.rs#L43)

Rust `cargo +1.98.1 test --offline --locked --workspace -- --test-threads=2` 共 65 项通过，4 项按既有标记跳过。Linux/ForgeOS 实机和 CompatForge 的应用级结果仍见下方验收条件。

## 商店服务、缓存和 Qt 待处理项

| 问题 | 证据与当前状态 | 可先做的工作及后续条件 |
| --- | --- | --- |
| 更早的终态作业缺查询入口 | 本轮服务已保留活动作业。`jobsHasMore` 提示历史被截断，更早的终态作业仍保存在 SQLite。历史 DOSBox 报告曾核对快照移出与完整 SQL 行。 [Store IPC](../crates/forge-store-core/src/service_api.rs#L73) · [DOSBox 证据](windows-rolling-20261011-dosbox.md#市场生命周期与恢复) | 历史查询仍需游标分页、合成回归及 Linux UI 联合验收。 |
| 排队和重试按当前目录重新绑定 | 作业保存应用 ID、后台类型和动作，执行时按 ID 读当前目录。v1 与 v2 的同一个 `.forgepkg` ID 在本机记录中对应不同版及摘要。重启换目录后的重放缺原版本绑定。缓存分支 `33f6b59` 已有候选方案。 [作业字段](../crates/forge-store-core/src/queue.rs#L129) · [执行入口](../crates/forge-store-core/src/bin/forge-store-service.rs#L522) | 先对比既有候选，建立旧行兼容及跨目录重放夹具，确定旧作业的继续、失败和重新提交规则后做迁移。 |
| CompatForge 超时清理与重新接管 | 本地代码显示 3 秒快照探测会取消整个操作，而请求文件删除位于子进程返回之后。已提交的兼容层作业 ID 只在本次 worker 中使用，Store 重启把原 `running` 标为 `interrupted`。这些路径尚缺针对超时和重启的运行回归。 [快照超时](../crates/forge-store-core/src/bin/forge-store-service.rs#L300) · [请求文件](../crates/forge-store-core/src/backends.rs#L217) · [CompatForge 轮询](../crates/forge-store-core/src/bin/forge-store-service.rs#L583) | 先用假的慢 CLI 和可恢复作业样本验证清理，随后对真实 Provider 确认重启后对账和取消语义。 |
| 缓存损坏后的重试不会自愈 | 摘要文件已存在但哈希不符时，成功接收的新临时文件仍遇到 `Mismatch`。旧对象保留，后续作业继续遇到同一条件。源代码已确认。 [缓存写入](../crates/forge-store-core/src/cache.rs#L96) · [最终提交](../crates/forge-store-core/src/cache.rs#L164) | 先用隔离缓存夹具区分错误数据、非普通文件和校验正确的替代，再验证单写入者与取消边界。 |
| UI 刷新超时早于部分合法探测完成 | Qt 等待 5 秒，Flatpak remotes 与 list 两段各可等待 3 秒。源码显示时间预算不一致。快照成功也会清除同一错误属性，其间的作业失败消息可被后续刷新覆盖。 [桥接超时与错误](../ui/src/StoreBridge.cpp#L11) · [回复处理](../ui/src/StoreBridge.cpp#L80) · [Flatpak 探测](../crates/forge-store-core/src/bin/forge-store-service.rs#L334) | 先用本地慢 socket 回放验证超时和错误存留，再选统一端到端预算或拆分探测刷新。 |
| 多安装代的回滚目标未显式选择 | 当前实现挑选最近的另一个 ready 代，历史回到较早安装代后再次触发可能回向较新的代。已有两代回滚记录，三代时的用户语义待决定。 [CompatForge 回滚选择](../crates/forge-store-core/src/bin/forge-store-service.rs#L636) | 可先用三代合成历史固定当前语义，产品确认目标选择、默认顺序及是否展示后再联调。 |
| 紧凑窗口和转屏恢复尚未进入当前检出 | 当前 QML 固定 1160×760 初始值及 820×580 最小值。缓存分支已有紧凑修复 `5e924da`、转屏修复 `76c1e6f`，无边框候选 `162be00` 还含 macOS 手势和模态策略。 [当前窗口](../ui/qml/Main.qml#L6) | 先比较 `76c1e6f` 的小屏与几何用例。窗口管理和透明效果需要 Qt 打包产物及实际目标平台、多屏和辅助功能设置验收。 |

## 签名分发、打包和跨仓合同

| 问题或已核验证据 | 当前状态 | 可先做的工作及后续条件 |
| --- | --- | --- |
| 历史活跃目录 v83 已过期 | 角色 92 的 timestamp、snapshot、targets 于 2026-11-11 08:00（上海）到期。v83 和历史 WinMerge 用的 v7 各四个角色的 RSA-PSS 签名均用仓内可信根离线核对通过。Store 启动启用安全到期检查。v7 的角色有效期到 2027-10-01 00:00 UTC。 [v83 timestamp](../catalogue/candidate-v83/tuf/metadata/timestamp.json#L6) · [v7 timestamp](../catalogue/candidate-v7/tuf/metadata/timestamp.json#L6) · [加载规则](../crates/forge-store-core/src/trusted_catalogue.rs#L45) | 既有受信环境需要由签名方提供有效且满足本地防回退状态的新目录，再重启和读回。WinMerge 可在干净数据存储里预检 v7。 |
| Store 加载时只验证目录与安装包目标绑定 | 新发布脚本已核对所复制的验收收据。运行时代码逐项核对安装包目标，`tested` 的证据字段仍按目录文本处理。v1/v2 有字符串证据标签，v3 起有独立收据目标。 [运行时](../crates/forge-store-core/src/trusted_catalogue.rs#L62) · [历史 v3 目标回归](../crates/forge-store-core/tests/candidate_catalog.rs#L55) | 先按历史格式和新格式分别建夹具，确认 `tested` 证据约束的兼容策略及启用版本，再做运行时校验。 |
| 镜像安装的异常中断恢复 | 本轮修复已覆盖可预判的布局冲突。归档内容校验后依次替换各文件，磁盘错误或中途进程终止仍涉及镜像切换或回滚设计。 [逐文件安装](../scripts/install_bundle.py#L158) | 先在临时 rootfs 加 I/O 故障注入。正式镜像部署需要独占的可恢复快照、已有包和实际启动验证。 |
| Flatpak、`.forgepkg` 仍是当前分支的本地夹具交付 | Flatpak 只接受签名本地样例 remote，Store 入口主要按 URL 检查。Flatpak 无回滚动作，`.forgepkg` 无卸载动作。历史 v12 确认 Flatpak 安装、更新、卸载、重装及 `.forgepkg` 两版回滚。Flatpak fixture 缺版本元数据，旧原生 digest 在回滚后以摘要展示。 [允许动作](../crates/forge-store-core/src/bin/forge-store-service.rs#L218) · [内容来源](../packaging/provision-flatpak-fixture#L6) · [v12 历史验收](evidence/2026-09-29-store-v12-acceptance.md#real-vm-results) | 先用两版已核对的包、固定 Flatpak 仓库和签名设置构造用例，再在 Linux 验安装、更新、取消、权限和重启读回。正式分发范围需要产品决定。 |
| CompatForge 精确来源与当前检出不同 | Store、ForgeDesktop 锁均指定 `cdd949b`、Provider `0.12.0`、合同 `2.0.0` 和 Linux x86_64。Store 与该对象的 11 份共享文件逐字节一致，ForgeDesktop 当前 HEAD 的 8 份 schema/向量一致。用同一不可变对象的适配器模拟，固定来源通过，将来源替换成本机 CompatForge HEAD `dac1dcd` 返回 `source-mismatch`，命令和 schema 反例分别被拒。固定提交也不在该 HEAD 的祖先链中。 [Store 锁](../contracts/compatforge-provider-lock-v1.json) · [ForgeDesktop 锁](../../ForgeDesktop/tools/compatforge-provider-lock-v1.json) · [边界说明](provider-preflight-v1.md#L34) | 保留来源绑定。先准备同一套固定 Linux CLI/daemon 和测试目录，再验证实际执行者身份、本地 Store 路径和应用行为。 |
| 四仓完整组合及 R-OS Rust 生产者 | ForgeOS 当前检出缺同版 Python Provider 适配器及包服务，缓存的 `origin/codex/provider-contract-v1` 含兼容适配器和包服务。历史 ForgeOS `f92f08f` 的请求结构及两份 fixture 摘要已定向校验。完整组合的四个干净固定检出及对应 Desktop v2 产物收据仍需准备，R-OS Rust 生产者保持 `unconfigured`。 [组合门槛](../tools/verify_provider_composition.py#L169) · [合成验证范围](provider-preflight-v1.md#L18) · [ForgeOS 架构](../../ForgeOS/docs/architecture/overview.md) | 可先核对组合锁所需字段和 Desktop 收据。需要固定源码提交、产物摘要、Ubuntu 26.04 runtime profile 及待联调镜像。ForgeMarket 有独立的 OS 镜像协议和验收入口。 [ForgeMarket 合同入口](../../ForgeMarket/README.md#L9) |
| Ubuntu 原生后端仍在独立候选分支 | 缓存分支 `5adfa85` 下的 `docs/evidence/ubuntu-20261005/README.md` 及 v4 发布收据记录两款历史通过样本（Kate `.deb` 与 Snap Calculator），Flatpak 两次 1800 秒超时。候选 v4 timestamp 到期为 2026-11-05 00:00 UTC。Ubuntu 的 replay、Flatpak 固定提交和 root peer 修订均尚待当前分支集成验证。 | 先在缓存引用审查 `8dee5e2`、`33f6b59`、`34ab5a7`、`c99a670` 和相关测试，需 Ubuntu VM、有效签名目录和明确的 `snap`、APT 与 Flatpak 上架范围。 |
| 客体启动、桌面会话和连接需分别验证 | 历史 ForgeOS 启动曾被旧 40 GiB 断言阻断，修订至已批准的 128 GiB 后恢复。启动后的 Core socket 仍依赖用户会话。另有连接恢复和两服务重启前后全字段核对记录。 [启动恢复](windows-rolling-20261003-system-boot.md#L3) · [连接恢复](evidence/2026-10-06-system-connection-recovery.json) · [服务恢复](evidence/2026-10-12-greenfish-runtime-recovery.json) | 可先核现有镜像、签名目录、启动约束与快照身份。真实复测需要可恢复快照、正常启动和登录以及可读可操作的桌面。 |
| 版本治理及公开分发授权 | 缓存 `835d5a2` 有版本清单、维护脚本和检查 CI。当前 Rust crate 分别为 `0.1.0`、`2.0.0`，协议版本由自己的锁定义。Store 和 UI 的分发许可当前为 `NOASSERTION`，UI manifest 记录的是本地候选。 [来源与许可](source-inventory.json#L3) · [UI 清单](../ui/manifest-v1.json) | 可先比对版本治理脚本的只读检查。统一发布仍需 Store 自身许可、各应用及安装包分发权、来源校验、签名渠道和回滚安排。 |

## Windows 应用的验收和未决项

账本的 74 个 Windows ID 均唯一。按各自历史归档和 v83 核对了 72 份目录、147 组应用与收据归档配对及 218 条仓内路径。74 款的版本、安装目标摘要、收据原字节和索引相符。v83 的 76 个条目包括两款内部 Linux 夹具。另定位到 118 份顶层失败类附件，其中 116 份 JSON 均可解析。其当前状态以应用的终态记录为准。 [历史账本](windows-1000-progress.json#L1045) · [最近 cdrtfe 验收](windows-rolling-20261014-cdrtfe.md)

WinMerge 2.16.58.2 已有安装、GUI 合并保存、商店同版本更新及恢复原安装代的历史记录，回滚后文件哈希相同。下一步在干净 ForgeOS v12 x86_64、Wine 11.14 或与已验收环境同等的快照中验证注册和商店初装，并在回到原安装代后用新进程重新打开文件、重复操作并读回结果。需要可操作桌面、匹配的 Store 及 CompatForge 产物、校验后的固定安装包和有效签名目录。 [WinMerge 原证据](evidence/2026-09-30-winmerge-rolling.md#签名市场与回退) · [原 P3 记录](windows-rolling-adaptation.md#2026-12-01-p3-轻量核查)

### 账本中的 18 个未决候选

| 应用 | 现有结果 | 下一步与条件 |
| --- | --- | --- |
| Firefox | 首次启动停在条款与诊断数据提示，后续功能待验。 [现场记录](evidence/2026-09-30-firefox-pending.md) | 先保留固定包及当前会话证据，实际继续需要用户作当时的条款和遥测选择。 |
| HoYoPlay CN | 迁移配方只描述已有安装路径。 [来源审查](evidence/2026-09-30-hoyoplay-source-review.md) | 先定位定版官方包、长度、摘要与许可，再决定正式安装测试。 |
| JASP 0.97.1 | 旧 MSI 误入 256 MiB PE 检查失败。兼容层后来已有托管 MSI 验收，JASP 包 1,299,197,952 字节仍超 Store 1 GiB 上限。 [失败记录](evidence/2026-09-30-jasp-pending.md) · [Store 上限](../crates/forge-store-core/src/catalogue.rs#L7) | 先评估流式上限、磁盘配额和取消用例。需要受审包及真实 JASP 安装和 GUI。 |
| Lenovo App Store | 本地配方有文件名及摘要，固定包、版本来源和许可仍待核实。 [来源审查](evidence/2026-09-30-lenovo-source-review.md) | 先在已有授权制品中按摘要寻找，取得固定版本与来源记录后进入运行验证。 |
| LibreOffice 26.8.0 | 历史下载重置、镜像 403、TLS 超时和网络不可达均有记录。尚缺匹配固定包。 [失败记录](evidence/2026-09-30-msi-candidates-pending.md) | 可先准备版本与包校验流程。需要稳定来源或已审缓存，再测 MSI 和文件往返。 |
| LTspice | 浮动官方 URL 已返回与旧固定摘要不同的 MSI。 [来源记录](evidence/2026-09-30-portableapps-pending.md) | 先重做版本、包摘要、来源和许可对应，锁定后再验。 |
| PortableApps Platform | 包已校验，`I Agree` 等待期间旧安装任务已取消。 [现场记录](evidence/2026-09-30-portableapps-pending.md) | 准备新隔离任务。正式继续需要用户对安装条款作选择。 |
| Steam | Bootstrap 摘要匹配，完整客户端版本、内容与许可待审。 [来源审查](evidence/2026-09-30-steam-pending.md) | 先固定正式客户端及授权工作流，需要允许该用途的环境和账号。 |
| WinSCP 6.5.7 | 已安装并到达 SFTP 主机，服务端只提供公钥认证，文件往返待验。 [现场记录](evidence/2026-09-30-winscp-pending.md) | 先准备合成文件和结果哈希，需要有授权公钥的测试 SFTP 账户。 |
| Kate 26.08.1-build12388 | Windows CI 包通过有限 GUI，实际 About 许可与参考源码和元数据未对齐。 [Windows 证据](windows-rolling-20261001-kate-pending.md) | 先确定构建提交和发行包组件许可证。发布需要对应许可和源制品关系。 |
| OpenSCAD 2021.01 | 主编辑器中文载入、保存、重开通过，中文名 STL 导出失败，ASCII 导出有测量证据。 [Unicode 失败记录](windows-rolling-20261005-openscad-unicode-pending.md) | 可先固化同一模型两种路径的夹具，需对应 Wine 环境复现欢迎页编码和导出。 |
| PDF Arranger 1.14.0 | 固定 MSI 摘要一致，两次只读 CFB 检查均拒绝末尾 DIFAT 链，对照包通过。 [包诊断](windows-rolling-20261007-pdfarranger-pending.md) | 先用已固定样本比较只读检查器，或评审正式 ZIP。安装需取得审查后的包与方案。 |
| BowPad 2.9.6 | Ribbon 缺失，替换与另存命令无输出。Wine 源码解释仍需实际 Trace 或 HRESULT。 [GUI 失败](windows-rolling-20261011-bowpad-pending.md) | 先准备做替换和保存的合成文本，需对应 Wine GUI 与调用跟踪。 |
| CopyQ 12.0.1 | 原代有限流程通过，市场代剪贴板客户端掉线、通知异常且无导出重导成功。预览已由更高签名角色移出。 [市场失败](windows-rolling-20261012-copyq-pending.md) | 先固定 IPC 事件、原代和市场代对照，需对应 Wine 桌面重新端到端查看。 |
| Zim 0.77.2 | 默认中文方框、英文裁切，局部字体尝试后仍未完成重开流程。 [字体诊断](windows-rolling-20261012-zim-pending.md) | 先整理可读性与保存的最小夹具，需要同字体环境和真实桌面。 |
| Greenfish 4.5 | 启动显示 MDB I/O error，关闭后退出 1。历史 3.6 许可不覆盖这里记录的 4.5 EULA。 [失败记录](windows-rolling-20261012-greenfish-pending.md) | 先核现有 EULA 及只读文件清单，后续需要允许诊断的包和 Wine 环境。 |
| Aegisub 3.2.2 | 实际 Wine 报告 `msvcr120.dll` 的 Concurrency `_NewCollection` 未实现，程序退出 1。 [启动失败](windows-rolling-20261013-aegisub-pending.md) | 先固定报错及最小字幕工作流，运行层修复与复测需要对应 CompatForge/Wine。 |
| dupeGuru 4.3.1 | 安装进程退出 0，正式代因 I/O ENOENT 失败。只读核实预期入口的父路径缺失，程序位于安装器默认目录。登记失败的完整原因仍待证。 [原失败](windows-rolling-20261014-dupeguru-pending-v2.md) · [后续只读诊断](windows-rolling-20261014-dupeguru-readonly-v2-2158.md) | 先对照固定 NSIS 入口和配方，随后用干净瓶验实际登记与 ready 代，再开真实 GUI。 |

此外，TeXmaker 5.1.4 仍是账本单列的安装前源码研究。先完成固定 MSI 结构、来源与许可核查，再决定是否登记应用。 [TeXmaker 研究](windows-rolling-20261013-texmaker-research.md) · [账本研究状态](windows-1000-progress.json#L1111)

### 已收录应用的已知限制与历史修复

| 证据项 | 已验证结果及剩余条件 |
| --- | --- |
| WinMerge 和 PeaZip | WinMerge 安装器退出后的 Wine Explorer 仍可能让等待不结束。PeaZip 已验经典外观、取消准备提示与 ZIP 往返，较早命令守卫拒绝仍待定位。分别需要同版本安装和受控进程跟踪。 [WinMerge](evidence/2026-09-30-winmerge-rolling.md#安装与功能证据) · [PeaZip 账本](windows-1000-progress.json#L90) |
| 托管 MSI、目录和安装权限 | Qalculate 已通过托管 MSI 的文件工作流和有限市场代回滚，带空格的自定义目录仍曾被拒绝。Xournal++ 使用默认安装路径通过，自定义路径和中文键盘输入待同环境核验。 [托管 MSI 回归](evidence/2026-10-03-managed-msi-regression.json) · [Qalculate](windows-rolling-20261003-qalculate.md) · [Xournal++](windows-rolling-20261003-xournalpp.md) |
| 图形与文本限制 | LibreCAD 的中文路径、Doxygen 的中文配置路径及 Dev-C++ 的中文名打开仍失败。Dev-C++ 和 CodeLite 的有限文字工作流需要编译工具及专门用例才能扩展到完整 IDE。DB Browser 启动 DPI 提示仍需确认。 [LibreCAD](windows-rolling-20261012-librecad.md) · [Doxygen](windows-rolling-20261012-doxygen.md) · [Dev-C++](windows-rolling-20261013-devcpp.md) · [CodeLite](windows-rolling-20261013-codelite.md) · [DB Browser](windows-rolling-20261011-dbbrowser.md) |
| 媒体与桌面交互 | Audacity 3.7.9 的合成音频工作流已验，4.0.0 首次启动向导未解决。MPC-HC 每代手工选择 VMR9，`00:40 / 00:20` 计时异常未修。VLC 的客体在线下载仍待实际镜像可达性验证。 [Audacity](windows-rolling-20261003-audacity.md) · [MPC-HC](windows-rolling-20261006-mpchc.md) · [VLC 账本](windows-1000-progress.json#L35) |
| GTK 字体与文件副作用 | CherryTree 和 RedNotebook 的应用级 Fontconfig 路径历史已使给定工作流可读。CherryTree 市场自动保存改变活动输入，已复核固定原备份及更正路径，首个 registry I/O ENOENT 的通用原因未定。RedNotebook 的 GTK 快捷键与 cp1252 路径日志待查。Poedit 通过应用内选定已有字体完成限定流程，需按版本复测。 [CherryTree](windows-rolling-20261011-cherrytree.md) · [RedNotebook](windows-rolling-20261011-rednotebook.md) · [Poedit](windows-rolling-20261012-poedit-corrected.md) |
| Artha 工作目录 | Core 的托管工作目录修复有已记录的红绿验证、真实 GUI、市场独立代次、精确回滚与正常重启证据。高级功能和新机注册待测。 [Artha 工作目录验收](windows-rolling-20261011-artha-working-directory.md) |
| 交付规则修订 | Tiled 的 `+` 及 Dev-C++ 的空格通过安装包字节完全相同的本地文件名别名解决了有限上架路径。InfraRecorder 将目录 origin 修正后通过原签名守卫，历史失败仍可追溯。MPC-HC 和 DOSBox 使用后续签名角色更正收据，旧证据保留供定位。 [Tiled](windows-rolling-20261011-tiled.md) · [Dev-C++](windows-rolling-20261013-devcpp.md) · [InfraRecorder](windows-rolling-20261013-infrarecorder.md) · [MPC-HC 更正](evidence/2026-10-06-mpchc-forward-correction.json) · [DOSBox](windows-rolling-20261011-dosbox.md) |
| Linux 镜像路径和依赖修订 | 历史 v12 记录了 fixture owner 与只读挂载的红绿回归、正常重启及各后端结果。`8e5edbe` 将 `bytes` 更新到 1.11.1，历史 VM 重启前后记录核对通过。 [v12 回归](evidence/2026-09-29-store-v12-acceptance.md#L36) · [bytes 历史回归](windows-rolling-20261003-bytes-security.md) |
| 原生文件、联网和硬件的边界 | cdrtfe 的 ASCII 项目文件与回滚后显式重开已验，五次启动组件警告、实际刻录和 ISO 待验。InfraRecorder 同样只验项目文件。Task Coach 标题问号未修，QuiteRSS 保留 SSL 提示，SynWrite 的完整源码/许可范围待核。各款有限功能、文件和路径覆盖范围见逐应用账本。 [cdrtfe](windows-rolling-20261014-cdrtfe.md) · [Task Coach](windows-rolling-20261014-taskcoach.md) · [QuiteRSS](windows-rolling-20261014-quiterss.md) · [SynWrite](windows-rolling-20261014-synwrite.md) · [应用逐条范围](windows-1000-progress.json#L5) |

历史报告中的独立校验失误有各自更正记录，包括 Transmission、NSIS、MKVToolNix 的暂存范围以及部分 GUI 回执。核对产品结果时应读取应用的最终发布、回滚及重启记录，同时保留原始失败。 [Transmission 更正](windows-rolling-20261011-transmission-git-stage-correction.md) · [NSIS 更正](windows-rolling-20261012-nsis-git-stage-correction.md) · [MKVToolNix 更正](windows-rolling-20261012-mkvtoolnix-stage-correction.md)
