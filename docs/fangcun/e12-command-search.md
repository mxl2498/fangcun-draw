# E12 助手指令搜索（Issue #182）

- 日期：2026-12-26
- 基线：`origin/main` `6858270`
- 分支：`feat/e12-command-search`
- 实现：`apps/tracedraw/src/assistant/command_search.rs`（纯逻辑，不依赖界面渲染、网络、时钟或文件）
- 规格来源：Issue #182「指令搜索」与任务书

## 范围与边界

为方寸助手提供命令面板式的指令搜索与状态机：调用方提供指令条目（预设、指令模板、助手内部操作等）与文档快捷键，本模块负责匹配、中文同义词扩展、排序、键盘导航、执行判定与快捷键冲突检查。

本模块不硬编码产品指令列表，不渲染面板，不执行任何指令，也不读写文件、不访问网络、不读取时钟。选中或回车只返回指令的稳定标识，由调用方执行。本次只做纯逻辑，面板渲染接入与语言包键留待后续 PR。

## 接口

```rust
use crate::assistant::command_search::{
    search, shortcut_conflict, CommandEntry, DocumentShortcut, MatchRank, Palette,
    PaletteKey, PaletteOutcome, QueryUpdate, SearchHit, ShortcutConflict, Synonyms,
    DEFAULT_UNAVAILABLE_REASON, MAX_QUERY_BYTES, PALETTE_SHORTCUT,
};
```

| 项 | 说明 |
|---|---|
| `CommandEntry { id, title, keywords, enabled, reason }` | 调用方提供的指令；`id` 为稳定标识，`title` 用于显示与匹配，`keywords` 含中文同义词，`enabled` / `reason` 表示当前能否执行及原因 |
| `CommandEntry::new(id, title, keywords)` | 创建可执行指令；`.unavailable(reason)` 标记不可执行，`.with_keyword(word)` 追加关键词 |
| `CommandEntry::unavailable_reason()` | 可执行返回 `None`；不可执行返回原因，缺失或空白时回退 `DEFAULT_UNAVAILABLE_REASON` |
| `Synonyms` | 同义词组表；`built_in()` / `Default` 含内置中文常用同义词，`empty()` 为空表，`add(a, b) -> bool` 合并扩展，`terms(term)` 返回整组词，`is_empty()` |
| `search(entries, query, synonyms) -> Vec<SearchHit>` | 纯函数搜索；`SearchHit { index, id, rank }` 中 `index` 为原始切片下标 |
| `Palette` | 状态机：`is_open()`、`query()`、`selected()`、`results()`、`open`、`close`、`set_query`、`press` |
| `set_query(query, entries, synonyms) -> QueryUpdate` | `Stored` 或 `Truncated`；重算结果并把选中项重置为 0 |
| `press(key, entries, synonyms) -> PaletteOutcome` | 处理 `Toggle`（Ctrl+K）、`Escape`、`Up`、`Down`、`Enter` |
| `PaletteOutcome` | `Ignored`、`Opened`、`Closed`、`Selected(usize)`、`Run { id }`、`Unavailable { id, reason }` |
| `DocumentShortcut::new(shortcut, action)` | 调用方提供的文档快捷键及其动作名 |
| `shortcut_conflict(candidate, document) -> Option<ShortcutConflict>` | 检查候选快捷键是否与文档快捷键冲突；`ShortcutConflict { candidate, document, action }` |
| `PALETTE_SHORTCUT` | 默认面板快捷键 `"Ctrl+K"` |

公开上限常量：`MAX_QUERY_BYTES = 128`、`MAX_TERM_BYTES = 64`、`MAX_SYNONYM_GROUPS = 128`、`MAX_SYNONYM_TERMS = 256`、`MAX_TITLE_BYTES = 256`、`MAX_KEYWORD_BYTES = 128`、`MAX_KEYWORDS = 32`、`MAX_ENTRIES = 1024`、`MAX_SHORTCUT_BYTES = 64`。

## 规则

### 匹配与排序

- 查询先按 `MAX_QUERY_BYTES` 在字符边界截断，再去除首尾空白（只含空白视为空查询）；匹配使用小写比较，大小写不敏感，按子串命中。
- 同义词表以整词扩展查询：查询词命中同义词组时，整组词都参与匹配；因此 `抠图` 与 `去背景` 都能命中同一指令。内置同义词组包括 `抠图 / 去背景 / 移除背景 / 去除背景`，以及 `撤销/撤回`、`重做/恢复`、`保存/存盘`、`打开/载入`、`导出/输出`、`复制/拷贝`、`新建/创建`。
- 排序等级由高到低：`ExactTitle`（查询词或同义词等于标题）、`TitlePrefix`（标题前缀）、`Keyword`（任一关键词包含查询词或同义词）、`TitleContains`（标题中段包含）。同级按原始条目顺序稳定排列，排序键为 `(rank, index)`。
- 空查询返回全部条目（最多 `MAX_ENTRIES` 条），保持原始顺序，等级为 `All`。
- 匹配只读取每条标题前 `MAX_TITLE_BYTES` 字节、前 `MAX_KEYWORDS` 个关键词各前 `MAX_KEYWORD_BYTES` 字节、前 `MAX_ENTRIES` 条，保证工作量有界。

### 状态机与键盘

| 按键 | 打开时 | 关闭时 |
|---|---|---|
| Ctrl+K（`Toggle`） | 关闭并清空查询、选中项与结果，返回 `Closed` | 以空查询打开并列出全部条目，返回 `Opened` |
| Esc（`Escape`） | 关闭并清空查询、选中项与结果，返回 `Closed` | 不改变状态，返回 `Ignored` |
| Up / Down | 在结果中循环移动选中项：0 再向上回到末尾，末尾再向下回到 0；无结果时返回 `Ignored` | 不改变状态，返回 `Ignored` |
| Enter | 对选中的可执行指令返回 `Run { id }` 并关闭清空；不可执行返回 `Unavailable { id, reason }` 且查询、结果、选中项与打开状态都不变；无匹配或不存在的指令返回 `Ignored` | 返回 `Ignored` |

- `selected` 是 `results()` 的下标；`set_query` 每次把选中项重置为 0，并重新计算结果。
- 回车按结果中的 `id` 在当前条目中查找指令，条目顺序变动时不会误执行其他指令。

### 快捷键冲突

`shortcut_conflict(candidate, document)` 复用 `crate::shortcuts::same` 的比较规则：按键与修饰键相同即冲突，忽略按键大小写并等同 Ctrl 与 Cmd。函数返回调用方顺序中的第一条冲突，包含候选键、冲突的文档快捷键及其动作名；无冲突、候选为空、无效或超长（超过 `MAX_SHORTCUT_BYTES`）时返回 `None`。方寸文档当前已把 Ctrl+K 用于 Break Apart，接入方应先用本函数检查 `PALETTE_SHORTCUT`，冲突时不得抢占文档快捷键，应提示原因或换用未占用的候选键。

### 边界与安全

- 查询超过 `MAX_QUERY_BYTES` 时按 UTF-8 字符边界截断并返回 `QueryUpdate::Truncated`，不会切断多字节字符。
- 同义词词条为空、超过 `MAX_TERM_BYTES`、自链接或超过组数 / 词数上限时 `Synonyms::add` 返回 `false` 且不修改表；匹配时大小写转换同样按字节上限截断。
- 非测试代码不使用 `unwrap`、`expect`、`panic!`、`todo!` 或未检查的越界访问；所有集合访问使用 `get`、`iter`、`position` 等安全接口，任何输入都不会 panic。

## 测试

`apps/tracedraw/src/assistant/command_search.rs` 内置 `#[cfg(test)] mod tests`，共 11 项离线测试，不访问网络、时钟或文件：

| 测试 | 覆盖点 |
|---|---|
| `ctrl_k_opens_and_closes_the_palette` | Ctrl+K 打开（空查询列出全部）与关闭清空 |
| `escape_closes_and_clears_the_query` | Esc 关闭并清空查询、选中项与结果，重新打开干净 |
| `chinese_synonyms_reach_the_same_command` | 内置同义词让「抠图」与「去背景」命中同一指令且结果一致 |
| `the_caller_can_extend_the_synonym_table` | 空表、扩展双向命中、大小写与空白、传递合并、非法词条拒绝 |
| `a_title_and_a_keyword_both_match_case_insensitively` | 标题、标题前缀、精确标题、英文与中文关键词、大小写不敏感 |
| `ranking_is_stable_and_an_empty_query_lists_everything` | 四级排序、同级保持原始顺序、大小写稳定、空查询与空白查询列出全部 |
| `up_and_down_move_the_selection_and_wrap_around` | 关闭时方向键无效、上下移动与首尾回绕、单结果保持 |
| `enter_runs_an_enabled_command_and_refuses_a_disabled_one` | 回车执行可执行指令并关闭；不可执行报告原因且状态不变；空白原因回退默认说明 |
| `enter_with_no_match_does_nothing` | 无匹配时结果为空，回车不改变任何状态；关闭时空车无效 |
| `shortcut_conflicts_with_document_shortcuts_are_reported` | Ctrl+K 与文档 Ctrl+K 冲突并带动作名；大小写与 Cmd 等价；其他键无冲突；无效文本无冲突 |
| `over_long_queries_are_cut_safely` | 超长 ASCII 与中文查询按字符边界截断、恰好上限原样保存、空输入与空条目安全 |

## 接入方式

```rust
let entries = vec![
    CommandEntry::new("view.zoom_fit", "适配窗口", &["缩放", "zoom"]),
    CommandEntry::new("bitmap.remove_background", "去掉背景", &["去背景", "抠图"])
        .unavailable("请先选中一张位图"),
];
let synonyms = Synonyms::default(); // 可继续 synonyms.add(...) 扩展

// 注册快捷键前检查冲突，文档已占用时不要抢占。
let document = vec![DocumentShortcut::new("Ctrl+K", "Break Apart")];
let conflict = shortcut_conflict(PALETTE_SHORTCUT, &document);

let mut palette = Palette::new();
// Ctrl+K -> press(PaletteKey::Toggle, ...)
// 文本变化 -> set_query(text, &entries, &synonyms)
// Esc / Up / Down / Enter -> press(PaletteKey::..., &entries, &synonyms)
// outcome 为 Run { id } 时由调用方执行对应指令。
```

- 渲染与输入框接入、Ctrl+K 冲突时的界面提示、24 个语言包键均不在本次范围；本次不新增语言包键。接入时指令标题、不可执行原因与冲突提示文案由调用方经 i18n 提供，面板按 `palette.is_open()`、`palette.query()`、`palette.results()` 与 `palette.selected()` 绘制。
- `mod.rs` 仅新增一行 `pub mod command_search;`。

## 本地验证结果与未验证项

本机没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`），按任务约定未在本地编译或运行测试：

- 已完成：逐行按编译器视角复核方法名、字段与类型；与 `crate::shortcuts::parse` / `same`、`assistant/mod.rs` 注册行核对；用检索确认模块与文档无 U+2014 长破折号、非测试代码无 `unwrap` / `expect` / `panic!` / `todo!`；`git diff --check` 通过，改动仅 3 个文件。
- 未验证：真实 `cargo test -p tracedraw --lib assistant::command_search`、`cargo clippy --workspace --tests`、wasm32 编译与渲染接入后的界面行为，需由云端 CI 与后续面板 PR 验证。

云端可运行：

```sh
cargo test -p tracedraw --lib assistant::command_search
cargo clippy --workspace --tests
```

## 可回退方法

本次改动仅新增一个纯逻辑模块、`assistant/mod.rs` 一行注册与本文档，无数据迁移、无依赖或配置变化。回退时删除 `apps/tracedraw/src/assistant/command_search.rs`、删除 `mod.rs` 中的 `pub mod command_search;` 一行并删除本文档即可，不影响任何已有功能与测试。
