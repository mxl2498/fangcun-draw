# E27 插件宿主接口（Issue #197）

- 日期：2026-12-26
- 基线：`origin/main` `586a15d`
- 分支：`feat/e27-plugin-host-api`
- 实现：`apps/tracedraw/src/assistant/plugin_host_api.rs`（纯逻辑，不依赖界面、文件系统、环境变量、进程、时钟、网络或线程）
- 规格来源：Issue #197「插件宿主接口（受限）」

## 范围与边界

给一次插件运行提供数量受限的宿主接口：只读查询页面与对象的有界摘要与详情、
读取与请求当前选择、提交宿主构造的多步计划预览。插件是不可信代码，
所有调用都要同时带合法插件标识（`plugin_manifest::valid_name`）和宿主传入的
`HostAuth` 授权视图；授权视图在构造时把清单声明的权限、用户授权和本次运行
获准的能力取交集，字段私有，插件无法自行扩大权限；没有任何授权时默认拒绝。

只读接口只接收 `&App`，返回一段纯数据（摘要、详情、选择视图），不交出
`&mut Document`、存储对象的引用或整份文档；结果里没有文件路径、超链接、
对象数据、文本内容或密钥。选择请求先校验全部 id 再调用 `App::select`，
任何一项不合格都整体拒绝且不产生部分修改。计划提交接收宿主构造的
`SequencePreview` 和 `plan_id: u64`，校验权限后直接委托给
`sequence::apply`，从而保留 A09 原子批处理、A10 计划 id 只成功一次、
A06 目标守卫和一步撤销；模块内不直接调用 `Engine::run` 或裸
`Command`。

模块是纯逻辑，可在 wasm32 下编译。宿主必须在每次调用前先把能力交给
`plugin_sandbox::Run::host_call` 检查，获准后再调用本模块，并在失败时按
沙箱给出的恢复步骤处理。

## 授权模型

`HostAuth` 只能由宿主构造且字段不可见：

1. `plugin` 必须是 `plugin_manifest::valid_name` 通过的标识，且与
   `PluginManifest::name` 相同，否则分别返回 `InvalidPlugin` 与
   `PluginMismatch`。
2. 权限集合取清单 `permissions` 与 `Permission::ALL` 的交集，去重并按名称排序。
3. 有效授权（`grants`）由 `PluginManifest::effective_grants(user)` 计算：
   清单声明的授权上限与用户实际给出的授权取交集，插件或模型都不能自行授权。
4. 能力映射到权限：

| 能力 `Capability` | 需要的权限 | 需要的用户授权 |
|---|---|---|
| `ReadDocument` | `local_read` | 无 |
| `ReadSelection` | `local_read` | 无 |
| `WriteSelection` | `local_edit` | 无 |
| `SubmitPlan` | `local_edit` | 无 |
| `ReadFileSystem` | 本接口不提供，永远拒绝 | 无 |
| `WriteFileSystem` | 本接口不提供，永远拒绝 | 无 |

5. 只有能力、对应权限和所需授权同时满足时，能力才进入允许集合。
   `HostAuth::none(plugin)` 构造没有任何权限、授权和能力的视图，所有调用
   都被拒绝（默认拒绝）。
6. 计划提交额外要求视图带有 `plan_tool`：`Capability::SubmitPlan` 获准、
   清单声明 `local_edit`、`PluginManifest::covers_tool(Tool::Impose)` 为真，
   且用户与有效授权都不缺该工具所需授权时，`plan_tool()` 才为
   `Some(Tool::Impose)`；否则提交计划返回 `PermissionDenied`。

## 接口

| 项 | 说明 |
|---|---|
| `MAX_PAGES` | 单次页面查询的页数上限，`32` |
| `MAX_SHAPES` | 单次对象查询返回的摘要条数上限，`256` |
| `MAX_SHAPES_PER_PAGE` | 每个页面摘要携带的对象摘要上限，`64` |
| `MAX_IDS` | 选择读取、选择请求或 id 列表允许的 id 数上限，`200`（与 `batch::MAX_TARGETS` 相同） |
| `MAX_NAME_CHARS` | 摘要或详情中保留的名称字符上限，`64` |
| `PLAN_TOOL` | 计划提交所依据的宿主选择工具，固定为 `Tool::Impose` |
| `HostError` | 拒绝原因枚举（20 种），带 `code()` 稳定短码、英文 `Display` 与 `std::error::Error` |
| `HostAuth` | 授权视图：`new(plugin, manifest, user, capabilities)`、`none(plugin)`、`plugin()`、`permissions()`、`grants()`、`capabilities()`、`plan_tool()`、`allows(capability)` |
| `ShapeKindTag` | 对象种类标签：`Rect`、`Ellipse`、`Polygon`、`Path`、`Text`、`Group`、`ClipFrame`、`Bitmap`、`Other`；`of(&ShapeKind)`、`as_str()` |
| `ShapeSummary` | 对象有界摘要：`id`、`kind`、`name`、`bounds`、`locked`、`hidden` |
| `ShapeDetail` | 对象有界详情：`summary`、`page`、`page_index`、`layer_name`、`opacity`、`text_chars` |
| `PageSummary` | 单页有界摘要：`index`、`count`、`id`、`name`、`size_mm`、`shape_count`、`shapes`、`truncated` |
| `PageSummaries` | 页面查询结果：`total` 与 `pages` |
| `PageQuery` | 页面查询：`offset`、`limit`、`shape_limit`、`page: Option<PageId>`；`all()` |
| `ShapeQuery` | 对象查询：`page: Option<PageId>`、`offset`、`limit`；`all()` |
| `SelectionView` | 当前选择视图：`page` 与 `ids` |
| `read_pages(auth, plugin, app, query)` | 读取有界页面摘要及其对象摘要；需要 `ReadDocument` |
| `read_shapes(auth, plugin, app, query)` | 读取某一页（默认当前页）上的有界对象摘要；需要 `ReadDocument` |
| `read_shape(auth, plugin, app, id)` | 按 id 读取一个对象的有界详情；需要 `ReadDocument` |
| `read_selection(auth, plugin, app)` | 读取当前页与有界选择 id；需要 `ReadSelection` |
| `request_selection(auth, plugin, app, ids)` | 校验后通过 `App::select` 修改选择；需要 `WriteSelection` |
| `submit_plan(auth, plugin, app, preview, plan_id)` | 校验授权后委托 `sequence::apply` 提交计划；需要 `SubmitPlan` |

```rust
use crate::assistant::plugin_host_api::{
    read_pages, read_selection, submit_plan, HostAuth, PageQuery,
};

// 宿主由已校验的清单、用户授权和本次运行能力构造授权视图。
let auth = HostAuth::new("batch-export", &manifest, &user_grants, &run_capabilities)?;

// 只读查询只拿 &App，返回有界摘要。
let pages = read_pages(&auth, "batch-export", &app, PageQuery::all())?;
let selection = read_selection(&auth, "batch-export", &app)?;

// 计划预览由宿主用 sequence 构造，确认后按 plan_id 提交；
// 原子批处理、重复计划防护、守卫与一步撤销由 sequence::apply 保证。
submit_plan(&auth, "batch-export", &mut app, preview, plan_id)?;
```

## 错误码

| 变体 | `code()` | 含义 |
|---|---|---|
| `InvalidPlugin` | `invalid_plugin` | 插件标识不合 `valid_name` |
| `PluginMismatch` | `plugin_mismatch` | 授权视图属于另一个插件 |
| `CapabilityDenied` | `capability_denied` | 本次运行未获准该能力 |
| `PermissionDenied` | `permission_denied` | 清单未声明所需权限，或未获准计划工具 |
| `GrantDenied` | `grant_denied` | 用户未给出所需授权 |
| `InvalidQuery` | `invalid_query` | 查询下限为 0，或偏移超过可用条目 |
| `LimitTooLarge` | `limit_too_large` | 查询上限或选择列表超过模块上限 |
| `UnknownPage` | `unknown_page` | 页面 id 不存在 |
| `UnknownShape` | `unknown_shape` | 对象 id 不存在 |
| `InvalidShapeId` | `invalid_shape_id` | 对象 id 为 0，不是可用 id |
| `TooManyIds` | `too_many_ids` | 单次选择请求的 id 数超过 `MAX_IDS` |
| `DuplicateId` | `duplicate_id` | 同一次选择请求中出现重复 id |
| `LockedShape` | `locked_shape` | 对象、图层或分组处于锁定状态 |
| `PageMismatch` | `page_mismatch` | 对象不在当前页面上 |
| `StalePreview` | `stale_preview` | 计划预览基于的选择或文档已变化 |
| `DuplicatePlan` | `duplicate_plan` | 该计划 id 已经成功执行过 |
| `BlockedPlan` | `blocked_plan` | A06 守卫阻止计划或选择为空 |
| `EmptyPlan` | `empty_plan` | 计划没有步骤 |
| `InvalidPlan` | `invalid_plan` | 步骤违反批处理协议限制 |
| `PlanStepFailed` | `plan_step_failed` | 某一步失败，原子批处理已全部撤回 |

英文 `Display` 均为固定句子，不回显插件标识、对象名称、文件路径、id 或密钥。

## 规则

### 只读查询

- 每次调用先校验授权，再检查查询参数；`limit` 或 `shape_limit` 为 0 返回
  `InvalidQuery`，超过对应上限返回 `LimitTooLarge`。
- `offset` 超过匹配条目数返回 `InvalidQuery`；指定页面不存在返回
  `UnknownPage`；`ShapeQuery.page` 为 `None` 时使用当前页。
- 页面摘要含页索引、总页数、页 id、清洗后的页名、页面毫米尺寸、对象总数、
  至多 `shape_limit` 条对象摘要，以及是否截断的标记。对象顺序按绘制顺序，
  包含分组与剪裁框内的子对象，使用迭代遍历避免深层嵌套耗尽栈。
- 对象摘要只含 id、种类标签、清洗后的名称、页面坐标下的有限边界、锁定与
  隐藏标志。边界任一值非有限时 `bounds` 为 `None`。
- 对象详情额外返回所在页 id 与索引、图层名、归一化到 0 到 1 的不透明度
  （非有限值按 1.0），文字对象只返回字符数 `text_chars`，不返回文字内容。
  `ShapeId(0)` 返回 `InvalidShapeId`，找不到返回 `UnknownShape`。
- 名称清洗：去掉控制字符，去除首尾空白，截断到 `MAX_NAME_CHARS` 个字符，
  为空返回 `None`。

### 选择

- 读取选择返回当前页 id 与选择 id 列表；列表超过 `MAX_IDS` 返回
  `LimitTooLarge`。
- 请求选择依次校验：id 数超过 `MAX_IDS` 返回 `TooManyIds`；逐项检查重复
  （`DuplicateId`）、id 为 0（`InvalidShapeId`）、对象不存在
  （`UnknownShape`）、对象不在当前页图层（含当前页显示的主版图层，
  `PageMismatch`）、对象或图层锁定或在 `App::locked_ids()` 中
  （`LockedShape`）。
- 全部通过后才调用 `App::select(ids)`；任一失败都不触碰现有选择。空列表
  通过校验并清空选择。选择变化不修改文档修订号。

### 计划提交

- 先校验 `SubmitPlan` 能力与 `plan_tool()`，再检查步骤：`steps` 或
  `plan_steps` 为空返回 `EmptyPlan`，任一列表长度超过 `batch::MAX_STEPS`
  返回 `InvalidPlan`。
- 校验通过后调用 `sequence::apply(app, preview, plan_id)`，并把
  `BatchError` 映射为宿主错误：`Empty` 到 `EmptyPlan`；`TooManySteps`、
  `TooManyTargets`、`EmptyTargets`、`BadStep` 到 `InvalidPlan`；`Blocked` 到
  `BlockedPlan`；`Stale` 到 `StalePreview`；`AlreadyApplied` 到
  `DuplicatePlan`；`StepFailed` 到 `PlanStepFailed`。
- 因此 A09 原子批处理、A10 同一计划 id 只成功一次、A06 守卫、失败回滚与
  一步 `App::undo` 都由现有实现保证，本模块不复制这些逻辑。

### 常量与无副作用

- 所有上限都是有界常量；摘要、详情、选择与错误都不含无界数据。
- 模块不使用 `std::fs`、`std::env`、`std::process`、`SystemTime::now`、
  `Instant`、网络或线程；非测试代码没有 `unwrap`、`expect`、`panic!`、
  `todo!`、`unimplemented!`，也不对用户或文件数据做裸索引。

## 测试

`assistant::plugin_host_api::tests` 共 18 项，全部使用 `App::headless()` 与
简单矩形、文字对象，不访问文件、不联网、不读时钟。

| 测试 | 覆盖点 |
|---|---|
| `default_deny_refuses_every_call` | 默认拒绝视图下六个接口都返回 `CapabilityDenied`，选择不变，`allows` 全为假 |
| `plugin_identifiers_and_auth_ownership_are_checked` | 非法插件标识、清单名不匹配、跨越插件使用授权视图分别被拒绝 |
| `authorized_queries_return_bounded_summaries_without_secrets` | 页面、对象摘要与详情返回预期字段与边界，调试输出不含文件路径、文字内容或密钥 |
| `read_only_authorization_cannot_mutate` | 只读清单可查询但不能读选择、改选择或提交计划；只有编辑权限的视图不能读文档 |
| `user_grants_intersect_manifest_grants` | 有效授权为清单与用户授权的交集，文件系统能力永不暴露 |
| `invalid_queries_unknown_ids_and_oversized_limits_are_refused` | 零上限、超上限、偏移越界、未知页面、id 0、未知对象分别返回对应错误；偏移到末尾返回空列表 |
| `page_and_shape_queries_scope_and_truncate` | 多页文档下页面筛选、对象查询、跨页详情定位与截断标记 |
| `names_are_bounded_and_sanitized` | 超长名称截断、控制字符剔除、纯控制字符名称变为 `None` |
| `selection_read_is_bounded` | 空选择、多选与超过 `MAX_IDS` 的选择读取 |
| `selection_request_valid_ids_updates_selection` | 有效选择与清空通过 `App::select` 生效且不改修订号 |
| `selection_request_refuses_bad_ids_without_partial_mutation` | 重复、未知、非法与超量 id 被拒绝且不产生部分修改 |
| `selection_request_refuses_locked_and_foreign_page_shapes` | 锁定对象与他页对象被拒绝，现有选择保留 |
| `submit_plan_applies_and_one_undo_restores` | 有效预览提交成功、撤销栈加一、一步 `App::undo` 恢复原边界并回到原撤销长度 |
| `submit_plan_refuses_stale_preview_and_duplicate_plan_id` | 过期预览与重复计划 id 被拒绝且不修改文档 |
| `submit_plan_refuses_blocked_empty_and_malformed_plans` | 空计划、超步数计划与守卫阻止的计划分别被拒绝，不写入计划账本 |
| `read_api_signatures_have_no_mutable_document_access` | 只读接口签名只取 `&App` 并返回纯值，调用后修订号、脏标记与对象不变 |
| `error_codes_and_display_are_stable` | 20 个错误短码唯一、符合小写蛇形命名，英文说明非空且不含 em dash |
| `malformed_inputs_are_refused_with_safe_messages` | 含密钥样式的非法插件标识被拒绝，错误信息不回显输入 |

## 接入方式

`apps/tracedraw/src/assistant/mod.rs` 在 `plugin_audit` 与 `plugin_manifest`
之间注册一行：

```rust
pub mod plugin_host_api;
```

本次不接入界面，不新增语言包键，不改 `docs/features.md`、
`DesignTasks-v1.1.csv` 或其他模块行为。后续宿主接入步骤：

1. 在插件运行起点用已校验的清单、用户授权和本次运行能力构造 `HostAuth`，
   同时创建 `plugin_sandbox::Run`。
2. 插件每次请求宿主能力时，先调用 `Run::host_call(Capability, elapsed_ms)`，
   只有 `Verdict::Allow` 才调用对应接口；被拒绝时按沙箱的拒绝码与恢复步骤处理。
3. 将 `HostError::code()` 写入 E30 插件审计日志的短代码说明，不把对象名称、
   文本内容、路径或密钥写入日志。
4. 计划预览由宿主调用 `sequence::from_text` 或 `sequence::build` 生成，
   经界面确认后由宿主生成 `plan_id` 并调用 `submit_plan`；不要绕过本接口直接
   执行命令。
5. 插件运行时若报告错误或崩溃，按 `plugin_sandbox::Run::report_error` 或
   `report_crash` 返回的 `Recovery::steps()` 顺序恢复。

云端可运行以下命令验证：

```sh
cargo test -p tracedraw --lib assistant::plugin_host_api
cargo clippy --workspace --tests
cargo build -p tracedraw
```

## 本地验证结果与未验证项

本地环境没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`、`rustc`），
因此：

- 已完成：对照真实源码逐项复核 `plugin_manifest::valid_name`、
  `PluginManifest::new`、`effective_grants`、`covers_tool`，
  `plugin_sandbox::Capability`，`tool_registry::{Grant, Grants, Tool}`，
  `sequence::{SequencePreview, apply, from_text}`，
  `batch::{BatchError, MAX_STEPS, MAX_TARGETS}`，`guard::layer_holding`，
  `snapshot::SelectionSnapshot`，以及 `App::{headless, doc, select, locked_ids,
  new_shape, run, undo}`、`Engine::{revision, undo_len, is_dirty}` 和
  `Document::{page, layers_for_page, find_shape, shape_on_page}` 的真实签名；
  按编译器视角检查了所有权、借用顺序、临时值生命周期、枚举变体与测试断言；
  修正了测试中同一调用里先取 `&mut app` 再借用 `&app` 的顺序问题、去掉了对
  `Size: Copy` 的不必要依赖，并合并了嵌套条件；确认非测试代码没有
  `unwrap`、`expect`、`panic!`、`todo!`、裸索引，没有 `std::fs`、环境变量、
  进程、时钟或网络调用，没有新增依赖，没有 em dash，未改动其他模块。
- 未验证：真实编译与 `cargo test` 运行结果、`cargo clippy --tests` 告警、
  `rustfmt` 格式检查、wasm32 构建；需要云端 CI 运行上面的命令确认。

## 可回退方法

删除 `apps/tracedraw/src/assistant/plugin_host_api.rs` 与
`docs/fangcun/e27-plugin-host-api.md`，并移除
`apps/tracedraw/src/assistant/mod.rs` 中的 `pub mod plugin_host_api;` 一行即可。
该模块自包含，没有其他模块引用，没有界面或语言包改动，回退不影响插件清单、
插件沙箱、工具契约或其他功能。
