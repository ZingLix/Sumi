# 只读 REST API v1

移动端接口复用现有账本业务实现。基础地址为 `SUMI_BASE_URL`，路径前缀为 `/api/v1`，例如 `https://example.com/sumi/api/v1/transactions`。现有子路径反代规则无需新增 location。

## 普通登录与只读会话

首版 iOS 使用服务器地址、用户名和密码登录。`POST /auth/login` 接收 JSON `{"username":"alice","password":"…"}`，成功返回 `access_token`、`token_type=Bearer`、`expires_at` 和 `read_only=true`。之后使用 `Authorization: Bearer <access_token>`。用户名去掉首尾空格后转小写，允许 3–64 个 ASCII 字母、数字、点、下划线和连字符。

密码通过管理员命令配置，使用 Argon2id 保存，长度为 12–256 UTF-8 字节；不存在开放注册或密码设置接口。服务端只保存随机会话令牌的 SHA-256 哈希，会话有效期 30 天。连续 5 次错误密码后该账号暂停登录 15 分钟，同一进程最多同时计算 4 个登录请求。用户名不存在和密码不正确返回相同错误。

`POST /auth/logout` 撤销当前会话，返回 204；管理员重设密码会撤销该用户的全部普通登录会话。用户停用、会话过期或撤销后返回 401，账本客户端授权撤销后读取和 bootstrap 返回 403。应用只取得 `sumi:read` 权限，不能通过 MCP 或业务写入接口改变账务。

只使用 App 时，无需外部 OAuth 服务；不设置 `SUMI_OAUTH_ISSUER` 即启用普通登录模式，MCP 不接受普通会话令牌。已经配置 OAuth 的部署继续保持现有 MCP 接口及 JWT 校验，REST 也兼容已有 OAuth 只读令牌，其 audience 仍为完整 MCP URL。管理员创建普通登录时可指定既有 OAuth subject，绑定到已有用户与账本，而不是复制数据。具体配置见 [iOS 指南](../ios/README.md)。

这些接口不接受 `ledger_id`，服务端从当前身份确定个人账本。除 `/config` 和 `/auth/login` 外均需认证。认证接口和保护接口响应含 `Cache-Control: no-store`。金额保持最小单位整数字符串，日期为 `YYYY-MM-DD`；缺失日期返回 null，不补造日期。读取不新增交易、分录或递增账本版本。

## 接口

| 方法 | 相对路径 | 用途 |
| --- | --- | --- |
| GET | `/config` | 公开 API 版本、Base URL、普通登录方式及只读能力 |
| POST | `/auth/login` | 用户名密码登录 |
| POST | `/auth/logout` | 撤销当前普通登录会话 |
| POST | `/bootstrap` | 幂等初始化当前身份的个人账本及客户端授权，并返回轻量基础信息 |
| GET | `/transactions` | 按日期倒序分页检索当前交易 |
| GET | `/transactions/{transaction_id}` | 读取交易详情、历史、分录、证据及来源定位 |
| GET | `/sources/{source_version_id}` | 读取指定不可变来源版本及关联片段 |
| GET | `/accounts` | 分页读取实际账户、原币余额及期初状态 |
| GET | `/operations/{operation_id}` | 读取当前账本内操作的客户端、请求、结果和时间 |

只读指不提供账务编辑操作。`POST /bootstrap` 会在首次连接时创建身份、空账本和客户端授权，所以使用 POST；已撤销授权不被重建。首次登录必须先完成此调用。bootstrap 返回 `data.ledger`（id、reporting_currency、timezone）、`data.accounts`（含系统账户，以便解析交易）、`data.preferences`（分类、标签等）、`data.currencies`（code、precision）、`data.read_only=true` 和 `ledger_revision`。不加载整本账的待处理资料及历史。

公开配置示例：

```json
{
  "api_version": "1",
  "auth_method": "password",
  "base_url": "https://example.com/sumi",
  "resource": "https://example.com/sumi/mcp",
  "issuer": "https://auth.example.com/",
  "scopes": ["sumi:read"],
  "read_only": true
}
```

## 交易列表

`GET /transactions` 支持：

| 参数 | 含义 |
| --- | --- |
| from / before | 发生日期范围 `[from, before)`，有日期筛选时不包含发生日未知的交易 |
| account_id | 实际账户，包括转账任一侧或独立手续费的付款账户 |
| kind | expense、income、transfer、refund、reimbursement、reimbursement_writeoff、opening、unresolved_movement |
| currency | 本金、退款原币本金、转账任一侧或手续费所涉及币种 |
| q | 商户、归一化商户、描述或处理备注的大小写不敏感子串；去掉首尾空白后最多 200 UTF-8 字节 |
| include_voided | 默认 false，是否包含已作废交易 |
| limit | 默认 50，范围 1–100 |
| cursor | 上页返回的原样不透明字符串，必须进行 URL query 编码 |

服务端在 PostgreSQL 中筛选和分页，排序为 `occurred_on DESC NULLS LAST, id DESC`，同日交易使用稳定 ID 排序，不把 ID 顺序解释为实际发生时刻。使用日期与 ID 的游标分页；证据质量仅为当前页计算。列表包含完整当前业务数据与质量标记，不加载历史、分录、来源正文或重复候选。

成功响应为：

```json
{
  "data": {
    "items": [
      {"id": "…", "version": 1, "state": "posted", "transaction": {}, "quality_flags": []}
    ],
    "next_cursor": "…",
    "order": "occurred_on_desc_nulls_last,id_desc"
  },
  "ledger_revision": 12,
  "warnings": [],
  "next_actions": []
}
```

`next_cursor=null` 表示结束。过滤条件变化必须重启分页；账本任何基础业务变化都会使旧游标返回 HTTP 409、`CURSOR_STALE`，客户端清空旧分页并重新读取，避免把不同版本的页拼接。第一版无增量同步或持久离线账本。

## 交易详情与来源

交易详情共用 `sumi_transactions_get` 的字段：`current`、`history`、`journal`、`quality_flags`、`evidence_history`、`active_evidence`、`refund_relationships`、`reimbursement_claim`、`duplicate_candidates`。额外返回 `sources`，每条包含：

- `id`：证据关联 ID，`observation_id` / `observation_version`。
- `source_id` / `source_version_id`、`provider`、`external_id`、`capture_kind`。
- `record_locator`：该证据版本实际引用的原文位置。
- `active`：是否为当前有效关联；`needs_review`：对应观测或来源是否已换版。

来源引用在与交易详情相同的数据库快照中生成。历史证据始终指向当时的来源版本，不自动跳转到更新后的原文。

`GET /sources/{source_version_id}?record_locator=…` 返回 `data.source`（完整保存正文、版本、来源标识、保存方式、哈希和时间等）、`data.positions`、`data.excerpt` 及真实性说明。来源不存在或不属于当前用户均返回 404。locator 无法在原文定位时 `excerpt=null`，完整原文仍可读取；定位支持 JSON Pointer、`line:N` 和 `$`。第一版只保存文本或 JSON，不提供 PDF、图片或附件下载。

## 账户与错误

`GET /accounts` 接受 `as_of`（含当日的原币余额）、`limit` 和 `cursor`，只返回实际金融账户，格式沿用 `sumi_accounts_list`。`balance_minor` 借方为正，因此信用卡欠款为负；期初未知时不能把记录净变动当作已确认实际余额。

业务错误使用 `{"error":{"code":"…","message":"…","next_actions":[]}}`，与 MCP 共用错误码。HTTP 状态：未登录、密码错误或令牌无效 401、权限或授权不足 403、当前账本内不存在 404、版本或游标冲突 409、参数非法 422、登录并发超限 429、数据库暂不可用 503。路径和查询参数非法也返回 JSON 业务错误；不支持的方法返回 405。Host 与存在时的 Origin 校验沿用现有部署规则。

新增的 `0005_password_login.sql` 及运行角色授权必须在更新时应用。登录凭据和会话强制启用 RLS，但不进入个人账本 JSON 导出；PostgreSQL 全库备份包含它们。从个人导出恢复后由管理员重新配置普通登录。
