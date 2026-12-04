# Windows 应用滚动适配流程

本流程面向 ForgeOS 上通过 CompatForge 运行、通过 ForgeStore 分发的 Windows 应用。2026 年 9 月 29 至 30 日的首批记录覆盖 7-Zip、Notepad++、SumatraPDF、SQLiteStudio 和 VLC。后续历史验收和待办以账本为准。 [第一轮](evidence/2026-09-29-windows-rolling.md) · [SQLiteStudio 接续轮](evidence/2026-09-30-sqlitestudio-rolling.md) · [VLC 接续轮](evidence/2026-09-30-vlc-rolling.md) · [进度账本](windows-1000-progress.json)

| 阶段 | 要保存的事实 | 进入下一阶段的条件 |
|---|---|---|
| 固定输入 | 应用 ID、版本、官方来源、许可、架构、文件名、大小、SHA-256、运行时版本 | 配方匹配精确安装包，不能用浮动 URL 替代固定摘要 |
| 安装 | 商店请求、作业 ID、终态、安装代和桌面入口 | 独立校验下载包；失败及缓存恢复分别记录 |
| 测试 | 窗口、实际文件操作、中文路径、重启和回退结果 | 不把安装成功、窗口存在或单元测试当作功能验收 |
| 修复 | 最小复现、失败测试、修改范围、复测 | 将问题交给所属仓库；保留原失败证据 |
| 记录 | 每应用、每版本的结果与限制，原始证据及摘要 | 可重现并可追溯到准确输入与测试环境 |
| 上架 | 审查后的兼容状态、证据引用、新签名元数据版本 | 签名、回退保护和真实市场安装/显示验证通过 |

`scripts/prepare_candidate_catalog.py` 仅生成待审查目录，Windows 应用默认 `unknown`。审核人在外部签名输入目录中补充经核对的 `compatibility.status/evidence`，再使用 `scripts/sign_candidate_catalog.py` 生成新的版本。测试通过只适用于记录中的应用、版本、安装包摘要和运行时组合。

使用已有私钥与可信根的正常签名流程，密钥始终保留在仓库外。仅把公开签名元数据、目录与验收记录纳入仓库。上架到本地预置目录和发布远程公共市场应分开记录。

将目录引用的 `*.acceptance.json` 验收收据作为独立 target 纳入签名输入。`sign_candidate_catalog.py` 会按签名元数据核对目录和收据的长度及 SHA-256，再将原始字节按 `<SHA-256>.<文件名>` 写入公开 `targets/`。安装包留在私有签名产物中。交付前通过 TUF 客户端读取核验。

每轮允许应用分别通过或阻塞；阻塞项保持原状态及原因，下一轮从缺失证据继续，不抹去失败作业、不复用其他版本的测试日期。

## 2026-12-01 P3 轻量核查

选 WinMerge 2.16.58.2 作为首个复测样本。2026-09-30 的记录显示，在 ForgeOS v12 x86_64 虚拟机（Wine 11.14）上，校验后的 x64 用户级安装包已安装成功，GUI 已比较两份文本并合并保存。ForgeStore 通过已校验的本地缓存完成同版本更新和回滚，恢复原安装代，合并文件的 SHA-256 保持一致。全新环境的配方注册与商店安装仍待验证。 [安装与 GUI 记录](evidence/2026-09-30-winmerge-rolling.md#安装与功能证据) · [商店作业记录](evidence/2026-09-30-winmerge-publication.json)

下次需要可恢复的干净 ForgeOS v12 x86_64 虚拟机快照（Wine 11.14、桌面可操作）、现有 ForgeStore 和 CompatForge 产物、与验收收据 SHA-256 一致的安装包，以及该快照可校验的 TUF 签名目录。可先核验历史 `candidate-v7`，其 timestamp、snapshot 和 targets 元数据列出的到期日均为 2027-10-01 UTC。 [安装包收据](evidence/windows-winmerge-20260930.acceptance.json) · [候选目录元数据](../catalogue/candidate-v7/tuf/metadata/)

在该快照上走配方注册和商店安装入口，完成 GUI 合并保存、同版本更新及回滚。回滚后核对原安装代，重新打开合并文件并与回滚前比对 SHA-256。记录环境、安装包 SHA-256、各作业 ID 与终态、更新前后及回滚后的安装代，以及 GUI 截图和输出文件 SHA-256。
