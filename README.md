<p align="center">
  <img src="src/assets/app-icon.png" alt="" width="92" />
</p>
<h1 align="center">Timelet · 时屿</h1>
<p align="center">时屿是 Mac 菜单栏里的日期和提醒工具。点一下，就能看到离旅行还有几天、写日记坚持了多久，以及今天几点还书。</p>
<p align="center">
  <a href="https://github.com/littleseven2003/Timelet/releases/tag/v0.1.0"><img src="https://img.shields.io/badge/版本-v0.1.0-30778A" alt="版本 v0.1.0" /></a>
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon-48796E" alt="适用于 Apple 芯片 Mac" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-GPL--3.0-586975" alt="GPL-3.0 许可证" /></a>
  <a href="https://github.com/littleseven2003/Timelet/actions/workflows/windows-build.yml"><img src="https://github.com/littleseven2003/Timelet/actions/workflows/windows-build.yml/badge.svg?branch=main" alt="macOS 安装包构建状态" /></a>
</p>
<p align="center">
  <a href="https://github.com/littleseven2003/Timelet/releases/download/v0.1.0/Timelet-0.1.0-macos-arm64.dmg"><img src="https://img.shields.io/badge/下载%20Mac%20版-DMG-126D86?style=for-the-badge" alt="下载 Mac 版安装包" /></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/main-dark.png" />
  <img src="docs/images/main-light.png" alt="时屿主窗口：距海岛旅行还有 12 天，归还图书的时间是 17:30，航海日记已写了 38 天。" width="1080" />
</picture>

## 下载与安装

当前版本适用于 **Apple 芯片的 Mac**。不确定机型时，点左上角苹果菜单 →「关于本机」，查看「芯片」一栏。Intel Mac 暂无现成安装包，Windows 版仍在计划中。

1. 打开 [v0.1.0 下载页](https://github.com/littleseven2003/Timelet/releases/tag/v0.1.0)，在 **Assets（下载文件）** 中点 `Timelet-0.1.0-macos-arm64.dmg`。
2. 双击下载好的文件，把 **Timelet** 图标拖进 **Applications（应用程序）** 文件夹。打开「应用程序」，双击 Timelet。
3. 点击屏幕顶部菜单栏里的时屿图标，就能打开快捷面板。

<details>
<summary>首次打开时，Mac 提示无法验证开发者，怎么办？</summary>

当前安装包尚未使用 Apple 的开发者分发签名，也未经 Apple 公证。如果你确认文件来自上面的项目下载页，并决定继续使用，先关闭提示，再到苹果菜单 →「系统设置」→「隐私与安全性」。找到关于 Timelet 的提示，点「仍要打开」，按系统提示确认。不同 macOS 版本的按钮名称略有差异。[Apple 操作说明](https://support.apple.com/zh-cn/guide/mac-help/mh40616/mac)

</details>

## 记下第一件事

在快捷面板点右上角的 **＋**，选一种条目，填好名称和日期。选「提醒」时还要填具体时间。

| 你想知道什么       | 选哪一种   | 试着记一笔                                  |
| ------------------ | ---------- | ------------------------------------------- |
| 离出发还有几天？   | **倒数日** | 记下旅行出发日，每天看剩余天数。            |
| 这件事坚持多久了？ | **正数日** | 填入第一次写日记的日期，从那天开始计数。    |
| 到点该做什么？     | **提醒**   | 记下还书日期和下午 5:30，打开「系统通知」。 |

**重复发生的事只需记一次。** 例如，每年的生日只填日期，选择「每年」重复。当天会显示「就是今天」，次日再开始倒数。只填日期的倒数日支持每周、每月或每年重复。加上时刻的倒数日和提醒，还可以选每天或周一至周五。

## 从菜单栏看今天

<p align="center">
  <img src="docs/images/panel.png" alt="菜单栏快捷面板，最上方是海岛旅行，下方列出还书提醒和写日记的天数" width="320" />
</p>

- **看最挂念的一件事。** 把旅行设为「近屿」，它就会出现在面板最上方。在「设置 → 菜单栏 / 系统托盘」里还可以让菜单栏图标旁直接显示剩余时间。
- **忙完再处理提醒。** 到点后，在时屿里完成本次提醒，或选 5、10、30 分钟后再提醒。开会时可以暂停全部提醒，结束后再恢复。
- **找以前记的日子。** 点面板底部的「打开主窗口」，按名称搜索、按分组筛选，或切到「时线」按日期浏览。

## 常见问题

<details>
<summary>数据保存在哪里？需要账号吗？</summary>

时屿把条目和设置保存在这台 Mac 上，无需注册。想查看文件时，打开访达，选择「前往 → 前往文件夹」，粘贴 `~/Library/Application Support/com.littleseven.timelet/`，再按回车。

</details>

<details>
<summary>换电脑时，怎样带走记录？</summary>

在旧电脑打开「设置 → 备份与恢复」，点「导出数据」，把保存的 JSON 备份文件复制到新电脑。在新电脑上的同一页点「选择备份…」，预览后再确认。「合并」会保留本机已有的条目和设置，补上新条目。「替换」会按备份恢复条目、分组和设置。导入前，时屿会自动留下一份备份，可从「打开备份文件夹」找到。备份里的文字可以直接读取，请妥善保管。

</details>

<details>
<summary>到了时间，为什么没收到通知？</summary>

打开「设置 → 提醒与通知」，点「请求通知权限」并允许。如果之前拒绝过，点「打开系统通知设置」，找到 Timelet 并开启通知。再打开对应条目，确认「系统通知」已开启，特别是从模板创建的条目。到点时请保持时屿运行，并确认提醒未暂停。

</details>

<details>
<summary>能用深色模式或英文界面吗？</summary>

在「设置」的「外观主题」中可选浅色、深色，或跟随系统。v0.1.0 的界面使用简体中文。项目已预留英文翻译，目前应用内没有语言切换选项。

</details>

<details>
<summary>开发者说明 · 本地运行、检查与打包</summary>

使用 Node.js 24、pnpm 11.9.0 与 Rust stable。在 macOS 上安装 Xcode Command Line Tools 后，从项目根目录运行：

```bash
pnpm install --frozen-lockfile
pnpm tauri dev     # 本地调试
pnpm check:desktop # 检查桌面端编译
pnpm lint          # 检查前端代码
pnpm test          # 运行前端测试
pnpm bundle:mac    # 在 Mac 上生成安装包
```

设计与维护资料见[产品设计](docs/DESIGN.md)、[演进计划](docs/EVOLUTION_PLAN.md)、[验收记录](docs/VALIDATION.md)和[协作规范](docs/GIT_WORKFLOW.md)。

</details>
