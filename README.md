<p align="center">
  <img src="src/assets/app-icon.png" alt="" width="92" />
</p>
<h1 align="center">Timelet · 时屿</h1>
<p align="center">在 Mac 菜单栏里看倒数日、记录坚持的天数，也让时屿在约定的时刻提醒你。</p>
<p align="center">
  <a href="https://github.com/littleseven2003/Timelet/releases/tag/v0.1.0"><img src="https://img.shields.io/badge/版本-v0.1.0-30778A" alt="版本 v0.1.0" /></a>
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon-48796E" alt="适用于 Apple 芯片 Mac" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-GPL--3.0-267575" alt="GPL-3.0 许可证" /></a>
</p>
<p align="center">
  <a href="https://github.com/littleseven2003/Timelet/releases/download/v0.1.0/Timelet-0.1.0-macos-arm64.dmg"><img src="https://img.shields.io/badge/下载%20Mac%20版-DMG-126D86?style=for-the-badge" alt="下载 Mac 版安装包" /></a>
</p>

<p align="center">
  <a href="#下载与安装">下载安装</a> ·
  <a href="#核心亮点">核心亮点</a> ·
  <a href="#主界面">主界面</a> ·
  <a href="#快捷面板">快捷面板</a> ·
  <a href="#常见问题">常见问题</a>
</p>

<hr />

## 核心亮点

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>倒数日 · 正数日 · 提醒</h3>
      <p><strong>一眼看清还有多久、过了几天、几点该做。</strong></p>
      <p>给旅行设倒数日，从第一篇日记开始正数，给还书定个提醒。</p>
    </td>
    <td width="50%" valign="top">
      <h3>快捷面板与近屿</h3>
      <p><strong>点一下菜单栏，就能看到最挂念的日子。</strong></p>
      <p>把旅行设为「近屿」，它就会出现在快捷面板最上方。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>系统通知</h3>
      <p><strong>到点收到 Mac 通知，忙时可以稍后处理。</strong></p>
      <p>在时屿里选 5、10 或 30 分钟后再提醒，也可以在开会时暂停全部提醒。</p>
    </td>
    <td width="50%" valign="top">
      <h3>本地存储与备份</h3>
      <p><strong>记录留在自己的 Mac，换机也能带走。</strong></p>
      <p>无需账号，在设置里导出 JSON 备份，再到新电脑上预览并导入。</p>
    </td>
  </tr>
</table>

## 主界面

**所有日子都在这里。** 按名称搜索、按分组筛选，或切到「时线」按日期浏览。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/main-dark.png" />
  <img src="docs/images/main-light.png" alt="时屿主窗口：距海岛旅行还有 12 天，归还图书的时间是 17:30，航海日记已写了 38 天。" width="1080" />
</picture>

## 快捷面板

<table>
  <tr>
    <td width="42%" align="center" valign="middle">
      <img src="docs/images/panel.png" alt="快捷面板顶部是海岛旅行，下方列出还书提醒和写日记的天数" width="320" />
    </td>
    <td valign="middle">
      <p><strong>看近屿。</strong>点菜单栏图标看置顶的日子。想直接看到剩余时间，可在「设置 → 菜单栏 / 系统托盘」中开启显示。</p>
      <p><strong>记一件事。</strong>点右上角的「＋」，选条目类型并填好名称和日期。创建提醒时再选具体时间。</p>
      <p><strong>找一条记录。</strong>点底部的「打开主窗口」，就能在全部条目中搜索。</p>
    </td>
  </tr>
</table>

## 下载与安装

1. 下载 [Timelet 0.1.0 安装包（DMG）](https://github.com/littleseven2003/Timelet/releases/download/v0.1.0/Timelet-0.1.0-macos-arm64.dmg)。
2. 双击 DMG，把 **Timelet** 拖进 **Applications（应用程序）** 文件夹。
3. 从「应用程序」打开 **Timelet**，点击屏幕顶部的菜单栏图标。

> [!NOTE]
> 当前安装包适用于 **Apple 芯片的 Mac**。点左上角苹果菜单 →「关于本机」，查看「芯片」一栏。Intel Mac 暂无现成安装包，Windows 版仍在计划中。

> [!TIP]
> **首次打开时提示无法验证开发者？** 当前安装包未经 Apple 开发者分发签名和公证。确认文件来自本项目的发布页并决定继续后，关闭提示，前往「系统设置 → 隐私与安全性」，找到 Timelet，点「仍要打开」并按提示确认。[Apple 操作说明](https://support.apple.com/zh-cn/guide/mac-help/mh40616/mac)

## 常见问题

<details>
<summary>生日和工作日提醒需要每次重新设置吗？</summary>

**设置一次重复规则即可。** 生日可选「每年」重复，当天显示「就是今天」，次日开始下一轮倒数。只填日期的倒数日支持每周、每月或每年重复。指定时刻的倒数日和提醒还可选每天或周一至周五。

</details>

<details>
<summary>数据保存在哪里？需要账号吗？</summary>

**条目和设置保存在本机，无需账号。** 在访达选择「前往 → 前往文件夹」，输入 `~/Library/Application Support/com.littleseven.timelet/` 即可查看。

</details>

<details>
<summary>换电脑时，怎样带走记录？</summary>

**在旧电脑导出备份，再到新电脑导入。** 打开「设置 → 备份与恢复」，点「导出数据」。把 JSON 文件复制到新电脑，在同一页点「选择备份…」，预览后确认。

- **合并**会保留本机条目和设置，补上新条目。
- **替换**会按备份恢复条目、分组和设置。导入前时屿会自动备份，可点「打开备份文件夹」查看。

</details>

> [!IMPORTANT]
> **备份文件里的文字可以直接读取。** 请把导出的 JSON 保存在只有你或受信任的人能访问的位置。

<details>
<summary>到了时间，为什么没收到通知？</summary>

**确认时屿正在运行、提醒未暂停，再检查两处通知开关。** 在「设置 → 提醒与通知」点「请求通知权限」，此前拒绝过可点「打开系统通知设置」为 Timelet 开启通知。然后打开对应条目，确认已启用「系统通知」。

</details>

<details>
<summary>能用深色模式或英文界面吗？</summary>

**支持浅色、深色和跟随系统，当前界面为简体中文。** 在「设置 → 外观主题」选择主题。v0.1.0 尚未提供语言切换选项。

</details>

<details>
<summary>怎么检查新版本或体验测试版？</summary>

**打开主窗口后会自动在后台检查，也可以在「设置 → 更新与通道」手动检查。** 默认开启自动测速，会从 GitHub 和内置加速源中挑选最快线路；切换为「测试版」通道即可抢先体验新功能。下载并校验通过后，点「立即重启更新」即可完成升级，原有记录和设置都会保留。

</details>

<hr />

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

设计与维护资料见[产品设计](docs/DESIGN.md)、[演进计划](docs/EVOLUTION_PLAN.md)、[验收记录](docs/VALIDATION.md)和[协作规范](docs/GIT_WORKFLOW.md)。发布签名更新需在 GitHub Secrets 配置 `TAURI_SIGNING_PRIVATE_KEY`（本地测试密钥位于 `~/.tauri/timelet-updater.key`），推送 `v*` 标签后由 [release.yml](.github/workflows/release.yml) 生成对应通道的 `latest.json` / `beta.json`。

</details>
