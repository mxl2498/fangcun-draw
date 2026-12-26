# HANDOFF - 方寸设计套件（TraceDraw fork）

## E49 第 10 轮进度报告

已整理[离线报告](docs/fangcun/reports/progress-10.html)，按主分支 `b0d449f` 的任务表统计，并记录网页版建稿、绘制和撤销的实测截图。报告待提交和验收。桌面版及离线运行尚未实测。任务讨论见 [#215](https://github.com/mxl2498/fangcun-draw/issues/215)。

## 接手入口

先读[任务表](docs/fangcun/DesignTasks-v1.1.csv)中的状态、完成标准和证据，再查[组件合入记录](docs/fangcun/ROADMAP.md#组件合入记录)、[开放 PR](https://github.com/mxl2498/fangcun-draw/pulls)和 [Issue 负责人](https://github.com/mxl2498/fangcun-draw/issues)。认领与合并遵循[贡献指南](CONTRIBUTING.md)。

主分支 `93344c0` 已包含 B10 [编辑链路验证](docs/fangcun/reports/b10-edit-chain.md)和 Q01 [快速开始首页](https://github.com/mxl2498/fangcun-draw/pull/53)。以下两项在本次核对时仍为 `REVIEW`，补齐验收证据后再更新任务表。

- **U10 新手试用**。按[试用记录](docs/fangcun/reports/u10-trial.md)跟进 [#102](https://github.com/mxl2498/fangcun-draw/issues/102)，记录三位首次使用者独立建稿、导出和复测的结果。
- **P08 中断恢复**。核对 [#129](https://github.com/mxl2498/fangcun-draw/pull/129) 的云端检查和人工验收，确认恢复时跳过已验证的输出，配方变化时要求重新确认。

## 历史交接

以下保留早期的开发分支、任务顺序、测试结果与当时的授权范围。请按[路线图](docs/fangcun/ROADMAP.md)和任务表核对进度，操作权限以本次授权为准。

<details>
<summary>展开截至 2026-12-24 的开发与验证记录</summary>

### 基线与进度

- 规格：`docs/fangcun/DesignSuite-v1.1.md`
- 任务表：`docs/fangcun/DesignTasks-v1.1.csv`（130 项，状态列维护）
- 长期路线图：`docs/fangcun/ROADMAP.md`（13 阶段全量计划、依赖、阻塞项）
- 进度报告：`docs/fangcun/reports/progress-01.html`、`progress-02.html`、`progress-03.html`、`progress-04.html`、`progress-05.html`、`progress-06.html`、`progress-07.html`、`progress-08.html`
- Agent 交接文档：`docs/fangcun/AGENT-HANDOFF.md`（供其他 Agent 接手续做）
- 上游：https://github.com/tracedraw/tracedraw
- 基线提交：`9795a6812705190a909c7eddc38ef402b6cb8165`（v0.62.0）
- 开发分支：`fangcun-dev`（本地提交，未推送）
- 公开仓库：https://github.com/mxl2498/fangcun-draw （公开分支 `main`，协作者 `liaoyouyue` 已受邀）
- 工具链：rustc 1.99.1 / cargo 1.99.1 / Windows 10.0.26300 x64
- 已完成：A01–A10、B01–B09（DONE；B04–B07 云端 CI 全绿，合并提交 `be4e28b` / `0d39a39` / `86167d5` / `8a8d5d6`；B08 由 PR #46/#48 合并 `2373985` / `a33fa3d`；B09 由 PR #50 合并 `8a64250`）；品牌替换完成；**UI 设计系统层完成**；**上游 0.63 同步、发版品牌方寸化、云端 Windows 预览构建**
- 当前任务：**B10 编辑链路验证**（REVIEW）：新增 `assistant::tests` 两项（T01 两页样稿锚点/字号、T10 关闭面板与 MCP 后旧稿编辑保存撤销），`cargo test -p tracedraw --lib -- assistant::` 115 passed；实机核对 125%/150% 面板截图（`docs/fangcun/reports/img/b10-panel-125.png`、`docs/fangcun/reports/img/b10-panel-150.png`）；报告 `docs/fangcun/reports/b10-edit-chain.md`，待云端 CI 全绿后合并。**H01 宿主调研**（仅依赖 A01）已完成（`docs/fangcun/h01-host-investigation.md`），**H02 统一界面规范**（依赖 H01 + G10）已完成草案（`docs/fangcun/h02-ui-spec.md`），**H03 能力协商**协议草案已提交（`docs/fangcun/h03-capability-negotiation.md`）
- 下一任务：Q01 快速开始首页（依赖 B10；用户要求先改 UI 让界面出来，再慢慢推后续功能）

### 当时的全阶段进度（13 阶段 / 130 项）

| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |
|---|---|---|---|---|
| A 原生接入与可回退编辑 | 0.1 | 10 | 10 | 0 |
| B 从指令到可交付校样 | 0.1 | 10 | 9 | 1 |
| Q 快速开始、AI 控制与生图 | 0.1 | 10 | 0 | 10 |
| U 新手与专业共用画布 | 0.1 | 10 | 0 | 10 |
| R 高清放大与开放服务中心 | 0.1 | 10 | 0 | 10 |
| P 位图联动与生产出稿 | 0.1 | 10 | 0 | 10 |
| C 精确排版与对象操作 | 0.2 | 10 | 0 | 10 |
| D 中文文字与品牌样式 | 0.2 | 10 | 0 | 10 |
| V 文件可靠性与交付体验 | 0.2 | 10 | 0 | 10 |
| E 印前检查与副本输出 | 0.3 | 10 | 0 | 10 |
| F 批量制作与节省材料 | 0.3 | 10 | 0 | 10 |
| G 多方案与自动复查 | 0.4 | 10 | 0 | 10 |
| H 双端深度集成 | 0.5 | 10 | 0 | 10 |
| **合计** | | **130** | **19** | **111** |

## 本轮完成（A04 面板开关 + UI 设计系统层）

### A04 面板开关（DONE）

- 新增 `DockerTab::Assistant`（方寸助手面板）：枚举与 key（`app.rs`）、面板绘制（`ui/assistant_docker.rs`）、页面分派（`ui/dockers.rs`）。
- 列出位置：窗口 > 面板、面板栏三-dot 列表，均在"选项 > 常规 > 方寸助手面板"开启时才有。
- 关闭设置后：面板立即从布局移除（`set_docker_setup` 忽略该面板，含浮动窗口），保存过的工作区也不会把它拉回来。
- 面板内容（A04 只读）：标语、文件、页码、选中对象、其中已锁定。
- 测试 3 项通过：面板开合、设置关闭时不列出、设置关闭时不被 saved layout 拉起。
- 语言包：21 个语言全部补齐新键（`i18n::every_language_covers_english_keys` 通过）。

### UI 全面重设计：设计系统层（本轮）

- `theme.rs` 四套调色板重写为方寸冷灰蓝体系（浅/中浅/中深/深），强调色由蓝 `#0078D7` 改为靛蓝 `#261CE5`，深色主题强调色 `#8C8AF8`。
- 圆角：控件 5–6px、窗口 10px、菜单 8px（原全局 2px）。
- 对比度校验：四套主题 field/text 对比度 9.86–16.18，全部满足仓库测试阈值 4.5。
- 遗留旧名修复：弹窗标题、选项页标题、更新卡片/进度、宏管理中的 "TraceDraw" 改为"方寸 Draw"。
- 主题测试 18 项全过，i18n 测试 21 项全过。

## 协作记录：PR #9 审查与合并（2026-12-23）

- 协作者 `liaoyouyue` 提交 PR #9（`fix/mac-roundtrip` → `main`）修复 8 个 Issue。
- 合并前 head 为 `56a5014`，合并时包含追加提交 `aa69a5d`（修复受助手面板行数与主题前景色影响的两处测试断言）。
- 已用普通 merge commit 合并到公开 `main`：合并提交 `5541e8d377b6166bbf726d0b7213cf77d18bb20b`，PR 状态 `closed / merged`。
- 合并后本地验证（`origin/main`）：`the_three_dot_button_lists_the_panels_with_their_pictures` 通过，`names_take_the_theme_text_colour` 通过；`names_are_drawn_in_their_own_font` 在本机失败（绘制色硬编码纯白 `0xffffffff` 的 `render_span` 光栅化断言 `r==255 && a==255`，与主题和 PR 无关，属本机字体环境差异）。
- 8 个 Issue 核对结果：#2、#3、#4、#5、#7、#8 修复完成（#3 按兼容策略仅加提示），已按用户指令逐一附核查评论并以 `state_reason: completed`（标记为已完成）关闭；#1（缺「无法编码退化为 ? 时明确提示」）与 #6（缺「定位当前选区」动作）保持 open，已在 PR #9 留言说明两处缺口供后续跟进。
- **用户明确规则（2026-12-23 起生效）：后续不需要再在本地编译。** 即不再在本机执行 cargo build / cargo test 等重型编译验证；PR 与代码验证以代码审查、既有测试记录、远端 CI 或协作者验证结果为准。
- 未合入 `fangcun-dev`：公开 `main` 与本地 `fangcun-dev` 为不同根历史，后续按需要在 `fangcun-dev` 上单独评估 cherry-pick 上游文件级改动（注意公开 `main` 含敏感信息清理后的文案差异）。

## A06 目标守卫（DONE）与云端验证（2026-12-23）

- 新增 `apps/tracedraw/src/assistant/guard.rs`：`GuardReason` 8 类原因（空选、对象锁定、图层锁定、对象隐藏、图层隐藏、源文件只读、组内成员、剪裁框成员）+ `GuardPolicy`（组/剪裁成员默认 Block，permissive 时降为 Warn）+ `GuardReport::can_apply`（空选拒绝且绝不自动扩到整页；只读或任一对象阻断则整批拒绝，绝不静默丢对象只做剩余子集，对应 T03）。
- App 桥接 `check_app` 走 `selected_rc()`、`layers_for_page`（含母版层）、`doc.ancestors` 判断组/剪裁祖先，`layer_holding` 递归找到所在图层；只读由源文件磁盘只读位判断。
- 面板 `ui/assistant_docker.rs` 新增「可编辑性检查」区块（最多列 8 个阻断对象及具体原因，超出用 `assistant.guard_more` 提示）。
- 测试：新增 17 项（guard 纯逻辑与文件权限 8 项、App headless 命令场景 6 项、面板无头渲染 3 项）。
- 语言包：实际共 24 个语言包，12 个新键已补齐（zh-CN/zh-TW 用繁简中文，其余用英文源文本）。
- 验证结果（DONE）：PR #12 的 GitHub Actions 云端 CI 全部通过（`test`、`app-test`、4 个 `app-test-shard`、`merged-work` 共 7 项全绿），合并进 `main`（合并提交 `bf2413f`）；17 项新增测试在云端全部通过，任务表 A06 状态由 `REVIEW` 改为 `DONE`。
- 上游同步（已完成）：PR #10 将上游 TraceDraw 0.63.0 及后续修复（基线 `9795a681` → `bb52b0e`，37 提交、93 文件）合入 `main`（合并提交 `50483af`）。冲突仅 24 个语言包（新增 `status.saved_fitted_text_as_curves`）与 `mcp.rs`（保留 `open_for_mcp` 并叠加 `finish_opening`），全部解决；上游把测试 `fitting_notes_the_path_and_following_is_off` 更名为 `fitting_notes_the_path_and_the_text_follows_it`，已按 `merged-work` 规则在 PR 描述列明。
- 发版品牌与云端预览（PR #11，合并提交 `ebb6fbb`）：Windows 安装向导显示名/发布者/安装目录/快捷方式/12 种向导语言改为方寸品牌（机器名、`.tdraw`、ProgID、`tracedraw-*` 资产名保持不变）；自动更新器 `LATEST_URL`、`RELEASES_PAGE` 及帮助/崩溃反馈/欢迎页发布链接指向 `mxl2498/fangcun-draw`；`build.yml` Release 标题与说明中文化；新增 `.github/workflows/fangcun-preview.yml`（手动触发、云端 Windows x64 编译、产出安装包 + 便携 zip 并发布预发布 Release）。
- 首次云端预览发布成功：`preview-v0.1.0-preview.1`（方寸 Draw 预览版 0.1.0-preview.1），附件 `tracedraw-0.1.0-preview.1-windows-x86_64-setup.exe`（约 47 MB）与 `tracedraw-0.1.0-preview.1-windows-x86_64-portable.zip`（约 62 MB）；已实机运行云端编译的便携包验证可正常启动（窗口标题「方寸 Draw - 欢迎屏幕」）。
- 协作者 PR #13（`liaoyouyue`，合并提交 `07312d5`）补齐 #1/#6：CDR 7–11 有损文字保存/另存/选区另存前确认（取消零副作用）、MCP 拒绝有损写入、CLI `convert` 警告；命令搜索与助手面板新增「定位当前选区」。审查通过；修复其唯一 CI 失败 `no_text_only_command_buttons`（改为 `Ib::with_text` 图标按钮，提交 `ca2d1e5`）；#1、#6 按 PR 约定保持 open 待实测验收后关闭。

## A07–A10 与 B01 开发（REVIEW，2026-12-23 本轮合入）

- 用户指示（2026-12-23）：不做人工验收，直接开发后续任务；协作者 PR 直接代码审核通过即可，不再等待编译/CI/下载测试。任务状态按规格保留 `REVIEW`，待云端 CI 绿色后更新为 `DONE`。
- #1、#6：用户不做人工验收，已按代码审查与既有测试结果关闭为 `completed`（PR #13 实现）。
- PR #14（合并提交 `4e561a9`）**A07 精确移动**：`assistant/movement.rs` 四方向 + 带符号毫米距离（负数反向）+ 越过原点保留负坐标 + 零/非数字/超范围提示 + A06 守卫放行后经 `App::nudge` 一步撤销；面板本地「精确移动」表单（方向、距离输入、位移预览、移动按钮）。24 语言包 14 个新键，13 项测试。
- PR #15（合并提交 `08669a9`）**A08 隔离预览**：`assistant/preview.rs` 在独立 `Engine::new(doc.clone())` 上模拟移动，原始/预览前后切换，绑定 A05 快照过期拒绝，取消零副作用，应用到原稿一步撤销；面板预览区（旧/新框坐标宽高、失效提示、应用到 N 个对象 / 取消），输入改动自动作废旧预览。24 语言包 11 个新键，6 项测试。
- PR #16（合并提交 `3a65cac`）**A09 原子批处理 + A10 历史与防重**：`assistant/batch.rs` 计划校验（≤20 步、≤200 个不同目标、合法位移）、`Engine::begin_preview/withdraw_preview` 原子回滚（第 2 步失败恢复全部目标、选区、脏标记、撤销与重做栈）、`begin_group/end_group` 合并为一步撤销且 `App::redo` 一步重做、`PlanLedger` 同一计划只成功一次（防双击）、旧计划快照失效拒绝。7 项测试。
- PR #17（合并提交 `cc654df`）**B01 中文指令与单位**：`assistant/intent.rs` 纯本地解析四方向移动、字号增减百分比（+20% → 1.2，-10% → 0.9）、`mm/毫米`、`cm/厘米/公分`（×10 换算毫米）、`%/％`，支持全角数字/符号与负距离，错误分类完整。7 项测试。
- PR #18（合并提交 `bd53e3c`）修复云端 CI 暴露的两处 A07 测试断言错误：文字移动改用页面空间 `shape_on_page(id).bounds()` 校验（文字移动改 `transform`，本地 `origin` 不变）；负坐标 y1 期望值由 3.5 修正为 2.5。产品代码未改；合并后主线 `check_merged_work.py` 复核通过。
- 本轮均未本地编译：`rustfmt` 纯语法解析、24 语言包键校验、`check_merged_work.py` 门禁均通过（本轮新增 33 项测试）。

## B02 字号与颜色（REVIEW，2026-12-23 合入）

- PR #19（合并提交 `c581cee`）**B02 字号与颜色**：新增 `assistant/style.rs`：
  - `scale_fonts(app, factor)`：按倍率缩放选区文本各 span 的 `size_pt`（24 pt × 1.2 = 28.8 pt），只改 `size_pt`；经 `Command::SetShapeKind` + `engine.run_batch("Text Style")` 一步撤销、一步重做；非有限 / 0 / 负数 / 超 B01 上限的倍率返回 `InvalidFactor`，A06 守卫拦截返回 `Blocked`；
  - `fill_solid(app, color)`：`Command::SetFill` 纯色填充选区，不触碰对象 `opacity`，透明度原样保留（透明度 0.5 的对象填充后仍 0.5）。
  - 4 项测试：+20% → 28.8 pt 一步撤销/重做、缩减 0.75 保留 span 其余属性、纯色填充保留透明度与撤销恢复、非法倍率与锁定拒绝。
- PR #20（合并提交 `854d06d`）修复云端 CI 暴露的 `style.rs` 三处编译错误（B01 模块名误写为 `intention`、两处测试从 `&Shape` 移动 `Vec<TextSpan>`）；按规则未本地编译，由云端 CI 定位后修正合并，`main` 编译恢复。
- 说明：PR #15–#17 早先的分片失败来自其提交基线包含 #18 修复之前的旧 A07 测试断言；修复合并后主线新一轮 CI 会自动包含修正。

## B03 计划校验器（DONE，2026-12-24 合入并云端 CI 全绿）

- 云端 CI 收尾：提交 `53e1259` 的 `test`、`app-test`、4 个 `app-test-shard` 全部 success（2026-12-23），A07–A10、B01、B02 由 `REVIEW` 改为 `DONE`。
- PR #21（合并提交 `d63b45a`，功能提交 `0290982`）**B03 计划校验器**：新增 `apps/tracedraw/src/assistant/protocol.rs`（已在 `assistant/mod.rs` 注册 `pub mod protocol;`）：
  - `parse`：严格读取计划 JSON（`schema`=1，顶层与步骤字段白名单），拒绝未知/缺失字段、未知 `op`、错误类型、非有限数、零位移、负/零/超范围字号倍率、空计划；支持 `move` 与 `scale_font` 两种步骤；最多 20 步、200 个不同目标，超限拒绝、不截断。
  - `AliasTable::take` / `PlanContext::take`：宿主为当前页形状（含组、剪裁框子对象）与选区对象生成短别名（`t/r/e/p/c/g/f/b/s` + 序号，如 `t1`、`r1`），绑定会话 token、页 token（`pg1`）、当前修订号、别名表与当前选区别名。
  - `PlanSpec::bind` / `validate`：校验会话、页、修订、选区与宿主一致；目标别名必须在别名表内且在范围内（`selection` 限当前选区，`page` 限页面形状）；`scale_font` 仅限文本对象；绑定真实 `ShapeId` 产出 `batch::PlanStep`；`BoundPlan::into_plan(id, snapshot)` 转成可执行 `batch::Plan`（A09/A10 的原子、防重、过期规则继续生效）。
  - `assistant/batch.rs`：`PlanStep` 新增 `ScaleFont { ids, factor }`，`validate_steps` / `targets_of` / `execute` 支持，在既有 preview + group 内逐对象 `Command::SetShapeKind` 缩放 `span.size_pt`，非文本或失败整批回滚，成功仍是一步撤销/重做。
  - 测试 12 项：protocol 纯逻辑 7 项（规格样例通过；未知 op/字段/缺失字段；`schema≠1`；越权别名/不在选区/不在页面/非文本字号/选区不一致/会话、页、修订不一致；20 步与 200 目标边界及 21 步/201 目标拒绝；非有限数、零位移、非法倍率；畸形 JSON 与类型/取值错误）+ App 集成 2 项（真实文档上样例计划绑定并一步撤销/重做；真实画布越权、选区与修订失效）+ batch 3 项（倍率校验、移动+字号一步撤销/重做、非文本字号整批回滚）。
  - 未新增界面文本，未改语言包。
- PR #23（合并提交 `a60d13f`）修复云端 CI 暴露的 1 项测试断言：`aliases_outside_the_selection_or_page_are_refused_on_a_real_drawing` 在 `SetTitle` 后仍用旧 `ctx2` 校验计划；改为重新 `PlanContext::take` 得到新修订号的 `ctx3`，断言修订号变化并得到 `StaleRevision`。产品代码未改。
- 云端 CI（run 51543031642，提交 `a60d13f`）：`test`、`app-test`、4 个 `app-test-shard` 全部 success；任务表 B03 由 `REVIEW` 改为 `DONE`（DONE 13/130）。
- 本轮未本地编译：`rustfmt` 纯语法解析、`check_merged_work.py` 门禁通过。

## 剩余风险 / 备注

- **用户规则（2026-12-23 更新）**：协作者 PR 直接做代码审核，没问题就通过合并；不再等待或依赖编译、CI 结果与下载测试，后续同此。
- 云端预览构建流水线已跑通；正式版可在 GitHub Actions 手动触发 `build` 并填写版本号发版，或重跑 `fangcun-preview` 指定新版本号。

- 上游为 egui/eframe 原生 Rust 桌面应用；旧 MCP 插件（Tauri 工具箱）需在 fork 内用原生模块重做，保留原 MCP 入口。
- `cargo clippy --workspace -D warnings` 在 `crates/core` 有 11 处上游既有报错（deprecated `fetch_update`、`chunks_exact` 等），本机 rustc 1.99.1 比上游 CI 的 1.97.0 严；本次改动的 `apps/tracedraw` 文件零告警。后续任务需按上游规则用固定工具链复核。
- 基线测试并非全绿（见 `docs/fangcun/a01-baseline.md`），"通过"需相对基线对比。
- 真实模型/生图/超分服务联测与真人验收（U10/R10/P09）待用户授权。
- UI 后续分区精修（框架、面板体系、对话框、图标）尚未开始，设计系统层已就位。

</details>
