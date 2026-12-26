# E39 请求预算与费用记账（Issue #209）

- 日期：2026-12-26
- 基线：`origin/main` `73e36af`
- 分支：`feat/e39-request-budget`
- 实现：`apps/tracedraw/src/assistant/request_budget.rs`（纯逻辑，不依赖界面、网络、文件或时钟）
- 规格来源：Issue #209「请求预算与费用记账」与任务书

## 范围与边界

统计各服务的请求次数与预估费用，支持日预算上限、会话预算上限与阈值提醒，
并保留可核对的历史明细（时间、服务、模型、数量、估算费用）。

本模块只做记账与判定：

- 不读时钟、不读文件、不发网络请求、不调用付费接口；
  `SystemTime::now` 在浏览器构建中会 panic，所以时间与「日」都由调用方传入。
- 不存密钥、不存完整提示内容，也不存任何自由文本：一条明细只有五个字段。
- 持久化只输出/读取严格文本（`to_json` / `from_json`），落盘或写入浏览器存储由宿主负责，
  本模块不使用 `std::fs`。
- 不改文档、不改界面、不新增界面文案或语言包键；24 个语言包无需同步。

## 接口

```rust
use crate::assistant::request_budget::{CapKind, Caps, Outcome, RequestBudget};

let mut budget = RequestBudget::new();

// 价格表由宿主注入：先按模型查，再按服务查，都没有则费用为 0。
budget.set_model_price("detail", 0.5)?;
budget.set_service_price("upscale", 0.25)?;

// 日上限 10、会话上限 20、阈值比例 0.8。
budget.set_caps(Some(10.0), Some(20.0), 0.8)?;

// 不记账的预估，供界面先行展示。
let cost = budget.estimate("upscale", "detail", 2)?;

// 记账：日键与时间戳都由调用方给出。
let outcome = budget.record(day_key, time_ms, "upscale", "detail", 2)?;
match outcome {
    Outcome::Allowed { cost } => { /* 已记账 */ }
    Outcome::ThresholdReached { cap, limit, spent, remaining, cost } => {
        /* 已记账，并提醒哪个上限、还剩多少 */
    }
    Outcome::Refused { cap, limit, spent, requested } => {
        /* 超限：未记账、未计费，宿主应拒绝这次请求 */
    }
}

// 只读查询。
budget.daily_total();      // 当日预估费用
budget.session_total();    // 会话预估费用
budget.total_requests();   // 会话内已接受请求数
budget.service_totals();   // 每个服务的次数、数量、费用
budget.service_total("upscale");
budget.history();          // 明细，最旧在前
budget.caps();             // 当前上限与阈值比例
budget.day_key();          // 当前日键
RequestBudget::day_key_of(time_ms); // 需要时把时间戳折成 UTC 日键

// 清空：明细与全部计数清零，上限、价格与日键保留。
budget.clear();

// 重启后恢复：只含上限、合计、各服务计数与明细。
let text = budget.to_json();
let restored = RequestBudget::from_json(&text)?;
```

`Outcome::is_billed()` 区分「已记账」与「被拒绝」；`BudgetError` 实现
`Display` 与 `std::error::Error`，英文说明可直接进日志。

## 规则

| 项 | 规则 |
|---|---|
| 明细字段 | 只有 `time_ms`、`service`、`model`、`quantity`、`cost` 五项，没有别的入口 |
| 名称校验 | 服务名与模型名：非空；不超过 `MAX_NAME_LEN = 64` 字节；只允许字母数字（含中文等字母类字符）与 `- _ . : /`，因此带空格或标点的提示文本会被拒绝 |
| 疑似密钥 | 名称转小写后含 `sk-`、`bearer`、`apikey`、`api_key`、`api-key`、`secret`、`authorization`、`-----begin` 之一，或其中连续 ASCII 字母数字超过 `MAX_NAME_RUN = 24` 个，一律 `SecretLike` 拒绝 |
| 数量 | `quantity` 必须为 1 至 `MAX_QUANTITY = 1000000000000`，0 或更大都拒绝 |
| 估算费用 | 先查模型单价，再查服务单价，都没有则为 0（请求照样计数）；单笔费用四舍五入到 6 位小数，合计同样四舍五入，便于与明细逐条核对 |
| 日边界 | `record` 的 `day_key` 由调用方给出；与已存日键不同就把当日合计清零，会话合计、各服务计数与明细都保留；日键回退同样视为换日 |
| 上限 | `daily` / `session` 为 `None` 表示不设上限；上限必须有限且不为负；记账后合计**超过**上限即 `Refused`（正好等于上限仍允许）；被拒绝的请求不记账、不计费、不进明细、不改各服务计数 |
| 阈值提醒 | 记入后若某上限满足 `合计 >= 上限 * threshold_ratio`（`>=`，即正好到比例也提醒）则返回 `ThresholdReached`；两个上限同时满足时报告使用率更高的那个，相同时报告日上限；上限为 0 时不提醒，但仍会拒绝 |
| 历史容量 | 最多 `MAX_HISTORY = 2048` 条，满后丢弃最旧一条；各服务计数与合计统计全部请求，不受容量影响 |
| 服务数量 | 最多跟踪 `MAX_SERVICES = 256` 个服务（价格表同样），超出返回 `TooManyServices` |
| 清空 | `clear()` 清空明细、各服务计数、当日合计与会话合计，保留上限、价格与日键 |
| 持久化 | `to_json` 写出 `version = 1`、日键、当日与会话合计、上限与阈值比例、各服务计数、明细；价格表属宿主，不写出 |
| 读取校验 | 文本超过 `MAX_PERSISTED_BYTES = 1048576` 字节直接拒绝；未知字段、缺字段、类型不对、负数或非有限数、名称疑似密钥、明细超过 2048 条、服务超过 256 个、服务重名、`version` 不是 1 都拒绝，不截断、不 panic |

## 测试（`assistant::request_budget::tests`，共 15 项）

| 测试 | 覆盖点 |
|---|---|
| `counts_and_costs_are_exact_and_match_the_history` | 各服务次数、数量、费用精确，且与明细逐条合计一致 |
| `a_request_without_a_price_is_counted_at_zero_cost` | 无价格时费用为 0 但仍计数、仍进明细 |
| `the_daily_cap_refuses_an_over_limit_request_without_billing_it` | 日上限拒绝超限请求，合计、明细、次数都不变 |
| `the_session_cap_refuses_an_over_limit_request_without_billing_it` | 会话上限拒绝超限请求，不计费 |
| `the_threshold_reminder_fires_at_the_ratio_and_not_below` | 阈值以下不提醒，正好到比例时提醒并给出剩余额度 |
| `the_busiest_cap_is_the_one_reported` | 两个上限同时到阈值时报告使用率更高的那个 |
| `a_new_day_resets_the_daily_total_and_keeps_the_session_and_history` | 换日清零当日合计，保留会话合计、服务计数与明细；同日不清零 |
| `the_history_is_bounded_and_the_oldest_entries_go_first` | 明细不超过 2048 条，最旧先丢，计数仍统计全部请求 |
| `clearing_empties_the_history_and_the_counters` | 清空后明细与计数为零、上限保留，且可继续记账 |
| `a_round_trip_keeps_caps_totals_and_history` | 文本往返后上限、合计、各服务计数与明细一致，再写出结果相同 |
| `malformed_and_oversized_data_is_refused_without_panicking` | 空串、非 JSON、数组、缺字段、未知字段、负数、版本不符、超长文本等一律拒绝且不 panic |
| `a_history_longer_than_the_bound_is_refused` | 明细超过 2048 条的文本被拒绝而不是截断 |
| `secret_like_and_over_long_names_are_refused` | 疑似密钥、带空格或标点的文本、超长名称、非法上限、非法比例、非法价格、数量为 0 都被拒绝，且不留下任何记录 |
| `no_entry_ever_holds_a_key_or_prompt_text` | 密钥与提示文本无法进入明细，写出的每条明细只有五个字段 |
| `errors_explain_themselves_in_english` | 各错误与上限名称的英文说明 |

所有用例都在模块内完成，不读文件、不访问网络、不使用真实密钥、不读时钟。

## 接入方式

`apps/tracedraw/src/assistant/mod.rs` 的模块声明区已加入一行，位于
`pub mod request;` 之后（按字母序）：

```rust
pub mod request_budget;
```

模块声明区其余内容与之后的 `#[cfg(test)] mod tests` 未改动。注册后运行：

```sh
cargo test -p tracedraw --lib assistant::request_budget
cargo clippy --workspace --tests
```

宿主接入时：启动后 `from_json` 读回上次记账（读不到或被拒绝就 `new()`），
注入价格表与上限，每次请求前 `record` 并按 `Outcome` 放行、提醒或拒绝，
需要落盘时把 `to_json` 的文本交给文件或浏览器存储。

## 本地验证结果与未验证项

本地环境没有 Rust 工具链（无 `cargo` / `rustfmt` / `clippy`），因此：

- 已验证：逐行按编译器视角复核了类型、方法名与借用（`serde_json` 的
  `Map` / `Number` / `Value` 与 `protocol.rs` 用法一致，`serde` 已在
  `apps/tracedraw/Cargo.toml` 依赖中，无需新增依赖）；确认模块内非测试代码
  不含 `unwrap` / `expect` / `panic!` / `todo!`，不读取外部数据的下标；
  确认全文件为 ASCII、无破折号。
- 未验证：真实 `cargo test` 运行结果、`cargo clippy` 告警、`cargo fmt` 差异与
  wasm32 编译；需由主理人经本地或云端 CI 运行上述命令确认。
- 未实现：预算面板与请求入口的接入、24 语言包文案（本任务不做界面）。

## 可回退方法

本任务只新增两个文件（`request_budget.rs` 与本文档），并在 `mod.rs` 增加一行
`pub mod request_budget;`。回退时删除这两个文件并移除该行即可恢复原状，
不涉及任何既有逻辑。
