# 1516归档助手

把散落的文件整理到「归档库 / 项目 / 类别」。先预览每份文档的去向，改好分类再确认。默认在本机处理，复制时保留原件。

[下载安装包](https://github.com/1516Cloudy/1516DocArchive/releases/latest) · [官网产品页](https://www.1516.cloud/products/tidy) · [开始界面](docs/start.png) · [从源码运行](#从源码运行) · [命令行](#命令行)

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

整理流程参考了 [smart-archive](https://github.com/oxhorse-tool/smart-archive) 的项目与类别分组思路。归档引擎及界面独立实现，文件夹插画来自 [1516.cloud 工作室](https://www.1516.cloud/)。
