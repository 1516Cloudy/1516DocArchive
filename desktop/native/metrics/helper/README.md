# 风扇调速服务

默认构建只读取传感器。`sensors.m` 中的 `daVerifiedModel` 按机型和 macOS 构建号精确匹配，当前验证名单为空。桌面端和独立服务都执行此检查。普通构建不包含服务，界面只有读数。AppleSMC 的格式和键不属于稳定的公开 SDK，某些设备可能只有部分读数。

## 离线验证

在仓库根目录执行。下列命令仅将服务编译到临时目录，并运行不含 IOKit 写入实现的模拟测试。无需管理员权限。

```sh
out=$(mktemp -d)
base=desktop/native/metrics
bash "$base/helper/build.sh" "$out/stage"
xcrun clang -mmacosx-version-min=13 -fobjc-arc -Wall -Wextra -Werror \
  -framework Foundation "$base/helper/Lease.m" "$base/tests/LeaseTests.m" -o "$out/test-lease"
"$out/test-lease"
```

## 开放控制前的验证

仅在具备独立散热监测和人工恢复条件的受控测试机上做物理验证。对每个机型、系统构建及每枚风扇核对以下项目，再决定是否加入名单。

1. 比对转速上下限、自动模式、目标与实测转速。确认传感器覆盖所有需要保护的部件，确认本机允许 `F?Md` 字节模式和 `F?Tg` 浮点转速协议。若需要解除其他固件保护，则此实现不适用。
2. 检查同团队双方签名、拒绝陌生客户端、用户拒绝授权、越界、缺失读数和同时请求。服务只允许单个客户端和单枚风扇。连接中断或心跳间隔超过 5 秒触发恢复，心跳不延长 10 分钟期限。
3. 验证立即恢复、10 分钟到期、关闭窗口、客户端意外退出、睡眠和唤醒。模拟温度异常、传感器失效、服务异常、部分写入和模式回读错误。保护条件包含 CPU 或 GPU 达 85 °C、电池达 47 °C、系统热状态达到严重。传感器能力和温度阈值均需逐机型复核。
4. 独立确认模式回到自动，目标值随系统策略改变，实测转速随后跟随。服务会重新读取模式、目标及实际转速，验证失败会继续尝试释放并提示未确认。强制终止守护进程、固件不响应或设备断电时无法保证恢复，未经验证的组合保持只读。

## 签名与分发

macOS 13 及以上。仅在上述验证通过、已有相应签名和公证流程时，才考虑将 `build.sh` 生成的 `Contents` 合并到待签名的应用。先用与主程序相同团队的 Developer ID Application 身份和加固运行时签署 `Contents/MacOS/cloud.1516.docarchive.fan`，标识符须为 `cloud.1516.docarchive.fan`。保留 `Contents/Library/LaunchDaemons/cloud.1516.docarchive.fan.plist`，再签署标识符为 `cloud.1516.docarchive` 的外层应用并完成 Apple 公证。不要用临时签名分发该服务。

应用安装到「应用程序」后，由用户点击「授权调速服务」触发 `SMAppService` 注册，经管理员在系统设置中批准后才可使用。撤销服务许可前先恢复系统控制并确认回读。更新服务文件后需要重新注册。服务不接受任意 SMC 键、命令行、路径或脚本。
