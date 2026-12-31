<p align="center">
  <img src="assets/logo/linux/hicolor/256x256/apps/stoat.png" alt="Stoat" width="112" height="112">
</p>

<h1 align="center">Stoat · 白鼬</h1>

<p align="center">
  <strong>All your agents. One workspace.</strong><br>
  一个工作空间，连接所有智能体。
</p>

Stoat is a lightweight, open-source workspace for AI agents. Chat with Claude Code, Codex and Pi side by side, track each task, and continue on a paired phone.

Stoat 是一款轻量、开源的 AI 智能体工作空间。你可以在同一个窗口里与 Claude Code、Codex 和 Pi 分屏对话，查看各项任务的进展，也可以用配对的手机继续操作。

Stoat manages sessions with [Herdr Core](https://github.com/herdrdev/herdr-core), with parts of the interface inspired by [herdr-app](https://github.com/herdrdev/herdr-app).

Stoat 用 [Herdr Core](https://github.com/herdrdev/herdr-core) 管理智能体会话，部分界面设计参考了 [herdr-app](https://github.com/herdrdev/herdr-app)。

**Project status · 项目进度**

Development previews are available for macOS, Windows, iOS and Android. See the [product requirements](docs/product-requirements.md) for the first release.

目前提供 macOS、Windows、iOS 和 Android 开发版。首版目标见[产品需求](docs/product-requirements.md)。

## Desktop preview · 桌面开发版

The macOS and Windows clients share a native Rust interface built with egui and wgpu. Build from source with Rust stable and [Herdr Core](https://herdr.dev/core). Install the agent CLIs you use on each host. The packages include Herdr Core, but agent CLIs and credentials remain on the host.

当前源码提供 macOS 和 Windows 桌面开发版。用 Rust stable 构建，图形界面由 egui 和 wgpu 直接绘制。开发环境需要 [Herdr Core](https://herdr.dev/core)。如系统找不到 `herdr-core`，可将 `STOAT_HERDR_BIN` 设为它的绝对路径。请在实际运行任务的主机上安装并登录所需的 Codex、Claude Code 或 Pi。

```sh
cargo run --locked
```

首次启动时，选择文件夹，点击「添加项目」。将鼠标移到项目行，点击右侧出现的新对话图标，或按 `⌘T` 打开选择页。切换项目的初始快捷键是 `F`，用上下键和回车确认。选择页只列出项目所在主机上已检测到且允许显示的智能体，终端始终保留。默认选中第一个可用的智能体。按每行右侧的快捷键启动对应程序。分屏时先选择方向，再在新窗格中选择项目和类型。

在「设置 → 智能体」用开关控制显示，拖动六点手柄排序，也可以聚焦手柄后按 ↑ 或 ↓。按 Esc 或拖出列表松手可取消。安装新智能体后，点击「重新检测」刷新已连接的主机。检测期间保留上次结果。

在「设置 → 快捷键 → 新对话选择页」点击键位，再按下新键，即可修改切换项目、启动智能体和打开终端的快捷键。也可以从「智能体」页的「设置新对话快捷键」直接进入。只有智能体按显示顺序分配 `1` 到 `9`。终端始终排在智能体后面，默认用 `0`，Windows 本机的 PowerShell 默认用 `P`。手动设置的键位固定不变，自动编号会跳过它们。隐藏或未检测到的程序仍保留手动键位。选择「恢复默认」可让智能体恢复自动编号，或将切换项目和终端恢复为各自的初始键位。这些快捷键和显示顺序仅保存在当前桌面工作区。

点击窗格标题可直接改名，回车保存，Esc 取消。点击右上角的关闭按钮或按 `⌘W` 时，空闲窗口直接关闭。若任务正在运行或等待确认，选择「停止并关闭」才会中止任务。未启动的新对话和确认没有内容的空会话会从侧栏移除。其他会话可以从侧栏重新打开，历史记录和草稿会保留。

选择「从侧边栏移除」并确认后，Stoat 会结束该会话并停止任务。右键选择「移除项目」并确认后，Stoat 会结束项目下的全部会话和终端，保留磁盘上的项目文件。移除前请保存草稿和终端中的未发送输入。

Stoat 默认使用独立的 Herdr 会话 `stoat`。用 `STOAT_HERDR_SESSION` 切换会话，用 `STOAT_DATA_DIR` 指定工作区存档目录。存档包含偏好、布局、远程主机地址和未发送的草稿。

同一份工作区存档只能由一个桌面窗口编辑。如果另一个窗口正在使用存档，请先关闭原窗口，再点击「重新打开」读取最新内容。保存失败时，Stoat 会持续提示并自动重试。退出时仍无法保存，请选择「返回编辑」保留草稿。

### Desktop packaging · 桌面打包

| 主机 | 构建工具 | 命令 |
| --- | --- | --- |
| macOS | Xcode Command Line Tools、Rust、Python 3 | `python3 scripts/package.py macos` |
| Windows x64 | Visual Studio C++ Build Tools、Windows SDK、Rust MSVC、Python 3 | `python scripts/package.py windows` |

脚本下载并校验 Herdr Core，连同客户端和第三方许可写入 `target/dist`。macOS 包默认使用临时签名。开发者可用环境变量 `STOAT_MACOS_SIGN_IDENTITY` 指定固定的签名身份。Windows 请完整解压后运行 `Stoat.exe`，保留同目录下的 Herdr Core 和 ConPTY 文件。

### Desktop features · 桌面功能

- 桌面版支持目录与会话搜索、分屏、终端、图形对话、SSH 主机、对话引用以及快捷键设置。「远程主机」只显示已添加的主机。点击「＋ 添加主机」后，Stoat 才从 `~/.ssh/config` 和 Include 文件读取 Host 别名。勾选后点击「确认导入」，再点击「连接」。也可以手动添加主机。连接时由 SSH 处理端口、密钥和跳板机。断开连接会保留远端任务。移除主机会同时清除本机保存的对应目录、会话、草稿，以及以该主机为来源或目标的待处理消息。无法确认主机归属的旧版消息保留供核对。远端进程继续运行。
- 通过标签栏切换对话和终端。对话只显示当前会话的结构化记录，包括 Markdown 回复、智能体公开的思考摘要、工具调用和文件变更。审批和登录请在终端处理。远端主机或手动从 shell 启动的智能体可能没有可用的结构化记录。添加本地文件会把路径插入草稿。
- 点击「＋」中的「引用其他对话」或输入 `@`，可引用其他本机对话。发送时，每个引用带入最近的用户消息和回复，最多 12 条、共 6000 字，单条最多 3000 字。引用不含工具输出和思考摘要。消息只发送给当前对话。
- 由 Stoat 管理的本地会话支持在输入框下方分别选择模型和思考强度。桌面端还可切换 Codex 的沙箱范围或 Claude Code 的权限模式。选项取决于主机的模型目录和智能体支持的参数。更改时，Stoat 先关闭空闲的智能体进程，释放会话锁，再用新参数恢复该会话。请先处理终端内未发送的输入。手机与桌面端需同时更新。
- 切换中断后，桌面端会检查已经启动的新进程。只有确认它属于原会话且可以接收输入时才重新连接。若无法确认，请在 Herdr 中检查提示的终端。无法匹配的本地会话草稿可从桌面端「待处理」或手机侧栏「未发送的草稿」复制，系统不会自动发送。解除配对会清空手机上的草稿。
- 终端中可按 `Ctrl+Shift+Space`，再按一次要传给终端的快捷键。按 `Esc` 可取消这次操作。
- 目前没有 Linux 桌面发行包。界面间距和资源见[设计说明](design/README.md)。

## Mobile access · 手机连接

Pair from **Settings → Mobile access** on your desktop. Access is off by default. A paired phone can read and control **all Stoat terminals**, including remote SSH hosts connected through Stoat. Compare the eight characters shown on both screens before approving. Revoke access on the desktop if your phone is lost.

手机端使用电脑上的智能体和终端。连接期间请保持电脑唤醒，并让 Stoat 桌面端保持运行。手机每次显示一个窗格，可切换会话、收发消息、查看任务进度或进入原生终端处理审批。在手机选「向右分屏」或「向下分屏」，电脑会在原窗格旁新开会话，沿用原主机和当前工作目录。断开手机不会结束电脑上的任务。

手机发消息后如果中途断连，Stoat 会保留尚未确认的消息和原收件会话，重连后可点击「发送结果未知，点此核对」查看。迟到的成功回执会自动移除对应记录。请在原会话核对后再决定是否重发，Stoat 不会自动重发。解除配对会清除本机草稿和待核对记录。

1. 在电脑打开「设置 → 手机连接」，选择「仅局域网」或「自动（允许跨网）」，点击「开启并配对手机」。自动模式需要确认使用中继。已开启连接时可点击「显示配对码」添加设备。使用自定义中继时，先打开「允许手机连接」，填写参数再点击「应用并连接」。
2. 在手机打开 Stoat，扫描二维码。也可以导入二维码图片或粘贴配对码。配对码只能使用一次，120 秒后失效。不要公开二维码或配对码。
3. 对照两端显示的 8 位核对码。确认设备和核对码都正确后，在电脑点击「授权」。

**授权范围**涵盖本机和已连接 SSH 主机上的所有 Stoat 终端。手机可以读取会话、发送消息、输入命令、新建或关闭终端。命令以目标主机上运行终端的账户权限执行。只授权你信任的设备。

### Network and revocation · 网络与撤销

- 局域网直连使用电脑的私有 IPv4 地址。两端应连接允许设备互访的同一网络。请按系统提示允许访问本地网络。电脑地址变化后，如果不能重连，请撤销旧授权再配对。
- 跨网连接需要另行确认。Stoat 通过 [Iroh](https://github.com/n0-computer/iroh) 建立端到端加密连接，优先直连，必要时由美国节点 `relay-us.stoatade.com` 转发加密流量。节点会看到设备的公开标识、IP 地址和流量大小。电脑和手机会同时尝试局域网直连和中继注册。中继暂时不可用时，局域网内仍可配对和操作，Stoat 会退避重试。已通过自动模式配对的手机换网后，可用原有凭据重连。跨网连接依赖中继服务可用性。
- 桌面端每次启动都默认关闭手机连接。重新开启后，已配对设备可用原凭据重连。关闭「允许手机连接」会断开所有手机，并保留授权。
- 在电脑的「手机连接 → 已授权的设备」中点击「撤销授权」可以立即断开指定设备。手机丢失时可在开关关闭的状态下点击「管理设备授权」撤销。如果系统凭据库不可用，Stoat 不会开启监听。请按照错误提示处理后点击「重新开启」或「重新读取」。在 macOS 上，更新临时签名的应用后，系统可能要求你重新授权读取配对记录。同一个 Herdr 会话只允许一个桌面进程管理手机连接。
- 桌面端使用系统凭据库保存身份和授权。iOS 通过本机钥匙串保护凭据。Android 用 Keystore 中的密钥加密凭据，并存放在不参与备份的目录。相机权限仅用于扫码。
- Android 13 及以上禁用最近任务预览截图。Android 8 至 12L 为防止系统在切后台前截取终端、聊天或配对画面，会同时限制普通截图、录屏及向非安全显示器投屏。

构建时可用 `STOAT_RELAY_URL` 指定一个或多个以英文逗号分隔的 HTTPS 中继地址，各节点使用独立域名，最多 4 个。桌面端和手机端需使用同一配置。多节点时，Iroh 会依据可达性和近期延迟选择中继，优先使用可用的直连路径。默认仅启用美国节点。旧版跨网连接使用 n0 公共中继，请同时升级两端。设置 `STOAT_RELAY_GUIDE_URL` 后，桌面端会在自定义中继表单显示 HTTPS 配置指南链接，并将它附在给 AI 的提示词中。

### Private relay · 自定义中继

如果你有自己的 [Iroh Relay](https://github.com/n0-computer/iroh/tree/main/iroh-relay)，在电脑和手机上分别填写地址和访问令牌。桌面端也能导出 JSON 备份，两端均可导入不超过 8 KiB 的 JSON。文件含明文令牌。请通过可信渠道传输文件，建议为每台设备签发不同的令牌。不要把配置文件、令牌或证书私钥放进仓库、聊天消息或二维码。

| 字段 | 格式 |
| --- | --- |
| `url` | 必填。HTTPS 源地址，如 `https://relay.example.com:32443/`。也可以填写 IP，如 `https://192.0.2.10:32443/`。两个示例地址均须换成实际地址，不附带路径、用户名、参数或片段。 |
| `token` | 必填。中继授权令牌，使用 32 至 256 个英文字母、数字、下划线或连字符。可将 32 字节随机值编码成无填充 Base64URL。 |
| `ca_der` | 可选。私有 CA 或自签证书的 DER 数据，使用标准 Base64 编码。省略时使用内置公共根证书。 |
| `expires_at` | 可选。过期时间，使用 Unix 时间戳，单位为秒。中继管理员仍需在服务端停用或轮换令牌。 |

在桌面端打开手机连接，选择「自定义中继」。可以复制配置提示词交给 AI 协助搭建。填写参数并应用后，在手机扫描配对码，核对地址并填写令牌。自建模式只连接指定的 HTTPS 中继，未启用直连或其他中继回退。证书或授权校验失败时，先检查两端配置和服务端令牌。

桌面端仅在本次运行中保留中继配置。手机配对后会将配置随配对凭据一起保护。要更换中继或改回局域网，请先撤销旧设备授权，在手机上解除配对，再选择新方式重新配对。**撤销 Stoat 设备授权后，还应在自建中继上停用对应的令牌。**

使用可从外网访问的服务器时，请配置 Iroh Relay 的 HTTPS 监听和访问控制，使用 `access.shared_token` 接受各设备令牌。两端必须能访问配置中的 TCP 端口。证书的备用名称（SAN）要包含实际连接的 IP 或域名。只配置 HTTPS 转发时，可关闭 QUIC 地址发现和监控接口。Stoat 不会替你配置公网监听、路由器或防火墙。

#### SSH 临时中继

仅在你有权管理的 Linux 主机上使用。脚本通过本机现有 SSH 配置连接指定别名，校验官方 Iroh Relay 1.7.0 软件包，并在远端临时目录启动服务。远端监听和本地转发均限制在 `127.0.0.1`，不向公网开放端口。

本机需要类 Unix 系统、Python 3.9 或更高版本、支持 `-addext` 的 OpenSSL 命令行、SSH 和 curl。远端需使用非 root 账户，具备 Python 3、GNU timeout 和可执行的 `/tmp`。把下面的 `my-relay` 换成已核对主机密钥的 SSH 别名。该别名应支持免交互登录，不能预设其他端口转发。请确认所选端口在本机和远端都未被占用。

```sh
python3 scripts/relay_ssh.py my-relay --minutes 15 --port 32443
```

脚本支持 1 至 60 分钟的有效期，默认 15 分钟。远端默认架构为 x86_64。ARM64 主机请加 `--arch aarch64`。可用 `--archive` 指定本机已下载的官方 musl 压缩包。脚本输出两个临时文件的位置，请保持脚本在前台运行，在电脑导入 `desktop.json`，在手机导入 `mobile.json`。脚本每次启动会生成新的令牌和证书，旧配置无法复用。

**手机必须具备到电脑回环端口的受信任隧道。** 同一 Wi-Fi 无法直接访问另一台设备的回环地址。Android 开发设备可以通过已授权的 USB 调试连接运行 `adb reverse tcp:32443 tcp:32443`，结束后用 `adb reverse --remove tcp:32443` 删除转发。

按 Ctrl+C 或等待到期可停止临时服务并清理转发及脚本生成的配置。请单独删除复制到其他位置的配置文件。此方式仅用于验证经 SSH 转发的加密中继。公网入口、外部域名和实际手机网络需在对应环境单独检查。

## Account and sync · 账号与同步

桌面和手机均从「设置 → 账号与同步」进入。工作区、手机配对和本地备份无需登录。跨设备同步需要登录同一个 Stoat 账号。

### Local backup · 本地备份

在「本地备份」中导入或导出 `stoat-settings.json`。手机还可以分享文件、复制或粘贴 JSON。请选择不超过 16 KiB 的 UTF-8 设置文件（版本 1）。客户端会先显示差异，确认后才应用。若已开启自动同步，导入并确认的变更也会参与同步。

备份是明文文件，包含通用偏好。桌面导出的文件还包含本系统的快捷键。手机只导入通用偏好。桌面导入时可以取消勾选「导入本系统快捷键」。旧文件没有本系统的快捷键时，本机键位保持不变。自定义中继 JSON 含明文令牌，不能用作偏好备份。

### Sign-in · 登录与注册

1. 点击「登录或注册」。在系统浏览器中选择 Google、GitHub 或邮箱验证码，以页面显示的可用方式为准。Google 登录目前处于测试阶段。邮箱验证码为 6 位数字，5 分钟内有效。
2. 确认浏览器显示的邮箱属于你要使用的账号。首次绑定其他登录方式时，若该邮箱已有账号，请先验证邮箱。第三方登录已绑定后，Stoat 按平台的固定身份标识识别该账号。不同邮箱可能对应不同账号，系统不会自动合并。
3. 核对应用与浏览器中的 8 位字符。只确认自己发起且两端一致的请求。登录请求在 10 分钟后失效。确认后请在 90 秒内返回 Stoat 完成登录。登录不会授予终端权限。

### Add a sign-in method · 添加登录方式

如果 Google 和 GitHub 邮箱不同，先用已有账号登录，避免用另一邮箱新建账号。在「设置 → 账号与同步」点击「绑定 Google」或「绑定 GitHub」。打开绑定页，输入本机显示的 10 位绑定码。只使用本人在这台设备上生成的绑定码，不要分享给他人。

先核对 Stoat 账号，再授权第三方身份。确认两边的身份后，点击「向原邮箱发送验证码」。验证码只发送到原 Stoat 邮箱。验证后还需点击「确认绑定」并及时返回原设备。原设备收到浏览器确认后才会完成绑定，账号邮箱、设置和手机授权保持不变。身份已归属其他账号时不能绑定，系统不会合并账号或替换已有登录方式。

绑定码只能使用一次，最长 10 分钟有效。可从原设备取消尚未完成的绑定。网络中断后，请先刷新账号查看已绑定方式，再决定是否重试。

### Session and sign-out · 登录保持与退出

登录有效期最长 30 天，重新打开应用或刷新账号信息不会延长有效期。桌面默认使用系统凭据库保存当前工作区的登录信息，可在登录前关闭「在此设备上保持登录」。iOS 使用本机钥匙串，Android 使用 Keystore 保护的加密存储。手机配对和账号登录使用独立的凭据。系统凭据库暂不可用时，仍可使用本地功能。

「账号与同步」显示脱敏邮箱、登录方式和到期时间。退出登录只影响当前工作区或设备的账号会话，不会解除手机配对、删除本机偏好或结束任务。离线退出时若服务器尚未确认撤销，联网后请查看状态，必要时点击「重试」。仅移除无法读取的本机记录不能保证服务器会话已撤销。

### Cloud sync · 云同步

默认手动同步。在「云同步」点击「立即同步」。首次上传前请核对内容。首次同步到另一台设备或切换账号后，本机和云端有差异时，请逐项选择要保留的值，再确认同步。同步页面显示最近成功时间和版本。

- 通用偏好包括语言、主题、对话字号、终端字号、行高、光标形状、连字和默认视图。主机、命令、聊天记录、草稿、终端内容、设备授权、关闭确认和凭据均留在原设备。
- 桌面快捷键按操作系统分别同步。关闭「同步快捷键」后，当前设备既不上传也不替换快捷键。手机更新偏好不会修改桌面的快捷键。遇到键位冲突时，可更改选择或关闭快捷键同步后仅同步通用偏好。
- 两端分别修改不同设置时，Stoat 会合并改动。同一设置改成了不同值时，先选择本机或云端的值再确认。确认期间如果云端版本变化，或上次写入结果不明确，客户端会重新比较，必要时请再次核对。
- 「自动同步」仅对当前设备或工作区生效。开启后，Stoat 在前台启动、回到前台或停止编辑约 3 秒后检查变更。发生冲突时暂停写入。离线时会有限次重试，也可在联网后手动重试。

账号服务位于美国的 `api.stoatade.com`。服务端保存账号邮箱和已绑定的第三方账号标识，向已登录设备提供配置密钥。客户端加密配置后上传，服务端能按账号恢复密钥。此机制与手机终端的端到端加密独立。

### Version history · 历史版本

历史版本默认关闭。开启后，账号服务在更新配置时才会保留被替换的加密版本，每个账号最多保留 20 个历史版本，每个版本从归档起最多保留 30 天。当前云端版本单独保存。

打开「历史版本」，选择要预览的版本，核对本机和云端将发生的变化。确认恢复后，Stoat 将所选设置写成一个新版本。若历史版本已过期或当前版本已变化，请重新查看列表。关闭历史需要再次确认，确认后会清除该账号的历史版本，保留当前云端配置和本机设置。

## Mobile builds · 移动端打包

### iOS and iPadOS

需要 Apple Silicon Mac、Xcode、XcodeGen、Python 3 和 Rust stable，设备最低系统版本为 iOS 或 iPadOS 17。在仓库根目录执行以下命令。

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
python3 scripts/package_ios.py
```

- 真机包 `target/dist/Stoat-iOS-arm64-unsigned.ipa` 未签名，无法直接安装。用 Xcode 打开生成的 `ios/Stoat.xcodeproj`，为应用配置开发团队、匹配的 Bundle ID 和签名描述文件，再构建并安装到设备。
- 模拟器包 `target/dist/Stoat-iOS-simulator-arm64.zip` 适用于 Apple Silicon。启动模拟器后，可用 `xcrun simctl install booted target/dist/iOS/Simulator/Stoat.app` 安装本地构建。

### Android

支持 Android 8.0 及以上的 ARM64 和 x86_64 设备。构建需要 JDK 17、Python 3.9 及以上、Rust stable、Android SDK Platform 35、Build Tools 35.0.0 和 NDK 28.2.13676358。请设置 `ANDROID_HOME`。若 NDK 位于其他目录，请设置 `ANDROID_NDK_HOME`。

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cd android
./gradlew :app:exportApk
```

Windows 上将最后一条命令换成 `gradlew.bat :app:exportApk`。开发版使用调试签名。将仓库根目录下的 `target/dist/Stoat-android.apk` 传到手机安装，也可以在仓库根目录执行 `adb install -r target/dist/Stoat-android.apk`。

## License · 许可证

[MIT](LICENSE)
