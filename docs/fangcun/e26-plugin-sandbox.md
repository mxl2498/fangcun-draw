# E26 插件执行沙箱（Issue #196）

- 日期：2026-12-26
- 基线：`origin/main` `73e36af`
- 分支：`feat/e26-plugin-sandbox`
- 实现：`apps/tracedraw/src/assistant/plugin_sandbox.rs`（纯逻辑，不依赖界面、网络、时钟或文件）
- 规格来源：Issue #196「插件执行沙箱」与任务书

## 范围与边界

为一次插件执行给出隔离边界：执行超时、内存上限、输出上限、宿主调用次数上限、
崩溃或异常回收，以及越权访问的拒绝。模块本身只做判定，不做执行：

- 不启动进程、不读写文件、不开套接字、不读时钟（`SystemTime` 在 wasm 下会 panic，
  因此经过的毫秒数一律由调用方传入）。
- 真正的强制动作（终止插件、释放内存、丢弃输出、还原现场）由宿主完成；
  本模块给出明确结论和必须还原的步骤清单。
- 不改文档、不改选区、不改界面，不新增界面文案或语言包键；24 个语言包无需同步。
- 与 E27（插件宿主 API，Issue #197，尚未实现）配套：本模块只暴露一个宿主调用闸门，
  不实现 E27。

## 接口

| 项 | 说明 |
|---|---|
| `Limits::new(timeout_ms, memory_bytes, output_bytes, host_calls) -> Result<Limits, LimitError>` | 四个预算的受检构造；`Default` 为默认值 |
| `Limits::with_timeout_ms / with_memory_bytes / with_output_bytes / with_host_calls` | 只改一项、同样受检的构造 |
| `Capability` | 宿主面：`ReadDocument`、`ReadSelection`、`WriteSelection`、`SubmitPlan`、`ReadFileSystem`、`WriteFileSystem` |
| `Capability::name / parse / is_read_only / grant` | 名称、反查、是否只读、所需用户授权（仅写文件需要 `Grant::WriteDisk`） |
| `Run::new(plugin, limits, granted) -> Result<Run, RunError>` | 一次执行的状态机；插件名必须是清单标识符 |
| `Run::host_call(capability, elapsed_ms) -> Verdict` | 唯一的宿主调用闸门 |
| `Run::check_time(elapsed_ms) -> Verdict` | 不带宿主调用的时间记账 |
| `Run::charge_memory(bytes) / charge_output(bytes) -> Verdict` | 内存与输出记账 |
| `Run::report_crash(detail) / report_error(detail) -> Recovery` | 宿主上报 panic 或错误，得到恢复记录 |
| `Run::recovery() -> Option<Recovery>` | 已终止运行的恢复记录 |
| `Run::finish() -> Outcome` | 结束运行：`Outcome::Clean` 或 `Outcome::Failed` |
| `Verdict` | `Allow`，或 `Deny(Denial)`；`Denial` 带 `DenyCode` 与可读英文消息 |
| `StopReason` | 终止原因：超时、内存、输出、调用次数、崩溃、插件错误 |
| `RestoreStep` | 还原步骤：撤回预览、还原选区、丢弃待处理宿主调用、释放运行 |
| `Recovery` | 插件名、终止原因、全部还原步骤、可读错误 |

## 规则

1. 预算必须有限且为正。零预算等于没有预算，在构造时拒绝；超过模块上限
   （`MAX_TIMEOUT_MS`、`MAX_MEMORY_BYTES`、`MAX_OUTPUT_BYTES`、`MAX_HOST_CALLS`）
   同样在构造时拒绝。默认值：超时 5000 ms、内存 64 MiB、输出 1 MiB、宿主调用 256 次。
2. 宿主调用只走一个闸门，检查顺序固定：运行是否已结束、经过时间、能力是否授予、
   调用次数预算。
3. 越权访问被拒绝且不消耗任何预算，也不终止运行：宿主保持可用，已授予的能力照常工作。
4. 越界即终止，且各有自己的原因码：经过毫秒数大于超时、内存或输出累计大于上限、
   第 N+1 次调用超过 N 次上限。恰好等于上限仍然放行。
5. 运行一旦终止（超限、崩溃、错误）或由宿主结束，之后任何宿主调用与任何记账一律拒绝
   （`already_terminated`），插件无法继续动作。
6. 崩溃与错误由宿主上报。恢复记录总是列出全部四个还原步骤，顺序固定：
   撤回打开的预览、还原选区、丢弃待处理的宿主调用、释放运行。已终止的运行再上报崩溃时
   保留第一个原因。
7. 失败的运行永远不会被描述为干净：只有始终未越界、由宿主结束的运行才是
   `Outcome::Clean`。
8. 可读错误必须同时写出插件名与原因；崩溃与错误细节按字符截断到
   `MAX_DETAIL_CHARS`（200），控制字符替换为空格，保证日志是一行。
9. 经过时间只增不减：调用方传入早于已记账的值会被忽略。
10. 同一能力重复授予只算一次；未授予任何能力时全部宿主调用都被拒绝。

原因码（`DenyCode`）：`capability_not_granted`、`already_terminated`、`timeout`、
`memory_limit`、`output_limit`、`call_limit`。
终止原因码（`StopReason::code`）：`timeout`、`memory_limit`、`output_limit`、
`call_limit`、`crash`、`plugin_error`。

## 测试（`assistant::plugin_sandbox::tests`，共 17 项，全部离线）

| 测试 | 覆盖点 |
|---|---|
| `a_well_behaved_run_inside_every_limit_is_allowed` | 四项预算内全部放行，边界值恰好等于上限仍放行，结束为 `Clean` |
| `a_run_past_its_timeout_is_terminated_and_refuses_further_calls` | 超时终止、原因码、后续调用与记账被拒 |
| `time_is_observed_without_a_host_call_and_never_goes_backwards` | 无宿主调用也能记账，时间不回退 |
| `a_run_past_its_memory_limit_is_terminated_and_refuses_further_calls` | 内存超限终止、后续调用被拒、未消耗调用预算 |
| `a_run_past_its_output_limit_is_terminated_and_refuses_further_calls` | 输出超限终止、后续调用被拒 |
| `a_run_past_its_call_limit_is_terminated_and_refuses_further_calls` | 调用次数超限终止、预算不增长 |
| `a_call_without_its_capability_is_denied_and_the_run_stays_usable` | 越权拒绝、不消耗预算、宿主保持可用 |
| `a_malicious_fixture_ends_on_its_first_reason_with_a_readable_error` | 恶意夹具同时尝试越权、超时、输出洪泛，按第一个原因终止并给出可读错误与全部还原步骤 |
| `a_reported_crash_returns_every_restore_step` | 上报崩溃得到四个还原步骤与可读错误，运行不再干净 |
| `a_reported_error_ends_the_run_and_a_late_crash_keeps_the_first_reason` | 上报错误终止运行；超限后再上报崩溃保留第一个原因 |
| `a_finished_run_takes_no_further_host_calls` | 宿主结束后的调用被拒 |
| `invalid_limits_are_refused_at_construction` | 零预算与超上限在构造时拒绝，默认值与构造器同样受检 |
| `an_invalid_plugin_name_is_refused` | 非法插件名被拒绝 |
| `a_capability_listed_twice_is_granted_once` | 重复授予只算一次 |
| `readable_errors_name_the_plugin_and_the_reason` | 各类可读错误写出插件名与原因，原因码稳定、互不重复 |
| `a_long_or_control_detail_is_shortened_for_the_log` | 细节截断与控制字符替换 |
| `capability_names_round_trip` | 能力名称往返、只读判定、仅写文件需要授权 |

所有用例只使用模块内的纯逻辑，不读文件、不访问网络、不使用时钟、不启动进程。

## 接入方式

在 `apps/tracedraw/src/assistant/mod.rs` 的模块声明区，`pub mod plugin_manifest;`
之后加入一行（按字母序）：

```rust
pub mod plugin_sandbox;
```

模块声明区之后的 `#[cfg(test)] mod tests` 保持不变。注册后运行：

```sh
cargo test -p tracedraw --lib assistant::plugin_sandbox
cargo clippy --workspace --tests
```

E27（插件宿主 API）接入约定：

1. 每次插件执行创建一个 `Run`，预算取自宿主设置，能力取自用户授权
   （清单的 `Permission` 与 `tool_registry::Grant` 的交集，`Capability::grant`
   指出哪些能力还需要用户授权）。
2. 每个宿主调用先过 `Run::host_call`，传入宿主自己测得的经过毫秒数；
   只有 `Verdict::Allow` 才允许执行动作。
3. 内存与输出用 `Run::charge_memory` / `Run::charge_output` 记账；
   宿主可以在两次调用之间用 `Run::check_time` 观察时间。
4. 插件 panic 或返回错误时调用 `Run::report_crash` / `Run::report_error`，
   并按 `Recovery::steps` 的顺序还原现场，把 `Recovery::error` 写进日志。
5. 只有 `Run::finish` 返回 `Outcome::Clean` 的运行，其产物才可保留。

## 本地验证结果与未验证项

本地没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`），因此：

- 已验证：逐行按编译器视角复读 `plugin_sandbox.rs`，核对了每个方法名与字段
  （`plugin_manifest::valid_name`、`tool_registry::Grant::WriteDisk` 均取自真实源码），
  并用脚本检查了括号配对、非测试代码不含 `unwrap` / `expect` / `panic!` / `todo!`、
  全文无破折号（em dash）。
- 未验证：真实 `cargo test` 结果、`cargo clippy` 告警、`cargo fmt` 差异与 wasm32 编译；
  需由主理人运行上面的命令确认。
- 未实现：E27 宿主 API 的接入、界面入口与语言包文案（本任务无界面改动）。

## 可回退方法

本任务只新增 `plugin_sandbox.rs` 与本文件，并在 `assistant/mod.rs` 增加一行模块声明；
回退时删除这两个新文件并去掉该行即可恢复原状，不影响任何既有文件的其他内容。
