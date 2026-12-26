# E37 多供应商配置与热切换（Issue #207）

- 日期：2026-12-26
- 基线：`origin/main` `27a4ded`
- 分支：`feat/e37-provider-profiles`
- 实现：`apps/tracedraw/src/assistant/provider_profiles.rs`（纯逻辑，不依赖界面、网络、时钟、文件系统或环境变量读取）
- 规格来源：Issue #207「多供应商配置与热切换（密钥不落盘、日志脱敏）」

## 范围与边界

按四种能力分别保存多个模型供应商配置，并让每种能力的当前配置可以立即热切换：
文本（`text`）、视觉（`vision`）、生图（`image`）、放大（`upscale`）。
槽位直接复用 `capability_check::Capability` 的四个枚举值，映射到导出 JSON
与日志中的稳定名称：`Capability::Text` 对应 `text`，`Capability::Vision`
对应 `vision`，`Capability::Image` 对应 `image`，`Capability::Upscale`
对应 `upscale`。

配置只保存密钥的**引用**，不保存密钥本身：`env:NAME` 指向环境变量名，
`session:<id>` 指向运行时内存中的会话密钥存储。环境变量与路径、控制字符、
空值、疑似明文密钥（`sk-...`、`Bearer`、长令牌串）一律拒绝。
会话密钥只存在于调用方传入的 `SessionSecrets` 内存表，不序列化、不在
`Debug` 输出中显示。导出 JSON 只含版本号、槽位、配置元数据（包括
`key_ref`）和每个槽位的当前配置 id。

模块不读写文件、不联网、不读时钟，也不直接读取进程环境：环境变量查询
由调用方以闭包传入，浏览器构建可用内存或浏览器存储接在外部。
本次不做界面，因此没有截图、没有语言包键，也未改 `docs/features.md`、
`DesignTasks-v1.1.csv` 或其他模块行为。

## 接口

| 项 | 说明 |
|---|---|
| `EXPORT_VERSION` | 导出格式版本，固定为 `1` |
| `MAX_EXPORT_BYTES` | 导出与导入文本的字节上限，`65536`（64 KiB） |
| `MAX_PROFILE_ID_LEN` | 配置 id 字节上限，`64` |
| `MAX_ENV_NAME_LEN` | `env:` 环境变量名字节上限，`64` |
| `MAX_SESSION_ID_LEN` | `session:` 会话 id 字节上限，`64` |
| `MAX_KEY_REF_LEN` | 密钥引用文本上限，`72`（`session:` 加最长 id） |
| `MAX_PROFILES_PER_SLOT` | 单个槽位最多配置数，`16` |
| `MAX_PROFILES_TOTAL` | 整个注册表最多配置数，`64` |
| `MAX_SESSION_SECRETS` | 会话密钥存储最多条数，`64` |
| `MAX_SECRET_LEN` | 单个密钥值字节上限，`4096` |
| `SECRET_RUN_LEN` | 连续字母数字被视作令牌串的最短长度，`20` |
| `slot_name(Capability)` / `slot_from_name(&str)` | 槽位与稳定名称的映射，含空槽位的四个名称 |
| `KeyRef` | 密钥引用：`Env(String)` 或 `Session(String)`；`parse(&str)`、`Display` |
| `ProviderProfile` | `{ id, config }`；`new(id, config)`、`validate()`、`key_ref()`、`redacted_summary(slot)` |
| `ProviderProfiles` | 配置注册表；`new()`、`register(slot, profile)`、`activate(slot, id)`、`profiles(slot)`、`profile(slot, id)`、`active(slot)`、`active_id(slot)`、`active_config(slot)`、`redacted_active(slot)`、`to_json()`、`from_json(&str)`、`import_json(&str)`、`len()`、`slot_len(slot)`、`is_empty()` |
| `SessionSecrets` | 内存会话密钥表；`new()`、`set(id, Secret)`、`resolve(id)`、`contains(id)`、`remove(id)`、`clear()`、`len()`、`is_empty()`；自定义 `Debug` 只显示条数与 `***` |
| `ProfileError` | 拒绝或解析失败的原因，带稳定 snake_case 短码 `code()` 与英文 `Display`，实现 `std::error::Error` |

```rust
use crate::assistant::capability_check::Capability;
use crate::assistant::provider_profiles::{ProviderProfile, ProviderProfiles, SessionSecrets};

// 会话密钥由运行时放入内存，不落盘。
let mut session = SessionSecrets::new();
session.set("laptop", Secret::new(session_key))?;

let mut profiles = ProviderProfiles::new();
profiles.register(Capability::Text, text_profile)?;
profiles.register(Capability::Image, image_profile)?;

// 热切换立即生效，返回该槽位之前的当前 id。
let previous = profiles.activate(Capability::Text, "text-main")?;

// 环境引用由调用方的闭包解析，模块自身不读环境变量。
let secret = profiles.resolve_active_secret(
    Capability::Text,
    |name| lookup_env(name),
    &session,
)?;

// 导出与导入：版本化 JSON，严格解析，失败不改动现有注册表。
let json = profiles.to_json()?;
profiles.import_json(&json)?;
```

## 规则

### 配置 id 与密钥引用
- 配置 id 只允许小写字母、数字、下划线和连字符，长度 1 到 64；空串、超长、
  大写、空格、斜杠等字符分别返回 `empty_profile_id`、`profile_id_too_long`、
  `invalid_profile_id`。
- `ProviderProfile::new` 依次校验 id、复用 `ProviderConfig::validate()` 校验
  名称、模型、密钥引用非空、超时、并发、费用上限与基础 URL，再要求
  `key_ref` 能解析为 `KeyRef`。`register` 会再次校验直接构造的配置。
- `env:NAME` 的 `NAME` 只允许大写字母、数字、下划线，长度 1 到 64；
  `session:<id>` 的 id 只允许小写字母、数字、下划线、连字符，长度 1 到 64。
- 密钥引用拒绝空值或纯空白、超过长度上限、控制字符与空白、路径分隔符
  `/` 与 `\`、缺少已知前缀、`Bearer`（不区分大小写）、`sk-`（不区分大小写）
  以及长度达到 `SECRET_RUN_LEN` 的连续字母数字串。
- `ProviderConfig.key_ref` 只能是引用。错误对象不携带输入文本或密钥值，
  `Display` 与 `Debug` 都不会回显被拒绝的密钥。

### 注册表与热切换
- 每个槽位独立保存配置列表与当前配置 id，注册顺序保留；四个槽位互不影响。
- `register` 拒绝重复 id（返回 `duplicate_profile`）、超出单槽上限
  （`too_many_profiles_in_slot`）和超出总上限（`too_many_profiles`）。
  注册不会自动切换当前配置。
- `activate(slot, id)` 只更新该槽位的当前 id，立即生效，返回之前的当前 id
  （首次激活返回 `None`）；id 不存在返回 `profile_not_found`，格式非法返回
  `invalid_profile_id`。相同 id 再次激活返回其自身。
- 读取接口 `active`、`active_id`、`active_config`、`profiles` 只读，不触发
  网络或重建客户端。

### 导出、导入与严格解析
- 导出结构为 `{ "version": 1, "slots": { "text": { "active": ..., "profiles": [...] }, ... } }`，
  四个槽位始终存在。每个配置为 `{ "id": ..., "config": { name, base_url,
  protocol, model, key_ref, timeout_secs, max_concurrency, cost_limit,
  capabilities: { text, tools, images } } }`，`active` 为字符串或 `null`。
- 导出保留基础 URL 原文（含子路径与末尾斜杠）、模型、协议、`key_ref`、
  超时、并发、费用上限、能力标记与当前 id；会话密钥值从不进入导出。
- `to_json` 与 `from_json` 都受 `MAX_EXPORT_BYTES` 限制。导入先按字节上限
  检查，再用 `serde_json` 解析，任何一层对象出现未知字段（包括 `api_key`、
  `key`、`secret`）都返回 `unknown_field`，不把字段名写入消息。
- 版本不是 `1` 返回 `unsupported_version`，版本类型错误返回
  `wrong_type`；缺失字段返回 `missing_field`；槽位名不在四个名称内返回
  `invalid_slot`；协议不是 `chat_completions` 或 `responses` 返回
  `invalid_protocol`。
- 同一槽位内重复 id 返回 `duplicate_profile`；`active` 指向槽位中不存在的
  配置返回 `active_profile_missing`；`active` 缺字段或类型错误分别返回
  `missing_field` 与 `wrong_type`；`null` 表示该槽位没有当前配置。
- 每个配置在导入时重新走 `ProviderProfile::new` 的全部校验，因此明文样式的
  `key_ref` 返回 `plaintext_key_ref`，非法 URL、超时、并发、模型等复用
  `ConfigError` 并以 `invalid_config` 返回。
- `import_json` 先完整解析到新注册表，成功后才替换；任何失败都保持原注册表
  与当前配置不变。JSON 解析失败、深层嵌套、错误类型与超大输入都只返回
  错误，不会 panic。

### 密钥解析与日志脱敏
- `resolve_secret(slot, profile_id, lookup_env, &session)` 与
  `resolve_active_secret(slot, lookup_env, &session)` 解析当前配置的
  `key_ref`；环境引用调用调用方闭包，会话引用读取 `SessionSecrets`。
- 未配置环境变量返回 `env_value_missing`，会话密钥缺失返回
  `session_secret_missing`，值为空或纯空白返回 `empty_secret`，超过长度
  返回 `secret_too_long`，未知配置或槽位没有当前配置返回
  `profile_not_found`。所有错误都不携带密钥值。
- `SessionSecrets::set` 校验会话 id、非空、长度上限与条数上限
  （`too_many_session_secrets`），替换已有 id 不增加条数。
- 密钥统一使用 `provider::Secret`，其 `Debug` 输出 `Secret(***)`、`Display`
  输出 `***`。`SessionSecrets` 的 `Debug` 只输出条数与 `***`。
- `ProviderProfile::redacted_summary(slot)` 与
  `ProviderProfiles::redacted_active(slot)` 生成形如
  `slot=text id=... name=... url=... model=... protocol=... key_ref=... secret=***`
  的单行摘要；无法校验的 URL 或 `key_ref` 显示为 `invalid`，不回显原文。
- 注册表 `Debug`、配置 `Debug`、导出 JSON、脱敏摘要和错误文本都不含
  会话密钥或环境密钥的明文值；`key_ref` 本身可见。

## 测试与验证

模块内 `#[cfg(test)]` 共 17 个测试，覆盖：
- 密钥引用有效与无效用例（空值、控制字符、路径、错误前缀、大小写、长度边界、
  连续长令牌、`sk-`、`Bearer`），并断言错误不泄露被拒绝的密钥；
- 配置 id 严格校验；`ProviderProfile::new` 复用 URL、超时、并发、模型、
  名称、费用上限与协议等 `ProviderConfig` 校验；
- 四种槽位注册、各自独立的当前配置、热切换立即生效并返回上一个 id、未知 id、
  重复 id、非法格式、单槽上限与总上限；
- 导出往返保留槽位、URL、模型、协议、`key_ref`、超时、并发、费用上限、
  能力标记与当前 id，空注册表也可往返；
- 严格解析拒绝未知字段（含 `api_key`、`key`、`secret`）、错误版本、缺失槽位、
  非法槽位、重复 id、缺失或悬空 `active`、明文 `key_ref`、错误类型、
  非法协议、非法费用上限与超大输入；深层嵌套与畸形 JSON 不 panic；
- 失败的 `import_json` 保持原注册表不变；
- 会话密钥存储的解析、空值、超长、非法 id、条数上限、替换、删除与清空；
- 环境闭包解析与会话解析、缺失环境变量、空密钥、缺失会话密钥、未知配置、
  无当前配置及错误不泄露密钥；
- 导出 JSON、各类 `Debug`/`Display`、错误文本与脱敏摘要均不含伪密钥，
  摘要包含 id、槽位、URL、模型、协议、`key_ref` 与 `***`；直接构造的明文
  `key_ref` 配置在摘要中只显示 `invalid`；
- 全部 `ProfileError` 变体的 `code()` 唯一、非空且为 snake_case，
  `Display` 非空。

验证命令（本环境无本地 Rust 工具链，仅完成静态审查与差异检查）：
- `git diff --check`：通过，无空白或行尾问题。
- 变更文件限定为 `apps/tracedraw/src/assistant/provider_profiles.rs`、
  `apps/tracedraw/src/assistant/mod.rs`（新增一行 `pub mod provider_profiles;`）
  与 `docs/fangcun/e37-provider-profiles.md`。
- 尚未在本地运行 `cargo test`/`cargo clippy`；编译、借用与测试执行待有
  Rust 工具链的环境验证。
