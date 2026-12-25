# 项目介绍

首先感谢原作者的开源，原项目 Tai 是用于在 Windows 上统计**软件**使用时长和**网站**浏览时长。

Taix 是 [Tai](https://github.com/Planshit/Tai) 的一次技术及架构的全面迁移：

- 当前客户端已完成 .NET 10 AOT 和 Avalonia 的迁移
- 已实现客户端与服务端的分离
- 服务端采用 Rust 进行全面重写，采用更高效准确的计时方案，资源占用可以忽略不计

### 协同组件

当前项目由以下组件协同工作：

| 组件 | 说明 |
|------|------|
| taix-shell | 创建客户端托盘，负责托管 server、monitor 与插件进程 |
| taix-server | 提供数据访问接口，接收浏览器插件和统计进程数据并写入 SQLite |
| taix-monitor | 监控应用使用与焦点切换，通过本地命名管道/Unix 套接字与 server 通讯 |

以上后台组件由 taix-shell 统一管理。使用默认服务端时，客户端启动会检查并按需拉起 taix-shell：Windows 需保证 `taix-shell.exe` 与客户端在同一目录，macOS 使用 `/Applications/TaixTools`；设置自定义 `TAIX_SERVER` 时不会拉起本地后台。

### 安装与卸载

#### Windows

- 推荐使用 Release 页面的 Setup 安装器，安装过程不再依赖 WebView2，会自动注册服务并启动
- 绿色版解压后以管理员身份运行 `install.ps1`；卸载运行 `uninstall.ps1`
- 绿色版移动目录后，在新目录重新运行 `install.ps1` 即可刷新计划任务与安装位置记录，卸载不会误删其他安装记录

#### macOS

- 下载 macOS arm64 DMG（macOS 12.0+，Apple Silicon），将 `Taix.app` 拖入 `Applications` 后启动
- 首次启动会自动打开「Taix 设置助手」，由它将后台组件部署到 `/Applications/TaixTools` 并注册登录自启（默认开启）
- 后续版本替换 `Taix.app` 后，首次启动会自动更新后台组件
- 卸载可在客户端「设置 → 关于 → 卸载 Taix…」执行，或运行 `/Applications/TaixTools/uninstall.sh`
- 若被 Gatekeeper 拦截，可先对 DMG 执行 `xattr -dr com.apple.quarantine ~/Downloads/Taix-<版本>-macos-arm64.dmg`，或按系统提示放行

### 常见问题

#### 客户端提示「无法连接到服务端」

通常是本地后台未成功启动。使用默认服务端时，打开客户端会自动尝试拉起 taix-shell；若仍失败，请优先查看 server 日志，常见原因包括端口占用、程序文件缺失或数据库损坏。若设置了自定义 `TAIX_SERVER`，客户端不会拉起本地后台，请确认目标服务端可访问。

- **端口占用**：server 默认占 `127.0.0.1:37091`、浏览器扩展 WebSocket 占 `8908`。若 37091 被占用，可设置环境变量 `TAIX_SERVER` 更换端口（如 `http://127.0.0.1:37100`，客户端与 server 均读取该变量）
- **日志位置**：macOS 在 `~/Library/Logs/Taix/`，Windows 在程序目录的 `Logs\`；单文件按大小上限截断，可用 `TAIX_LOG_DIR` 覆盖

### 运行表现

3 个应用协作长期运行下的内存情况：

![内存占用](a1.png)

## 对Tai数据兼容

- 在 1.2.0 前支持 Tai 最新版本的 db 文件，1.2.0 及后的新版本暂不确定。不过当前程序有对旧版数据有较为完整的数据迁移步骤，理论上是支持的
- 迁移前会自动校验数据库完整性、写锁并备份原库（`data.db.backup.YYYYMMDD_HHMMSS`），但仍建议迁移前手动保留一份 db 备份

## 部分界面

![界面展示1](a2.png)

![界面展示2](a3.png)