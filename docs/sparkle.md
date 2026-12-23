# 在 macOS 版中接入 Sparkle CLI

这份说明供打包维护者使用。1516归档助手可调用独立签名的 `sparkle.app`，默认构建不会下载或安装它。缺少辅助工具、签名不符合要求或应用的更新源不受支持时，软件管理页会说明原因，用户可以打开原应用自行检查更新，完成后用“重新核验版本”读取本机结果。

## 构建与签名

1. 从 [Sparkle 官方仓库](https://github.com/sparkle-project/Sparkle) 选择经过审核的 2.x 发布标签，记录提交号并按上游说明初始化依赖。使用完整 Xcode 打开 `Sparkle.xcodeproj`。检查该版本的 `sparkle-cli/main.m` 是否同时支持 `--probe`、`--check-immediately`、`--feed-url` 和 `--user-agent-name`。退出码定义见 `sparkle-cli/SPUCommandLineDriver.m`。
2. 只修改 `sparkle-cli` 目标的 Release 设置。在 `Configurations/ConfigSparkleTool.xcconfig` 将 `PRODUCT_BUNDLE_IDENTIFIER` 设为 `cloud.1516.DocArchive.sparkle`，`PRODUCT_NAME` 保持 `sparkle`。启用 Hardened Runtime，按上游要求用 Developer ID Application 配置嵌套组件和辅助应用的签名。保留框架、安装工具与 XPC 服务各自的标识符和权限。避免在命令行全局覆盖所有目标的标识符。
3. 在 Sparkle 源码根目录执行下面的构建命令，或通过 Xcode 构建同一目标。将产物及其许可证一起纳入发布检查。发行架构需要覆盖目标 Mac。

```sh
xcodebuild -project Sparkle.xcodeproj -target sparkle-cli \
  -configuration Release SYMROOT="$PWD/build" build
helper="$PWD/build/Release/sparkle.app"
test -x "$helper/Contents/MacOS/sparkle"
test -d "$helper/Contents/Frameworks/Sparkle.framework"
/usr/bin/otool -L "$helper/Contents/MacOS/sparkle"
/usr/bin/codesign --verify --deep --strict --verbose=2 "$helper"
/usr/bin/codesign -dv --verbose=4 "$helper"
```

`Copy Sparkle` 构建阶段会复制框架。保留 `@executable_path/../Frameworks/` 运行路径、整个应用包和框架内部的链接。若 Xcode 使用了不同的构建目录，以该目标的 `TARGET_BUILD_DIR` 为准。签名应从嵌套组件向外完成。上面的 `--deep` 仅用于检查。分发前按 Apple 要求完成公证和验证。

## 安装位置

助手只识别下列两个路径，优先使用内置版本。两个位置均检查辅助应用及其主程序的签名和标识，不会从 `PATH`、用户自选路径或下载目录启动工具。

| 方式 | 位置 | 附加条件 |
| --- | --- | --- |
| 内置 | `1516归档助手.app/Contents/Helpers/sparkle.app` | 辅助工具和宿主必须由同一团队签名。在签名、公证宿主前放入完整的辅助应用。 |
| 独立 | `/Library/Application Support/1516DocArchive/sparkle.app` | 由管理员使用受信任的安装包部署，目录 `Application Support`、`1516DocArchive` 和 `sparkle.app` 必须归 root 所有，组及其他用户均不可写。确保整个包的内容也受此权限保护。 |

使用临时签名时，内置辅助工具会被拒绝。不要用脚本、别名或指向其他位置的链接替代 `Contents/MacOS/sparkle`。

## 验收方法

在隔离的测试账户中使用自己签名的测试应用、有效的 `SUPublicEDKey` 和受控的 HTTPS appcast。不要用日常应用做升级实验。

- 进入软件管理只读本机信息。单独确认“检查更新”后才调用 `--probe`，显式指定来自已签名 `Info.plist` 的 `SUFeedURL` 和 `--user-agent-name 1516DocArchive`。带凭据、查询参数、片段、非标准端口的源会被拒绝。地址必须使用域名，且不能以 `.local` 或 `.localhost` 结尾。
- 探测返回 `0` 表示有可用更新，`4` 表示本次未发现更新。`2` 表示大版本升级，`3`、`5`、`6`、`8` 表示权限或交互问题。其他失败不推断版本状态。缺少有效格式的 Ed25519 公钥时只给提示。
- 单独确认安装并退出目标应用后，助手使用 `--check-immediately`。不会传入 `--interactive`、`--allow-major-upgrades`、`--grant-automatic-checks` 或 `--send-profile`。需要进一步授权时回到原渠道。
- 安装进程退出后，助手重新读取相同位置的应用，核对应用标识符、团队签名和版本号或构建号。仅当版本确有提升并且签名一致时报告成功。验证失败时可在原应用核实，再刷新列表。
