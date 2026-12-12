# Timelet（时屿）

时屿常驻 macOS 菜单栏或 Windows 系统托盘。点击图标打开快捷面板，查看倒数日、正数日和提醒。

## 使用说明

1. 从快捷面板「打开主窗口」，新建倒数日（距目标日）、正数日（从起始日计时）或提醒（指定日期与时刻）。「套用模板」可用项目节点、纪念日或发薪提醒预填草稿，检查后再创建。
2. 给倒数日加上时刻，或创建提醒，即可按每天、周一至周五、每周、每月或每年循环。开启条目的系统通知后，可在「更多选项」添加倒数日提前 7 天和 1 天通知，或正数日每周年、每满 100 天的里程碑。
3. 在侧栏管理分组，在编辑器「更多选项」中分配条目。工具栏可搜索、切换「列表 / 时线」，两种视图共用筛选条件。条目可置顶、手动排序、归档或设为唯一的近屿。
4. 在「设置 → 菜单栏 / 系统托盘」选择仅图标、最近更新的条目或指定条目。macOS 的数字在菜单栏图标旁显示，Windows 的代码使用悬停提示，恢复 Windows 工作后再实机验证。归档或删除指定条目会回到仅图标。
5. 在 macOS 应用内前往「设置 → 提醒与通知」请求系统权限。曾拒绝授权时，可从该页打开系统通知设置重新开启。授权后还需开启条目的「系统通知」，模板默认保持关闭。提醒支持完成本次、稍后提醒和全局暂停。
6. 在「设置 → 备份与恢复」导出 JSON，也可选中备份预览合并或替换。合并保留现有同 ID 条目及本地设置，替换按备份恢复数据和设置。确认时先保存可重新导入的回退备份，再更新数据。可从同页打开备份文件夹。JSON 含明文数据，请妥善保管。

设置还可调整面板条目数量、切换浅色或深色主题、开启自启，以及隐藏 Dock 图标并保留菜单栏入口。

在「设置 → 更新与通道」可以检查更新、切换正式版或测试版，以及选择自动测速、GitHub 官方或内置加速源。自动检查默认开启，打开主窗口后会在后台运行。发现更新时，可以查看说明、跳过该版本，或下载并在验签后重启安装。

数据保存在本机，无需账号。存储版本 2 或 3 的文件通过校验后迁移至版本 4，并保留原始文件的独立迁移备份。界面目前使用中文，关于页文案同步维护中英文资源。

> 当前开发版本为 `0.1.0`。P3 与 P4-1（备份恢复）、P4-2（条目模板）已合入 `main`。本轮发布准备覆盖 macOS Apple Silicon 的本地工程检查及安装包校验。公网发布、付费签名及公证、Windows 恢复后的实机验收均由维护者另行安排。详见[设计文档](docs/DESIGN.md)、[演进计划](docs/EVOLUTION_PLAN.md)和[验收记录](docs/VALIDATION.md)。

## 开发

与 CI 一致的开发环境使用 Node.js 24、pnpm 11.9.0 和 Rust stable。贡献流程见 [Git 协作规范](docs/GIT_WORKFLOW.md)。

```bash
pnpm install --frozen-lockfile # 按锁文件安装前端依赖
pnpm tauri dev      # 本地开发调试
pnpm check:desktop # 同步当前平台特性并验证桌面调试编译（不打包）
pnpm lint           # 前端代码检查
pnpm test          # 前端逻辑回归
```

## 本地打包

macOS 需 Xcode Command Line Tools；Windows 需 MSVC C++ 构建工具、Windows SDK、Rust MSVC 工具链与 WebView2。依赖需事先安装，不通过本项目脚本修改系统环境。跨平台检出后，先运行对应的 Tauri 开发或构建命令，使其同步当前平台的 Cargo 特性，再单独运行 Cargo 测试与 Clippy；直接使用另一平台留下的清单可能触发特性一致性错误。

| 执行环境 | 命令                  | 产物                                                                                                 |
| -------- | --------------------- | ---------------------------------------------------------------------------------------------------- |
| macOS    | `pnpm bundle:mac`     | `src-tauri/target/release/bundle/macos/Timelet.app` 与 `Timelet-0.1.0-macos-arm64.dmg`（按当前架构） |
| Windows  | `pnpm bundle:windows` | `Timelet-0.1.0-windows-x64-setup.exe`（NSIS 安装向导可选当前用户或所有用户）                         |

macOS 命令按本机构架构建，当前 Apple Silicon 产物不是 Intel/Universal 包（可通过 `node scripts/bundle-desktop.mjs macos-x64` 构建 Intel 包）。最低系统声明为 macOS 12.0，仍需对应旧系统实测。打包命令使用 Cargo 锁文件，并明确跳过分发签名；本地运行的临时签名不等于 Developer ID 签名或公证，不能承诺下载到其他设备后可直接通过系统安全检查。

Apple Silicon 本机可运行 `hdiutil verify src-tauri/target/release/bundle/dmg/Timelet-0.1.0-macos-arm64.dmg` 校验磁盘映像。用户安装、升级、重启、自启和通知权限需在正式分发配置下另行验收。

Windows 安装界面为简体中文，采用单包 NSIS 向导（`installMode: "both"`），安装时可按需选择“仅为当前用户安装”或“为所有用户安装”（选择所有用户时自动请求 UAC）。普通环境推荐安装到当前用户目录；需要切换安装范围时请先卸载原安装，默认不删除应用数据。安装、更新或卸载时如果 Timelet 正在运行，安装程序会先提示关闭。缺少 WebView2 时需要联网下载并安装运行时；Windows ARM 上的 x64 仿真测试与原生 ARM64（`node scripts/bundle-desktop.mjs windows-arm64`）验收分别记录。

“macOS 安装包构建”工作流当前执行 macOS arm64 检查和打包，本地仍可使用 Windows 单包构建命令。参见 [工作流与触发条件](docs/GIT_WORKFLOW.md#2-分支规范)。

登录 GitHub 后在 Actions 运行详情核对提交号及结果，从 Artifacts 下载 `Timelet-macos-arm64-…`。下载项包含 DMG、保留权限的 APP 归档及 `SHA256SUMS.txt`，保留 7 天。产物用于验证，正式安装包、发布签名与完整桌面验收仍待完成。

## 发布更新

发版前将与仓库内置公钥配对的私钥内容配置到 GitHub Actions 的 `TAURI_SIGNING_PRIVATE_KEY`。本地私钥保存在 `~/.tauri/timelet-updater.key`，文件权限为 `0600`，使用空口令。保留安全备份。若使用带口令的签名私钥，同时配置 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

推送 `v<版本>` 标签触发 [Signed desktop release](.github/workflows/release.yml)。CI 在构建时使用该版本，例如 `v0.2.0` 或 `v0.2.0-beta.1`。工作流验证 macOS 和 Windows 四个平台的更新包签名，将安装包、签名、通道清单和 `SHA256SUMS.txt` 一起发布。测试版使用 `updater-beta` Release 上的 `beta.json`，该 Release 需要允许替换资产。正式版使用 GitHub Latest 上的 `latest.json`。

更新包的 Minisign 签名用于应用内验签。macOS 工作流使用临时系统签名。面向公众分发前仍需按目标平台验证 Developer ID、公证及 Windows 安装权限。

## 许可证

[GPL-3.0](./LICENSE)
