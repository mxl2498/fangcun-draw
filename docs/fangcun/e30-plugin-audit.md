# E30 插件审计日志（Issue #200）

- 日期：2026-12-26
- 基线：`origin/main` `85b4400`
- 分支：`feat/e30-plugin-audit`
- 实现：`apps/tracedraw/src/assistant/plugin_audit.rs`（纯逻辑，不依赖界面、网络、时钟或文件系统）
- 规格来源：Issue #200「插件审计日志」与任务书

## 范围与边界

记录插件的安装、启用、停用、权限变更和执行结果（成功、失败、拒绝），
每条事件追加一行带版本号的 JSON 文本，按时间从旧到新排列。
模块只负责校验、脱敏检查、序列化、读取、筛选、清空和有界裁剪；
真正的读写在宿主实现的 `AuditSink` 小接口后面（追加一行、读取全部行、清空），
模块内部不使用 `std::fs`，不联网，不读时钟（时间戳由调用方传入），
浏览器构建可以把 sink 接到内存或浏览器存储。

条目只含事件类型、插件标识、毫秒时间戳、结果和一段很短的说明，
不含密钥、提示词或客户文本。说明字段只接受长度不超过 80 的 ASCII
短代码文本（如 `permissions=local_read,paid`、`tool=inspect`），
非 ASCII 文本（包括中文客户稿内容）、引号、反斜杠和控制字符一律拒绝，
可疑密钥内容一律拒绝而不是截断或替换。

本次不做界面，因此没有截图、没有语言包键，也未改 `docs/features.md`、
`DesignTasks-v1.1.csv` 或其他模块行为。日志不是防篡改签名，清空与查看
只在本机进行；权限变更详情由调用方用短代码表达，不写完整权限对象。

## 接口

| 项 | 说明 |
|---|---|
| `LOG_VERSION` | 序列化格式版本，固定为 `1` |
| `MAX_PLUGIN_LEN` | 插件标识字节上限，复用 `plugin_manifest::MAX_NAME_LEN`（64） |
| `MAX_DETAIL_LEN` | 说明字符上限，`80` |
| `MAX_ENTRIES` | 内存中最多保留的条数，`4096` |
| `SECRET_RUN_LEN` | 连续字母数字被视作密钥体的最短长度，`20` |
| `EventKind` | 事件类型：`Installed`、`Enabled`、`Disabled`、`PermissionChanged`、`ExecutionSucceeded`、`ExecutionFailed`、`ExecutionDenied`；`ALL`、`name()`、`parse(&str)`、`outcome()` |
| `Outcome` | 结果：`Succeeded`、`Failed`、`Denied`；`ALL`、`name()`、`parse(&str)` |
| `AuditEntry` | 一条记录：`timestamp_ms: u64`、`kind`、`plugin`、`outcome`、`detail` |
| `AuditEntry::new(kind, plugin, timestamp_ms, detail)` | 校验并生成条目，拒绝时返回 `AuditError`，不截断、不入日志 |
| `AuditEntry::to_line()` | 生成单行带版本的 JSON 文本 |
| `AuditEntry::parse_line(&str)` | 严格解析一行，未知字段、缺字段、类型错误、版本不符均返回错误 |
| `AuditError` | 拒绝或解析失败的原因，带稳定短码 `code()` 与英文 `Display` |
| `Filter` | 读取筛选：`plugin: Option<String>`、`kind: Option<EventKind>`；`none()`、`by_plugin()`、`by_kind()`、`with_plugin()`、`with_kind()`、`matches()` |
| `SinkError` | 宿主 sink 调用失败的简短原因 |
| `AuditSink` | 宿主持久化接口：`append(&str)`、`read_all()`、`truncate()` |
| `Notice` | 供宿主提示的情况：`SkippedLines(n)`、`LoadFailed(reason)`、`AppendFailed(reason)`、`ClearFailed(reason)`；`code()` 与 `Display` |
| `RecordOutcome` | `record` 的结果：保留的 `entry` 与可选的 `notice` |
| `PluginAudit<S>` | 日志本体；`open(sink)`、`record(...)`、`entries()`、`query(&Filter)`、`clear()`、`skipped_lines()`、`notice()`、`take_notice()`、`len()`、`is_empty()`、`sink()`、`sink_mut()` |

```rust
use crate::assistant::plugin_audit::{EventKind, Filter, PluginAudit};

// 宿主实现 AuditSink：追加一行、读取全部行、清空。
let mut audit = PluginAudit::open(sink);

// 时间戳由调用方提供，模块不读时钟。
let outcome = audit.record(
    EventKind::PermissionChanged,
    "batch-export",
    1_700_000_000_000,
    "permissions=local_read,paid",
)?;
if let Some(notice) = &outcome.notice {
    // 条目已保留在内存，但未写入 sink，提示宿主。
}

let alpha: Vec<_> = audit
    .query(&Filter::by_plugin("batch-export").with_kind(EventKind::ExecutionDenied))
    .into_iter()
    .collect();

// 清空：sink 截断失败时条目保留，并返回 Notice。
audit.clear().map_err(|notice| notice.code())?;
```

## 规则

### 条目字段与序列化

每行是一个 JSON 对象，字段固定 6 个，顺序固定：

```json
{"version":1,"timestamp_ms":1700000000000,"kind":"permission_changed","plugin":"batch-export","outcome":"succeeded","detail":"permissions=local_read,paid"}
```

| 字段 | 类型 | 规则 |
|---|---|---|
| `version` | 无符号整数 | 必须为 `1`，其他值返回 `UnsupportedVersion` |
| `timestamp_ms` | 无符号整数 | 调用方传入的毫秒时间戳，模块不读时钟 |
| `kind` | 字符串 | 7 种事件名之一，大小写敏感 |
| `plugin` | 字符串 | 必须是合法插件标识，且不含可疑密钥 |
| `outcome` | 字符串 | `succeeded`、`failed`、`denied`，必须与事件类型一致 |
| `detail` | 字符串 | 不超过 80 字符的 ASCII 短说明，且不含可疑密钥 |

事件类型与结果的固定对应：

| 事件类型 | 名称 | 结果 |
|---|---|---|
| 安装 | `installed` | `succeeded` |
| 启用 | `enabled` | `succeeded` |
| 停用 | `disabled` | `succeeded` |
| 权限变更 | `permission_changed` | `succeeded` |
| 执行成功 | `execution_succeeded` | `succeeded` |
| 执行失败 | `execution_failed` | `failed` |
| 执行拒绝 | `execution_denied` | `denied` |

条目只允许这 6 个字段。读取时先判断 JSON 对象与 `version`，再拒绝任何
未知字段，然后逐字段检查缺失与类型，最后重新执行与 `AuditEntry::new`
相同的插件与说明校验，并确认 `outcome` 与 `kind` 一致。

### 脱敏与长度

- 插件标识复用 `plugin_manifest::valid_name`：首字符小写字母，其后为小写
  字母、数字、`-`、`_`，长度 1 到 64 字节。超长返回 `PluginTooLong`，
  其他格式错误返回 `InvalidPlugin`。
- 说明只允许 ASCII 字母、数字、空格和 `- _ . : = / + , ( )`。
  超过 80 字符返回 `DetailTooLong`，含其他字符（非 ASCII 中文、引号、
  反斜杠、分号、控制字符等）返回 `InvalidDetail`。空说明允许。
- 对插件标识和说明都做不区分大小写的密钥检查，命中即拒绝，不静默截断：
  - 含 `bearer`、`api_key`、`api-key`、`apikey`、`secret`、`authorization`、
    `-----begin`、`password`、`private_key`、`token` 之一：`SecretLikePlugin`
    或 `SecretLikeDetail`。
  - 含 `sk-` 且位于词首或非字母数字字符之后（例如 `sk-live-abc`、
    `key=sk-...`、`my-sk-key`）：拒绝。`task-list`、`risk-free`、
    `disk-export` 这类词内部的 `sk-` 不误判。
  - 连续 20 个及以上 ASCII 字母或数字（如 32 位十六进制串）：拒绝。
- 被拒绝的事件不进入内存、不写入 sink，错误信息不携带被拒的原字符串。
- 说明字段不是自由文本入口：中文客户内容被非 ASCII 规则拒绝，长段落被
  长度规则拒绝；调用方只应传入短代码说明，不得把提示词、客户名或图稿
  文本拼进来。

### 有界大小

内存中最多保留 `MAX_ENTRIES = 4096` 条，记录新事件超过上限时丢弃最旧的
条目；打开时若存储中的合法行超过上限，同样只保留最新的 4096 条。
sink 的存储轮转由宿主负责（可在需要时用 `read_all` 与 `truncate` 重写，
或直接 `clear` 清空）。

### 读取、损坏与写失败

- 读取按从旧到新的顺序返回；`Filter` 可按插件、按事件类型单独或同时筛选，
  顺序不变。
- 日志按行存储。打开时逐行严格解析：格式错误、空行、版本不符、未知字段、
  类型错误、可疑密钥或结果不一致的行被跳过并计数，其余合法行全部保留，
  不因为坏行失败或丢失；`skipped_lines()` 返回跳过行数，并给出
  `Notice::SkippedLines(n)`。解析任何输入都不会 panic。
- 读取失败（`read_all` 报错）：日志以空内容打开并可继续使用，给出
  `Notice::LoadFailed(reason)`。
- 追加失败（`append` 报错）：新条目仍保留在内存中，返回
  `RecordOutcome.notice = Some(Notice::AppendFailed(reason))`，同时存入
  `notice()`，不 panic；后续追加成功时自动清除这条追加失败提示，
  失败期间未写入的条目不会被重试补写。
- 清空：先调用 `truncate`，成功后才清空内存、跳过计数和提示；若截断失败，
  条目保留，返回并存入 `Notice::ClearFailed(reason)`。
- `notice()` 返回最近一条未取走的提示，`take_notice()` 取出并清除；
  宿主应在界面或状态栏提示，同时日志继续可用。

## 测试

`assistant::plugin_audit::tests` 共 13 项，全部使用内存假 sink（`MemorySink`），
不联网、不读时钟、不访问文件，不使用真实密钥。

| 测试 | 覆盖点 |
|---|---|
| `every_event_kind_is_recorded_and_read_back` | 7 种事件全部记录、结果与类型对应、旧到新顺序、行往返解析、重新打开一致、名称表稳定 |
| `entries_and_serialised_lines_never_hold_a_key_or_customer_text` | 含密钥、中文客户文本、引号、超长段落的记录被拒绝；正常条目的字段、调试输出、序列化行与存储行均不含密钥或客户文本 |
| `filters_by_plugin_and_by_kind` | 按插件、按事件类型、两者组合筛选，顺序不变，无匹配返回空 |
| `clear_empties_the_log_and_truncates_the_sink` | 清空后内存、查询、sink 行均空，计数增加，之后仍可继续记录 |
| `the_size_bound_drops_the_oldest_entries` | 记录 4101 条后保留最新 4096 条，最旧被丢弃；从更长存储打开也只保留最新 4096 条 |
| `a_corrupted_log_keeps_its_good_lines_and_reports_the_skipped_count` | 混合坏行（非 JSON、空行、版本 2、未知字段、密钥插件、结果不一致、未知类型、数组）时保留 3 条好行并计数跳过 9 行，给出提示 |
| `a_failing_append_keeps_the_entries_and_returns_a_notice` | 追加失败时条目保留、返回并保存提示、sink 无新行；恢复后记录成功并清除追加失败提示 |
| `a_failing_clear_keeps_the_entries_and_returns_a_notice` | 截断失败时条目和存储保留并返回提示；恢复后清空成功 |
| `a_failing_read_opens_empty_with_a_notice` | 读取失败时以空日志打开并提示，仍可继续记录并追加到 sink |
| `secret_like_and_over_long_inputs_are_refused` | 超长或非法插件、各类密钥样式、超长说明、非法字符与非 ASCII 说明均被拒绝；80 字符边界通过；词内 `sk-` 不误判 |
| `the_serialised_form_is_versioned_and_strict` | 带版本行往返；缺字段、版本不符、未知字段、类型错误、未知事件或结果、结果不一致、密钥插件均按各自错误拒绝 |
| `malformed_lines_are_skipped_without_panicking` | 空串、截断 JSON、缺字段、未知字段、超长行、深层嵌套、控制字节等都不 panic；全坏行日志打开为空且计数正确 |
| `error_codes_and_notice_text_are_stable` | 15 个错误短码唯一且非空，4 个提示短码与英文说明非空，`SinkError` 显示文本正确 |

## 接入方式

`apps/tracedraw/src/assistant/mod.rs` 在 `planner` 与 `plugin_manifest` 之间
注册一行：

```rust
pub mod plugin_audit;
```

宿主实现 `AuditSink` 并注入：

```rust
struct HostSink { /* 原生可用 files.rs 打开日志文件，浏览器用内存或浏览器存储 */ }

impl AuditSink for HostSink {
    fn append(&mut self, line: &str) -> Result<(), SinkError> { /* 追加一行并换行 */ }
    fn read_all(&mut self) -> Result<Vec<String>, SinkError> { /* 按行读取，去掉行尾换行 */ }
    fn truncate(&mut self) -> Result<(), SinkError> { /* 清空文件或存储 */ }
}
```

宿主在插件安装、启用、停用、权限变更以及执行结束或拒绝的位置调用
`record`，传入已有的毫秒时间戳与短代码说明（例如
`format!("permissions={}", names)`、`tool=inspect`）。查看时用 `entries()`
或 `query(&Filter)`；清空用 `clear()`。每次 `record` 后检查
`RecordOutcome.notice`，以及界面打开时检查 `notice()` / `skipped_lines()`，
把提示展示给用户。

云端可运行以下命令验证：

```sh
cargo test -p tracedraw --lib assistant::plugin_audit
cargo clippy --workspace --tests
cargo build -p tracedraw
```

## 本地验证结果与未验证项

本地环境没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`、`rustc`），
因此：

- 已完成：对照真实源码逐项复核 `plugin_manifest::valid_name`、
  `MAX_NAME_LEN`、`serde_json` 在 `apps/tracedraw` 中的既有用法
  （与 `plugin_manifest.rs` 相同的 `Map`/`Value` 严格解析方式），以及
  `mod.rs` 注册位置；逐段按编译器视角检查了所有权、借用、类型和测试
  断言；确认非测试代码没有 `unwrap`、`expect`、`panic!`、`todo!` 或对
  外部数据的裸索引，没有 `std::fs`、时钟或网络调用，没有新增依赖，
  没有 em dash，未改动其他模块。
- 未验证：真实编译与 `cargo test` 运行结果、`cargo clippy --tests` 告警、
  `rustfmt` 格式检查、wasm32 构建；需要云端 CI 运行上面的命令确认。

## 可回退方法

删除 `apps/tracedraw/src/assistant/plugin_audit.rs`、
`docs/fangcun/e30-plugin-audit.md`，并移除
`apps/tracedraw/src/assistant/mod.rs` 中的 `pub mod plugin_audit;` 一行即可。
该模块自包含，没有其他模块引用，也没有界面或语言包改动，回退不影响
插件清单、工具契约或其他功能。
