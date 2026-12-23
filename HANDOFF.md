# HANDOFF - 方寸设计套件（TraceDraw fork）

## 基线与进度

- 规格：`docs/fangcun/DesignSuite-v1.1.md`
- 任务表：`docs/fangcun/DesignTasks-v1.1.csv`（130 项，状态列维护）
- 长期路线图：`docs/fangcun/ROADMAP.md`（13 阶段全量计划、依赖、阻塞项）
- 进度报告：`docs/fangcun/reports/progress-01.html`、`progress-02.html`、`progress-03.html`、`progress-04.html`
- 上游：https://github.com/tracedraw/tracedraw
- 基线提交：`9795a6812705190a909c7eddc38ef402b6cb8165`（v0.62.0）
- 开发分支：`fangcun-dev`（本地提交，未推送）
- 公开仓库：https://github.com/mxl2498/fangcun-draw （公开分支 `main`，协作者 `liaoyouyue` 已受邀）
- 工具链：rustc 1.99.1 / cargo 1.99.1 / Windows 10.0.26300 x64
- 已完成：A01、A02、A03、A04、**A05**；**A06 目标守卫（REVIEW，待云端 CI 验证）**；品牌替换完成；**UI 设计系统层完成**
- 当前任务：**A06 目标守卫**（REVIEW：代码与 17 项测试已写好，由 GitHub Actions 云端 CI 编译并验证后转 DONE）
- 下一任务：A07 精确移动（依赖 A06 转 DONE）

## 全阶段进度（13 阶段 / 130 项）

| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |
|---|---|---|---|---|
| A 原生接入与可回退编辑 | 0.1 | 10 | 5 | 5 |
| B 从指令到可交付校样 | 0.1 | 10 | 0 | 10 |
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
| **合计** | | **130** | **5** | **125** |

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

## A06 目标守卫（REVIEW）与云端验证（2026-12-23）

- 新增 `apps/tracedraw/src/assistant/guard.rs`：`GuardReason` 8 类原因（空选、对象锁定、图层锁定、对象隐藏、图层隐藏、源文件只读、组内成员、剪裁框成员）+ `GuardPolicy`（组/剪裁成员默认 Block，permissive 时降为 Warn）+ `GuardReport::can_apply`（空选拒绝且绝不自动扩到整页；只读或任一对象阻断则整批拒绝，绝不静默丢对象只做剩余子集，对应 T03）。
- App 桥接 `check_app` 走 `selected_rc()`、`layers_for_page`（含母版层）、`doc.ancestors` 判断组/剪裁祖先，`layer_holding` 递归找到所在图层；只读由源文件磁盘只读位判断。
- 面板 `ui/assistant_docker.rs` 新增「可编辑性检查」区块（最多列 8 个阻断对象及具体原因，超出用 `assistant.guard_more` 提示）。
- 测试：新增 17 项（guard 纯逻辑与文件权限 8 项、App headless 命令场景 6 项、面板无头渲染 3 项）。
- 语言包：实际共 24 个语言包，12 个新键已补齐（zh-CN/zh-TW 用繁简中文，其余用英文源文本）。
- 验证方式：按用户规则不在本机编译；由 GitHub Actions 云端 CI 编译并运行全部测试，通过后 CSV 状态由 REVIEW 改为 DONE 并补面板实机截图。
- 上游同步（已完成）：PR #10 已将上游 TraceDraw 0.63.0 及后续修复（基线 9795a681 → bb52b0e，37 提交）合入公开 `main`（合并提交 `50483af`）；发版品牌改方寸由 PR #11 完成。

## 剩余风险 / 备注

- 上游为 egui/eframe 原生 Rust 桌面应用；旧 MCP 插件（Tauri 工具箱）需在 fork 内用原生模块重做，保留原 MCP 入口。
- `cargo clippy --workspace -D warnings` 在 `crates/core` 有 11 处上游既有报错（deprecated `fetch_update`、`chunks_exact` 等），本机 rustc 1.99.1 比上游 CI 的 1.97.0 严；本次改动的 `apps/tracedraw` 文件零告警。后续任务需按上游规则用固定工具链复核。
- 基线测试并非全绿（见 `docs/fangcun/a01-baseline.md`），"通过"需相对基线对比。
- 真实模型/生图/超分服务联测与真人验收（U10/R10/P09）待用户授权。
- UI 后续分区精修（框架、面板体系、对话框、图标）尚未开始，设计系统层已就位。
