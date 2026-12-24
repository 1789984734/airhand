# Airhand 个人版维护约定

本仓库是 `https://github.com/sqlpxc/airhand` 的个人 fork。后续开发、升级和发布必须遵守本文，保持个人补丁清晰、可维护。

## 仓库与分支

- Fork：`https://github.com/1789984734/airhand`
- 本机工作区：`/Volumes/Dev/Projects/airhand`
- `origin`：`https://github.com/1789984734/airhand.git`
- `upstream`：`https://github.com/sqlpxc/airhand.git`
- `main` 只跟踪上游；所有个人修改只在 `personal` 分支进行，fork 的默认分支固定为 `personal`，让 GitHub 登记个人工作流。
- 当前个人基线是上游稳定标签 `v0.5.8`（提交 `db86dd4`）。
- 个人补丁保持线性历史，按“剪贴板默认行为、macOS 防窥本机输入、签名发布、维护文档”等独立主题分别提交。

## 固定的个人行为

- 新建远程会话默认关闭剪贴板同步；用户可以手动开启，重连保留本次选择，仅观看时仍受输入权限限制。
- 私有中继可选启用 `AIRHAND_RELAY_TOKEN`。macOS / Windows 桌面端和 Android 的主中继、附加中继均在“设置 → 服务器”保存各自密钥；空值保持开放兼容。生产启用前先给全部新版客户端配置相同密钥，再重启服务器启用强制鉴权，避免未更新设备掉线。
- macOS 防窥默认允许被控 Mac 的本机物理键鼠输入；设置项为“防窥时允许本机键鼠”。进行中的防窥不随设置切换，下一次开启时生效。
- macOS 被控端防窥放行本机键鼠（`screenOnly`）时，桌面和 Android 控制端只在工具栏/防窥菜单显示状态，不弹顶部常驻黄色警告胶囊；Windows 的 `screenOnly` 顶部警告保持上游行为。Android 防窥菜单在 Mac 上使用独立的 `privacy_screen_only_mac` 文案。
- 远程注入输入与本机物理输入必须在事件处理上保持可区分；无论拦截还是放行，本机操作仍要用于结束空闲远程会话的检测。
- macOS 防窥真正关闭实体显示器是后续独立实验项，本轮不实现；需要先验证恢复路径，不能影响退出防窥后的显示恢复。
- 通用缺陷修复优先单独向上游提交 PR。上游接受后，在下一次 rebase 中删除重复的个人补丁。

## 跟随上游更新

只跟随经过确认的稳定标签，不把上游日常提交直接合入个人分支：

```bash
git fetch upstream --tags
git switch personal
git rebase <新稳定tag>
```

- 不反复执行 `git merge upstream/...` 到 `personal`，也不在 `main` 上开发。
- 冲突优先保留上游结构，再把个人行为以小补丁重新应用；同步更新相关测试、文案和本文。
- rebase 后检查准入密钥仍贯通协议、桌面主中继与附加中继、Windows 服务 IPC、Android 主中继与附加中继及服务端。必须复跑信令 v10 固定字节测试和密钥鉴权测试，确保无密钥时的线上格式与旧版完全一致。
- rebase 后必须重新运行测试，并检查个人行为和签名配置。
- 提交、推送、创建 PR、打标签和发布均需用户明确授权。rebase 后的推送只允许使用 `git push --force-with-lease origin personal`，禁止普通强制推送。

## macOS 签名与发布

- Bundle ID 固定为 `app.airhand.client`。
- 签名身份固定为 `Airhand Personal Code Signing`，配置在 `client/src-tauri/tauri.macos.conf.json`。
- 当前证书 SHA-256：`DD:84:16:A8:0A:11:0C:05:4C:C5:04:22:6B:DD:D5:91:E3:50:9D:0A:92:7C:2E:BF:ED:D1:0A:8C:25:64:10:E3`。
- 当前证书有效期至 2027 年 12 月 22 日。每次发布必须使用同一证书和私钥；换证书会改变 designated requirement，需要重新授予一次 macOS 隐私权限。
- 不得把签名身份改回 ad-hoc，也不得为不同发布随意更换证书、bundle ID 或更新公钥。
- GitHub Actions 必需变量 `AIRHAND_SERVER`、`AIRHAND_SERVER_FP`，以及签名 Secrets `AIRHAND_MACOS_CERTIFICATE_BASE64`、`AIRHAND_MACOS_CERTIFICATE_PASSWORD`。
- 发布包的中转服务器默认值必须始终跟随上游官方同版本发布包。跟随新稳定标签时，从对应上游官方包核对并同步 `AIRHAND_SERVER` 和 `AIRHAND_SERVER_FP`。
- 严禁把用户的自部署服务器地址或指纹写入公开 fork 的变量、Secrets、代码、文档、Actions 日志、Release 或安装包；自部署服务器只能由用户在各端本机设置中配置。
- `AIRHAND_RELAY_TOKEN` 同样是私有秘密。真实值只能放服务器权限 600 的私有 `.env` 和用户各端本机配置，禁止进入公开 fork、Actions、Release、日志、调试输出或构建默认值；文档和测试只使用占位值。
- 个人版发布只构建 Windows 11 x64、macOS Apple Silicon arm64（包括 M4）和 Android arm64-v8a。Android 通过 `AIRHAND_ABIS=arm64-v8a` 限定 ABI；其他发布任务只在上游 `sqlpxc/airhand` 启用，Publish 不依赖或发布它们。
- 当前公开仓库的 macOS 发布使用 GitHub-hosted 的 `xcode-27` arm64 runner 和 Xcode 27.2；旧版 actionlint 可能尚未识别这个 runner 标签。
- 可选的更新加速使用 `AIRHAND_UPDATE_PUBLIC_KEY` 和 `AIRHAND_UPDATE_PRIVATE_KEY`；启用后必须始终使用同一密钥对。发布工作流自动把 `AIRHAND_UPDATE_REPO` 设为当前 fork。
- 本机发布构建也要设置 `AIRHAND_UPDATE_REPO=1789984734/airhand`，以及上游官方发布使用的中转地址和指纹；未设置更新仓库的本地构建不会检查更新。
- 证书和私钥由用户在“钥匙串访问”中导出为带密码的 `.p12`，再通过 GitHub Actions Secrets 的安全界面配置。不要把私钥、`.p12`、导出密码或更新私钥写入仓库、命令输出、提交、Issue 或 PR。
- 发布前检查新旧 App 的 `codesign -d -r-` designated requirement 完全一致，并运行 `codesign --verify --deep --strict`。
- 实际权限保留必须用安装后的旧版到新版升级验证；单元测试和最小 App 签名测试不能替代这一步，也不要为了测试清除用户已有 TCC 授权。

## Android 签名与发布

- GitHub Actions 固定复用本机 `~/.android/debug.keystore` 里的既有密钥；四个 Secrets 为 `ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。必须保留本机密钥文件和全部 Secrets，禁止更换签名密钥。
- 当前证书 SHA-256：`A0:8C:74:E4:8D:60:22:4C:E0:22:00:4F:5C:0D:91:1D:7B:5B:07:3F:A1:C5:CE:71:DC:69:C7:A3:85:49:54:BA`。发布工作流必须核对每个 APK 的证书，缺少签名配置时直接失败。
- `v0.5.7-rc.1` 使用 GitHub runner 的临时签名，证书与固定密钥不同，不能直接覆盖升级。必须先让用户确认数据迁移和重装方式，禁止擅自卸载应用或清除设备数据；从 `v0.5.7-rc.2` 起，后续同签名版本可以正常覆盖升级。

## 验证要求

- 前端：`cd client && npm test`。
- Rust：`cd client/src-tauri && cargo test --lib`。
- 发布前还要完成真实 macOS 被控会话验证：默认剪贴板行为、防窥时本机键鼠可用、退出防窥恢复正常，以及旧版升级后的权限保留。
- 不运行会真实黑屏、创建虚拟显示器或拦截键鼠的 ignored 测试，除非用户明确提供安全验证条件。
- 完成后检查 `git status --short`、`git diff --check` 和完整 diff；清理测试产生的临时文件，不提交构建产物或秘密。
