# E17 会话变量与参数插值（Issue #187）

- 日期：2026-12-26
- 基线：`origin/main` `aefd766`
- 分支：`feat/e17-session-variables`
- 实现：`apps/tracedraw/src/assistant/variables.rs`（纯逻辑，不依赖界面、网络或文件）
- 规格来源：Issue #187「会话变量与参数插值」与任务书

## 范围与边界

为快捷指令、预设和模板提供本地占位符替换，例如把
「把 {selection} 个对象上移 {mm} 毫米，重复 {n} 次」展开成实际数字。
解析在本地一次完成，结果只是展示文本：调用方在执行前把它展示给用户，
本模块不把模板、变量值或结果当作表达式、命令或脚本执行，也不拼接命令行。

本模块不改文档、不改选区、不改界面，也不新增界面文案或语言包键；
24 个语言包无需同步。`assistant/mod.rs` 未改动，由主理人注册模块。

## 变量

| 占位符 | 含义 | 默认值 | 说明 |
|---|---|---|---|
| `{selection}` | 当前选中对象数量 | `0` | 取 `app.selection.len()` |
| `{page}` | 当前页序号，从 1 开始 | `1` | `app.page_index() + 1`，与面板“第几页”一致 |
| `{pages}` | 当前文档总页数 | `1` | 取 `app.doc().pages.len()` |
| `{mm}` | 距离，单位毫米 | `3` | 规格示例「上移 3 毫米」的默认移动距离，可设为给定距离 |
| `{n}` | 通用数量 | `1` | 由调用方设置，如重复份数、份数 |

`NAMES` 按上表顺序列出全部名称。名称区分大小写、不裁剪空白：
`{Selection}`、`{ page }` 都是未知变量。

## 采样与刷新

```rust
use crate::assistant::variables::{interpolate, Variables};

// 只读采样：选区数量、当前页（从 1 起）、总页数；{mm}=3，{n}=1。
let mut vars = Variables::sample(&app);
vars.mm = 2.5; // 或 Variables::sample(&app).with_mm(2.5)
vars.n = 3; // 或 Variables::sample(&app).with_n(3)

let text = interpolate("把 {selection} 个对象上移 {mm} 毫米，重复 {n} 次", &vars)?;
// 执行前把 text 展示给用户；text 只是文本，不执行。

// 选区、页码或文档切换后刷新：更新 selection / page / pages，
// 保留调用方设置的 mm 与 n。
vars.refresh(&app);
```

- `Variables::sample(&app)` 只读，不修改文档、历史或修订号。
- `Variables::refresh(&mut self, app)` 用于选区变化、翻页、切换文档后的自动刷新；
  调用方设置的 `{mm}` 与 `{n}` 不会被重置。
- `{page}` 从 1 开始，避免把内部的 0 基页索引直接展示给用户。

## 语法、转义与错误

`interpolate(template, &vars) -> Result<String, VarError>` 一遍扫描完成替换，
非 ASCII 文本（中文、符号、emoji）原样按 UTF-8 复制，只在 ASCII 花括号处切分，
不会切断多字节字符。

| 输入 | 结果 |
|---|---|
| `{{` | 字面量 `{` |
| `}}` | 字面量 `}` |
| `{{{n}}}`（`n = 4`） | `{4}` |
| `{{selection}}` | 字面量 `{selection}`，不替换 |
| `{width}` | `Err(VarError::UnknownVariable("width"))` |
| `{}` | `Err(VarError::EmptyName)` |
| `上移 {mm` | `Err(VarError::UnclosedBrace)` |
| `{a{b}` | `Err(VarError::UnclosedBrace)`（闭合前又出现 `{`） |
| `a } b` | `Err(VarError::UnexpectedClose)` |
| 模板超过 2048 字节 | `Err(VarError::TemplateTooLong)` |
| 结果超过 4096 字节 | `Err(VarError::OutputTooLong)` |
| `{mm}` 非有限或绝对值超过 100000 | `Err(VarError::InvalidDistance)` |

- 长度上限按 UTF-8 字节计：`MAX_TEMPLATE_LEN = 2048`，`MAX_OUTPUT_LEN = 4096`。
  超限返回错误，不静默截断；出错时不返回部分结果。同一模板与同一组变量
  总是得到同一结果或同一错误。
- 未知变量返回明确错误并携带变量名，不会原样保留后继续执行。
- `{mm}` 复用 `movement::MAX_DISTANCE_MM`（100000 mm，允许负值反向）；
  输出为普通十进制文本：整数不带 `.0`，`-0` 写为 `0`，不用科学计数法。
- `VarError` 实现 `std::fmt::Display` 与 `std::error::Error`，英文说明可直接进日志。

## 测试覆盖（`assistant::variables::tests`，共 13 项）

| 测试 | 覆盖点 |
|---|---|
| `every_session_value_is_replaced_in_one_template` | 多变量、中文模板一次替换 |
| `the_defaults_are_three_millimetres_one_count_and_page_one` | 默认值 `mm=3`、`n=1`、页从 1 起、`{{mm}}` 字面量 |
| `names_are_case_sensitive_and_unknown_ones_report_their_name` | 未知变量报错并带名称、大小写与空白、空名、`NAMES` 全部可用 |
| `doubled_braces_are_literal_and_triples_mix_escape_and_value` | `{{` / `}}` 转义与混排 |
| `unclosed_and_stray_braces_are_refused` | 未闭合花括号、嵌套 `{`、孤立 `}` |
| `chinese_and_other_multibyte_text_is_copied_whole` | 中文与多字节符号完整复制 |
| `interpolation_is_plain_data_and_never_runs_the_text` | 命令样式文本只作数据输出 |
| `distances_are_plain_decimals_and_bad_ones_are_refused` | `{mm}` 格式、边界 ±100000、`-0`、非有限与超界拒绝 |
| `templates_past_the_template_limit_are_refused_not_truncated` | 模板 2048 字节通过、2049 字节拒绝 |
| `output_past_the_output_limit_is_refused_at_the_exact_boundary` | 结果 4096 字节通过、4104 字节拒绝 |
| `sampling_reads_the_drawing_without_editing_it` | `App::headless()` 采样只读，修订号与页面不变 |
| `refresh_follows_selection_page_and_document_switches` | 选区变化、加页翻页、新建并切回文档后刷新，保留 `mm` / `n` |
| `errors_explain_themselves_in_english` | 各错误类型的可读说明 |

所有用例使用 `App::headless()` 合成样稿（矩形、加页），不读客户文件，不访问网络。

## 接入位置

在 `apps/tracedraw/src/assistant/mod.rs` 的模块声明区末尾，第 83 行
`pub mod upscale_replace;` 之后加入一行：

```rust
pub mod variables;
```

模块声明区之后的 `#[cfg(test)] mod tests` 保持不变。注册后运行：

```sh
cargo test -p tracedraw --lib assistant::variables
cargo clippy --workspace --tests
```

## 本地验证结果与未验证项

本地按项目约定未运行 `cargo build` / `cargo test` / `cargo clippy`，因此：

- 已验证：`rustfmt --edition 2021 --emit stdout apps/tracedraw/src/assistant/variables.rs >/dev/null`
  语法检查通过，格式化输出稳定无差异；用 Python 按同一扫描算法复核了 28 组
  模板用例、`{mm}` 格式与 2048 / 4096 边界，结果与测试期望一致（仅为逻辑辅助核对，
  不等同于 Rust 单元测试）。
- 未验证：真实 `cargo test` 运行结果、`cargo clippy` 告警与 wasm32 编译；
  需由主理人注册模块后经本地或云端 CI 运行上述命令确认。
- 未实现：面板预览区与快捷指令入口的接入、24 语言包文案（本模块无界面改动）。

## 可回退方法

本任务只新增两个文件，不修改既有文件；回退时还原该提交即可恢复原状。
