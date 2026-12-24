# B10 编辑链路验证（首版回归集 T01–T10）

- 日期：2026-12-24
- 基线：`main` `8a64250`（PR #50，B09 另存校样已合入）
- 分支：`feat/b10-edit-chain-verification`
- 规格：`docs/fangcun/DesignSuite-v1.1.md` 第 437–455 行「首版必须通过的回归集」
- 环境：Windows 10.0.26300 x64，rustc/cargo 1.99.1；debug 构建 `D:\TraceDraw\tracedraw.exe`（由 `main` 等价代码编译，含 B08 面板与 B09 校样区）
- 样本：合成样稿，由无头测试现建（24 pt「标题」文本，锚点 (30, 40) mm；两页稿用 `App::add_page()` 加第二页同名标题；矩形与锁定对象按用例需要构造）。未使用真实客户文件。无头测试使用默认页面尺寸，位移按 mm、字号按 pt 计算，不依赖页面尺寸。

## 结果汇总

| 用例 | 结果 | 自动化证据（`cargo test -p tracedraw --lib -- assistant::`） | 说明 |
|---|---|---|---|
| T01 | 通过 | `assistant::tests::the_spec_title_edit_lands_on_its_anchor_and_leaves_page_two_alone`；`movement::tests::moving_a_title_up_three_millimetres_is_one_undo_step`；`style::tests::scaling_a_text_by_20_percent_gives_28_8_pt_in_one_undo_step`；`sequence::tests::a_move_then_font_scale_sentence_previews_each_step` | 24 pt 标题上移 3 mm + 字号 +20% → 锚点 (30, 37)、28.8 pt；第 2 页同名标题保持 (30, 40) / 24 pt |
| T02 | 通过 | `preview::tests::a_preview_leaves_the_document_history_and_save_state_alone`、`cancelling_a_preview_changes_nothing_else`、`applying_a_preview_moves_once_and_one_undo_restores` | 取消无历史，应用一步撤销，重做一致 |
| T03 | 通过 | `guard::tests::mixed_selection_with_one_locked_object_blocks_the_whole_batch`、`each_blocker_has_its_own_reason_and_layer_name`、`headless_empty_selection_is_reported_and_refused`；`batch::tests::blocked_targets_are_refused` | 混选锁定对象整批零修改并指明阻断对象/原因 |
| T04 | 通过 | `request::tests::an_edit_after_sending_makes_the_late_answer_stale`、`answers_for_another_session_page_or_drawing_are_refused`、`switching_documents_cancels_pending_requests`；`snapshot::tests::a_snapshot_does_not_hold_after_another_page`；`batch::tests::an_old_plan_is_refused_after_selection_or_drawing_changes` | 换页/换稿/手工改字号后过期响应被拒，不套到新选区 |
| T05 | 通过 | `batch::tests::a_plan_succeeds_only_once`、`a_failing_second_step_restores_targets_selection_dirty_and_history`；`request::tests::a_live_answer_applies_once_and_a_duplicate_is_refused` | 双击/重复回答只成功一次；第二步失败全量恢复（目标、选区、脏标记、历史） |
| T06 | 通过 | `protocol::tests::unknown_operations_and_fields_are_refused`、`targets_outside_the_snapshot_or_page_are_refused`、`oversized_plans_are_refused_not_truncated`、`malformed_plans_are_refused`、`aliases_outside_the_selection_or_page_are_refused_on_a_real_drawing`；`batch::tests::validation_refuses_empty_bad_and_oversized_plans` | 未知操作、超量步骤、伪造/越界 ID 一律校验拒绝；协议为纯 JSON 数据，不执行脚本、不读任意路径 |
| T07 | 通过（离线模拟） | `provider::tests::connection_errors_are_classified`、`secrets_never_show_in_debug_output_or_redacted_requests`；`outbound::tests::logs_and_previews_never_contain_the_key`；`request::tests::stop_cancels_the_request_and_its_late_answer_changes_nothing`；`input::tests::escape_dismisses_popup_before_cancelling_request` | 断网/超时/取消/密钥无效按分类处理，画布与本地动作不受影响，密钥不入日志；真实断网与真实无效密钥未实测（见下） |
| T08 | 通过 | `input::tests::ime_composition_or_confirmation_enter_does_not_submit`、`commit_after_enter_in_same_frame_cannot_submit`、`shift_enter_inserts_a_newline`、`escape_dismisses_popup_before_cancelling_request`、`focus_loss_restores_canvas_shortcuts_and_clears_composition`、`disabled_ime_does_not_leave_enter_blocked` | 实机 125% / 150% 截图核对：面板按钮可见可达，见 `img/b10-panel-125.png`、`img/b10-panel-150.png` |
| T09 | 通过 | `proof::tests::*`（6 项：当前页 PDF 且原文件哈希不变、拒绝已有文件与原文件、目录不可写失败不伪成功、建议名避重名、扩展名规范、欢迎页不导出）；`ui::assistant_docker::render_tests::the_proof_section_offers_a_copy_and_reports_the_unchanged_original`、`the_proof_section_explains_a_refused_copy` | 重名、原文件、不可写目录均明确失败提示、原文件 SHA-256 不变、无伪成功 |
| T10 | 通过（无头） | `assistant::tests::an_old_drawing_still_edits_saves_and_undoes_with_the_panel_and_mcp_off` | `assistant_panel=false` 且 `mcp_window=false`（MCP 仅由 `--mcp` / `--mcp-window` 启动，默认关闭）时：旧 `.tdraw` 打开、移动、撤销/重做、保存、重开、再编辑与撤销均正常 |

## 实机证据

- `docs/fangcun/reports/img/b10-panel-125.png`：125% 缩放下右侧方寸助手面板；指令框、精确移动、预览/移动按钮与底部「另存校样...」全部可见。
- `docs/fangcun/reports/img/b10-panel-150.png`：150% 缩放并滚动面板后；「另存校样」区完整可见，按钮可达。
- 说明：150% 下助手面板变高，校样区位于折叠线以下，需要滚动面板才能看到（滚动后按钮可达，满足 T08「按钮可达」）；后续可把校样区收紧或做成可折叠区。
- `docs/fangcun/reports/img/b09-proof-copy.png`：B09 校样区在 100% 缩放的实机截图。

## 未实测项（如实保留）

1. T07 真实断网 / 超时 / 无效密钥：本机未对真实端点断网或填错密钥实测，仅验证错误分类、取消与密钥脱敏。
2. T08 真人中文输入法选字上屏与指针焦点切换：为事件级单元测试；实机只核对 125% / 150% 面板布局。
3. T10 真人界面流程：为无头回归；实机只确认默认启动与面板显示。
4. 性能预算（1,000 简单对象 / 选中 20 个 / 本地预览 30 次，P50/P95 ≤ 250 ms）属「性能与生产复测」，不在 T01–T10 内，未测。

## 可回退构建与回退方法

- 基线构建：`main` `8a64250`；`cargo build -p tracedraw`（debug）通过并实机启动。
- 本次改动：`apps/tracedraw/src/assistant/mod.rs` 末尾新增测试模块（T01、T10 两项）与文档/报告；不改产品代码。
- 回退：`git revert <B10 提交>`，或 `git checkout 8a64250` 重新构建。
- 本机验证：`cargo test -p tracedraw --lib -- assistant::` → 115 passed, 0 failed（含新增 2 项）；`rustfmt --check` 对改动文件无差异（仓库内其他文件有既有格式差异，未触碰）；未改语言包。
- 云端 CI：本 PR 的 GitHub Actions（test、app-test、4 个 shard、merged-work）全绿后合并。
