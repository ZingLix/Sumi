# Sumi iOS

iOS 17+ 的 SwiftUI 只读客户端，无第三方运行依赖。首版包含普通用户名密码登录、交易列表与筛选、详情、退款原消费跳转、修改历史与操作客户端、复式分录、证据关联和来源原文，以及会话设置。账户和分类基础数据用于展示交易信息；概览图表、独立账户页和核对工作台留待后续版本。

## 打开与运行

用 Xcode 16+ 打开 `ios/Sumi.xcodeproj`，选择 Sumi scheme 和 iOS Simulator，直接运行。工程引用仓库内的 `SumiCore` Swift package，无需生成工程或安装依赖。仓库不配置个人开发团队；后续如需签名分发，由维护者选择自己的 Team。

运行时 Keychain 需要应用签名，模拟器正常 Run 会使用本地签名。`CODE_SIGNING_ALLOWED=NO` 仅用于 CI 编译检查，不用于运行登录流程。

输入部署的 `SUMI_BASE_URL`（不包含 `/mcp`，保留部署子路径）、用户名和密码。App 直接向服务器登录，取得只读会话，不打开 OAuth 网页，也不需要 client_id。远程连接要求 HTTPS，loopback HTTP 仅用于本机开发。

## 管理员设置账号

先使用数据库所有者执行迁移，并重新执行 `scripts/grant-runtime.sql`，加入普通登录表与运行角色权限。服务端不会创建默认账号或默认密码，不提供开放注册。

使用数据库管理员连接和与部署一致的 Base URL 运行：

```sh
DATABASE_URL="$SUMI_ADMIN_DATABASE_URL" \
SUMI_BASE_URL=https://ledger.example.com \
  cargo run --locked -- set-password alice
```

命令会隐藏密码输入。用户名允许 3–64 个 ASCII 字母、数字、点、下划线和连字符，忽略大小写；密码为 12–256 UTF-8 字节。重复运行可重设密码并撤销该用户全部普通登录会话。命令必须使用数据库管理员，HTTP 运行角色没有设置密码权限。

只用普通登录时无需外部 OAuth：不设置 `SUMI_OAUTH_ISSUER`，用户身份以 Base URL 下的 `/auth` 为 issuer、规范化用户名为 subject。服务端仍支持日后启用 MCP，但身份切换需要显式规划，不能只换 issuer 就期待自动关联原账本。

**关联既有 MCP 账本**时，使用该部署原有 `SUMI_OAUTH_ISSUER`，并将已有用户的 subject 作为第三个参数：

```sh
DATABASE_URL="$SUMI_ADMIN_DATABASE_URL" \
SUMI_BASE_URL=https://ledger.example.com \
SUMI_OAUTH_ISSUER=https://auth.example.com/ \
  cargo run --locked -- set-password alice existing-subject
```

这是给已有用户添加普通登录，不迁移或复制账目。issuer 必须与已有用户完全一致。不要为有账目的用户改用默认 subject，否则会建立另一身份。

Docker Compose 可使用已有管理员配置的 migrate 服务运行命令：

```sh
docker compose --env-file .local/compose.env run --rm -it \
  -e SUMI_BASE_URL=https://ledger.example.com \
  migrate set-password alice
```

已有 OAuth 用户需额外传入与部署一致的 `-e SUMI_OAUTH_ISSUER=...`，并在 alice 后追加其已有 subject。命令仅设置账号，正常 HTTP 服务继续使用独立运行角色。

自动化环境支持 `--password-stdin` 从标准输入读取密码；不通过命令行参数或日志传递密码。

## 会话与只读权限

服务端用 Argon2id 保存密码，只保存随机会话令牌的 SHA-256 哈希。会话有效期 30 天；连续 5 次错误密码后暂停登录 15 分钟，重设密码可解除暂停。App 只保存会话令牌到本机 Keychain（WhenUnlockedThisDeviceOnly），不保存密码，不把令牌写入 UserDefaults、磁盘缓存或日志。UserDefaults 仅保存服务器地址和用户名。

App 重新打开时恢复会话并在线重读。退出时请求服务器撤销会话，然后清除本机凭据及内存数据；网络失败仍清除本机凭据，并提示服务器会话未能撤销。会话过期后重新登录。普通会话固定只有读取权限，不能调用 MCP 写入账务；原有 OAuth MCP 客户端继续使用已有鉴权配置。

登录凭据和会话不进入个人 JSON 导出，PostgreSQL 全库备份会保留它们。从个人导出恢复后，管理员重新设置登录账号。

## 展示与刷新

交易按发生日期倒序分组，日期未知的放在末尾。可以搜索商户、描述与处理备注，筛选本月、账户、交易类型、币种及是否包含已作废记录。列表按页加载，下拉刷新；若后台 AI 更新账本使游标过期，自动重新读取第一页。

金额不转换为 Double，使用最小单位字符串和服务端返回的币种精度精确排版，支持服务端的 38 位金额范围。分类、账户和标签从 bootstrap 获取。设置页可以重新读取这些基础数据。

详情与来源分别加载。来源显示证据实际引用的不可变版本、对应片段与全文，历史关联与待复核关联明确区分。原文以纯文本显示，不执行 HTML。`posted` 只展示为已入账，证据质量另外呈现，不等同于对账或导入完整。

第一版在内存中保留已加载的交易和资料，不实现持久离线查询、增量同步或编辑账务。HTTP 传输不自动跟随重定向，避免把密码或会话令牌发往其他地址。

## 检查

```sh
swift test --package-path ios/SumiCore
xcodebuild -project ios/Sumi.xcodeproj -scheme Sumi -configuration Debug \
  -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
  CODE_SIGNING_ALLOWED=NO build
```

Swift 测试覆盖金额完整精度、子路径和 URI 编码、不安全 URL、接口模型与错误脱敏。REST 数据库验收包含普通登录、错误密码与暂停、密码重设、会话过期与退出撤销、只读权限、跨用户交易和来源隔离、授权撤销、来源版本定位、日期倒序、过滤及过期游标。
