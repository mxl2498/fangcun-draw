# 方寸 Draw（TraceDraw Fork）Agent 交接文档

> 更新：2026-12-24（第 8 轮结束）。本文件供接手 Agent 直接续做，先读「0. 接手必读规则」和「1. 当前状态」，再按「7. 工作流配方」操作。

> **历史进度提醒**　本页保留 2026-12-24 的记录。接手前请核对[最新交接](../../HANDOFF.md)、[任务表](DesignTasks-v1.1.csv)与[贡献指南](../../CONTRIBUTING.md)，避免重复领取已完成任务。

---

## 0. 接手必读规则（用户明确要求，优先级最高）

1. **全程中文沟通**；回复简洁直接，先给结论，再给关键结果与待办。
2. **不在本机编译/测试**：禁止运行 `cargo build` / `cargo test` / `cargo clippy` 等重型编译命令。允许的静态检查：`rustfmt --edition 2021 --emit stdout <file> > /dev/null`（只读语法解析）、`python scripts/ci/check_merged_work.py --base origin/main --head HEAD`、Python 校验语言包键/占位符/CSV 格式等。
3. **PR 直接审核，没问题就通过合并**：协作者和自家 PR 都按此办理；**不再等待或依赖编译、CI 结果、下载测试**，后续同此。但云端 CI 仍然在后台自动运行——**若发现 CI 红了（编译错误/测试失败），拉日志定位并立即 fix-forward（开修复 PR 直接合并）**，不要因为「不等 CI」而放任代码编译不过（第 6、7、8 轮都靠云端 CI 抓到过测试/编译错误）。
4. **用户不做人工验收**：Issue 按实现 + 代码审查 + 既有测试结果直接关闭（`state_reason: completed`）；任务表状态按规格「演示未验证时保留 REVIEW」，代码合入且云端 CI 变绿后可把 `REVIEW` 改为 `DONE`。用户不希望被要求做验收，直接继续开发后续任务。
5. **每轮交付必须有可视化进度报告**（HTML + 截图 + 文字）：`docs/fangcun/reports/progress-0N.html`（沿用 05/06/07 风格），图片放 `docs/fangcun/reports/img/`，同时复制到工作区 `方寸进度报告\`（含 `img/`），用 `OpenResultView` 打开，并把报告、CSV/ROADMAP/HANDOFF 更新直接 push 到公开 `main`。
6. **用户已授权直接推送文档/报告到公开 `main`、直接合并 PR**（连续多轮如此）；若某次用户改口要求先确认，以用户最新消息为准。
7. **不泄露隐私/密钥**：公开仓库与报告不写本机路径、用户名、邮箱、token；截图裁掉底部 Windows 任务栏（约 42px）；不打印/不提交任何凭据。
8. **通知协作者用 GitHub**：无 SMTP/Outlook/邮件客户端，不要尝试发普通邮件；在 PR/Issue 评论里 `@liaoyouyue`（GitHub 会自动发送通知邮件）。
9. 不要删除 `.codebuddy` 目录；临时脚本用 `.py` 文件放在工作区（用完删除），不要留在仓库。
10. 发布品牌约定：显示名「方寸 Draw / Fangcun Draw」；机器名、`.tdraw`、ProgID、`tracedraw-*` 资产文件名保持上游约定；自动更新器已指向方寸仓库 `mxl2498/fangcun-draw`。

---

## 1. 当前状态（截至最新 commit `a60d13f`）

### 1.1 仓库与路径
- 代码仓库根即本仓库；本地工作区另设 `方寸进度报告/` 存放报告副本
- 远端：`origin` = https://github.com/mxl2498/fangcun-draw.git ；`upstream` = https://github.com/tracedraw/tracedraw
- 当前分支：`main`（已同步 `origin/main`，工作树干净），HEAD `a60d13f`
- 旧本地分支 `fangcun-dev`（0.62 旧系谱，已废弃，不要基于它开发）；已合并的 `feat/*`、`fix/*`、`release/fangcun-branding`、`sync/upstream-0.63` 可不管
- 推送 git 需要禁用代理参数：
  ```bash
  git -c http.https://github.com/.proxy= -c http.proxy= -c https.proxy= push -u origin <branch>
  ```
- git 没有全局 user 配置，commit 用：
  ```bash
  git -c user.name="mxl2498" -c user.email="mxl2498@users.noreply.github.com" commit -s -m "..."
  ```
- GitHub API 凭据：通过 `git credential fill` 取（不落盘）：
  ```python
  import subprocess
  p = subprocess.run(['git', 'credential', 'fill'], input='protocol=https\nhost=github.com\n\n', text=True, capture_output=True)
  token = dict(l.split('=', 1) for l in p.stdout.strip().splitlines() if '=' in l)['password']
  ```

### 1.2 任务进度（`docs/fangcun/DesignTasks-v1.1.csv`，130 项）
- **DONE 13 项**：A01–A10（锁定上游、诊断旧插件、命令映射表、面板开关、选区快照、目标守卫、精确移动、隔离预览、原子批处理、历史与防重）、B01 中文指令与单位、B02 字号与颜色、B03 计划校验器。A07–B02 的 DONE 依据是提交 `53e1259` 的云端 CI 全绿；B03 的依据是提交 `a60d13f`（run 51543031642，2026-12-24）的云端 CI 全绿。
- **REVIEW 0 项**
- **TODO 117 项**：下一项 **B04 模型适配器**（依赖 B03）→ B05 数据发送控制 → B06 多步指令 → B07 请求与取消 → B08 面板体验 → B09 另存校样 → B10 编辑链路验证 → 其余按 `docs/fangcun/ROADMAP.md`
- Issue：全部已关闭（#1–#8 completed）；当前无开启 Issue
- 已发布预发布包：`preview-v0.1.0-preview.1`（「方寸 Draw 预览版 0.1.0-preview.1」），含 `tracedraw-0.1.0-preview.1-windows-x86_64-setup.exe` 与 `-portable.zip`；该包只含上游 0.63 + 品牌，不含 A06–B03

### 1.3 已合并 PR 一览
| PR | 主题 | 合并提交 |
|---|---|---|
| #9 | 协作者 liaoyouyue 修复 8 个 Issue（mac/中文等） | `5541e8d`（此前） |
| #10 | 同步上游 TraceDraw 0.63.0 + 后续修复（bb52b0e，37 提交/93 文件） | `50483af` |
| #11 | 发版品牌方寸化 + 云端 Windows 预览工作流 `fangcun-preview.yml` | `ebb6fbb` |
| #12 | A06 目标守卫（17 项测试，云端 CI 7 项全绿） | `bf2413f` |
| #13 | 协作者 liaoyouyue 补齐 #1 旧版 CDR 有损提示 + #6 定位当前选区（含我们的图标按钮修复 `ca2d1e5`） | `07312d5` |
| #14 | A07 精确移动 | `4e561a9` |
| #15 | A08 隔离预览 | `08669a9` |
| #16 | A09 原子批处理 + A10 历史与防重 | `3a65cac` |
| #17 | B01 中文指令与单位 | `cc654df` |
| #18 | 修复 A07 测试两处断言（云端 CI 发现） | `bd53e3c` |
| #19 | B02 字号与颜色 | `c581cee` |
| #20 | 修复 B02 `style.rs` 三处编译错误（云端 CI 发现） | `854d06d` |
| #21 | B03 计划校验器（`protocol.rs` + `batch.rs` `ScaleFont`，12 项测试） | `d63b45a` |
| #23 | 修复 B03 修订号失效测试（云端 CI 发现，改用新 `PlanContext` 校验旧计划） | `a60d13f` |
| — | 文档/报告提交（第 6 轮、第 7 轮、交接文档、第 8 轮） | `7ee3530`、`53e1259`、`6d19d09`、本轮文档提交 |

### 1.4 报告与文档
- 第 1–8 轮报告：`docs/fangcun/reports/progress-01.html` … `progress-08.html`；工作区副本 `方寸进度报告/`
- `HANDOFF.md`：项目状态/协作记录（每轮更新）
- `ROADMAP.md`：13 阶段路线图与当前指针
- `docs/fangcun/DesignSuite-v1.1.md`：完整规格（**开发前必读对应任务验收标准与相关章节**）
- `docs/fangcun/a03-command-map.md`：命令链路映射（移动/字号/填充/撤销/导出及复用建议）
- `docs/fangcun/DesignTasks-v1.1.csv`：130 项任务表（列：编号,版本,任务,依赖,最低验收,状态,验证命令与结果,证据路径,阻塞及下一步,回退方法；UTF-8-BOM + CRLF，修改用 Python csv writer 保持格式）

### 1.5 待收尾（建议接手后先做）
1. 当前无待收尾的 CI 修复：提交 `a60d13f`（run 51543031642）的 `test`、`app-test`、4 个 `app-test-shard` 全部 success；接手后先 `git fetch origin main` 并确认 `main` 仍绿（若有新红，拉日志修，见第 4.2 节）。
2. 可选：在 Actions 手动触发 `fangcun-preview.yml`（版本如 `0.1.0-preview.2`）打包含 A06–B03 的云端 Windows 预览包；用户未要求实机测试时不要下载/运行，除非需要实机截图。
3. 继续 **B04 模型适配器**（见第 2 节）。

---

## 2. 下一步任务清单（按规格与依赖）

### B03 计划校验器（DONE，2026-12-24 已完成，勿重做）— 最低验收：正确样例通过，未知操作、附加字段和越权目标被拒
- 代码：`apps/tracedraw/src/assistant/protocol.rs`（已在 `assistant/mod.rs` 注册 `pub mod protocol;`）：`parse(json) -> Result<PlanSpec, PlanError>`、`AliasTable::take(&App)`、`PlanContext::take(&App, session)`、`PlanSpec::check()`、`PlanSpec::bind(&PlanContext) -> Result<BoundPlan, PlanError>`、`validate(json, &PlanContext)`、`BoundPlan::{steps, target_ids, into_steps, into_plan(id, snapshot)}`。
- 规则：`schema` 必须为 1；顶层字段白名单 `schema/plan/session/page/revision/selection/scope/steps`，步骤按 `op` 白名单（`move`: `op/ids/dx_mm/dy_mm`；`scale_font`: `op/ids/factor`）；拒绝未知/缺失字段、未知 `op`、错误类型、非有限数、零位移、超距离、负/零/超范围字号倍率、空计划；最多 20 步、200 个不同目标（超限返回 `TooManySteps`/`TooManyTargets`，不截断）；别名表由宿主生成（`t/r/e/p/c/g/f/b/s` + 序号，如 `t1`、`r1`）；会话/页/修订/选区不一致拒绝（`WrongSession`/`WrongPage`/`StaleRevision`/`SelectionMismatch`）；目标别名必须在表内（`UnknownTarget`）且在范围内（`scope=selection` 限当前选区、`scope=page` 限页面形状，否则 `TargetOutOfScope`）；`scale_font` 仅限文本对象（`UnsupportedTarget`）。
- `assistant/batch.rs`：`PlanStep` 新增 `ScaleFont { ids, factor }`，`validate_steps`/`targets_of`/`execute` 支持，在既有 preview + group 内逐对象 `Command::SetShapeKind` 缩放 `span.size_pt`，非文本或失败整批回滚，成功仍是一步撤销/重做。
- 测试 12 项（`protocol.rs` 纯逻辑 7 + App 集成 2；`batch.rs` 3）；云端 CI 在 `a60d13f` 全绿。
- 交接：模型输出（B04）与本地多步指令（B06）统一走 `protocol::validate(json, &ctx)` → `BoundPlan::into_plan(id, SelectionSnapshot::take(&app))` → `batch::execute(&mut app, &plan)`。

### B04 模型适配器（下一项，依赖 B03）— 最低验收：一个兼容接口完成连接测试，模拟响应可离线回放
- 规格「第三方 API 与 AI 生图」：连接配置（名称、Base URL、协议、模型 ID、密钥引用、超时、并发、费用上限、能力标记）；Chat Completions `/chat/completions` 或 Responses `/responses`；一个兼容接口完成连接测试；模拟响应可离线回放；默认 HTTPS（本机开发可显式回环 HTTP）；不跨域转发鉴权头；错误 401/404/429 分类提示；**日志/界面查不到密钥**。
- 注意：写网络代码+离线模拟样例/单元测试（测试用本地 mock 或离线回放夹具，不联网也可测）。建议先做纯模块 `assistant/provider.rs`（配置与密钥引用类型、Base URL 规范化与 HTTPS/回环校验、请求体构造、响应解析、401/404/429 错误分类、密钥脱敏展示），模型返回的计划 JSON 交给 `protocol::validate`；`tracedraw` 已有 `ureq`（仅非 wasm 目标）与 `serde_json`，注意 wasm/Android 目标的 `cfg` 边界，纯逻辑与传输层分开。

### B05 数据发送控制（依赖 B04）
- 默认不发整稿；可查看出站字段预览；日志查不到密钥。

### B06 多步指令（依赖 B05）
- 同一句内先移动再改字号；预览显示逐项差异（可基于 `intent.rs` 扩展多条指令解析 + `batch.rs` 多步 + `preview.rs` 多步预览）。

### B07 请求与取消（依赖 B06）
- 切文档或按停止后，晚到响应不能改变画布（请求代次/会话 token 校验，丢弃迟到回包）。

### B08 面板体验（依赖 B07）
- 输入法、键盘、焦点、澄清及继续修改逐项回归。

### B09 另存校样（依赖 B08）— 最低验收：选择新路径导出当前页 PDF，原文件哈希保持不变
- 复用 `export::prepare_export` / `ExportState`（见 `a03-command-map.md` 导出章节与 `apps/tracedraw/src/export.rs`，`ExportState` 在 `ui/dialogs.rs`）；导出到新路径不改原文件。

### B10 编辑链路验证（依赖 A02、A03、B09）
- 执行规格第 21 页首版用例，提交测试结果与可回退构建。

之后按 `docs/fangcun/ROADMAP.md` 的后续阶段与依赖推进（Q/U/R/P/C/D/V/E/F/G/H 等）；可选 H01 调研等。

---

## 3. 代码结构地图（核心）

### 3.1 `apps/tracedraw/src/assistant/`（方寸助手核心模块，全为纯逻辑 + App 桥接 + 单测）
- `mod.rs`：模块注册与说明（**新增模块必须在此写 `pub mod xxx;`，否则不参与编译！** 曾踩坑）
- `snapshot.rs`（A05，368 行）：不可变选区快照 `SelectionSnapshot`：`take(&App)`、`still_holds(&App)`、`stale_reason(&App) -> &'static str`（返回 `assistant.stale_changed/selection/other_page/other_drawing` 等键）、`bounds()`、`len()/is_empty()`、`objects`（含 `id`、bounds、属性）；绑定 `engine.instance()`/`revision()`/`page`/`selection`/对象属性。
- `guard.rs`（A06，653 行）：`GuardReason` 8 类（EmptySelection、ObjectLocked、LayerLocked、Hidden、LayerHidden、ReadOnly、GroupMember、ClipMember）、`GuardPolicy`（组/剪裁默认 Block）、`GuardReport { total, issues, can_apply() }`、`check_app(&App, &GuardPolicy) -> GuardReport`；i18n 键 `assistant.guard_*`。
- `movement.rs`（A07，423 行）：`MoveDirection::{Up,Down,Left,Right}`（`ALL`、`name_key()`、`unit()` 上=(0,-1) 下=(0,1) 左=(-1,0) 右=(1,0)）；`MAX_DISTANCE_MM = 100_000.0`；`MoveError::{Empty,NotANumber,Zero,OutOfRange}`（`key()`）；`MoveForm { direction, distance_text }`（`Default` 默认 Up + 空；`plan()`）；`parse_distance(text)`（支持小数、`,`/`，`→`.`、全角负号、全角数字由调用方 normalize? 这里接受 `,`/`，`/`−`/`－`；拒绝空/坏数字/0/非有限/超上限）；`displacement(dir, mm)`；`plan(dir, mm)`；`apply(app, dir, mm) -> Option<usize>`（先 `check_app` 放行，再 `app.nudge(Vec2::new(dx,dy))`；一步撤销）。
- `preview.rs`（A08，345 行）：`PreviewState { snapshot, direction, distance_mm, dx, dy, before: Rect, after: Rect, show_before: bool }`；`build(&App, dir, dist) -> Result<PreviewState, PreviewError>`（`plan` → guard → snapshot → `Engine::new(app.doc().clone())` 跑 `Command::TransformShapes` 得 after 边界）；`is_valid/stale_reason/shown_bounds/toggle/len/is_empty`；`apply(&mut App) -> Option<usize>`（take 预览、校验快照有效、走 `movement::apply`）；`cancel(&mut App)`；`PreviewError::{Distance(MoveError), Blocked, Failed}`。
- `batch.rs`（A09/A10/B03，约 700 行）：`MAX_STEPS=20`、`MAX_TARGETS=200`、`REMEMBERED_PLANS=64`；`PlanStep::Move { ids: Vec<ShapeId>, dx_mm, dy_mm }` 与 `PlanStep::ScaleFont { ids: Vec<ShapeId>, factor }`；`Plan { id: u64, snapshot, steps }`（`Plan::new(id, snapshot, steps) -> Result<Plan, BatchError>`）；`validate_steps(&[PlanStep])`、`targets_of(&[PlanStep]) -> BTreeSet<ShapeId>`；`PlanLedger`（`was_applied(id)`, `mark_applied(id)`, `len`, `is_empty`）；`execute(&mut App, &Plan) -> Result<usize, BatchError>`：校验→拒绝已应用→拒绝过期→guard；`engine.begin_preview()` + `begin_group()` 逐条 `engine.run(&Command::TransformShapes{...})`（`ScaleFont` 逐对象 `Command::SetShapeKind`，非文本或失败即 `StepFailed`）；任一步失败 → `withdraw_preview()` + `end_group(mark,"Assistant Plan")` + 恢复 `app.selection` → `Err(StepFailed(index))`；成功 → `end_group` + `keep_preview()` + `assistant_plans.mark_applied(id)`，返回不同目标数。`BatchError::{Empty,TooManySteps,TooManyTargets,EmptyTargets,BadStep,Blocked,Stale,AlreadyApplied,StepFailed(usize)}`。
- `intent.rs`（B01，351 行）：`Intent::Move { direction, distance_mm }` / `Intent::ScaleFont { factor }`；`parse(text) -> Result<Intent, ParseError>`（纯本地，无网络）；支持方向词 上移/下移/左移/右移/向上/向下/向左/向右/往上/往下/往左/往右 + 可选填充词 移动/挪动/平移，方向词前可带对象名；字号增减词 增加/增大/加大/提高/上调/加/+ 与 减少/减小/降低/缩小/下调/减/- + `%`/`％`；单位 mm/毫米、cm/厘米/公分（×10 换算一次）；全角数字、`．`、`％`、`－`/`−`、全角空格归一化；负数距离允许；`MAX_FONT_PERCENT=1000.0`；`ParseError::{Empty,Unrecognized,MissingNumber,BadNumber,MissingUnit,UnknownUnit,Zero,OutOfRange,MissingPercent,BadPercent}`。
- `style.rs`（B02，237 行）：`MAX_FONT_FACTOR = 1.0 + intent::MAX_FONT_PERCENT/100.0`（=11）；`StyleError::{Blocked, InvalidFactor, Failed}`；`scale_fonts(&mut App, factor) -> Result<usize, StyleError>`（校验 factor→guard→遍历 `app.selection` 中 `doc().find_shape(id)` 的 `ShapeKind::Text`，克隆 spans 后 `span.size_pt *= factor`，`Command::SetShapeKind { shape: id, kind: Text{spans,origin,frame,align,para,on_path} }` → `app.engine.run_batch("Text Style", &commands)`；无文本返回 Ok(0)；一步撤销/重做）；`fill_solid(&mut App, color) -> Result<usize, StyleError>`（guard→`app.engine.run(&Command::SetFill { shapes: selection, fill: Fill::Solid(color) })`，**不改 opacity**）。
- `protocol.rs`（B03，约 1460 行含测试）：`SCHEMA_VERSION=1`、`MAX_TOKEN_LEN=64`、`MAX_ALIAS_LEN=32`；`PlanScope::{Selection, Page}`；`PlanOp::{Move{dx_mm,dy_mm}, ScaleFont{factor}}`；`PlanStepSpec { ids: Vec<String>, op }`；`PlanSpec { schema, plan, session, page, revision, selection, scope, steps }`；`PlanError`（`Json/MissingField/UnknownField/WrongType/InvalidValue/UnsupportedSchema/UnsupportedOp/NonFinite/InvalidFactor/ZeroMove/NoSteps/TooManySteps/TooManyTargets/EmptyTargets/DuplicateTarget/UnknownTarget/TargetOutOfScope/UnsupportedTarget/WrongSession/WrongPage/StaleRevision/SelectionMismatch`）；`AliasEntry { alias, id, kind: ObjectKind, on_page }`；`AliasTable { entries, selection }`（`take(&App)`、`entries()`、`selection()`、`get(alias)`、`id_of(alias)`、`is_selected(alias)`、`len()/is_empty()`）；`PlanContext { session, page, revision, aliases }`（`take(&App, session)`，页 token 为 `pg<page_index+1>`）；`BoundPlan { spec, steps: Vec<batch::PlanStep> }`（`steps()`、`target_ids()`、`into_steps()`、`into_plan(id, snapshot)`）；`parse(json)`、`validate(json, &ctx)`、`PlanSpec::{plan_number(), check(), bind(&ctx)}`。
  - 别名规则：按当前页图层顺序深度优先（`Group.children`、`ClipFrame.frame/contents` 也收录），前缀 `t` 文本、`r` 矩形、`e` 椭圆、`p` 多边形、`c` 曲线、`g` 组、`f` 剪裁框、`b` 位图、`s` 其他，同类从 1 编号；选区里不在页面图层上的对象（如母版对象）追加别名并标 `on_page=false`（只允许 `scope=selection`）。

### 3.2 UI 面板
- `apps/tracedraw/src/ui/assistant_docker.rs`（763 行）：`assistant(app, ui)` 主干顺序：停用检查 → tagline → `context_bar` → 定位选区按钮（`Ib::with_text("assistant.locate_selection", ...)`，PR #13）→ `selection_list` → `guard_section`（A06）→ `move_form`（A07 四方向 + 距离输入 + 位移预览 + 移动/预览按钮）→ `preview_section`（A08 原始/预览切换、框坐标宽高、失效提示、应用到 N 个对象 / 取消）。
- 状态控件：`ui.selectable_value(&mut ..., value, tr(...))`、`ui.add(egui::TextEdit::singleline(&mut ...).desired_width(72.0).hint_text("3.00"))`、`ui.label(RichText::new(...).color(Tokens::text_dim()).size(11.0))`；图标+文字按钮用 `crate::ui::btn_icons::Ib::with_text(key, text)` + `ui.add_enabled(ready, ...)`。
- `render_tests`（模块内）：`texts(&mut app, 320.0)` 等辅助收集绘制文字做断言；新增 UI 文字记得同步更新/新增渲染断言。
- `for` 循环里若先调用 `check_app(app, ...)` 再修改 `app`，注意借用顺序；`preview_section` 里先只读 `app.assistant_preview.as_ref()` 收集动作标记，再统一改 `app`。

### 3.3 App 状态（`apps/tracedraw/src/app.rs`）
- 字段（约 2466 行附近）：
  - `pub assistant_move: crate::assistant::movement::MoveForm`
  - `pub assistant_preview: Option<crate::assistant::preview::PreviewState>`
  - `pub assistant_plans: crate::assistant::batch::PlanLedger`
- 初始化：`App::build`（唯一结构体字面量构造点，约 3879 行）里对应 `assistant_move: Default::default()`, `assistant_preview: None`, `assistant_plans: Default::default()`；测试统一 `App::headless()`。
- 常用 pub 字段/方法：`engine`、`selection`、`file: Option<PathBuf>`、`doc()`、`new_shape(kind) -> Result<ShapeId>`、`select(ids)`、`run(Command)`、`undo()`、`redo()`、`nudge(Vec2)`、`transform_selection(Affine)`、`zoom_to_selection()`、`engine.run_batch(...)`、`engine.run(&cmd)`、`engine.begin_preview()/withdraw_preview()/keep_preview()`、`engine.begin_group()/end_group(mark,label)`、`engine.instance()/revision()/is_dirty()/undo_len()/history_labels()`。

### 3.4 核心库（`crates/core/src/`）
- `Engine`：`Engine::new(Document)`、`document()`、`run(&Command) -> Result<()>`、`run_batch(label: &'static str, &[Command]) -> Result<()>`（**内部原子**：任一命令失败恢复 `doc`、不入历史）；`begin_preview/withdraw_preview/keep_preview`（回滚/保留录制步骤并恢复 redo 栈与保存状态）；`begin_group/end_group` 合并撤销步；`undo/redo`；`is_dirty`、`undo_len`、`history_labels()`（含 redo labels）、`instance`、`revision`。
- `Document: Clone`（`app.doc().clone()`）；`find_shape(id) -> Option<&Shape>`（返回存储态，含嵌套）；`shape_on_page(id) -> Option<Shape>`（**页面空间**，移动后边界检验用它）；`Shape::bounds()`；`shape.kind`；`ShapeKind::Text { spans, origin, frame, align, para, on_path }`；`TextSpan { text, font_family, size_pt, ... }`。
- `Command` 变体（`crates/core/src/command.rs`）：`TransformShapes { shapes: Vec<ShapeId>, transform: Affine }`、`SetShapeKind { shape: ShapeId, kind: ShapeKind }`、`SetFill { shapes: Vec<ShapeId>, fill: Fill }`、`SetOpacity { shapes, opacity: f64 }`、`SetLocked { shapes, locked }`、`SetVisible { shapes, visible }`、`SetTitle { title }` 等。
- 类型：`tracedraw_core::{Affine, Vec2, Point, Rect, Size, ShapeId, Color, Fill, Command, Engine}`；`Color::rgb8(r,g,b)`、`Color::WHITE`、`Fill::Solid(Color)`、`Affine::translate((dx, dy))`、`Rect::new(x0,y0,x1,y1)`（坐标单位 mm，页面左上原点，右/下为正）。

### 3.5 语言包（`apps/tracedraw/lang/*.toml`，**24 个**：ar bn cs de en eo es fr hi hu id it ja ko lo nl pl pt-BR ru tr uk vi zh-CN zh-TW）
- `en.toml` 为全量基准（约 14677 键）；其他 23 个必须覆盖 en 全部键（测试 `i18n::tests::every_language_covers_english_keys`）；`zh-CN.toml`/`zh-TW.toml` 用本地化中文，其余 21 个用英文源文本。
- 新增键插入同锚点（在 24 个文件里都插在同一已有键之后）；现有顺序：`assistant.guard_*`（在 `assistant.guard_more` 后）→ `assistant.move_*`（在 `assistant.move_err_range` 后）→ `assistant.preview_*`（在 `assistant.move_err_range` 后/其后）。
- 占位符必须保留：`{dir} {mm} {n} {x} {y} {w} {h} {dx} {dy} {side} {box} {reason} {layer} {max} ...`（`trf` 使用）；`tr(key)` 无占位符。
- 校验脚本模式（可复用）：Python 读取 `key_counts` 确保 `en - other` 为空、新键在每个文件恰好出现 1 次、占位符在行内；保留文件原 BOM/CRLF。
- 新语言键可与 `assistant` 模块同时提交；测试数会随 `#[test]` 增加。

### 3.6 发版/CI（`.github/workflows/`）
- `build.yml`：push main/PR/版本 tag 触发；`test`（linux libs/clippy?）+ 4 个 `app-test-shard` + `app-test` 总闸 + `merged-work` 门禁 + 平台 build/release。Release 标题/说明已方寸化；资产名为上游机器名 `tracedraw-<ver>-windows-<arch>-setup.exe` / `-portable.zip`。
- `merged-work.yml`：`scripts/ci/check_merged_work.py` —— 60 天内删除 >15 行同文件同 PR 会被拦；测试函数消失需在 PR body 用 `Moved tests:` / `Removed tests:` / `Replaces:` 列表说明。
- `fangcun-preview.yml`：**仅 `workflow_dispatch`**，输入 `version`（默认 `0.1.0-preview.1`），在 windows-latest 云编译 `tracedraw`、`tracedraw-cli`、`tracedraw-thumbnailer`，ISCC 打包安装程序 + 便携 zip，上传 Artifacts 并发布预发布 Release `preview-v<version>`（会先删同名旧 release）。
- 触发方式（GitHub API，POST）：
  ```
  POST https://api.github.com/repos/mxl2498/fangcun-draw/actions/workflows/fangcun-preview.yml/dispatches
  {"ref":"main","inputs":{"version":"0.1.0-preview.2"}}
  ```
- 品牌/链接已改方寸：`packaging/windows/tracedraw.iss`（显示名 方寸 Draw / 安装目录 Fangcun Draw / 独立 AppId；`OutputBaseFilename=tracedraw-...` 保持）、`updates.rs` 的 `LATEST_URL`/`RELEASES_PAGE` 指向 `mxl2498/fangcun-draw`、帮助/崩溃/欢迎页链接、24 语言包 `dialog.no_window` 链接、Issue 模板、`build.yml` release 文案。

---

## 4. 工作流配方（接手后照做即可）

### 4.1 开新功能分支 + 提交 PR 直接合并
```bash
cd "<代码仓库根目录>"
git fetch origin main -q && git checkout main -q && git merge --ff-only origin/main -q
git checkout -b feat/<task-name> -q
# ...编辑代码/测试/语言包/CSV/ROADMAP...
rustfmt --edition 2021 --emit stdout <改动的 .rs 文件> > /dev/null   # 只读解析；新文件可 rustfmt 写回
python scripts/ci/check_merged_work.py --base origin/main --head HEAD
git add -A
git -c user.name="mxl2498" -c user.email="mxl2498@users.noreply.github.com" commit -s -m "..."
git -c http.https://github.com/.proxy= -c http.proxy= -c https.proxy= push -u origin feat/<task-name>
```
然后用 Python 脚本（写临时 `.py` 文件，**不要用 bash 双引号 -c 嵌反引号**）：
1. `POST /repos/mxl2498/fangcun-draw/pulls`，`{"title": "...", "head": "feat/<task-name>", "base": "main", "body": "..."}`；
2. 轮询 `GET /pulls/<n>` 直到 `mergeable` 非 None；若 `True`（`mergeable_state` clean）：
3. `PUT /pulls/<n>/merge`，`{"commit_title": "Merge pull request #<n>: ...", "commit_message": "...", "merge_method": "merge", "expected_head_sha": "<head sha>"}`；
4. 回本地：`git fetch origin main -q && git checkout main -q && git merge --ff-only origin/main -q`。

### 4.2 查云端 CI / 拉失败日志（不本地编译时的唯一报错来源）
- 某 SHA 的检查：`GET /repos/mxl2498/fangcun-draw/commits/<sha>/check-runs?per_page=50`（每个 name 取 `started_at` 最新一条；`conclusion == 'skipped'` 忽略）。关注：`test`、`app-test-shard (0..3)`、`app-test`、`merged-work`。
- 某分支最新 workflow run：`GET /actions/runs?branch=<branch>&per_page=10`（筛 `name == 'build'`）；jobs：`GET /actions/runs/<run_id>/jobs?per_page=30`（找 `conclusion == 'failure'` 的 job，其 `id` 即 job_id）。
- 下载日志：`GET /actions/jobs/<job_id>/logs`，会 302 到 zip：用自定义 `HTTPRedirectHandler`，**重定向请求必须去掉 `Authorization` 头**（否则 401）；返回 zip（`PK`）时 `zipfile` 解压拼成一个文本；每行去掉时间戳前缀（`re.sub(r'^\S*Z ', '', line)`）后搜：
  - 编译错误：`error[E....]`、`error:`、`could not compile`（注意有时错误在日志中段，不能只看尾部）
  - 测试失败：`FAILED`、`failures:`、`panicked at`（`test <name> ... FAILED` 行）
- 修复方式：从 `origin/main` 开 `fix/<task>-compile` 分支，改完跑门禁、push、开 PR、直接合并（可像第 20 号 PR 一样合并）。若修复删除/替换了自己之前 PR 写入的超 15 行，PR body 加 `Replaces: <sha>` 说明。
- 注意：PR #15/#16/#17 的旧 CI 红来自其基线（含 #18 修复前的旧 A07 测试断言）；修复后的新提交/主线会重新跑绿。

### 4.3 每轮收尾（报告 + 文档推送）
1. 更新 `docs/fangcun/DesignTasks-v1.1.csv` 对应任务行（状态 `REVIEW`/`DONE`，填验证命令与结果、证据路径、阻塞及下一步、回退方法）；保持 10 列、UTF-8-BOM、CRLF。
2. 更新 `ROADMAP.md` 当前进度行、`HANDOFF.md`（顶部已完成/当前任务/下一任务、进度报告列表、新章节记录本轮 PR 与教训）。
3. 截取本轮已合并 PR 页面截图（headless Chrome）：
   ```bash
   "/c/Program Files/Google/Chrome/Application/chrome.exe" --headless=new --disable-gpu --no-proxy-server \
     --hide-scrollbars --window-size=1440,1000 --virtual-time-budget=12000 \
     --screenshot="方寸进度报告\\img\\pr<N>-merged.png" \
     "https://github.com/mxl2498/fangcun-draw/pull/<N>"
   ```
   PowerShell 下 `& chrome ...` 会立刻返回（chrome 子进程还没写完文件），要用 `Start-Process -FilePath <chrome> -ArgumentList @(...) -Wait -NoNewWindow`；截图后打开图片确认显示的是 PR 页面且已合并。
4. 写 `docs/fangcun/reports/progress-0N.html`（复用 05/06/07 的 CSS 与结构：KPI 卡片、进度条、PR 表格+截图网格、各任务实现/测试说明、验证与如实记录、任务明细表、下一步；页脚日期）。
5. 复制报告与截图到工作区 `方寸进度报告/`（`progress-0N.html` + `img/pr*-merged.png`），并复制截图到 `docs/fangcun/reports/img/`。
6. 提交并推送文档/报告到 `origin/main`：
   ```bash
   git add HANDOFF.md docs/fangcun/ROADMAP.md docs/fangcun/DesignTasks-v1.1.csv docs/fangcun/reports/progress-0N.html docs/fangcun/reports/img/...
   git -c user.name="mxl2498" -c user.email="mxl2498@users.noreply.github.com" commit -s -m "Record <task> work and add progress report 0N"
   git -c http.https://github.com/.proxy= -c http.proxy= -c https.proxy= push origin main
   ```
7. 用 `OpenResultView` 打开工作区 `方寸进度报告/progress-0N.html`。

### 4.4 实机运行云端包截图（仅在确有需要时；用户默认不让下载测试）
- 下载 GitHub Release 资产（便携 zip `tracedraw-<ver>-windows-x86_64-portable.zip`）→ 解压 → 运行 `tracedraw.exe`（便携模式，配置在 exe 同目录 `tracedraw-settings/`）。
- 窗口激活/截图经验：`SetWindowPos(HWND_TOPMOST)` + `AttachThreadInput(当前线程, 前台线程, True)` + `SetForegroundWindow` + `BringWindowToTop`，捕获前验证 `GetForegroundWindow() == hwnd`，否则可能截到别的窗口；`PIL.ImageGrab.grab(bbox=window_rect)`；窗口标题为「方寸 Draw - 欢迎屏幕」等；截图后裁掉底部 Windows 任务栏（约 42px），像素尺寸一般 1920×1040→1920×998 或 1616×989→1616×947（DPI 环境差异）。
- 进程通过 Windows PID 管理，结束后 `taskkill //PID <pid> //F`。

---

## 5. 已知坑 / 教训（务必避免重蹈）
1. **新模块忘记在 `assistant/mod.rs` 写 `pub mod xxx;`** → 文件不参与编译，本地看门禁也可能计数「假通过」。提交前务必 `grep "pub mod <name>" assistant/mod.rs`。
2. **文字对象移动不改 `ShapeKind::Text.origin`**：`TransformShapes` 改的是对象 `transform`；断言位置/位移用 `doc.shape_on_page(id).expect("shape").bounds()`，不要断言 `find_shape(id).kind` 里的 `origin`（A07 曾因此挂 CI）。
3. **`find_shape(id)` 返回 `&Shape`**：`let ShapeKind::Text { spans, .. } = shape.kind` 会移动非 Copy 的 `Vec<TextSpan>` 编译失败；必须 `match &shape.kind` 或对 `shape.kind.clone()` 解构（B02 曾因此挂 CI）。
4. **`btn_icons` 规则测试 `ui::btn_icons::tests::no_text_only_command_buttons`**：禁止源码出现 `.button(tr("`、`Button::new(tr("`、`menu_button(tr("` 纯文字命令按钮（白名单 `TEXT_ONLY` 里的对话框键除外）。命令按钮用 `crate::ui::btn_icons::Ib::with_text(key, text)`；键需在 `btn_icons::source(key)` 可解析出图标（`exact` 或 `by_words`：含 apply→Check、cancel→Cross、preview→Eye、selection/locate→SelectAll、save→Save、加/减? 等；不确定时查 `btn_icons.rs`）；`Ib::with_text` 第一参数若写成字符串字面量，静态扫描 `icon_keys` 会要求 `has(key)` 为真，用变量 `let key = "assistant.xxx"; Ib::with_text(key, tr(key))` 可规避（但仍建议让 key 有合理图标）。文字选项用 `selectable_value/selectable_label`（不算命令按钮）。
5. **YAML 不要写裸双花括号**：工作流/代码里出现字面 `{{...}}` 会被 YAML 当嵌套映射导致 `Invalid workflow file`（曾因此出过红叉）；Actions 表达式必须写 `${{ ... }}` 且有 `$`。写完 `.github/workflows/*.yml` 用 Python `yaml.safe_load` 验证。
6. **Cargo 模块名/路径核对**：如 B01 文件是 `intent.rs` 不是 `intention.rs`；引用前 `ls`/`grep` 确认。
7. **bash 里写含反引号的文本**（PR 评论/body/commit 多行）：用临时 `.py` 文件里的 Python 三引号字符串，不要放进 `bash -c "..."` 双引号中（反引号会被 shell 当命令替换吞掉）。
8. **`check_merged_work.py` 退出码**：改自己之前 PR 的测试行/删行时，可能因「60 天内其他提交写入的行」被拦（阈值 15 行）；在 PR body 加 `Replaces: <sha>` 说明；合并到 main 后对 `origin/main` 再复核退出码为 0。
9. **GitHub 日志下载 401**：`/actions/jobs/<id>/logs` 跳转外部域时必须去掉 `Authorization` 头。
10. **测试断言精度/算数**：规格误差 ≤0.01 mm，用 `< 0.01` 容差；负坐标算术仔细（A07 曾把 y1 5−2.5 误写成 3.5）。
11. **`App` 字段**：新增状态需同时在 `pub struct App` 与 `App::build` 初始化列表加（只有这一个结构体字面量构造点）；测试用 `App::headless()`。
12. **`Rect` 等几何类型**：避免依赖 `Rect: PartialEq` 精确相等，用字段容差比较 `same_rect`。
13. **CSV/BOM/CRLF**：用 `utf-8-sig` 读、`io.StringIO` + `csv.writer(lineterminator='\r\n')` 写、写回 `\xef\xbb\xbf` BOM；改 `HANDOFF.md`/`ROADMAP.md`/`lang/*.toml` 也要保留原 BOM 与行尾风格（脚本先检测 `\ufeff`/`\r\n`）。
14. **不要在本地编/测**：即使很想验证也只用静态检查 + 云端 CI 反馈；云端 CI 结果可能延迟 10–15 分钟，合并后可以在做报告/继续下一任务间隙偶尔查一次，发现红就修。
15. **推送 git 代理问题**：必须带 `-c http.https://github.com/.proxy= -c http.proxy= -c https.proxy=`。
16. **`protocol::validate(json, &ctx)` 只把计划与传入的 `PlanContext` 比对，不会自己去读当前 `App`**：测试「文档变化后旧计划失效」时，必须在变更后重新 `PlanContext::take(&app, "d2")` 得到新修订号的 `ctx`，再用它校验按旧修订号生成的计划，才会得到 `StaleRevision`（B03 首轮唯一失败测试就是用了旧 `ctx2`）。
17. **PowerShell 截图 Chrome 要 `Start-Process -Wait`**（见 4.3）；`& chrome --screenshot=...` 直接返回时文件还没写出来。
18. **CI 等待节奏**：push/merge 后 run 可能 `pending` 1–2 分钟；`test`（core crates）约 4 分钟出结果，4 个 `app-test-shard` 约 13–15 分钟，`app-test` 总闸在其后。用户说「别等」时不要一直轮询，先去写报告/下一任务，间隙再查。

---

## 6. 常用 GitHub API 速查（repo = `mxl2498/fangcun-draw`）
- 列表/状态：`GET /pulls?state=open`、`GET /pulls/<n>`、`GET /commits/<sha>/check-runs?per_page=50`
- 创建 PR：`POST /pulls` `{title, head, base:"main", body}`
- 合并 PR：`PUT /pulls/<n>/merge` `{commit_title, commit_message, merge_method:"merge", expected_head_sha}`
- 改 PR body：`PATCH /pulls/<n>` `{body}`
- 评论/通知协作者：`POST /issues/<n>/comments` `{body}`（body 里 `@liaoyouyue`）
- 关闭 Issue：`PATCH /issues/<n>` `{state:"closed", state_reason:"completed"}`
- Actions：`GET /actions/runs?branch=<b>&per_page=10`；`GET /actions/runs/<id>/jobs`；`GET /actions/jobs/<job_id>/logs`（注意去 Auth 重定向）
- 手动触发云端预览：`POST /actions/workflows/fangcun-preview.yml/dispatches` `{"ref":"main","inputs":{"version":"0.1.0-preview.2"}}`
- 请求头：`Authorization: Bearer <token>`、`Accept: application/vnd.github+json`、`User-Agent: ...`；JSON POST/PATCH 带 `Content-Type: application/json`。

---

## 7. 术语与参考
- 规格书：`docs/fangcun/DesignSuite-v1.1.md`（阶段 A–H 任务表、计划协议、面板状态、首版整单测试 S01 等）
- 命令映射：`docs/fangcun/a03-command-map.md`
- 路线图：`docs/fangcun/ROADMAP.md`；状态记录：`HANDOFF.md`；任务表：`docs/fangcun/DesignTasks-v1.1.csv`
- 协作者：`liaoyouyue`（GitHub 用户名 liaoyouyue，通过 GitHub @提及评论通知）
- 公开仓库：https://github.com/mxl2498/fangcun-draw
- 工具链环境：Windows（Python 3 + PyYAML/PIL；headless Chrome；git）
- 进度报告：`docs/fangcun/reports/progress-01..08.html`

> 接手第一步建议：`git fetch origin main && git checkout main && git merge --ff-only origin/main` → 查 CSV/最近报告/CI 状态 → 从 B04 模型适配器开始开发（按第 4.1 节流程）。
