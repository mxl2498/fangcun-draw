# E18 批量对齐、等距分布与重命名（Batch Align, Distribute and Rename）

对应 GitHub Issue #188（`mxl2498/fangcun-draw`）。为多选对象提供六向对齐、等间距分布与批量重命名（前缀 / 序号 / 替换），统一作为一个 A09 计划步骤原子执行，支持一步撤销，并由 A06 守卫整批拒绝。本文件说明规则、接口与边界；纯逻辑实现见 `apps/tracedraw/src/assistant/batch_edit.rs`，本次不含本地指令解析与界面面板接入。

- 分支：`feat/e18-batch-edit`（基于 `origin/main` `626c8f2`）。
- 依赖：`assistant::batch`（`Plan`、`PlanStep`、`validate_steps`、`execute`）、`assistant::snapshot`（A05 选区快照）、`assistant::guard`（A06 守卫，经 `batch::execute` 生效）。
- 改动：新增 `batch_edit.rs` 与本文档；`assistant/batch.rs` 新增三种 `PlanStep` 变体及其校验、执行与辅助枚举；`assistant/mod.rs` 注册 `pub mod batch_edit;`；`assistant/sequence.rs` 的 `PlanStep` 穷尽匹配补一个分支（本地指令暂不生成这三种步骤）。不改 `crates/core`、不改界面与语言包。

## 1. 接口

| 项目 | 说明 |
|---|---|
| `BatchEdit` | `Align(AlignHow)` / `Distribute(DistributeAxis)` / `Rename(RenameRule)` |
| `AlignHow` | `Left`、`CenterH`、`Right`、`Top`、`CenterV`、`Bottom` |
| `DistributeAxis` | `Horizontal`（沿 x 等距）、`Vertical`（沿 y 等距） |
| `RenameRule` | `Prefix(String)`、`Sequence { prefix, start, step }`、`Replace { from, to }` |
| `plan(app: &App, plan_id: u64, edit: &BatchEdit) -> Result<Plan, EditError>` | 按当前选区与 A05 快照生成一步计划，只读 `App` |
| `apply(app: &mut App, plan_id: u64, edit: &BatchEdit) -> Result<usize, EditError>` | 生成计划并调用 `batch::execute` 原子执行，返回涉及的不同目标数 |
| `EditError` | `Blocked`、`TooFewForAlign`、`TooFewForDistribute`、`BadRule`、`Batch(BatchError)` |

- 计划步骤分别为 `PlanStep::Align { ids, how }`、`PlanStep::Distribute { ids, axis }`、`PlanStep::Rename { ids, rule }`，每个计划恰好一步，目标为快照里的全部选中对象（按选区顺序）。
- 所有 `ids` 必须非空且互不重复；`Align` 至少 2 个目标，`Distribute` 至少 3 个目标，`Rename` 至少 1 个目标；不同步骤合计目标数仍受 `MAX_TARGETS = 200` 限制。

## 2. 对齐（Align）

- 对齐目标框是这一步全部目标的页面坐标外接框（并集）；每个目标按方向移到该框对应边或中心：
  - `Left`：左边缘对齐并集左边缘；`CenterH`：水平中心对齐并集水平中心；
  - `Right`：右边缘对齐并集右边缘；`Top`：上边缘对齐并集上边缘；
  - `CenterV`：垂直中心对齐并集垂直中心；`Bottom`：下边缘对齐并集下边缘。
- 页面坐标单位毫米、原点在左上，y 向下增大（与 B01 指令一致：上移为负的 dy）。`Top` 是较小的 y，`Bottom` 是较大的 y。
- 目标框使用 `Document::shape_on_page(id).bounds()`，与 `sequence::bounds_of` 同一规则，包含对象自身及祖先容器的变换；框的任一边不是有限数时该步失败并整批回滚。
- 偏移在 `1e-9` mm 以内视为无需移动，不发命令。

## 3. 等距分布（Distribute）

- 目标按主轴起点边排序（`Horizontal` 按 x0，`Vertical` 按 y0），起点相同再按终点边、再按原下标，结果与选区顺序无关。
- 最外侧两个目标保持不动；其余目标移动到相邻间距相等的位置：
  `gap = (最后目标的终点边 − 第一个目标的起点边 − 所有目标在主轴上的尺寸之和) / (n − 1)`，
  然后从第一个目标的起点边开始依次放置，每个目标之后游标前进 `自身尺寸 + gap`。
- 目标尺寸不同各自保持原尺寸；目标互相重叠时 `gap` 为负，仍按同一公式等分重叠（与 `App::distribute_with` 的等间距规则一致，不做截断）。
- `gap` 或任一偏移不是有限数时该步失败并整批回滚；少于 3 个目标在生成计划前即被 `TooFewForDistribute` 拒绝。

## 4. 批量重命名（Rename）

目标按选区顺序编号（第 0 个为第一个）：

| 规则 | 新名称 | 无名对象 | 校验 |
|---|---|---|---|
| `Prefix(prefix)` | `prefix` + 原名 | 直接取 `prefix` | `prefix` 去空白后非空，且不超过 `MAX_RENAME_CHARS = 120` 字符 |
| `Sequence { prefix, start, step }` | `prefix` + 序号，序号从 `start` 起、逐个加 `step` | 同样编号 | `step ≥ 1`，序号用 `u32` 计算且不溢出；`prefix` 不超过 120 字符（可为空） |
| `Replace { from, to }` | 把原名中所有 `from` 替换为 `to` | 保持不变 | `from` 非空；`from`、`to` 均不超过 120 字符（`to` 可为空，即删除匹配文本） |

- 新名称做首尾去空白；结果为空则名称为 `None`（无名）。
- 新旧名称相同（含都为 `None`）的目标跳过，不发 `Command::SetShapeName`。
- 规则不合法时 `plan`/`apply` 返回 `EditError::BadRule`，不改动任何对象。

## 5. 原子执行、撤销与守卫（A09 / A10 / A06）

- `apply` 通过 `batch::execute` 执行：先 `validate_steps`，再检查计划 id 未执行过（`AlreadyApplied`）、A05 快照仍成立（否则 `Stale`）、A06 守卫整批允许（否则 `Blocked`）。
- 整步在引擎 preview 与一个历史分组内运行；任一步失败则 `withdraw_preview` 回滚已做的全部改动并恢复选区，撤销/重做栈与脏标记保持原样。
- 成功后整个批量编辑是 **一步撤销、一步重做**（历史标签为 `Assistant Plan`）；同一计划 id 只成功一次。
- 守卫按 A06 默认策略整批拒绝：锁定对象、隐藏对象、只读源文件、选中组或剪切框的成员时 `apply` 返回 `EditError::Batch(BatchError::Blocked)`，不会静默跳过被阻断对象只处理其余对象。
- 计划绑定选区快照：选区、页面或文档发生变化后旧计划返回 `Stale`。
- 若所有目标都已在位（偏移为零、名称不变），这一步不产生任何命令：撤销栈不变，计划仍记为已应用，`apply` 返回目标数。

## 6. 离线测试

`apps/tracedraw/src/assistant/batch_edit.rs` 的 `mod tests` 使用 `App::headless()` 与虚构矩形对象，覆盖：

1. `every_alignment_lines_the_targets_up_and_is_one_undo_step`：六向对齐结果正确，各为一步撤销与一步重做。
2. `horizontal_distribution_leaves_the_ends_and_equalises_the_gaps`：水平等间距分布，两端不动，一步撤销与重做。
3. `vertical_distribution_leaves_the_ends_and_equalises_the_gaps`：垂直等间距分布，两端不动。
4. `distribution_orders_by_position_and_keeps_each_size`：按位置排序、与选区顺序无关，不同尺寸保持原尺寸。
5. `rename_prefix_sequence_and_replace_rules_are_one_undo_step`：前缀 / 序号 / 替换三种规则、选区外对象不受影响、一步撤销与重做。
6. `the_guard_refuses_locked_hidden_readonly_and_group_members`：锁定、隐藏、只读文件、分组成员四种阻断均整批拒绝且零改动。
7. `too_few_targets_and_an_empty_selection_are_refused`：对齐少于 2 个、分布少于 3 个、空选区在生成计划前被拒绝。
8. `an_empty_or_unusable_rename_rule_is_refused`：空前缀、超长文本、`step = 0`、空 `from` 等非法规则被拒绝。
9. `a_plan_runs_once_and_a_changed_selection_makes_it_stale`：同一计划 id 只成功一次；选区变化后计划为 `Stale`。

注册模块后在仓库根目录运行：

```sh
cargo test -p tracedraw --lib assistant::batch_edit
cargo test -p tracedraw --lib assistant::batch
cargo test -p tracedraw --lib assistant::sequence
cargo clippy --workspace --tests
```

## 7. 接入方式（后续）

- 本地指令（B01）：可在 `intent.rs` 增加 `Align` / `Distribute` / `Rename` 意图并解析「左对齐」「水平等间距分布」「重命名 前缀 A-」等中文短语，再在 `sequence::build` 中把意图转换为本模块的 `BatchEdit`，由 `batch_edit::plan` 生成步骤；`sequence::build` 的模拟循环需要为三种新步骤补上隔离预览分支。
- 模型计划协议（B03）：可在 `protocol.rs` 的 `PlanOp` 与 `parse_step` 中增加对应操作，映射到同样的 `PlanStep` 变体。
- 界面：面板步骤文案与 24 个语言包键（如 `assistant.sequence_step_align` 等）在接入界面时一并新增；本次无界面改动，未新增语言包键。

## 8. 本地验证结果与未验证项

本地未安装 Rust 工具链（`cargo` / `rustfmt` / `clippy` 均不可用），因此按项目约定未运行 `cargo build` / `cargo test` / `cargo clippy`：

- 已验证：逐行人工审阅与结构检查（括号配对、导入、穷尽匹配分支、类型推导）；另由独立复核逐文件核对类型与借用、`PlanStep` 穷尽匹配、导入是否使用，并按 `batch.rs` 的公式重算了每个测试的期望值。复核结论是没有编译错误，并发现两处期望值错误：只读文件用例只有 2 个目标、分组成员用例只选中 1 个目标，都会先被 `TooFewForDistribute` / `TooFewForAlign` 拒绝而到不了守卫；两处已改为 3 个目标与同时选中两个子对象，测试现在真正走守卫。
- 未验证：真实 `cargo test`、`cargo clippy --workspace --tests`、`rustfmt` 格式与 wasm32 编译结果，由云端 CI 运行确认。
- 未实现：本地指令解析、模型计划协议操作、面板预览与 24 语言包文案（本模块无界面改动）。

## 9. 可回退方法

本任务新增 `apps/tracedraw/src/assistant/batch_edit.rs` 与本文档，并在 `batch.rs`、`mod.rs`、`sequence.rs` 做增量修改，未删除或改动既有行为。回退时 `git revert <提交>` 即可；如需手工回退，还原 `batch.rs`、`mod.rs`、`sequence.rs` 的改动并删除上述两个新文件。
