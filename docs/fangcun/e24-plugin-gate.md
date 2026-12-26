# E24 插件能力授权门（Issue #194）

- 日期：2026-12-26
- 基线：`origin/main` `27a4ded`
- 分支：`feat/e24-plugin-gate`
- 实现：`apps/tracedraw/src/assistant/plugin_gate.rs`（纯逻辑，不依赖界面、网络、时钟、环境变量、进程或文件系统）
- 规格来源：Issue #194「插件能力授权门」与任务书
- 关联模块：`plugin_manifest`（E23，清单与权限声明）、`tool_registry`（工具契约与用户授权）、`plugin_audit`（E30，审计日志，可选对接）

## 范围与边界

把插件清单声明的权限（`plugin_manifest`）接到助手工具契约（`tool_registry`）上：
插件注册时 5 项权限全部关闭，清单只说明插件「可以申请什么」，不说明
「已经被允许做什么」；只有宿主在用户同意后显式调用 `grant` 或 `revoke`
（传入调用方提供的时间戳）才能改变某插件某权限的状态。授权门在每次
工具调用前检查插件是否注册、工具是否属于清单声明范围、用户是否已授权，
最后把「用户授权与清单上限的交集」交给 `tool_registry::validate_call`
完成参数、禁用字段、路径与预算检查，返回 `AuthorizedCall`。

每次实际生效的授权或撤销都记入内存中的有界变更日志（`MAX_CHANGES = 1024`），
按从旧到新的顺序保留，超出时丢弃最旧记录；注册、无变化的重复授权/撤销、
被拒绝的变更都不记录。模块不执行工具、不读写文件、不联网、不读时钟
（时间戳由调用方传入、原样记录），可在 wasm32 构建中使用。

本次不接界面：没有截图，没有语言包键，未改 `docs/features.md`、
`DesignTasks-v1.1.csv` 或其他模块行为。变更日志只保存在内存中，需要持久化
时由宿主转写到 E30 `plugin_audit` 的 `AuditSink`。

## 权限与工具类矩阵

`tool_registry` 的 10 个工具有 4 个类，`required_permissions(tool)` 给出一次
调用需要的全部清单权限（类的权限加上工具契约的 `Tool::requires()` 授权）：

| 工具类 `ToolClass` | 所需清单权限（按序） | 对应 `Grant` | 工具 |
|---|---|---|---|
| `read_only` | `local_read` | 无 | `inspect`、`brief`、`preflight` |
| `layout_draft` | `local_edit` | 无 | `create_page`、`add_text`、`add_shape`、`place_image`、`impose` |
| `paid_image` | `paid`、`outbound` | `Grant::Paid`、`Grant::Outbound` | `generate_image` |
| `disk_output` | `write_disk` | `Grant::WriteDisk` | `export_batch` |

判定规则：

1. 清单必须声明所需权限的每一项，且 `manifest.covers_tool(tool)` 为真；
   否则返回 `GateError::ToolNotCovered { tool, missing }`，`missing` 按上表顺序
   列出清单未声明的权限。例如只声明 `paid` 的清单对 `generate_image` 仍是
   `ToolNotCovered`，缺 `outbound`。
2. 清单覆盖后，用户必须已授予所需权限的每一项；否则返回
   `GateError::MissingPermissions { tool, missing }`，`missing` 按上表顺序列出
   用户尚未授予的权限。注册后未调用 `grant` 时所有工具都被拒绝（默认拒绝）。
3. 两项都通过后，构造有效授权
   `effective = manifest.effective_grants(&user_grants.tool_grants())`，即
   「用户已授权」与「清单已声明」的交集（`Grants::none()` 时为空），再调用
   `tool_registry::validate_call(tool_name, arguments, &effective, budget)`。
   清单不能放宽用户授权，用户授权也不能扩大清单未声明的权限。
4. `validate_call` 通过后返回 `AuthorizedCall` 并消耗 1 点预算；任何一步被拒绝
   都不消耗预算。

## 授权、撤销与变更日志规则

- `PluginGate::register(manifest)`：校验插件标识（`valid_name`，1 到 64 字节，
  小写字母开头，其后为小写字母、数字、`-`、`_`）、查重（`DuplicatePlugin`）
  和数量上限（`MAX_PLUGINS = 64`，`TooManyPlugins`）。注册成功时以
  `UserGrants::none()` 安装，5 项权限全部关闭，不读取清单生成任何授权，
  不写变更日志；重复注册被拒绝且不重置已有授权。
- `PluginGate::grant(plugin, permission, timestamp_ms)`：仅允许授予清单已声明
  的权限，未声明的权限返回 `PermissionNotDeclared`，不能通过任何接口授予。
  从关到开时返回 `Ok(true)` 并追加一条 `Granted` 记录；已开启时返回
  `Ok(false)`，属于空操作，不记录。
- `PluginGate::revoke(plugin, permission, timestamp_ms)`：同样要求权限已声明；
  从开到关时返回 `Ok(true)` 并追加一条 `Revoked` 记录；已关闭时返回
  `Ok(false)`，不记录。授权与撤销在下一次 `authorize` 调用立即生效。
- 插件不能自我授权：`PluginGate` 的 `plugins` 字段私有，`UserGrants` 字段
  私有且只能经 `grant`/`revoke` 修改；没有任何接口从清单内容、工具参数或
  插件名推导授权；模型与插件只能触发 `authorize`（只读 `&self`），
  写操作只有宿主侧持有 `&mut PluginGate` 的调用方才能执行。
- 变更日志 `changes()` 按从旧到新返回，最多 `MAX_CHANGES = 1024` 条；
  追加超过上限时丢弃最旧记录。被拒绝的授予/撤销（非法插件、未知插件、
  未声明权限）与空操作都不记录。
- 时间戳 `timestamp_ms: u64` 完全由调用方传入并原样写入 `ChangeRecord`，
  模块内不读系统时钟。

## validate_call 不绕过

授权门只在完成插件、工具名、清单覆盖、用户授权检查后调用
`tool_registry::validate_call`，参数检查、禁用字段检查、路径检查与预算
消耗全部由原契约完成，不做简化或跳过：

- 非法 JSON、非对象参数、嵌套过深、字符串含控制字符：`BadArguments`。
- 含 `path`、`file`、`url`、`command`、`api_key`、`secret`、`token` 等禁用
  字段（不区分大小写、任意深度）：`ForbiddenField`，错误中不回显字段值。
- `place_image` 与 `export_batch` 的字符串形似路径（含 `/`、`\`、`~` 开头、
  盘符前缀）：`PathNotAllowed`。
- 超过 `MAX_ARGUMENT_BYTES = 4096` 字节：`ArgumentsTooLarge`。
- 单次订单调用预算耗尽（`CallBudget`）：`BudgetExhausted`，被拒绝的调用不
  消耗预算；被授权门提前拒绝的调用同样不消耗预算。

工具名检查顺序：先查插件是否注册，再解析工具名；未知工具名返回
`GateError::Tool(ToolError::UnknownTool(..))`。为了不回显无界输入或控制
字符，只有长度不超过 `MAX_ECHOED_TOOL_NAME = 64` 字节且全部是可打印 ASCII
的工具名才原样写入错误；超长或含其他字符时替换为固定占位
`NO_TOOL_NAME_ECHO`（`"<tool name not echoed>"`）。`GateError` 的英文
`Display` 只输出插件名（已由 `valid_name` 限制）或静态工具名，不输出参数
内容、提示词或密钥；`Tool` 变体的 `Display` 只输出内部 `ToolError::code()`。

## 接口

| 项 | 说明 |
|---|---|
| `MAX_PLUGINS` | 最多注册的插件数，`64` |
| `MAX_CHANGES` | 变更日志最多保留的条数，`1024`，超出丢弃最旧 |
| `MAX_ECHOED_TOOL_NAME` | 错误中原样回显未知工具名的最大字节数，`64` |
| `NO_TOOL_NAME_ECHO` | 超长或含非可打印字符的未知工具名占位文本 |
| `required_permissions(tool) -> &'static [Permission]` | 工具所需清单权限，按类映射并含工具契约授权，顺序固定 |
| `UserGrants` | 某插件的显式用户授权：`none()`、`allows(permission)`、`granted() -> Vec<Permission>`（`Permission::ALL` 顺序）、`missing(&[Permission])`、`tool_grants() -> Grants` |
| `ChangeAction` | 变更动作：`Granted`、`Revoked`；`ALL`、`name() -> &'static str`、`parse(&str) -> Option<ChangeAction>` |
| `ChangeRecord` | 一条变更记录：`timestamp_ms: u64`、`plugin: String`、`permission: Permission`、`action: ChangeAction` |
| `GateError` | 拒绝原因枚举（见错误码表），`code() -> &'static str`、英文 `Display`、`std::error::Error` |
| `PluginGate::new()` / `default()` | 空授权门 |
| `PluginGate::register(manifest) -> Result<(), GateError>` | 注册清单，全部权限关闭，不写日志 |
| `PluginGate::grant(plugin, permission, timestamp_ms) -> Result<bool, GateError>` | 显式授予已声明权限，返回是否发生变化 |
| `PluginGate::revoke(plugin, permission, timestamp_ms) -> Result<bool, GateError>` | 显式撤销已声明权限，返回是否发生变化 |
| `PluginGate::authorize(plugin, tool_name, arguments, budget) -> Result<AuthorizedCall, GateError>` | 授权一次工具调用，通过后消耗 1 点预算 |
| `PluginGate::len()` / `is_empty()` | 已注册插件数 / 是否为空 |
| `PluginGate::manifest(plugin) -> Option<&PluginManifest>` | 已注册清单查询，非法或未注册返回 `None` |
| `PluginGate::grants(plugin) -> Result<UserGrants, GateError>` | 某插件的当前用户授权 |
| `PluginGate::is_authorized(plugin, permission) -> Result<bool, GateError>` | 权限是否既已声明又已授予 |
| `PluginGate::effective_permissions(plugin) -> Result<Vec<Permission>, GateError>` | 当前生效权限（声明与授予的交集），`Permission::ALL` 顺序 |
| `PluginGate::missing_permissions(plugin, tool) -> Result<Vec<Permission>, GateError>` | 该工具仍缺的权限（未声明或未授予），按所需顺序 |
| `PluginGate::changes() -> &[ChangeRecord]` | 保留的变更日志，从旧到新 |
| `PluginGate::change_count()` | 变更日志条数 |
| `PluginGate::changes_for(plugin) -> Vec<&ChangeRecord>` | 某插件的变更记录，从旧到新 |

```rust
use crate::assistant::plugin_gate::PluginGate;
use crate::assistant::plugin_manifest::{Permission, PluginManifest};
use crate::assistant::tool_registry::CallBudget;

let manifest = PluginManifest::parse(text)?;
let mut gate = PluginGate::new();
gate.register(manifest)?; // 5 项权限全部关闭

// 宿主在用户同意后显式授予，时间戳由宿主提供，模块不读时钟。
let changed = gate.grant("batch-export", Permission::LocalRead, now_ms)?;

// 插件或模型提议调用：通过前不消耗预算，通过后返回 AuthorizedCall。
let mut budget = CallBudget::new();
let call = gate.authorize("batch-export", "inspect", r#"{"scope":"selection"}"#, &mut budget)?;

// 用户收回权限，下一次调用立即被拒绝。
gate.revoke("batch-export", Permission::LocalRead, now_ms + 1)?;
```

## 错误码表

`GateError::code()` 返回 8 个互不重复的 snake_case 短码：

| 错误码 | 变体 | 触发条件 |
|---|---|---|
| `invalid_plugin` | `InvalidPlugin` | 插件标识不符合 `valid_name`（空、超长、非法字符，或清单名非法） |
| `unknown_plugin` | `UnknownPlugin(String)` | 插件标识合法但未注册 |
| `duplicate_plugin` | `DuplicatePlugin(String)` | 同一插件标识重复注册，已有条目与授权保持不变 |
| `too_many_plugins` | `TooManyPlugins` | 已注册插件数达到 `MAX_PLUGINS` |
| `permission_not_declared` | `PermissionNotDeclared(Permission)` | 授予或撤销清单未声明的权限 |
| `tool_not_covered` | `ToolNotCovered { tool, missing }` | 清单未声明工具所需的全部权限 |
| `missing_permissions` | `MissingPermissions { tool, missing }` | 清单已覆盖但用户尚未授予全部所需权限 |
| `tool_refused` | `Tool(ToolError)` | `validate_call` 或工具名解析拒绝，内部短码见下 |

`tool_refused` 内部携带的 `ToolError::code()`：

| 内部短码 | 触发条件 |
|---|---|
| `unknown_tool` | 工具名不在契约的 10 个工具中（大小写敏感，回显受 `MAX_ECHOED_TOOL_NAME` 限制） |
| `bad_arguments` | 参数不是 JSON 对象、嵌套过深或字符串含控制字符 |
| `arguments_too_large` | 参数超过 `MAX_ARGUMENT_BYTES` 字节 |
| `forbidden_field` | 参数任意深度出现禁用字段 |
| `path_not_allowed` | `place_image` 或 `export_batch` 的字符串形似路径 |
| `budget_exhausted` | 订单调用预算已用完 |
| `missing_grants` | 由 `tool_registry` 定义；经授权门调用时不会出现，因为授权门已先行检查用户授权并只传入交集授权 |

## 测试

`assistant::plugin_gate::tests` 共 18 项，全部为纯内存逻辑测试，不联网、
不读时钟、不访问文件，不使用真实密钥。

| 测试 | 覆盖点 |
|---|---|
| `registration_installs_every_permission_off` | 注册后 5 项权限全部关闭、无变更记录、`is_authorized` 全假、生效权限为空 |
| `default_deny_refuses_every_tool_without_consuming_budget` | 对 `Tool::ALL` 默认拒绝，缺失权限按序，错误文本含工具名与权限名，预算为 0 |
| `the_authorization_matrix_allows_only_exact_permissions_for_each_tool` | `Tool::ALL` 与 `Permission::ALL` 的完整授权矩阵：只授予单个权限时仅对应单权限工具通过，其余返回精确缺失集合；全部授予后 10 个工具均通过并各消耗 1 点预算 |
| `paid_tools_need_paid_and_outbound_while_export_needs_write_disk` | `generate_image` 需 `paid` 与 `outbound` 同时授予，`export_batch` 需 `write_disk`，经 `authorize` 通过并计数 |
| `read_and_edit_need_local_permissions_not_paid_or_disk` | `paid`/`outbound`/`write_disk` 不能代替 `local_read`/`local_edit`，逐级授予后生效 |
| `undeclared_permissions_cannot_be_granted_and_manifests_cannot_self_authorize` | 清单仅声明 `local_read` 时：未授予即拒绝、其余 4 项授予/撤销均被 `PermissionNotDeclared` 拒绝且不记录、清单未覆盖的工具返回 `ToolNotCovered` |
| `a_partially_declared_paid_tool_stays_uncovered` | 只声明 `paid` 的清单对 `generate_image` 仍为 `ToolNotCovered`，不能授予未声明的 `outbound` |
| `grant_and_revoke_take_effect_immediately` | 授予后可调用，撤销后立即拒绝且不消耗预算，再次授予恢复；三条记录按序对应时间戳 |
| `the_change_log_records_actual_grants_and_revokes_in_order` | 注册不记录，实际授予/撤销按从旧到新记录，`changes_for` 筛选，`ChangeAction` 名称与解析 |
| `no_op_and_refused_changes_are_not_recorded` | 重复授权/撤销为空操作不记录；未声明权限、未知插件、非法插件被拒绝且不记录 |
| `the_change_log_is_bounded_to_the_newest_records` | 追加 `MAX_CHANGES + 5` 条后只保留最新 1024 条，最旧被丢弃，时间戳与动作逐条核对 |
| `tool_registry_argument_checks_are_not_bypassed` | 经授权门调用时坏 JSON、非对象、禁用字段（`path`、`api_key`）、`place_image`/`export_batch` 路径字符串、超长参数、未知工具名均被原契约拒绝；密钥值不回显；超长或含控制字符的工具名不原样回显；全部被拒调用不消耗预算，随后合法调用通过并计数 |
| `tool_registry_budget_is_enforced_through_the_gate` | 0 预算立即 `BudgetExhausted` 且不计数；1 预算只允许一次；未授权调用在预算检查前返回 `MissingPermissions` 且不消耗预算 |
| `unknown_invalid_and_duplicate_plugins_are_refused` | 空、大小写、空格、斜杠、超长标识为 `InvalidPlugin`；合法未注册为 `UnknownPlugin`；重复注册被拒且不重置已有授权；非法清单名不能注册 |
| `the_plugin_count_is_bounded` | 注册 `MAX_PLUGINS` 个后新插件为 `TooManyPlugins`，已有标识仍为 `DuplicatePlugin`，非法名优先返回 `InvalidPlugin` |
| `grants_are_isolated_per_plugin` | 两个插件授权互不影响，变更日志按插件区分 |
| `helpers_report_required_declared_and_missing_permissions` | `required_permissions` 对全部工具与类一致；`UserGrants` 的 `granted`/`missing`/`tool_grants`；`missing_permissions`、`effective_permissions`、`is_authorized`、`manifest` 查询 |
| `error_codes_and_messages_are_stable` | 8 个错误短码唯一、非空且为 snake_case；`Display` 与 `Error` 可用；缺失权限、未覆盖、未声明的英文文本；`tool_refused` 显示内部短码 |

## 接入方式

`apps/tracedraw/src/assistant/mod.rs` 在 `plugin_audit` 与 `plugin_manifest`
之间注册一行：

```rust
pub mod plugin_gate;
```

本次不接界面，宿主（后续 UI 或执行器 PR）按以下步骤接入：

1. 用 `PluginManifest::parse` 解析并校验清单，再 `gate.register(manifest)`；
   把 `manifest.permissions` 展示给用户，初始全部为关闭状态。
2. 用户在界面勾选同意后，宿主读取自己的时间戳并调用
   `gate.grant(plugin, permission, timestamp_ms)`；用户关闭时调用
   `gate.revoke(plugin, permission, timestamp_ms)`。界面展示权限状态用
   `effective_permissions(plugin)`、`is_authorized(plugin, permission)` 与
   `missing_permissions(plugin, tool)`。
3. 插件或模型提议工具调用时，宿主调用
   `gate.authorize(plugin, tool_name, arguments, &mut budget)`；只有拿到
   `AuthorizedCall` 才交给执行器，拒绝时按 `code()` 与 `Display` 提示用户。
4. 需要审计时，宿主把每次 `grant`/`revoke` 返回 `Ok(true)` 的
   `ChangeRecord` 转写为 E30 `PluginAudit::record` 的短代码说明（例如
   `format!("permission={} action={}", permission.name(), action.name())`）；
   授权门自身的变更日志仅在内存中，最多 1024 条。

## 本地验证结果与未验证项

本地环境没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`、`rustc`），
因此本次改动**未在本地编译、未运行测试**：

- 已完成：对照真实源码逐项复核 `plugin_manifest` 的 `valid_name`、
  `PluginManifest::{has_permission, covers_tool, effective_grants}`、
  `Permission::ALL` 与 `tool_registry` 的 `Tool::ALL`、`Tool::class`、
  `Tool::requires`、`Tool::parse`、`Grants::{none, allows, grant}`、
  `CallBudget::{new, with_limit, used, remaining}`、`validate_call` 的签名与
  返回类型、`ToolError` 各变体与 `code()`、`AuthorizedCall` 字段；修正了
  测试模块的相对路径导入、文档内链接以及未知工具名的无界回显；按编译器
  视角检查了所有权、借用、临时值与测试断言；确认非测试代码没有 `unwrap`、
  `expect`、`panic!`、`todo!`、`unimplemented!` 或裸索引，未使用 `std::fs`、
  网络、时钟、环境变量或进程接口，没有新增依赖，没有 em dash，未改动
  其他模块。
- 未验证：真实编译与 `cargo test` 运行结果、`cargo clippy --workspace --tests`
  告警、`rustfmt` 格式检查、`wasm32-unknown-unknown` 编译；授权门尚未接入
  界面或执行器，界面行为不在本次范围。

云端 CI 兜底验证命令：

```sh
cargo test -p tracedraw --lib assistant::plugin_gate
cargo clippy --workspace --tests
cargo build -p tracedraw
```

## 可回退方法

删除 `apps/tracedraw/src/assistant/plugin_gate.rs` 与
`docs/fangcun/e24-plugin-gate.md`，并移除
`apps/tracedraw/src/assistant/mod.rs` 中的 `pub mod plugin_gate;` 一行即可。
该模块自包含，除 `plugin_manifest` 与 `tool_registry` 的既有公开接口外不
依赖其他模块，没有其他代码引用它，也没有界面、语言包或数据格式改动，
回退不影响插件清单、工具契约、插件审计或其他功能。
