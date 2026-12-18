# Timelet Git 协作规范

本规范适用于 Timelet 的日常维护、外部贡献和 AI 协作。路线图与阶段范围见 [EVOLUTION_PLAN.md](EVOLUTION_PLAN.md)，平台构建入口见 [README](../README.md)，实机结果见 [VALIDATION.md](VALIDATION.md)。

## 1. Commit 规范

新提交的标题使用 `<type>(<scope>): <中文简洁描述>`。type、scope 用小写英文，词间用短横线，冒号后空一格。描述写清动作和对象，句末省略标点。需要补充背景时，空一行后说明变更原因、兼容影响或关联 Issue（如 `Refs #42`）。有破坏性变更时，在正文尾部以 `BREAKING CHANGE: <受影响范围及迁移方式>` 标明。

| Type                | 用途                                                               |
| ------------------- | ------------------------------------------------------------------ |
| `feat` / `fix`      | 新增用户能力 / 修复缺陷                                            |
| `docs` / `test`     | 只改文档 / 只改测试或测试样例                                      |
| `refactor` / `perf` | 重构且保持外部行为 / 性能改进                                      |
| `style`             | 代码格式改动，例如空白与缩进。用户可见的界面改动用 `feat` 或 `fix` |
| `build` / `ci`      | 构建与打包 / 持续集成工作流                                        |
| `chore` / `revert`  | 工程维护、依赖或升版 / 回退提交，正文注明目标 SHA 与原因           |

| Scope                                                        | 适用范围                                       |
| ------------------------------------------------------------ | ---------------------------------------------- |
| `entry`、`panel`、`window`、`tray`、`settings`、`ui`、`i18n` | 条目、面板、窗口、托盘、设置、共用界面、多语言 |
| `storage`、`reminder`、`notification`                        | 本地数据与迁移、提醒规则与调度、系统通知适配   |
| `macos`、`windows`、`build`、`ci`                            | 平台适配、构建与安装包、工作流                 |
| `deps`、`workflow`、`milestone`、`release`                   | 依赖、仓库协作、路线图、版本发布               |

选择变更的主要职责。新增稳定模块需要独立 scope 时，在相关 PR 中同步维护上表。历史上的 `docs: …`、`chore: …` 等提交原样保留。

| 推荐                                          | 避免                              |
| --------------------------------------------- | --------------------------------- |
| `fix(entry): 修正当天条目的过期判定`          | `修了几个问题`                    |
| `feat(notification): 增加 macOS 通知撤回能力` | `Feat(Notification): add support` |
| `docs(workflow): 补充发布验收流程`            | `chore: update`                   |

- 每个提交聚焦一个可理解、可评审、可回退的意图。按存储、界面、通知和独立文档等职责拆分，需要同时更新的清单与锁文件、实现与对应回归用例一起提交。保证中间提交能够验证，移除无关格式化。
- AI 协作时先确认当前分支和工作区，逐文件核对差异与暂存内容（`git diff`、`git diff --cached`）。保留用户与其他协作者的改动，按文件或代码块暂存；由授权维护者决定是否提交、推送、合并、发版或改写历史。披露影响评审的 AI 改动及验证范围，实测结果须有实际证据。

## 2. 分支规范

仅 `main` 常驻。短期分支用小写英文及短横线，名称反映任务范围。

| 分支         | 用途与示例                             |
| ------------ | -------------------------------------- |
| `feat/*`     | 用户能力，例如 `feat/reminder-storage` |
| `fix/*`      | 缺陷修复，例如 `fix/tray-position`     |
| `docs/*`     | 文档，例如 `docs/git-workflow`         |
| `chore/*`    | 工程维护，例如 `chore/refresh-deps`    |
| `refactor/*` | 重构，例如 `refactor/storage-io`       |
| `release/*`  | 已确认的发版准备，例如 `release/0.2.0` |

从最新 `main` 创建分支。例如工作区干净时执行以下命令，有 fork 时使用指向上游仓库的远端名。

```bash
git fetch origin
git switch -c feat/reminder-storage origin/main
```

合入前同步最新基线，复验冲突处理和实际待合入内容。共享分支只追加提交。合入后先 `git fetch origin`，确认远端分支尖端和待清理本地提交均已处理、无后续分支依赖、无其他协作者或 worktree 仍在使用，再删除。常规合并可用 `git merge-base --is-ancestor <branch> origin/main` 核对祖先关系，切离后用 `git branch -d <branch>`；Squash 则以已合并的 PR、其最终分支 SHA 及无后续改动为证据，经分支所有者确认后清理。远端分支由有权限的维护者在 PR 页面或通过 `git push origin --delete <branch>` 删除。保留未合并的用户分支和历史里程碑提交。

[macOS 安装包构建](../.github/workflows/windows-build.yml) 要求推送同时匹配分支与路径。分支为 `main`、`feat/**`、`fix/**`，路径包括工作流本身、`src/**`、`src-tauri/**`、`public/**`、`package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`、根目录 `*config*` 和 `index.html`。仅开 PR 或打标签不会触发，纯文档推送通常跳过。当前仅跑 macOS arm64 检查及 APP/DMG 打包，Windows 作业已暂停。

分支或路径未命中时，在 PR 记录本地验证。需要远端构建时，由维护者对同仓库对应分支用 `workflow_dispatch` 运行并核对 SHA。外部 PR 若需复验，可由维护者审阅后在本地或同仓库审阅分支运行并记录所用基线和 SHA。无需为了触发 CI 给任务换前缀。

## 3. Main 分支规范

- 禁止强推、删除 `main` 和未经验证的直推。常规变更通过 PR，个人维护也使用 PR 记录验证。仅当远端规则允许、项目所有者明确授权且同等审查和验证已有可追溯记录时，才可按已有流程在本地合并后推送。发现主干回归时，通过新 PR 修复或回退。
- 有 GitHub 设置权限时，对 `main` 启用禁止强推和删除、要求 PR 的规则。团队有第二位维护者时要求至少一人批准并解决审查讨论。保留 merge commit 选项，避免开启与之冲突的线性历史限制。本规范描述采用的策略，托管端设置由维护者核实。
- 当前打包作业带分支及路径过滤，不将它配置成适用于所有 PR 的 required check。对需要构建的变更，在 PR 逐次核对运行与合入基线。今后若接入必跑的 PR 检查，再将对应作业设为 required check，以免被过滤的工作流令 PR 卡在 Pending。[GitHub 所需状态检查说明](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks)

涉及代码、依赖、构建或版本的变更，合入前在对应平台按顺序执行以下检查。先运行 Tauri 命令同步当前平台 Cargo 特性，并在结束时检查是否产生意外清单或锁文件差异。

```bash
pnpm install --frozen-lockfile
pnpm lint
pnpm test
pnpm build
pnpm check:desktop
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked --lib
```

- PR 记录通过、失败或未执行的项目、平台、SHA 及 Actions 链接（如有）。纯文档或模板仅复核差异、格式、链接和模板结构，并写明代码检查不适用。更新基线或修冲突后，复跑受影响检查。
- 涉及原生行为时，按改动覆盖实机托盘、窗口、通知权限及动作、安装或升级。涉及数据时用独立标识和隔离数据验证迁移、写入失败与重启。记录到 PR，阶段性验收同步 [VALIDATION.md](VALIDATION.md)。当前 Windows 暂缓的范围及影响须明确记录；声明支持某平台的发布须完成该平台验收。
- 默认使用 GitHub **Create a merge commit**，等价于 `git merge --no-ff`。多步功能、迁移、原生适配、阶段与发布集成保留分支历史，编辑合并标题使其符合第 1 节。只在维护者确认历史无独立追踪价值的小型、单目的文档或仓库维护 PR 中使用 **Squash and merge**。检查 squash 后的标题并记录于 PR，保留已有历史，不使用 Rebase and merge。

## 4. PR 规范

标题沿用提交格式，例如 `fix(tray): 修正混合缩放下的弹窗定位`。目标分支为 `main`。使用仓库 PR 模板填写动机、范围、关联 Issue、验证结果、兼容影响和待办。完整解决 Issue 且希望合并后自动关闭时填 `Closes #42`，仍有后续步骤时用 `Refs #42`。

- 作者确认差异聚焦、锁文件同步、CI 运行对应提交、实机证据准确。界面变更可附经过脱敏的截图或录像，涉及旧数据及安装升级时说明备份、迁移和回退办法。
- Reviewer 检查需求边界、原子性与可回退性，关注已有数据兼容、权限与平台差异、构建和锁文件、自动检查及实际桌面操作覆盖。未解决的阻塞意见或适用检查失败时继续在分支修复。
- 合并前清除调试日志、临时产物、工作进度占位和无关差异，检查基线与验证记录，处理审查讨论。按第 2 节收尾分支。

## 5. Issue 规范

- Bug 反馈使用 Bug 模板，记录应用版本或 SHA、操作系统版本与架构、安装来源、复现步骤、预期与实际结果及发生频率。附件脱敏后提供。安全漏洞或密钥泄露请通过维护者的私密渠道联系。
- 功能提案使用功能模板，说明用户场景、当前困难、预期行为、可验收结果，以及涉及的平台与数据影响。较大提案分成可独立验收的任务，每个子任务标注范围、依赖、完成判据，双向链接父 Issue 与实施 PR。
- 维护者按需创建和分配标签。类型选 `bug`、`enhancement`、`task` 或 `documentation`；平台选 `platform:macos`、`platform:windows` 或 `platform:shared`；补充状态可用 `needs-info`、`blocked`。模板提交后可由维护者补标，现有标签可复用。
- Milestone 记录交付节点（如 M4 或后续发布里程碑）。路线图标签从 `P0` 至 `P4` 选所属阶段：可靠性基线、界面管理、基础提醒、增强能力、数据与发布验收。它们用于追踪 [演进计划](EVOLUTION_PLAN.md)，紧急程度另记在 Issue。阶段标签、Milestone 与版本号各自管理。

## 6. .gitignore 规范

忽略依赖、可重建产物、本地状态和私密资料，保留复现构建及验收需要的源码、公共配置、锁文件和脱敏测试样例。新增规则优先限定实际目录或文件，检查已跟踪的文件和应保留的例外。

| 范围                  | 处理                                                                                                                                                                                                                                                            |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Node/Vite、Rust/Tauri | 忽略 `node_modules/`、根目录 `.pnpm-store/`、`dist/`、`dist-ssr/` 及 `*.tsbuildinfo`。`src-tauri/.gitignore` 负责 `target/` 和 `gen/schemas/`。保留两端锁文件、Tauri 配置、capabilities 和打包图标。                                                            |
| 系统与 IDE            | 忽略 `.DS_Store`、`Thumbs.db`、`Desktop.ini`、IDE 本地文件与交换文件。保留根目录 `.vscode/extensions.json` 共享推荐。                                                                                                                                           |
| 本地配置与凭据        | 忽略 `.env`、`.env.*`、`.envrc`、`*.local` 及常见签名凭据和 provisioning profile。`.env.example` 只放变量名和占位值。实际签名凭据存放在仓库外，按需从受控密钥存储注入。                                                                                         |
| 测试与 AI 协作        | 保留 `AGENTS.md` 的本地忽略约定。草稿、会话导出、临时配置、隔离数据、测试 APP 和手动验收手册放在根目录 `temp/` 或仓库外。忽略本地日志、根目录测试报告与缓存，以及误放在根目录的实际条目、设置、窗口状态及其备份和临时文件。原生测试使用独立应用标识与测试数据。 |

禁止提交真实条目或设置、备份和迁移快照、带个人信息的日志/截图、访问令牌、签名私钥、凭据环境文件、编译与安装产物。先用 `git check-ignore -v <path>` 核对匹配，再检查 `git status --short` 和 `git diff --cached`。忽略规则只影响未跟踪文件，发现已跟踪的敏感信息应立即告知维护者、吊销或轮换凭据，并由维护者处理索引与历史。

## 7. 版本号管理

当前开发基线为 `0.1.0`。版本字段写 `X.Y.Z`，发布标签加 `v`，如 `v0.2.0`。在 `0.y.z` 阶段，兼容修复增加 patch，成组功能或需通知用户的兼容变更增加 minor，附迁移说明。公开承诺的行为和数据兼容边界明确、发布验收达标后，可批准迈向 `v1.0.0`。从 1.0 起，兼容修复增加 patch、兼容能力增加 minor、破坏兼容增加 major；增加高位时低位归零。[SemVer 2.0.0](https://semver.org/lang/zh-CN/)

Milestone 表示工作进度，例如 M4 或 P2-A 完成后可以继续沿用 `0.1.0`。公开验证版本使用 `X.Y.Z-alpha.1`、`X.Y.Z-beta.1` 或 `X.Y.Z-rc.1`，标签保留同一后缀，在 GitHub 标成 Pre-release。构建前验证目标平台能否正确读取并打包拟用版本，预发布也须通过其声明支持的安装测试。`v0.2.0` 等示例由项目所有者按实际范围决定。

| 文件                        | 同步要求                                                                                                                                                                            |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `package.json`              | 更新根包 `version`。                                                                                                                                                                |
| `src-tauri/Cargo.toml`      | 更新 `[package].version`。                                                                                                                                                          |
| `src-tauri/Cargo.lock`      | 用 Cargo 更新名为 `timelet` 的包记录。可用 `cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1` 同步清单后检查差异，避免顺带升级依赖，再执行第 3 节的锁定检查。 |
| `src-tauri/tauri.conf.json` | 更新顶层 `version`；检查平台覆盖配置有无独立版本字段，当前各覆盖文件继承基础版本。                                                                                                  |
| `pnpm-lock.yaml`            | 当前只锁依赖，根 importer 无应用版本字段。升版后用 `pnpm install --frozen-lockfile` 验证；只有依赖清单变化时才用 pnpm 更新锁文件。                                                  |
| `README.md` 等              | 更新当前版本提示及适用的发行说明、支持范围。有自动更新宣告或元数据时一并核对。                                                                                                      |

1. 项目所有者确认版本、平台、签名方式与发布范围。从最新 `main` 创建 `release/<版本>`，在同一 PR 更新版本字段、锁文件和说明，检查干净检出的构建和安装。按第 3 节合入。
2. 对 `main` 上拟标记的精确 SHA 完成构建、功能及安装验收。macOS 按发布范围验证应用启动、许可、签名/公证与升级；发布 Windows 时验收对应 NSIS 安装范围、升级/卸载和签名。核对版本、架构、产物来源及 SHA-256。当前 Actions 产物仅保留 7 天，现有打包命令跳过分发签名，正式产物须符合已确认的分发方式。
3. 维护者确认远端标签名未占用后，在已验收的 `main` 提交创建注释标签，例如 `git tag -a v0.2.0 <已验收SHA> -m "Timelet v0.2.0"`，并仅推送该标签（`git push origin refs/tags/v0.2.0`）。现有工作流没有 tag 发布触发器。
4. 在 GitHub 创建对应标签的 Release，上传经核验的安装包与 `SHA256SUMS.txt`，写明变更、已知限制、系统与架构、安装和升级方式。对预发布启用 Pre-release 标记。公开后保留标签与产物的对应关系，修正代码或替换产物需发新版本。

## 双语更新说明

在发布工作流运行前，为目标标签准备 GitHub Release 草稿。在正文中使用以下两个二级标题，每条变更占一行。

```markdown
## 中文

- 改进搜索结果的排序。
- 修复深色模式下的文字对比度。

## English

- Improve the order of search results.
- Fix text contrast in dark mode.
```

`publish-updater.sh` 读取草稿正文，`release-updater.mjs` 将 `body` 原样写入清单的 `notes`。客户端按界面语言选择对应分段，缺少译文时使用另一段。未准备草稿时，工作流使用 GitHub 自动生成的更新说明。客户端保留变更标题和换行，省略提交类型、作者、PR 链接和完整对比链接。发布后只修改 Release 正文不会同步已上传的清单。
