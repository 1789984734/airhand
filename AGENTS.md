# Airhand 个人版维护约定

本仓库是 `https://github.com/sqlpxc/airhand` 的个人 fork。后续开发、升级和发布必须遵守本文，保持个人补丁清晰、可维护。

## 仓库与分支

- Fork：`https://github.com/1789984734/airhand`
- 本机工作区：`/Volumes/Dev/Projects/airhand`
- `origin`：`https://github.com/1789984734/airhand.git`
- `upstream`：`https://github.com/sqlpxc/airhand.git`
- `main` 只跟踪上游；所有个人修改只在 `personal` 分支进行，fork 的默认分支固定为 `personal`，让 GitHub 登记个人工作流。
- 当前个人基线是上游稳定标签 `v0.6.0`（提交 `7511e0f`）；日常只跟确认的稳定标签。
- 个人补丁保持线性历史，按“剪贴板默认行为、macOS 防窥本机输入、签名发布、维护文档”等独立主题分别提交。
- 上游 0.6.0 已移除 Tauri `client/`：原生桌面在 `desktop/`（GPUI 界面 `desktop/src`、被控端核心 `desktop/host`、控制器资料 `desktop/profile`、原生设置页 `desktop/src/hub/settings*`），`web/ui` 仅为网页控制台；桌面 Rust 工具链用 `1.100.1`（本机 `cargo +1.100.1`）。

## 固定的个人行为

- 新建远程会话默认关闭剪贴板同步（原生桌面 `SessionDefaults::default().clipboard_sync = false` 在 `desktop/profile/src/session.rs`，网页在 `web/ui/src/lib/session.ts`）；用户可在工具栏手动开启，或在“设置 → 会话”/设备覆盖中显式开启默认值，同窗口重连保留本次选择，仅观看时仍受输入权限限制。上游新增会话默认值/偏好功能时，默认开启剪贴板的设置必须改为默认关闭。
- 私有中继可选启用 `AIRHAND_RELAY_TOKEN`。桌面“设置 → 连接与服务器”中，控制端密钥在服务器编辑页（存 `profile.dat` 的 `relays[].relay_token`），被控端密钥在共享列表每行“准入密钥”按钮（存 `config.toml` 各 `[[relays]]` 的 `relay_token`）；Android 在服务器设置对话框（`relays[].relayToken`），主/附加共享中继均生效，LAN 直连不带；网页控制台服务读环境变量 `AIRHAND_RELAY_TOKEN`。空值保持开放兼容。生产启用前先给全部新版客户端配置相同密钥，再重启服务器启用强制鉴权，避免未更新设备掉线。
- macOS 防窥默认允许被控 Mac 的本机物理键鼠输入；设置项为“防窥时允许本机键鼠”。进行中的防窥不随设置切换，下一次开启时生效。
- macOS 被控端防窥放行本机键鼠（`screenOnly`）时，桌面、网页控制台和 Android 控制端只在工具栏/防窥菜单显示状态，不弹顶部常驻黄色警告胶囊；Windows 的 `screenOnly` 顶部警告保持上游行为。Mac 与 Windows 的 `screenOnly` 文案分开：Android 用 `privacy_screen_only_mac`，网页控制台用 `privacy.screenOnlyMac`。
- 远程注入输入与本机物理输入必须在事件处理上保持可区分；无论拦截还是放行，本机操作仍要用于结束空闲远程会话的检测。
- macOS 防窥真正关闭实体显示器是后续独立实验项，本轮不实现；需要先验证恢复路径，不能影响退出防窥后的显示恢复。
- 通用缺陷修复优先单独向上游提交 PR。上游接受后，在下一次 rebase 中删除重复的个人补丁。

## 跟随上游更新

只跟随经过确认的稳定标签，不把上游日常提交直接合入个人分支（预发布标签仅在用户明确授权时跟进）：

```bash
git fetch upstream --tags
git switch personal
git merge-base --is-ancestor <旧基线提交SHA> <新基线提交SHA> && git rebase <新基线提交SHA>
```

- 先用 `git merge-base --is-ancestor <旧基线提交SHA> <新基线提交SHA>` 判断。若旧基线提交不在新基线祖先链上（例如上游把预发布分支改写后合入 `main`：`v0.6.0-rc.1` 标签提交 `4959f45` 就不是 `v0.6.0-rc.2` 的祖先），必须改用 `git rebase --onto <新基线提交SHA> <旧基线提交SHA> personal`，只移植个人提交区间；不能直接 `git rebase <新基线>`，否则会把旧分支上的上游提交一起重放。rebase 目标一律写提交 SHA，避免同名标签歧义。
- 上游同名标签撞名处理：上游后来发布了 `v0.6.0-rc.2`（`17d7272`），与本 fork 已发布的个人 `v0.6.0-rc.2`（`a5796da`，对应已公开 Release）同名。本地和 `origin` 的个人 `v0.6.0-rc.2` 保持不动，禁止强推覆盖。普通 `git fetch upstream --tags` 遇到该同名标签会拒绝更新并返回非零（不影响其他引用）；需要查看上游同名标签时用 `git fetch upstream "+refs/tags/<tag>:refs/remotes/upstream/tags/<tag>"`，rebase 用提交 SHA。

- 不反复执行 `git merge upstream/...` 到 `personal`，也不在 `main` 上开发。
- 冲突优先保留上游结构，再把个人行为以小补丁重新应用；同步更新相关测试、文案和本文。
- rebase 后检查准入密钥仍贯通协议（`crates/airhand-proto/src/signal.rs`）、桌面控制器 `profile.dat` 与 `link_for`（缓存键含 token，`desktop/src/workspace/persistence.rs`）、被控端 `[[relays]].relay_token`（`trust.rs::relay_link`）、Windows 服务 IPC（`ToAgent::SetRelayToken` / `RelayTokenEdit`）、Android（`airhand-mobile` 的 `LinkSettings` / `RelayConfig`）、服务端三角色 `broker` 与网页控制台 `web/src/main.rs`。必须复跑信令 v10 固定字节测试和密钥鉴权测试，确保无密钥时的线上格式与旧版完全一致。
- rebase 后必须重新运行测试，并检查个人行为和签名配置。
- 提交、推送、创建 PR、打标签和发布均需用户明确授权。rebase 后的推送只允许使用 `git push --force-with-lease origin personal`，禁止普通强制推送。

## macOS 签名与发布

- Bundle ID 固定为 `app.airhand.client`（`packaging/macos/Info.plist` 与 `crates/airhand-paths/src/lib.rs` 的 macOS `DESKTOP_ID`）。
- 签名身份固定为 `Airhand Personal Code Signing`，默认配置在 `packaging/macos/build.sh`（`AIRHAND_MACOS_SIGNING_IDENTITY`，entitlements 为 `packaging/macos/Entitlements.plist`）；`release.yml` macOS job 负责导入证书、校验 DR 和清理 keychain。
- 当前证书 SHA-256：`DD:84:16:A8:0A:11:0C:05:4C:C5:04:22:6B:DD:D5:91:E3:50:9D:0A:92:7C:2E:BF:ED:D1:0A:8C:25:64:10:E3`。
- 当前证书有效期至 2027 年 12 月 22 日。每次发布必须使用同一证书和私钥；换证书会改变 designated requirement，需要重新授予一次 macOS 隐私权限。
- 不得把签名身份改回 ad-hoc，也不得为不同发布随意更换证书、bundle ID 或更新公钥。
- GitHub Actions 必需变量 `AIRHAND_SERVER`、`AIRHAND_SERVER_FP`，以及签名 Secrets `AIRHAND_MACOS_CERTIFICATE_BASE64`、`AIRHAND_MACOS_CERTIFICATE_PASSWORD`。
- 发布包的中转服务器默认值必须始终跟随上游官方同版本发布包。跟随新稳定标签时，从对应上游官方包核对并同步 `AIRHAND_SERVER` 和 `AIRHAND_SERVER_FP`（上游 `v0.6.0-rc.1`、`v0.6.0-rc.2` 与 `v0.6.0` 官方 DMG/APK 核对值均为 `39.105.40.56:4433` 与指纹 `5c1e5ad85089bfa938b8b7f5008076c42ad6dfe3aee5e623300ef93d0efa8fbe`；APK dex 中的 `2c069d74…` 是 R8 映射 ID 不是证书指纹）。
- 发布标签只用 `release.yml` 接受的 `vX.Y.Z` 或 `vX.Y.Z-rc.N`（Android `versionCode` 要求 `rc.N` 的 N 在 `1..98`），且不得复用上游已占用的同名标签，也不得与本 fork 已发布的个人标签同名。当前上游已占用 `v0.6.0-rc.1`、`v0.6.0-rc.2`、`v0.6.0`，本 fork `origin` 还额外占用 `v0.6.0-rc.3`（指向旧提交 `99448c5`，对应 Release 未发布成功；不覆盖复用，删除远端标签需用户授权）：基于 `v0.6.0` 的下一次个人预发布用 `v0.6.1-rc.1`（更新器按 semver 比较，`0.6.1-rc.1` 高于 `0.6.0`；发布前先 `git ls-remote --tags upstream refs/tags/v0.6.1-rc.1` 确认上游未占用）。推送该标签即触发 `Release` 工作流构建三平台并自动发布 Pre-release Release。
- 严禁把用户的自部署服务器地址或指纹写入公开 fork 的变量、Secrets、代码、文档、Actions 日志、Release 或安装包；自部署服务器只能由用户在各端本机设置中配置。
- `AIRHAND_RELAY_TOKEN` 同样是私有秘密。真实值只能放服务器权限 600 的私有 `.env` 和用户各端本机配置，禁止进入公开 fork、Actions、Release、日志、调试输出或构建默认值；文档和测试只使用占位值。
- 个人版发布只构建 Windows 11 x64、macOS Apple Silicon arm64（包括 M4）和 Android arm64-v8a。Android 通过 `AIRHAND_ABIS=arm64-v8a` 限定 ABI；其他发布任务只在上游 `sqlpxc/airhand` 启用，Publish 不依赖或发布它们。
- 当前公开仓库的 macOS 发布使用 GitHub-hosted 的 `xcode-27` arm64 runner 和 Xcode 27.2；旧版 actionlint 可能尚未识别这个 runner 标签。
- 可选的更新加速使用 `AIRHAND_UPDATE_PUBLIC_KEY` 和 `AIRHAND_UPDATE_PRIVATE_KEY`；启用后必须始终使用同一密钥对。发布工作流自动把 `AIRHAND_UPDATE_REPO` 设为当前 fork。
- 本机发布构建也要设置 `AIRHAND_UPDATE_REPO=1789984734/airhand`，以及上游官方发布使用的中转地址和指纹；未设置更新仓库的本地构建不会检查更新。
- 证书和私钥由用户在“钥匙串访问”中导出为带密码的 `.p12`，再通过 GitHub Actions Secrets 的安全界面配置。不要把私钥、`.p12`、导出密码或更新私钥写入仓库、命令输出、提交、Issue 或 PR。
- 发布前检查新旧 App（`dist/Airhand.app`）的 `codesign -d -r-` designated requirement 完全一致，并运行 `codesign --verify --deep --strict`。
- 实际权限保留必须用安装后的旧版到新版升级验证；单元测试和最小 App 签名测试不能替代这一步，也不要为了测试清除用户已有 TCC 授权。

## Android 签名与发布

- GitHub Actions 固定复用本机 `~/.android/debug.keystore` 里的既有密钥；四个 Secrets 为 `ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。必须保留本机密钥文件和全部 Secrets，禁止更换签名密钥。
- 当前证书 SHA-256：`A0:8C:74:E4:8D:60:22:4C:E0:22:00:4F:5C:0D:91:1D:7B:5B:07:3F:A1:C5:CE:71:DC:69:C7:A3:85:49:54:BA`。发布工作流必须核对每个 APK 的证书，缺少签名配置时直接失败。
- `v0.5.7-rc.1` 使用 GitHub runner 的临时签名，证书与固定密钥不同，不能直接覆盖升级。必须先让用户确认数据迁移和重装方式，禁止擅自卸载应用或清除设备数据；从 `v0.5.7-rc.2` 起，后续同签名版本可以正常覆盖升级。

## 验证要求

- 网页前端：`cd web/ui && npm test`（本机 Node 26 下 `input.test.ts` 有 2 个 Caps Lock 上游固有失败，CI 用 Node 24）。
- Rust 根工作区：`cargo test --locked --workspace`、`cargo test --locked -p airhand-link --no-default-features`。
- 原生桌面（Rust `1.100.1`）：
  - `cargo +1.100.1 check --locked --release --manifest-path desktop/Cargo.toml --workspace --all-targets`
  - `cargo +1.100.1 test --locked -p airhand-paths`
  - `cargo +1.100.1 test --locked --manifest-path desktop/Cargo.toml --workspace --exclude airhand-host`
  - `airhand-host` 只跑 `.github/workflows/desktop.yml` 中列出的无硬件 `--lib` 过滤测试（`config::`、`local::`、`runtime::relays::` 等），不无过滤跑整个 `airhand-host --lib`。本机 `/Applications/Airhand.app` 正在运行时会占用单实例锁，需追加 `--skip single_instance::tests::only_one_instance`（该测试在 CI 无桌面 App 环境中正常运行）。
- 打包脚本：`uv run --no-project --with pyyaml python .github/scripts/check-packaging.py`、`node --test .github/scripts/*.test.mjs`、`python3 -m unittest discover -s tools/tests`。macOS 自带 `/bin/bash` 3.2 不支持 `packaging/linux/airhand-headless.sh`（上游文件）里的 `[[ -v $var ]]`（需 bash 4.2+），本机无新版 bash 时 `check-packaging.py` 的 `test_workflow_and_shell_syntax` 会在这一个脚本上误报，可跳过该单测并单独核对其余检查（CI Ubuntu 24.04 无此问题）。
- Android：`cd android && ANDROID_HOME=$HOME/Library/Android/sdk ./gradlew :app:testDebugUnitTest`。
- 发布前还要完成真实 macOS 被控会话验证：默认剪贴板行为、防窥时本机键鼠可用、退出防窥恢复正常，以及旧版升级后的权限保留。
- 不运行会真实黑屏、创建虚拟显示器或拦截键鼠的 ignored 测试，除非用户明确提供安全验证条件。
- 完成后检查 `git status --short`、`git diff --check` 和完整 diff；清理测试产生的临时文件，不提交构建产物或秘密。
