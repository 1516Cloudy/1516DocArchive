# 1516归档助手

把散落的文件整理到「归档库 / 项目 / 类别」。先预览每份文档的去向，改好分类再确认。默认在本机处理，复制时保留原件。

[下载已发布版本](https://github.com/1516Cloudy/1516DocArchive/releases/latest) · [官网产品页](https://www.1516.cloud/products/tidy) · [开始界面](docs/start.png) · [Mac 工具](#mac-工具) · [从源码运行](#从源码运行) · [命令行](#命令行)

**[v0.2.0 正式版](https://github.com/1516Cloudy/1516DocArchive/releases/tag/v0.2.0)** 在 Mac 侧栏新增智能清理、软件管理、系统优化、磁盘分析和状态仪表盘。应用启动后仍打开「整理文档」。Windows 版保留原有归档流程。

## 下载与安装

- **macOS 13 及以上，Apple Silicon**　打开 `.dmg`，将「1516归档助手」拖入「应用程序」。本版使用临时签名，未经 Apple 公证，系统可能阻止首次打开。
- **Windows x64**　运行 `-setup.exe`。安装包未做代码签名，系统可能显示安全提示。缺少 WebView2 运行时的设备可能需要联网安装。

请从上述发布页下载安装包与 `SHA256SUMS.txt`。在下载目录中，Mac 用户可运行 `shasum -a 256 1516DocArchive-v0.2.0-macOS-arm64.dmg`，Windows 用户可在 PowerShell 运行 `Get-FileHash .\1516DocArchive-v0.2.0-Windows-x64-setup.exe -Algorithm SHA256`。将结果与清单中同名文件的摘要逐字核对，来源不明或摘要不符时请勿安装。

![归档预览示例，合同、发票和会议纪要按项目分组，重名文件自动编号](docs/preview.png)

## 第一次整理

1. 准备一个已有的归档文件夹。可以提前在里面新建「星河书展」等项目目录，助手会尝试沿用这些名称。
2. 拖入文件或文件夹，选择归档库，保留默认的「复制」方式，点击「预览方案」。预览不会写入归档库。
3. 核对分组和每份文件的分类理由。点击铅笔可以调整项目和类别。搜索只会筛选视图，已经勾选的其他文件仍会一并处理，请核对确认框里的总数。
4. 确认后在「归档记录」查看每个来源、目标和处理结果。若有同名文件，预览会加上 ` (2)`、` (3)` 等编号。预览后才出现的冲突会单独报错，原文件会保留。

例如，归档库里已有 `星河书展/合同协议/场地租赁合同.pdf`，再整理一份同名合同时，预览会显示 `星河书展/合同协议/场地租赁合同 (2).pdf`。截图使用虚构的示例文档。

**移动和撤销**仅适用于同一磁盘卷且文件系统支持硬链接的情况。移动后可在归档记录里按批次撤销。助手会核对文件大小、修改时间和 SHA-256 摘要，原目录需仍然存在，原路径也需空闲。若撤销失败，请先检查两处文件。跨盘请用复制，复制产生的副本需手动清理。

## 分类与隐私

- 「规则与模型」里可按优先级保存多个关键词。按相对路径或正文片段匹配，命中第一条就使用该项目和类别。规则保存在本机桌面应用中。
- 本地分类会结合已有项目名、相对目录、文件名和扩展名。支持从 TXT、Markdown、CSV、TSV、RST、JSON、XML 以及部分 DOCX 和 XLSX 文件中读取开头最多 500 个字符。大于 32 MiB 的 Office 文件跳过正文提取。PDF 和图片只使用路径、名称和格式信息，不进行 OCR。
- 归档记录保存在 macOS 的 `~/Library/Application Support/cloud.1516.docarchive/history/` 或 Windows 的 `%LOCALAPPDATA%\cloud.1516.docarchive\history\` 中。记录包含路径、时间、大小、操作结果和移动时的内容摘要。删除记录会失去对应的撤销入口。

助手按需扫描，每次最多预览 10,000 份普通文件。会跳过符号链接、以点开头的路径项、常见临时文件、部分应用包和嵌套的归档库。请勿将归档库本身或库内文件选作来源。当前没有后台目录监听。

### 辅助分类模型

1. 打开「规则与模型」，勾选「本次开启」。填写服务地址和 API 密钥。远程地址需使用 HTTPS，本机可用 `http://127.0.0.1:11434/v1`。服务无需鉴权时可留空密钥。
2. 点击「获取可用模型」。助手向服务的 `GET /models` 接口查询列表，例如地址以 `/v1` 结尾时会请求 `/v1/models`。也可直接粘贴以 `/chat/completions` 或 `/models` 结尾的完整地址。查询只使用服务地址和密钥，不发送文件信息。
3. 从下拉列表选择支持 Chat Completions 的模型，点击「保存设置」。列表由服务返回，可能包含无法用于对话的模型。若服务未开放列表接口，可直接填写模型名称。

![辅助分类设置，使用模拟服务获取模型并选择其中一个](docs/models.png)

模型辅助默认关闭。地址、密钥和模型列表只在当前会话中使用。预览前会再次确认发送范围，包含未命中自定义规则的文件名和至多 50 个已有项目名。只有勾选正文选项才会附上支持的文档片段。使用外部服务前请确认这些信息可共享。分类请求失败或返回无效目录名时，本批和后续文件会沿用本地分类，并在预览时提示。

## Mac 工具

### 智能清理

在侧栏打开「智能清理」，按需添加项目，再开始扫描。点击候选文件可查看完整路径、大小、修改时间和入选原因，也可以在访达中定位。确认前核对所有已选项目，包括其他页的选择。

- 默认检查 Codex、Claude 等应用的已知缓存和日志，Chrome、Edge、Safari、Firefox 的临时文件，Xcode 的构建中间文件和旧版设备调试符号。
- 项目需手动选择个人主目录中的根文件夹。助手通过项目清单识别 Rust、Node、Swift 和 Python，只检查特定目录中可重建的产物。源码、配置、会话、模型、设备备份和已识别的归档库均受保护。
- 候选文件至少 7 天没有修改。日志还须大于 10 MiB。设备调试符号至少 180 天没有修改，并保留检测到的最高版本。单次最多检查 100 万项、列出 10 万个候选，结果 30 分钟后过期。
- 执行时再次检查路径、文件变动和使用状态。文件仅移入废纸篓，可在访达中放回。助手不会清空废纸篓，移入文件的总大小也不代表磁盘可用空间的增量。

### 软件管理

进入页面时读取本机软件清单。选择应用并确认「检查更新」后才会向对应渠道查询。安装需要另行确认，请先保存工作并退出应用。

| 渠道 | 更新方式 |
| --- | --- |
| Homebrew | 识别受管理的 Cask，由 Homebrew 检查和安装更新。 |
| Sparkle | 可信的签名辅助工具可以检查和安装兼容更新。默认包未附带该工具，可打开原应用自行检查。详见 [Sparkle 接入说明](docs/sparkle.md)。 |
| Electron | 可识别 GitHub 发布源时查询正式版，通过原应用安装。 |
| Mac App Store | 按所选地区查询公开版本，进入 App Store 获取更新。 |

从原渠道完成更新后，点击「重新核验版本」核对本机结果。公开版本只作参考，实际可用性由原渠道决定。

卸载前先查看清单。应用本体与可选残留分别列出，仅在签名可核实且标识符唯一时匹配个人目录中的偏好设置、缓存和应用支持文件等。个人文件默认不选，支持目录和沙盒容器可能含有数据库、文档等重要数据。请先备份，再确认移入废纸篓。受系统、安装包或其他工具管理的应用需按页面提示处理。

### 系统优化

选择「重建快速查看」「修复缩略图缓存」或「审查登录项与后台项目」，点击「运行维护」，核对安全提示后批量执行。快速查看可能暂时中断。缩略图缓存重置无法撤销，后续访问时会重新生成。登录项审查只读取当前账户的状态，授权变更由用户在系统设置中完成。

### 磁盘分析

扫描启动磁盘或指定的本地文件夹。矩形面积表示已扫描文件占用的磁盘块大小。点击目录进入下一级，点击路径返回上层，也可查看大文件、大目录和类型分布。在访达中定位文件，或转到「智能清理」核对是否符合清理规则。分析页没有删除操作。

![磁盘分析矩形树图，使用虚构的目录和容量演示下钻](docs/disk.png)

扫描会跳过符号链接、重复硬链接、其他挂载卷及无权读取的位置。APFS 共享块、快照和权限限制可能导致总和与系统显示不同。索引仅保存在内存中，节点和名称累计约 640 MiB 时停止并保留部分结果，可缩小范围重扫。清空结果会移除索引，保留磁盘文件。

### 状态仪表盘

查看 CPU、内存、GPU、网络、电池和温度的实时读数及最近 60 秒趋势。可用内存为估计值，GPU、温度与风扇传感器取决于机型。离开页面后停止采样。

**本版风扇只读。** 支持的机型可查看转速，安装包不包含调速服务。开放限时调速前需要逐机型实测、正式签名、公证和用户授权。维护者可查阅[风扇服务与离线保护测试](desktop/native/metrics/helper/README.md)。

## 从源码运行

桌面版使用 Rust 和 Tauri 2，界面资源随程序构建，无需 Node.js。安装 Git、Rust 1.85 或更新版本及平台开发工具。macOS 需要 Xcode 命令行工具，Windows 需要 MSVC C++ 构建工具、Windows SDK 和 WebView2 运行时。

```sh
git clone https://github.com/1516Cloudy/1516DocArchive.git
cd 1516DocArchive
cargo run --locked -p doc-archive-desktop
```

macOS 本机打包并打开应用可运行以下命令。脚本使用本机临时签名，未做 Apple 公证。

```sh
./scripts/package-macos.sh
open 'target/release/1516归档助手.app'
```

Windows 可用 `cargo build --locked --release -p doc-archive-desktop` 构建 `target\release\doc-archive-desktop.exe`。如需生成 x64 安装包，可在 GitHub Actions 手动运行「Windows installer」。它会在 Windows 上测试归档引擎，用 Tauri CLI 打包 NSIS 安装程序，校验安装后的程序并检查主窗口能否打开。通过检查后可从本次运行的 Artifacts 下载安装包。公开版本见 [GitHub Releases](https://github.com/1516Cloudy/1516DocArchive/releases)。

## 命令行

`cargo build --locked --release -p doc-archive` 只构建命令行程序。以下示例在 macOS 创建一份临时样本，运行预览、复制并查看记录。

```sh
demo="$(mktemp -d)"
mkdir "$demo/待整理" "$demo/归档库"
printf '%s\n' '本周会议纪要' > "$demo/待整理/【青禾】例会.txt"
./target/release/doc-archive preview "$demo/待整理" "$demo/归档库"
./target/release/doc-archive copy "$demo/待整理" "$demo/归档库" --confirm
./target/release/doc-archive history
```

将 `copy` 换为 `move` 可执行移动。使用 `./target/release/doc-archive undo <批次编号> --confirm` 撤销该批移动，批次编号是结果中的 `id`。命令行只用内置本地规则，执行时会重新扫描，输出 JSON。批次中有失败项时返回非零退出码。要调整分组、逐项勾选或使用自定义规则，请用桌面版。

## 开发检查

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
```

可选的界面测试使用 Node.js 和 Playwright。在能加载 `playwright` 且已安装 Chromium 和 WebKit 的环境中运行 `node scripts/check-mac-ui.cjs`。脚本模拟桌面接口，检查 Mac 页面、Windows 导航、确认与取消流程以及两种窗口尺寸。它不操作真实软件或硬件。

整理流程参考了 [smart-archive](https://github.com/oxhorse-tool/smart-archive) 的项目与类别分组思路。归档引擎及界面独立实现，文件夹插画来自 [1516.cloud 工作室](https://www.1516.cloud/)。
