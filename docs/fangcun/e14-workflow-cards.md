# E14 工作流卡片（Issue #184）

- 日期：2026-12-26
- 基线：`origin/main` `27a4ded`（分支起点，当前仓库的 merge-base）
- 分支：`feat/e14-workflow-cards`
- 实现：`apps/tracedraw/src/assistant/workflow_cards.rs`（纯逻辑，不依赖界面、文件系统、环境变量、进程、时钟、网络或线程，可编译到 wasm32）
- 规格来源：Issue #184「工作流卡片」与任务书

## 范围与边界

新增内置预设工作流卡片：卡片带可编辑参数、只读预览和一步应用。
模块提供 3 张内置模板（两张中文字号/移动指令卡片和一张校样卡片），
把参数渲染成确定性中文指令并交给真实本地语法（`intent::parse_all` 经
`sequence::from_text`），预览只读取 `&App`，应用委托给 `sequence::apply`，
因此整张卡片是一个批次步骤，一次 `App::undo` 即可还原。

本次只改动 3 个文件：

1. 新增 `apps/tracedraw/src/assistant/workflow_cards.rs`
2. 修改 `apps/tracedraw/src/assistant/mod.rs`，只新增一行 `pub mod workflow_cards;`
3. 新增 `docs/fangcun/e14-workflow-cards.md`

不做界面，不新增语言包键，不改 `Cargo.toml` 或依赖，不改 `docs/features.md`、
`DesignTasks-v1.1.csv`，不改变现有模块行为。卡片尚未接入界面或助手面板。
校样卡片不写盘：它只描述目标页并返回 `HostActionRequired`，真正的校样保存
仍由宿主调用现有 `assistant::proof::save_proof` 完成。

## 内置模板

`WorkflowTemplate::ALL` 按展示顺序列出 3 张模板：

| 模板变体 | `id()` | 显示名 `name()` | 默认参数 | 默认渲染指令 |
|---|---|---|---|---|
| `TitleUpFontScale` | `title_up_font_scale` | 标题上移 3mm + 字号 +20% | `move_mm = 3.0`，`font_percent = 20.0` | `把标题上移 3 毫米，字号增加 20%` |
| `SubtitleDownFontScale` | `subtitle_down_font_scale` | 副标题下移 2mm + 字号 -10% | `move_mm = 2.0`，`font_percent = -10.0` | `把副标题下移 2 毫米，字号减少 10%` |
| `ProofCopy` | `proof_copy` | 预览并另存校样 | 保留 `WorkflowParams::default()`，不参与渲染 | 无；`instruction()` 返回 `NoInstruction` |

模板 B 的措辞对照 `intent.rs` 的真实语法确定：方向词 `下移` 属于
`DIRECTION_WORDS`，字号词 `减少` 属于 `FONT_DOWN`、`增加` 属于 `FONT_UP`，
单位 `毫米`、百分号 `%`、分隔符 `，` 均在解析器支持范围内。同一张副标题模板
在参数为正百分比时渲染「字号增加 N%」，为负百分比时渲染「字号减少 N%」。
模板 A 的默认指令与 `sequence.rs` 现有测试使用的句子逐字一致。

## 参数与校验

`WorkflowParams` 有两个公开字段，宿主可原地编辑，卡片在每次渲染、预览和
应用时重新校验。

| 字段 | 默认值 | 允许范围 | 说明 |
|---|---|---|---|
| `move_mm` | `3.0` | `0.1..=1000.0`（`MOVE_MM_MIN..=MOVE_MM_MAX`） | 移动距离，单位毫米，方向由模板固定（上移或下移）。下限为正数，保证不会因负距离反转模板方向；上限远低于本地语法上限 `MAX_DISTANCE_MM = 100000`。 |
| `font_percent` | `20.0` | `-90.0..=500.0`（`FONT_PERCENT_MIN..=FONT_PERCENT_MAX`）且不等于 `0` | 字号变化百分比，正数为增加，负数为减少。`-90` 对应缩放因子 `0.1`（仍大于 0）；`500` 对应因子 `6.0`（不超过 `style::MAX_FONT_FACTOR = 11.0`，也不超过 `intent::MAX_FONT_PERCENT = 1000`）。 |

`WorkflowParams::default()` 为 `(3.0, 20.0)`，与模板 A 的默认值一致。

`WorkflowParams::validate()` 的检查顺序固定：

1. `move_mm` 非有限（NaN、+∞、-∞）返回 `NonFiniteMove`；
2. `move_mm` 不在 `0.1..=1000.0` 返回 `MoveOutOfRange`；
3. `font_percent` 非有限返回 `NonFiniteFontPercent`；
4. `font_percent == 0.0`（含 `-0.0`）返回 `FontPercentZero`；
5. `font_percent` 不在 `-90.0..=500.0` 返回 `FontPercentOutOfRange`。

错误信息的 `Display` 只使用固定英文句子和范围常量，不回显任何输入值，
不含用户文本或密钥。

### 指令渲染

`WorkflowCard::instruction()` 按固定格式渲染：

```text
把{标题|副标题}{上移|下移} {move_mm} 毫米，字号{增加|减少} {|font_percent|}%
```

正百分比用「增加」，负百分比用「减少」并取绝对值；数字使用 Rust `f64`
的默认十进制输出（`3.0` 输出 `3`，`0.1` 输出 `0.1`，`12.5` 输出 `12.5`，
`1000.0` 输出 `1000`），不含指数形式或多余尾零，因此解析器可以稳定识别。
所有通过校验的取值（包括边界 `0.1`、`1000`、`-90`、`-0.5`、`0.5`、`500`）
渲染出的句子都能被 `intent::parse_all` 与 `sequence::from_text` 接受，
由测试逐一覆盖。

## 接口

| 项 | 说明 |
|---|---|
| `MOVE_MM_MIN` / `MOVE_MM_MAX` | 移动距离范围常量：`0.1` / `1000.0` 毫米 |
| `FONT_PERCENT_MIN` / `FONT_PERCENT_MAX` | 字号变化范围常量：`-90.0` / `500.0` 百分比 |
| `WorkflowTemplate` | 模板枚举：`TitleUpFontScale`、`SubtitleDownFontScale`、`ProofCopy`；`ALL`、`id()`、`name()`、`is_instruction()`、`default_params()` |
| `WorkflowParams` | 参数：`move_mm: f64`、`font_percent: f64`；`Default`；`validate() -> Result<(), CardError>` |
| `WorkflowCard` | 卡片：公开字段 `template`、`params`；`new(template, params)`（校验参数）、`for_template(template)`（默认参数）、`instruction()`、`preview(&App)`、`apply(&mut App, CardPreview, u64)` |
| `CardPreview` | 预览结果：`Sequence { template, params, instruction, preview: Box<SequencePreview> }` 或 `Proof(ProofDescriptor)`；`template()` 返回所属模板 |
| `ProofDescriptor` | 校样目标页：`page`（从 1 开始）、`pages`（总页数）；`target_pages() -> Vec<usize>` 返回 `[page]`，越界时为空 |
| `HostAction` | 宿主需执行的动作：`SaveProofCopy { page, pages }` |
| `CardOutcome` | 应用结果：`Applied { changed }`（变更的不同对象数）或 `HostActionRequired(HostAction)` |
| `CardError` | 20 个带类型错误变体；`code()` 返回稳定 snake_case 短码；`Display` 为英文说明；实现 `std::error::Error` |
| 私有辅助 | `proof_descriptor(&App)` 生成校样描述；`map_sequence_error(&App, SequenceError)` 与 `map_batch_error(BatchError)` 把底层错误映射为 `CardError`；`parse_error_text(ParseError)` 提供固定英文解析说明 |

```rust
use crate::assistant::workflow_cards::{
    CardOutcome, HostAction, WorkflowCard, WorkflowParams, WorkflowTemplate,
};

let card = WorkflowCard::new(
    WorkflowTemplate::TitleUpFontScale,
    WorkflowParams {
        move_mm: 3.0,
        font_percent: 20.0,
    },
)?;
// 预览只读 App，不改文档、选区、历史或保存状态。
let preview = card.preview(&app)?;
// 应用时由宿主提供唯一 plan_id；整张卡片是一个批次步骤。
match card.apply(&mut app, preview, plan_id)? {
    CardOutcome::Applied { changed } => {
        // changed 为变更的不同对象数；一次 app.undo() 可整体还原。
    }
    CardOutcome::HostActionRequired(HostAction::SaveProofCopy { page, pages }) => {
        // 宿主询问保存路径后调用 assistant::proof::save_proof；
        // 工作流卡片模块自身从不写盘。
    }
}
```

## 预览、应用与撤销语义

### 指令卡片预览

`WorkflowCard::preview(&App)` 先调用 `instruction()` 重新校验参数并渲染，
再把指令交给 `sequence::from_text(app, &instruction)`。该过程只读取
`&App`：`sequence::build` 在克隆的隔离 `Engine` 上模拟步骤，不修改原文档、
revision、`undo_len`、选区、dirty 状态或文件路径。

预览错误映射（`map_sequence_error`）：

| `SequenceError` | `CardError` | 判定方式 |
|---|---|---|
| `Empty` | `BadInstruction` | 渲染结果为空（正常参数不会出现） |
| `Parse(e)` | `Parse(e)` | 真实解析器拒绝；`Display` 使用固定英文说明 |
| `Blocked` | `NoSelection` 或 `Blocked` | 调用 `guard::check_app(app, &GuardPolicy::default())`：`is_empty_selection()` 为真表示没有选中对象；否则表示选区被限制（对象或图层锁定、隐藏、只读来源、编组或剪切框成员） |
| `TooManySteps` | `TooManySteps` | 透传 |
| `TooManyTargets` | `TooManyTargets` | 透传 |
| `StepFailed(index)` | `StepFailed(index)` | 透传；只选中非文本对象时字号步骤无法准备，返回 `StepFailed(1)` |

成功时返回 `CardPreview::Sequence`，其中包含模板、参数、渲染后的指令和
真实的 `SequencePreview`（每步的 `before`/`after`、位移、字号前后值等）。

### 指令卡片应用

`WorkflowCard::apply(&mut App, CardPreview, plan_id)` 先重新渲染本卡片的
指令，然后要求传入预览必须是 `CardPreview::Sequence`，且其中的模板、
参数和渲染指令与当前卡片完全一致；否则返回 `PreviewMismatch`（把校样
预览传给指令卡片、把指令预览传给校样卡片、或预览后修改了卡片参数都会
得到该错误）。

校验通过后调用 `sequence::apply(app, *sequence_preview, plan_id)`：

- 整张卡片（固定为「移动」和「字号」两步）作为一个 `batch::Plan` 原子执行，
  成功返回 `CardOutcome::Applied { changed }`，其中 `changed` 是变更的不同
  对象数；成功批次恰好产生一步撤销记录（`undo_len` 加 1），一次
  `App::undo()` 恢复原始位置与字号，一次 `redo()` 重做。
- `BatchError::Stale` 映射为 `StalePreview`：预览后图纸 revision、当前页、
  选区或选中对象发生变化时拒绝，不产生部分修改。
- `BatchError::AlreadyApplied` 映射为 `AlreadyApplied`：同一 `plan_id`
  只允许成功一次，重复应用被拒绝且没有第二次变更；账本与 `sequence`/`batch`
  共用 `app.assistant_plans`。
- `BatchError::Blocked` 映射为 `Blocked`。
- `BatchError::StepFailed(index)` 映射为 `ApplyFailed(index)`，批次已整体
  回滚。
- `BatchError::TooManySteps` / `TooManyTargets` 透传；`Empty`、
  `EmptyTargets`、`BadStep` 映射为 `ApplyRefused`。

`sequence::apply` 的拒绝顺序为：`Plan::new` 校验（步骤校验与空选区检查），
随后依次检查账本 `AlreadyApplied`、快照 `Stale`、守卫 `Blocked`，全部通过后
才原子写入。

### 校样卡片预览

`ProofCopy` 模板的 `preview(&App)` 只读 `App`：

1. 若 `!app.drawing_shown()`（欢迎页或文档已关闭）或 `app.doc().pages` 为空，
   返回 `NoDrawing`；
2. 若 `app.page` 不在 `app.doc().pages` 中，返回 `NoPage`；
3. 否则返回 `CardPreview::Proof(ProofDescriptor { page, pages })`，其中
   `page` 为当前页从 1 开始的序号，`pages` 为图纸总页数，
   `target_pages()` 返回当前页。

预览不改变文档、选区、revision、历史或 dirty 状态。

### 校样卡片应用

`ProofCopy` 模板的 `apply` 不写任何文件：

- 传入的预览必须是 `CardPreview::Proof`，否则返回 `PreviewMismatch`；
- 重新计算当前 `proof_descriptor(app)`：图纸消失返回 `NoDrawing`，当前页
  或总页数变化（例如新增页面）返回 `StalePreview`；
- 与预览一致时返回 `CardOutcome::HostActionRequired(HostAction::SaveProofCopy { page, pages })`，
  文档、选区、revision、历史、dirty 状态与 `app.file` 均不变。宿主收到该
  结果后询问保存路径并调用现有 `assistant::proof::save_proof`。

## 错误码

`CardError` 的 `code()` 短码唯一且稳定，`Display` 为英文说明，均不回显
输入原文。

| 变体 | `code()` | 含义 | 英文 `Display` |
|---|---|---|---|
| `NoInstruction` | `no_instruction` | 校样卡片没有可渲染的指令 | `workflow card has no instruction` |
| `NonFiniteMove` | `non_finite_move` | `move_mm` 为 NaN 或无穷 | `move distance must be a finite number` |
| `MoveOutOfRange` | `move_out_of_range` | `move_mm` 不在 `0.1..=1000.0` | `move distance must be between 0.1 and 1000 mm` |
| `NonFiniteFontPercent` | `non_finite_font_percent` | `font_percent` 为 NaN 或无穷 | `font percentage must be a finite number` |
| `FontPercentZero` | `font_percent_zero` | `font_percent` 为 `0`（含 `-0.0`） | `font percentage must not be zero` |
| `FontPercentOutOfRange` | `font_percent_out_of_range` | `font_percent` 小于 `-90` 或大于 `500` | `font percentage must be between -90 and 500 percent and not zero` |
| `BadInstruction` | `bad_instruction` | 渲染结果为空（真实解析器返回 `Empty` 时映射到此） | `rendered instruction is empty or invalid` |
| `Parse(ParseError)` | `parse_error` | 真实语法解析失败（10 种 `ParseError`） | `instruction could not be parsed: <固定英文解析说明>` |
| `NoDrawing` | `no_drawing` | 未显示图纸（欢迎页或已关闭）或没有页面 | `no drawing is shown` |
| `NoPage` | `no_page` | 当前页 ID 不在图纸页面中 | `the current page does not exist` |
| `NoSelection` | `no_selection` | 没有选中对象 | `nothing is selected` |
| `Blocked` | `blocked` | 选区被目标守卫拦截 | `the selection is locked, hidden, read-only or otherwise blocked` |
| `StepFailed(usize)` | `step_failed` | 第 index 步无法准备（如非文本选区改字号） | `step {index} could not be prepared` |
| `TooManySteps` | `too_many_steps` | 步骤数超过单批次上限 | `the card has too many steps for one batch` |
| `TooManyTargets` | `too_many_targets` | 目标对象数超过单批次上限 | `the card targets too many objects for one batch` |
| `PreviewMismatch` | `preview_mismatch` | 预览不属于本卡片或模板、参数、指令不一致 | `the preview does not match this card` |
| `StalePreview` | `stale_preview` | 预览已过期（图纸、页面、选区、对象或校样页数变化） | `the preview is stale: the drawing, page or selection changed` |
| `AlreadyApplied` | `already_applied` | `plan_id` 已成功应用过 | `this plan id was already applied` |
| `ApplyFailed(usize)` | `apply_failed` | 批次第 index 步失败并已整体回滚 | `step {index} failed and the batch was rolled back` |
| `ApplyRefused` | `apply_refused` | 批次因空计划或无效步骤拒绝 | `the batch refused the card` |

`Parse(ParseError)` 的 `Display` 前缀固定为
`instruction could not be parsed: `，其后按 `ParseError` 变体给出固定英文
说明（空指令、未识别短语、缺少数字、数字格式错误、缺少单位、未知单位、
距离或百分比为零、超出范围、缺少百分号、百分比格式错误），不拼接用户输入。

## 测试

`assistant::workflow_cards::tests` 共 20 项，全部使用 `App::headless()` 与
真实形状（`ShapeKind::Text` 文本 `标题`、`Arial`、24pt、原点 `(30, 40)` 以及
`ShapeKind::Rect` 矩形），不访问文件、环境、时钟或网络。

| 测试 | 覆盖点 |
|---|---|
| `default_cards_render_parseable_chinese_instructions` | 两个指令模板的默认参数与默认中文指令；`intent::parse_all` 解析出两步意图（上移 3mm 加因子 1.2；下移 2mm 加因子 0.9）；`sequence::from_text` 成功；校样卡片 `instruction()` 返回 `NoInstruction` |
| `template_ids_and_names_are_stable` | 3 个模板的 `ALL`、稳定 `id()`（snake_case 且首尾无下划线、无连续下划线）、中文 `name()`、`is_instruction()`，标识与名称唯一 |
| `preview_renders_and_leaves_the_app_unchanged` | 预览返回 `Sequence` 卡片预览，含渲染指令与 2 个步骤（`dy = -3.0`，字号 `24 -> 28.8`）；预览后位置、字号、选区、revision、`undo_len`、dirty 均不变 |
| `applying_the_title_card_moves_up_three_mm_and_scales_font_to_28_8` | 应用默认标题卡片：`changed = 1`、`undo_len` 加 1；文本锚点 y 减少 3.0、字号 24 变 28.8；边界盒等于预览 `after`；一次 `app.undo()` 恢复位置、字号与边界盒 |
| `custom_params_render_parse_and_apply` | 自定义参数 12.5mm 与 +35% 的渲染、解析与应用（字号 32.4）；副标题模板在正百分比下渲染「字号增加 15%」并解析为下移 4mm、因子 1.15 |
| `boundary_params_render_instructions_the_parser_accepts` | 两个模板乘 3 个边界移动（0.1、0.5、1000）乘 4 个边界字号（-90、-0.5、0.5、500）共 24 组参数，渲染指令均被真实解析器与 `sequence::from_text` 接受；最小与最大组合的具体指令文本 |
| `non_finite_params_are_rejected` | `move_mm` 或 `font_percent` 为 NaN、+∞、-∞ 时，`new`、`instruction`、`preview` 分别返回 `NonFiniteMove` 或 `NonFiniteFontPercent` |
| `out_of_range_and_zero_params_are_rejected` | 移动距离 0、-0.0、负数、低于下限、超过上限返回 `MoveOutOfRange`；字号 0 与 -0.0 返回 `FontPercentZero`；-90.1、-100、-200、500.1、1000 返回 `FontPercentOutOfRange`；边界值本身合法；校样卡片同样拒绝非有限参数 |
| `preview_without_selection_reports_no_selection` | 有文本但未选中、空白图纸均返回 `NoSelection`；校样卡片在空白图纸上仍可预览当前页 |
| `non_text_selection_cannot_scale_font` | 只选中矩形时两个指令模板预览均返回 `StepFailed(1)`，文档、`undo_len`、revision 不变 |
| `locked_hidden_and_layer_locked_selections_are_blocked` | 对象锁定、对象隐藏、图层锁定均返回 `Blocked`；恢复后预览成功且不改文档与历史 |
| `mixed_selection_moves_everything_and_scales_only_the_text` | 矩形与文本同选：移动步骤作用于两者，字号步骤只作用于文本；`changed = 2`；一次撤销恢复 |
| `stale_preview_is_refused_without_changing_the_drawing` | 预览后清空选区、或修改文档标题导致 revision 变化，再应用均返回 `StalePreview`，文档、字号、`undo_len`、revision 不变 |
| `duplicate_plan_id_is_refused_without_a_second_change` | 同一 `plan_id` 第二次应用返回 `AlreadyApplied`，没有第二次变更，一次撤销恢复原始 |
| `preview_and_apply_mismatches_are_typed` | 参数被修改后的卡片、换用副标题模板的卡片、指令卡片与校样预览交叉应用均返回 `PreviewMismatch`；校样预览后新增页面导致页数变化再应用返回 `StalePreview` |
| `proof_preview_describes_the_current_page_without_mutation` | 校样卡片无指令；预览返回 `ProofDescriptor { page: 1, pages: 1 }` 且 `target_pages() == [1]`，不改 revision、`undo_len`、dirty、选区；新增页与切换页后描述符和目标页正确 |
| `proof_apply_requires_the_host_and_touches_nothing` | 校样应用返回 `HostActionRequired(SaveProofCopy { page: 1, pages: 1 })`，文档、历史、dirty、选区、`app.file` 均不变 |
| `proof_preview_refuses_missing_drawing_or_page` | 欢迎页、关闭文档后返回 `NoDrawing`；预览后重新进入欢迎页再应用返回 `NoDrawing`；页面 ID 不在图纸中返回 `NoPage` |
| `sequence_and_batch_errors_map_to_typed_card_errors` | `SequenceError` 的 6 个变体（含空选区与锁定选区对 `Blocked` 的区分）与 `BatchError` 的 9 个变体到 `CardError` 的映射逐一核对 |
| `error_codes_are_unique_and_display_is_english` | 20 个错误变体的 `code()` 具体值、snake_case 格式与唯一性；`Display` 非空、纯 ASCII、无控制字符；可转 `&dyn std::error::Error`；不同解析错误的说明不同 |

## 接入方式（尚未接入界面）

`apps/tracedraw/src/assistant/mod.rs` 在 `pub mod variables;` 之后新增一行：

```rust
pub mod workflow_cards;
```

本任务不接界面，宿主可按以下流程集成：

1. 用 `WorkflowTemplate::ALL` 展示卡片，`id()` 作为稳定键，`name()` 作为当前
   中文显示名（后续界面任务可改用语言包键并补充截图）。
2. 参数编辑写回 `card.params` 或用 `WorkflowCard::new` 校验；`instruction()`、
   `preview()`、`apply()` 都会重新校验，非法参数返回对应 `CardError`。
3. 点击预览调用 `card.preview(&app)`：指令卡片把 `CardPreview::Sequence` 中的
   `instruction` 与 `preview.steps`（每步 `before`/`after`、`dx`/`dy`、
   `font_before`/`font_after`）交给面板；校样卡片展示 `ProofDescriptor` 的
   `page` 与 `pages`。
4. 点击应用调用 `card.apply(&mut app, preview, plan_id)`，`plan_id` 由宿主为
   每次应用生成唯一 `u64`（与 `sequence`/`batch` 共用计划账本）。返回
   `CardOutcome::Applied { changed }` 后界面可直接提供一次 `app.undo()` 撤销；
   返回 `CardOutcome::HostActionRequired(HostAction::SaveProofCopy { page, pages })`
   时，宿主询问新路径并调用现有 `assistant::proof::save_proof(app, path)`。
5. 错误提示使用 `CardError::code()` 作为稳定键、`Display` 作为英文说明；
   参数错误可在参数编辑处即时显示。

## 本地验证与云端 CI

本地环境没有 Rust 工具链（无 `cargo`、`rustc`、`rustfmt`、`clippy`），按任务
约定未在本地运行 `cargo build` / `cargo test` / `cargo clippy`，也未执行
wasm32 构建与 `rustfmt` 格式检查，编译与测试结果以云端 CI 为准。

已完成的静态核对：

- 对照真实源码逐项复核：`sequence::from_text` / `sequence::apply` 的签名与
  错误顺序、`intent::parse_all` 的方向词、字号词、单位、百分号和分隔符、
  `batch::execute_plan` 的拒绝顺序（`AlreadyApplied`、`Stale`、`Blocked`）与
  `app.assistant_plans` 账本、`guard::check_app` 与
  `GuardReport::is_empty_selection`、`snapshot::still_holds` 的 revision 检查、
  `proof::save_proof` 签名，以及 `App::headless`、`drawing_shown`、
  `close_active_document`、`add_page`、`goto_page`、`select`、`new_shape`、
  `undo` 与 `Engine::revision` / `undo_len` / `is_dirty` 的可见性。
- 默认指令 `把标题上移 3 毫米，字号增加 20%` 与 `sequence.rs` 现有测试使用
  的输入逐字一致；边界指令与自定义指令由测试对照真实解析器断言。
- 静态扫描 `workflow_cards.rs`：共 20 个 `#[test]`；非测试代码没有 `unwrap`、
  `expect`、`panic!`、`todo!`、`unimplemented!` 或裸索引；没有 em dash；
  没有 `std::fs`、`std::env`、`std::process`、`SystemTime`、`Instant`、网络
  或线程调用；`mod.rs` 仅新增一行，工作区只有预期的 3 个文件变化。

未验证项：真实编译、`cargo test` 运行结果、`cargo clippy` 告警、`rustfmt`
格式检查和 wasm32 构建。云端可运行以下命令确认：

```sh
cargo test -p tracedraw --lib assistant::workflow_cards
cargo clippy --workspace --tests
cargo build -p tracedraw
cargo build --target wasm32-unknown-unknown --profile web -p tracedraw
```

仓库现有的 `build.yml` 中 `app-test` 分片会执行
`cargo test -p tracedraw --lib` 覆盖本模块测试，`fangcun-web.yml` 会执行
上述 wasm32 构建。

## 可回退方法

删除 `apps/tracedraw/src/assistant/workflow_cards.rs`、
`docs/fangcun/e14-workflow-cards.md`，并移除
`apps/tracedraw/src/assistant/mod.rs` 中的 `pub mod workflow_cards;` 一行即可。
该模块自包含，仅被 `mod.rs` 声明，没有其他模块引用，也没有界面、语言包或
`Cargo.toml` 改动，回退不影响现有 assistant 模块的行为。
