# E11 方寸助手快捷指令预设（GitHub Issue #181）

分支：`feat/e11-quick-presets`（基于最新 `origin/main` 83ea04e）
范围：`apps/tracedraw/src/assistant/presets.rs`（新增）、`assistant/mod.rs`、`assistant/panel_input.rs`、`settings.rs`、`ui/assistant_docker.rs`、`ui/btn_icons.rs`、24 个语言包新增 `preset.*` 段、`docs/features.md`。

## 目标

在方寸助手面板增加快捷指令预设区：内置常用指令（「上移 3 毫米」「字号增加 20%」等），支持保存当前指令为预设、分类、导入导出 JSON；预设只保存在本机，字段校验与大小上限齐全；坏数据整份拒绝且不改动已保存的预设；点击预设只填入输入框，不提交、不应用、不绕过预览确认。

## 数据模型与校验（`assistant/presets.rs`）

- `Preset { name, category, instruction }`：用户保存的预设，存入 `Settings.assistant_presets`（`settings.json` 或浏览器本地存储），只在本机；默认设置不写出该字段，旧设置文件读出为空列表，恢复默认设置（`reset_keeping_history`）保留预设。
- 内置预设 `BUILTINS`（5 条，不写入设置、不导出）：`上移 3 毫米`、`下移 3 毫米`、`字号增加 20%`、`字号减小 20%`、`上移 3 毫米，字号增加 20%`；名称与分类走语言包键，指令保持本地解析器可解析的中文原文，单元测试逐条调用 `intent::parse_all` 确认。
- 字段上限：名称 40 字符（去首尾空白后按字符计），分类 24 字符（可为空，空分类显示为默认「自定义」），指令 2048 字节（与输入框模板上限 `MAX_TEMPLATE_LEN` 一致）；名称、分类、指令均拒绝控制字符（换行、制表符等），空名称、空指令拒绝。
- 列表上限：用户预设最多 64 条（`MAX_CUSTOM_PRESETS`）；同名（去首尾空白比较）保存为替换，满额时仍可替换、不可新增。
- 导出格式：`{ "version": 1, "presets": [ { "name": ..., "category": ..., "instruction": ... } ] }`，只导出用户预设；导出前逐条校验并拒绝空列表、非法字段、重名和超过 64 KB 的结果。
- 导入校验：字节数上限 64 KB（`MAX_IMPORT_BYTES`，解析前先判）；JSON 形状不符、未知字段、缺少字段、版本不是 1、空列表、超过 64 条、文件内重名、任一条字段非法都整份拒绝；通过后按名称合并（同名替换、其余新增），合并后超过 64 条同样拒绝，已保存列表保持不变。
- 点击预设：`use_preset` / `use_builtin` 只把指令写入 `assistant_panel.input`，清掉旧的输入状态提示并重置输入法组词；不调用 `panel_input::submit`，不进入应用步骤，用户仍需提交并确认预览。

## 面板界面（`ui/assistant_docker.rs` 的 `preset_section`）

- 位置：指令区下方、选区列表上方。
- 保存行：预设名称输入框、分类输入框（可选）与「保存当前指令」按钮；保存/替换、字段错误都会在预设区下方显示说明；成功与删除后立即 `save_settings()`。
- 分类筛选：`全部` + 内置分类（移动、字号、组合）+ 用户分类（按首次出现顺序，空分类归入「自定义」）；选中的分类不存在时自动回到 `全部`。
- 预设列表：内置预设与用户预设各占一行，按钮显示名称，右侧显示将填入的指令原文；用户预设行带「删除」按钮；当前分类下没有预设时显示空列表说明。
- 导入/导出：「导入预设...」读取 JSON 文件并按上述规则合并；「导出预设...」写出用户预设 JSON；没有用户预设时导出按钮禁用；读写失败显示对应错误说明。
- 所有新增按钮都通过 `Ib` 带图标（`ui/btn_icons.rs` 的 `exact` 映射）：保存 `Action(Save)`、导入 `Action(Import)`、导出 `Action(Export)`、删除 `B(Minus)`、预设项 `B(Pencil)`、分类筛选 `B(List)` / `B(Folder)`、内置预设移动 `ArrowUp` / `ArrowDown`、字号 `Grow` / `Minus`、组合 `Play`。
- 文件对话框与读写全部走 `crate::files::Dialog` / `read_to_string` / `write`，不直接调用 `rfd` 或 `std::fs`，桌面与网页版都可用。
- 新增 `preset.*` 键 43 个，在 24 个语言包中同步（zh-CN / zh-TW 为中文，其余 22 个为英文源文本）；每个语言包只在最后一个 `assistant.*` 键后新增 `preset.*` 段，不改其它段落。

## 测试

新增测试（均为离线单元/交互测试）：

- `assistant::presets::tests`：
  - `the_builtin_instructions_are_parsed_by_the_local_assistant`
  - `every_builtin_has_its_own_id_name_key_and_category`
  - `a_valid_preset_normalizes_whitespace_and_keeps_its_fields`
  - `bad_fields_are_refused_at_their_exact_limits`（名称/分类按字符计、指令按字节计、控制字符）
  - `saving_adds_replaces_and_stops_at_the_list_limit`
  - `the_list_limit_is_enforced_and_replacing_at_the_limit_still_works`
  - `removing_a_preset_returns_its_name_and_a_missing_one_is_none`
  - `export_and_import_round_trip_and_keep_the_version`
  - `export_refuses_an_empty_or_invalid_list_instead_of_writing_it`
  - `broken_files_are_refused_without_a_partial_import`（非 JSON、错误形状、未知字段、缺少字段、版本不符、空列表、超条数、重名、坏行、超大文件）
  - `merging_counts_new_and_replaced_and_never_exceeds_the_limit`（失败时列表不变）
  - `categories_list_builtin_first_then_saved_and_include_the_custom_default`
  - `the_filter_keeps_only_the_chosen_category_and_none_shows_all`
  - `using_a_preset_only_fills_the_instruction_box`
- `settings::tests::assistant_presets_are_kept_on_reset_and_round_trip_in_json`：旧设置默认空列表、默认不写出空字段、JSON 往返、恢复默认设置保留预设。
- `ui::assistant_docker::render_tests`：
  - `the_preset_section_lists_saves_filters_and_deletes_presets`：面板画出预设区、内置名称与指令、保存后的自定义预设与提示、按「字号」分类筛选隐藏移动类预设、恢复「全部」、删除与提示。
  - `choosing_a_preset_fills_the_box_and_keeps_the_preview_confirmation`：选择预设只填输入框，文档与修订号不变；提交后只生成预览，仍需用户确认应用。

已有测试未删除、未修改。

## 验证命令与实际结果

本机未安装 Rust 工具链，未在本地运行 `cargo test` / `cargo clippy` / wasm 构建（按项目约定以云端 CI 为准）。

本地已执行的静态检查：

- `git diff --check`：通过。
- `python3 scripts/ci/check_lang_keys.py`：通过，`OK: no new problem.`（`uk.toml` 的 3 条 baseline warning 为既有问题）。
- 24 个语言包各新增 43 个 `preset.*` 键（`git diff --stat -- apps/tracedraw/lang`：24 files changed, 1032 insertions(+)），无其它行改动。
- 人工核对：非测试代码未使用 `unwrap` / `expect` / `panic!`；界面文件未新增 `rfd` / `std::fs` 调用。

云端待验证（PR 检查）：`cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`merged-work`、`fangcun-web.yml` 网页版构建。

## 未验证项

- 桌面与网页版实机点击截图：待云端构建后补充预设区（保存、分类筛选、导入导出、删除）截图。
- 文件对话框在桌面与浏览器的实际导入导出交互（逻辑与校验已由单元测试覆盖，对话框本身未在实机点选）。
- 21 个小语种的语言措辞（沿用英文源文本）。

## 回退方法

回退本 PR 的提交即可恢复原状：删除 `assistant/presets.rs`、`assistant/mod.rs` 的模块声明、`panel_input.rs` 的 4 个预设字段、`settings.rs` 的 `assistant_presets` 字段与默认值、`assistant_docker.rs` 的 `preset_section` 及两处调用、`btn_icons.rs` 的 `preset.*` 图标映射、24 个语言包的 `preset.*` 段与 `docs/features.md` 对应行。`assistant_presets` 为空列表时不影响旧设置与文档；已保存的预设字段回退后被忽略，无数据迁移。

## 分工说明

E11（#181）由 Qoder 负责，分支 `feat/e11-quick-presets`；只改助手预设区和设置中的 `assistant_presets` 字段，未触碰 Codex 负责的 #186、#187、#189、#190、#192、#198、#201、#213、#214、#232、#183、#191、#202、#203，也未触碰 #238 的 AI 面板与 aigen.* / conn / history / plugin / select / 快捷键 / 吸管段落。共享语言包仅新增独立的 `preset.*` 段。
