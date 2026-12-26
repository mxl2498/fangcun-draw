# E19 智能选区（Smart Select）

对应 GitHub Issue #189（`mxl2498/fangcun-draw`）。按参考对象的某个属性，在当前页面上找出所有符合条件的可选对象。本文件说明条件定义、边界行为与后续接入方式；纯逻辑实现见 `apps/tracedraw/src/assistant/smart_select.rs`，本次不含界面面板与命令。

- 分支：`feat/e19-smart-select`（基于 `origin/main` `aefd766`）。
- 依赖：`&App`、`app.page`、`app.doc()`（`Document::layers_for_page`）与 `assistant::snapshot::ObjectKind`。
- 不改动：`assistant/mod.rs`（注册由主理人完成）、`crates/core`、`select_same` / `select_similar` 现有逻辑。

## 1. 接口

| 项目 | 说明 |
|---|---|
| `same_fill_color(app: &App, reference: ShapeId) -> Vec<ShapeId>` | 同填充色 |
| `same_font_size(app: &App, reference: ShapeId) -> Vec<ShapeId>` | 同字号（文本） |
| `same_layer(app: &App, reference: ShapeId) -> Vec<ShapeId>` | 同图层 |
| `same_kind(app: &App, reference: ShapeId) -> Vec<ShapeId>` | 同类形状 |
| `FONT_SIZE_TOLERANCE_PT: f64 = 0.01` | 字号容差（pt，含边界） |
| `SmartSelectCondition` | 四种条件的枚举，`ALL` 为面板顺序，`matching(self, app, reference)` 转发到上面四个函数 |

- 四个函数都是纯查询：只读 `&App`，不修改文档、撤销历史、当前选区、脏标记或修订号。
- 结果保持**文档顺序**（见第 2 节的遍历顺序）。
- **包含参考对象**：只要参考对象本身可用（可选且可比较），它就一定出现在自己的结果里；其余命中对象按文档顺序排列。
- 参考对象不可用（不存在、在别的页面、被锁定/隐藏、所在图层被锁定/隐藏、不可比较）时返回**空 `Vec`**，不会退化成"匹配全部"。
- 同一条件下无其他命中时，结果只有参考对象自己（长度 1）；不会有"无匹配但非空"的其他情况。

## 2. 公共规则

四个条件共用同一套候选对象与有效性规则：

1. **范围**：只查当前页 `app.page`，不跨页；`layers_for_page(app.page)` 给出的图层顺序（母版底层 → 页面图层 → 母版顶层），每个图层内按 `shapes` 的存储顺序（自下而上），容器先于其内容（前序遍历）。
2. **图层**：隐藏或锁定的图层整层跳过。
3. **对象**：`visible == false` 或 `locked == true` 的对象跳过，并且不进它的子树（组内隐藏/锁定分支整体不算候选）。
4. **持有锁定对象的容器**：组或剪切框内部任意深度有锁定对象时，该容器本身不算可选（与 Select All / `select_similar::holds_locked`、core `Select Same` 的规则一致），但它内部未锁定的对象仍可单独成为候选。
5. **参考对象**：必须出现在上述候选集合中，否则返回空（锁定、隐藏、位于隐藏/锁定图层、位于隐藏/锁定祖先内、持有锁定对象的容器、不存在、在其它页面，全部统一为空）。
6. **容器代表其内容**：命中的组或剪切框一旦进入结果，它内部的对象不再单独列出；持有参考对象的容器不会与参考对象同时出现（由参考对象取代）。因此结果中**不会同时出现祖先与后代**，可直接交给 `App::select` 作为选区使用。
7. **剪切框**：只遍历 `contents`；`frame` 内部的框架形状不是候选（与 core `Select Same` 一致）。
8. **不依赖当前选区**：函数只使用传入的 `reference`，与 `app.selection` 无关。

## 3. 条件定义

### 3.1 `same_fill_color` — 同填充色

- 按整个 `Fill` 值比较（`==`），**没有容差**，不做颜色模型换算或近似：
  - `Fill::Solid(a)` 只匹配 `Fill::Solid(b)` 且 `a == b`（颜色模型与各分量完全相同）。
  - `Fill::None` 匹配所有无填充对象。
  - 渐变（`Fountain`）、图案（`Pattern`）、纹理（`Texture`）、网格（`Mesh`）、程序（`Procedural`）只匹配**完全相同的同一种填充**；渐变不会匹配纯色，即使纯色等于它的某个色标。
- 不比较透明度 `Shape::opacity`、描边与混合模式。
- 组与剪切框没有自己的填充：既不会成为候选，也不能作为参考对象（作参考时返回空）；它们内部的对象正常参与比较。
- 参考对象为非容器、可选即可；结果包含参考对象。

### 3.2 `same_font_size` — 同字号

- 只比较文本对象（`ShapeKind::Text`）；非文本对象永不命中，也不能作参考对象。
- 文本的字号取它**所有 span 中最大的 `size_pt`**（与 `assistant::snapshot` / `assistant::style` 的取值一致）；非有限值（`NaN`、无穷）忽略；没有任何有限字号的文本（空 spans 或全为非有限值）不可作参考，也不命中任何结果。
- 两个字号之差 `<= FONT_SIZE_TOLERANCE_PT`（0.01 pt，含边界，内部加 `1e-9` 吸收二进制浮点误差）即视为相等。
- 不比较字体族、粗体/斜体、文本内容、对齐方式。
- 嵌套在组/剪切框内的文本同样是候选。

### 3.3 `same_layer` — 同图层

- 对象所属图层 = 它最外层组/剪切框所在的图层（顶层对象就是自身所在的图层）；因此组、剪切框内部的对象都属于该容器的图层。
- 命中的组/剪切框代表其内容，且持有参考对象的容器会被略去：
  - 参考对象是顶层对象时：结果是该图层上所有可选的**顶层对象**（与 Select All 按该图层取的候选口径一致，组/剪切框作为一个整体列出，内部对象不单独列出）。
  - 参考对象嵌套在组/剪切框内时：持有它的容器不列出，参考对象本身、它的同级对象以及该图层其余可选对象按文档顺序列出；其他命中的顶层容器仍代表其内容。
- 注意：嵌套参考对象的结果**包含参考对象**，但不包含它的容器；顶层对象的结果包含该对象自身。
- 参考对象所在图层被隐藏或锁定时返回空；其它图层不参与。

### 3.4 `same_kind` — 同类形状

- 使用 `snapshot::ObjectKind::of(&shape.kind)` 分类：

| `ShapeKind` | `ObjectKind` |
|---|---|
| `Rect` | `Rectangle` |
| `Ellipse` | `Ellipse` |
| `Polygon` | `Polygon` |
| `Path` | `Curve` |
| `Text`（艺术字与段落文本） | `Text` |
| `Group` | `Group` |
| `ClipFrame` | `ClipFrame` |
| `Bitmap` | `Bitmap` |
| 其余（`Table`、`SymbolInstance` 及未来新增类型） | `Other` |

- `Other` 会把表格、符号实例等归为一类（与 `snapshot` 对界面展示的口径一致），这是已知的粗粒度边界。
- 组/剪切框按"容器代表内容"处理：
  - 参考对象是组时，结果列出所有可选的组（含嵌套在其它容器里的组），但外层已列出的组内部的组不再重复列出；
  - 参考对象本身嵌套在同类的组/剪切框里时，外层的同类容器被略去，则参考对象被列出，它内部的同类容器不再单独列出；
  - 矩形/椭圆/文本等叶子对象不受容器省略影响，组内的同类叶子照常命中。
- 参考对象不可选时返回空。

## 4. 边界行为汇总

| 场景 | 行为 |
|---|---|
| 参考对象 id 不存在 | 四个函数均返回空 `Vec` |
| 参考对象被锁定 / 隐藏 | 返回空（即使它自身"等于"自己） |
| 参考对象位于隐藏/锁定图层 | 返回空 |
| 参考对象位于隐藏/锁定的组/剪切框内 | 返回空 |
| 参考对象是持有锁定对象的组/剪切框 | 返回空 |
| 参考对象在其它页面 | 返回空，且不会搜索其它页面 |
| `same_fill_color` 参考对象是组/剪切框 | 返回空 |
| `same_font_size` 参考对象不是文本 / 无 span / 无有限字号 | 返回空 |
| 候选对象被锁定 / 隐藏 / 在隐藏或锁定分支内 | 从结果中排除 |
| 候选对象持有锁定对象（组/剪切框） | 不作为候选，其未锁定子对象仍可命中 |
| 容器与其内容同时满足条件 | 只列容器（同一类容器嵌套时列最外层的一个，参考对象所在链例外：列参考对象、略去其容器） |
| 隐藏/锁定的图层 | 整层不参与 |
| 当前页无任何其他命中 | 返回只含参考对象的 `Vec`（参考有效时）或空（参考无效时） |
| 调用后的文档 / 选区 / 历史 | 完全不变（只读，`&App`） |

## 5. 测试覆盖

`apps/tracedraw/src/assistant/smart_select.rs` 末尾 `#[cfg(test)] mod tests`，全部用 `App::headless()` 构造：

- `same_fill_color_matches_equal_solid_fills_only`：同色纯色命中（矩形/椭圆跨形状）、异色/无填充不命中、锁定/隐藏/不存在参考为空、忽略选区、只读不改文档/修订号/脏标记。
- `gradients_and_unfilled_objects_compare_only_with_the_same_fill`：相同渐变命中、不同渐变不命中、纯色等于渐变色标也不命中、`Fill::None` 互相匹配。
- `fill_skips_containers_but_matches_leaves_inside_them`：嵌套组内叶子正常命中，组本身不命中且不能作参考。
- `same_font_size_uses_the_largest_span_within_a_tolerance`：多 span 取最大字号；`24.005`、`24.01` 命中，`24.03`、`12.0` 不命中；非文本/空 spans/NaN 字号/锁定/隐藏参考为空。
- `same_layer_lists_the_selectable_objects_of_that_layer_only`：两层文档各自命中；顶层参考、组参考与嵌套参考（组内子对象）的结果；嵌套参考包含自身、略去其组。
- `locked_hidden_and_unselectable_objects_are_never_listed`：锁定叶子、隐藏叶子、持有锁定子对象的组、锁定子对象、隐藏/锁定图层；嵌套参考组内结果；`SmartSelectCondition::ALL` 一致性。
- `another_page_is_never_searched`：跨页不搜索；其它页对象作参考为空。
- `same_kind_matches_the_kind_of_the_reference_across_groups`：矩形/椭圆/文本/组在组内外命中、嵌套矩形纳入。
- `same_kind_lists_a_matched_container_once_in_place_of_its_contents`：嵌套组只列外层；参考为内层组时略去外层、列出内层；叶子参考列全部同类叶子。
- `clip_frames_are_seen_through_their_contents_not_their_frame`：手工 `Command::AddShape` 构造剪切框，验证内容可命中、`frame` 内部形状不算候选、同图层/同类/同色行为一致。

验证方式（按项目规则未在本地运行 `cargo build/test/clippy`）：`rustfmt --edition 2021 --emit stdout apps/tracedraw/src/assistant/smart_select.rs > /dev/null` 通过；`rustfmt` 格式化后无差异。

## 6. 后续接入

### 6.1 模块注册

在 `apps/tracedraw/src/assistant/mod.rs` 的模块声明区，按字母顺序加在 `pub mod sequence;` 与 `pub mod snapshot;` 之间：

```rust
pub mod smart_select;
```

（可选：在 `mod.rs` 顶部 `//!` 说明中补一句 `smart_select` 的职责。）

### 6.2 面板 / 命令接入建议

1. **参考对象**：面板取当前选区的主对象 id（如 `app.selection.first().copied()`，或产品定义的目标对象），调用 `SmartSelectCondition::matching` 或对应的 `same_*`；无选区时不调用并禁用按钮。不要直接拿 `app.selected_rc()` 的索引当 id，对象 id 以 `ShapeId` 为准。
2. **预览**：`Vec<ShapeId>` 可直接高亮/列出计数；重复执行结果确定（同文档、同参考、同条件）。
3. **应用选区**：结果已保证不含"容器 + 其后代"的组合，可直接交给一次性选区历史步骤（参考 `select_similar.rs` 的 `SelectionStep` / `App::selection_command`），使选区变化可撤销且不把文档标脏，不改文档修订号。若当前处于剪切框内容编辑态，可按 `select_same.rs` 的做法再用 `outside_clip_edit` 过滤。
4. **多参考对象（可选扩展）**：本模块一次只接受一个参考对象；若要支持"以多个选中对象为参考"，由调用方对每个参考调用后按文档顺序做并集去重即可，无需改本模块。
5. **命令（可选扩展）**：如后续要进 `Command`/脚本接口，可复用这四个纯函数作为查询实现（参考 core `Command::SelectSame` 只读查询、不进撤销历史的模式），本次不新增。
6. **界面文案**：本次未改 i18n 文件；接入面板时再补 `assistant.smart_select_*` 相应语言的键（`SmartSelectCondition` 目前只带 `ALL` 与 `matching`，未内置文案 key）。

### 6.3 明确未包含

- 界面面板、菜单项、快捷键、i18n 文案。
- 颜色容差 / 感知近似色 / 渐变按色标比较（core `Select Same` 的 `color_tolerance`、`gradient_colors` 能力未引入；需要时由调用方改用 `select_same::matching_ids`）。
- 箭头/维度的"同尺寸"、同描边、同透明度等其它条件。
- 多参考并集与跨页选区。
