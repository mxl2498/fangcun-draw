# E36 网页版快捷键与命令面板适配（GitHub Issue #206）

分支：`feat/e36-web-shortcuts`（基于最新 `origin/main`）
范围：`apps/tracedraw/src/web_page.rs`、`apps/tracedraw/src/web.rs`、`apps/tracedraw/src/ui/command_search.rs`、24 个语言包、行为文档（`docs/behavior/web.md`、`shortcuts.md`、`command-search.md`）。

## 目标

浏览器环境下的快捷键不与浏览器保留键冲突；命令面板（Help > Find Functions，Ctrl+Shift+P）在网页版可打开、搜索、执行；输入法组词不误触命令；焦点不丢；提供可读的按键提示。

## 原状与改动

### 1. 输入法组词与修饰键不再被按键守卫拦截

原状：`web.rs` 的 `guard_shortcuts` 在 window capture 阶段对所有 keydown 调用 `prevent_default()`，未区分输入法组词状态；`web_page::guard_keeps_from_browser` 也会把 Ctrl/Cmd 加修饰键（如 Ctrl+Shift 切换输入法/键盘布局）当作编辑器快捷键保留，可能打断输入法切换与候选/上屏/取消。

改动：

- `web_page.rs` 新增 `composing_key(is_composing, key_code)`：`KeyboardEvent.isComposing` 或 `keyCode == 229` 均视为组词按键。
- `web.rs` 的 keydown 守卫在组词期间直接返回，不 `prevent_default()`，也不更新 Alt 守卫状态；按键留给输入法，不交给浏览器快捷键，也不进入编辑器命令。eframe 的 `TextAgent` 本身也会跳过组词事件，形成双重保障。
- `web_page.rs` 新增 `modifier_or_process_key(key)`：Shift、Control、Alt、Meta、AltGraph、CapsLock、NumLock、ScrollLock、OS、Compose、Dead、Process、Unidentified 视为系统/输入法所有；`guard_keeps_from_browser` 对它们返回 false，但对真实快捷键（S、P、w、F1 等）的保留不变。

### 2. 命令面板在网页版显示并可按替代键搜索

原状：`ui/command_search.rs` 中菜单命令用 `menus::invoke::shown_shortcut`（已映射浏览器替代键），但工具行 `Found::tool` 与面板行 `Found::panel` 直接显示 `tool.shortcut()` / `tab.shortcut()` 原始字符串，网页版会显示浏览器保留键（如 Text 面板的 Ctrl+T），既不可用也搜不到替代键。

改动：工具行与面板行改用 `shortcuts::shown(...)`，网页版显示浏览器替代键（如 Text 面板 Alt+Shift+X、File > New Alt+Shift+N），列表可按显示的键搜索；桌面版行为不变（macOS 仍按原有显示规则）。

### 3. 焦点不丢与可读按键提示

原状：命令面板文本框打开后只请求一次焦点（`std::mem::take(&mut st.focus)`），网页版首帧焦点可能被浏览器移走，导致第一个字母丢失；网页版列表里也没有说明替代键来源的提示。

改动：

- `CommandSearch::show` 改为持续请求焦点直到文本框取得焦点（`edit.has_focus()`）；`close()` 同时清除 `focus`，Esc 关闭后键盘交还，下一次 Ctrl+Shift+P 可再次打开。
- 网页版在列表下方显示提示行 `command_search.web_keys`（`command_search` 段，24 语言包同步：zh-CN / zh-TW 中文，其余英文源文本）；`box_size` 为提示行预留 22 点高度（`WEB_HINT_H`），小窗口时列表仍按可用高度收缩。
- 语言包仅在各自 `command_search.show_field` 行后各加 1 行，不修改其他段落，不整文件格式化。

## 测试

新增测试（均为单元/交互测试）：

- `web_page::tests::composition_and_modifier_keys_are_left_to_the_system`：覆盖 `isComposing`、`keyCode 229` 组合，修饰/锁定/进程键不被保留，同时 S / P / w / F1 等真实快捷键仍被保留。
- `ui::command_search::tests::the_browser_version_shows_the_keys_it_can_use`：开启测试用 web 键映射，验证 Text 面板显示 `Alt+Shift+X` 且可按 `alt+shift+x` 搜索、`menu.file.new` 显示 `Alt+Shift+N`、文本框取得焦点、`box_size` 预留提示行高度、Esc 关闭后 Ctrl+Shift+P 可再次打开。

已有测试保持不删不改：`box_keeps_its_size_and_fits_the_window`、`the_box_lists_menu_commands_and_runs_the_one_chosen`、上述 web_page 既有按键守卫测试。

## 验证命令与实际结果

本机未安装 Rust 工具链，未在本地运行 `cargo test` / `cargo clippy` / wasm 构建（按项目约定以云端 CI 为准）。

本地已执行的静态检查：

- `git diff --check`：通过（无空白错误）。
- `python3 scripts/ci/check_lang_keys.py`：通过，输出 `OK: no new problem.`（`uk.toml` 的 3 条 baseline warning 为既有问题）。
- 人工核对新键 `command_search.web_keys` 在 24 个语言包中均存在且仅出现一次；`git diff --stat -- apps/tracedraw/lang` 为 24 files changed, 24 insertions(+)。

云端待验证（PR 检查）：`cargo test --workspace`、`cargo clippy -D warnings`、`merged-work`、`fangcun-web.yml` 网页版构建。

## 未验证项

- 真机 Chrome / Edge 下的快捷键与浏览器保留键行为、输入法（中文/日文等）组词、焦点往返：待网页版云端构建后进行实机验证。
- 界面截图：待网页版构建完成后补充提示行与替代键列表截图。
- 本地无法编译确认 `web_sys::KeyboardEvent::is_composing()` / `key_code()` 在目标特性集下通过；该特性集已被同目标下的 eframe 使用，仍以云端 wasm 构建为准。

## 回退方法

回退本 PR 的提交即可恢复原状：`web.rs` 守卫恢复为不判断组词，`web_page.rs` 去掉 `composing_key` 与 `modifier_or_process_key` 分支，`command_search.rs` 的工具/面板快捷方式恢复原字符串并去掉提示行与持续请求焦点，24 语言包删除 `command_search.web_keys` 行，行为文档还原对应段。无数据迁移，无配置兼容影响。

## 分工说明

E36（#206）由 Qoder 负责，分支 `feat/e36-web-shortcuts`；未触碰 Codex 负责的 #186、#187、#189、#190、#192、#198、#201、#213、#214、#232 及新接手的 #183、#191、#202、#203，也未触碰 #238 的 AI 面板与 aigen.* / conn / history / plugin / select / 快捷指令 / 吸管段落。共享语言包仅在 `command_search` 段新增 1 个键。
