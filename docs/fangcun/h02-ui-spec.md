# H02 统一界面规范（2026-12-24）

## 背景

H01 已定宿主：**eframe/egui**（无新位图宿主）。H02 在其上建立统一界面规范，供 H03（能力协商）之后的 UI 组件使用。
依赖：H01（完成）+ G10（模型评测，可先起草规范，不阻塞于 G10 完成）。

## 现状盘点（基于 `main` 仓库事实）

| 项 | 现状 |
|---|---|
| 宿主 | eframe/egui，`apps/tracedraw/src/main.rs` 为薄入口，`Shell` 在 `lib.rs` 管理窗口生命周期 |
| 主题 | `apps/tracedraw/src/theme.rs`：`Theme` 枚举（Light/MediumDark/Dark/HighContrast）、`Palette`、`Tokens`（`title_bar`、`panel`、`text`、`text_dim`、`window_border`、`field`、`border`、`tab_strip`、`tool_button` 等）、`link_color()` |
| 品牌色 | `apps/tracedraw/src/ui/brand.rs`：TOP_LEFT `#261CE5` / TOP_RIGHT `#0D09AD` / BOTTOM `#00026A`（深蓝渐变）、CURVE `#B4C0FF`、NAME_ACCENT `#FD8601`（橙）、TAGLINE `#DCE0FF` |
| 对话框 | `ui/chrome.rs`：31px 白色标题栏、5px 白框、浅灰 body、居中型窗口；控件高度 FIELD_H=28、行距 ROW_PITCH=33、标题 13px |
| 工具栏 | `ui/bars.rs`：`Tokens::panel()`、`Tokens::tool_button()`、`Tokens::tab_strip()`、`Tokens::text_dim()`；工具图标 `ui/btn_icons.rs` |
| AI 面板 | `ui/assistant_docker.rs`（助手侧边栏）、`ui/ai_bar.rs`、`ui/ai_docker.rs`、`ui/ai_generate_docker.rs` |
| 多语言 | `i18n` 模块，界面文本走语言包；品牌文案「方寸 Draw」 |

## 规范草案

### 1. 颜色体系（以现有 Tokens 为锚点，不引入新主题）

Palette 字段（`theme.rs`）：`panel / menu_bar / panel_dark / border / icon_off / text / text_dim / page_shadow / page_border / ruler_bg`；`Tokens` 宏从当前 `Theme` 的 Palette 取色。

| 角色 | 取值 | 说明 |
|---|---|---|
| 主背景（面板） | `Tokens::panel()` | egui 默认浅灰，一致 |
| 文字 | `Tokens::text()` / `text_dim()` | 以当前主题为准（Light/Dark/HighContrast） |
| 强调 | `Tokens::ACCENT`（靛蓝 `#261CE5`，全主题一致） | 仅用于选中/悬停/主按钮；品牌橙 `#FD8601` 仅作 `brand::NAME_ACCENT` 用于品牌区 |
| 链接 | `link_color()`：浅色 `Tokens::ACCENT`，暗色 `#8C8AF8`，高对比用 `hot_light` | 统一走该函数 |
| 危险 | `#D02B2B`（`ui/bars.rs` 私有常量 `ROWS_ALERT_RED`） | 后续可上移到 `theme.rs` 统一管理 |
| 品牌渐变 | `brand.rs` 三色 | 仅用于启动页/About 等品牌区 |

**禁止**：在面板中直接使用未注册的 `Color32::from_rgb` 硬编码值；新增颜色先落到 `Tokens` 或 `theme.rs` 的 Palette。具体 RGB 取值在 H02 细化时以 Theme 实测值为准，本表不预设。

### 2. 控件形态（基于 `chrome.rs` 对话框规范）

| 控件 | 规范 |
|---|---|
| 窗口标题栏 | 31px 白底、深色文字、1px 边框、右对齐关闭按钮；悬停红色（`CLOSE_HOVER`） |
| 对话框主体 | 31px 标题栏 + 5px 白框包围浅灰 body；正文居中于主窗口 |
| 字段行 | 标签右对齐、28px 字段高、行距 33px；焦点蓝色（`FIELD_FOCUS`） |
| 按钮 | 默认白底灰边；主按钮用 `Tokens::ACCENT` 填充或边框；危险按钮 `#D02B2B` |
| 列表 | 白底灰边，焦点态蓝边；行高 28 |
| Tab | `tab_strip()` + `tool_button()` 形态 |

### 3. 尺寸与间距

| 项 | 值 |
|---|---|
| 字段/按钮高 | 28px |
| 行距 | 33px |
| 小控件（工具图标） | 24–28px 格 |
| 面板间隙 | 4px（现有 `Margin::spacing` 惯例） |

### 4. 字体与排版

- 界面文本统一走 `i18n` 语言包；
- 标题 13px（`TITLE_FONT`），正文 13px，数字/代码 12px；
- 界面字体为 `Selawik`（已内置于 `apps/tracedraw/assets/fonts/`）；当前仓库**未内置**中文字体（无 `Noto Sans CJK`），中文回退依赖系统字体，后续如需跨端一致再随包内置。

### 5. AI 面板统一（H03 前置）

| 位置 | 职责 |
|---|---|
| 左侧 `assistant_docker` | 助手对话、命令列示、历史记录 |
| 顶部 `ai_bar` | 快捷命令输入（Prompt 输入 + 发送） |
| 右侧 `ai_generate_docker` | AI 生成/编辑预览、参数 |
| **样式** | 所有面板共享 `chrome` 边框/标题栏规范、`Tokens` 色系、28px 字段高 |

### 6. 图标规范

- 工具图标集中 `ui/btn_icons.rs`，单图标 24px 格；
- 图标风格统一（线性/面性二选一，H03 定）；
- 悬停态用 `Tokens::ACCENT` 高亮。

### 7. 布局网格

- 主窗口内页采用 8px 网格；
- 侧边栏宽度建议 320–420px，可拖拽；
- 工具栏行高 48px（双图标行）。

## 执行规则

1. 新增 UI 组件先对照本规范检查颜色/控件/尺寸；
2. 需要新颜色/新控件形态 → 先加到 `Tokens` 或 `chrome.rs`，再在组件中使用；
3. 既有组件与本规范冲突的，列入 H03 后的迁移清单。

## 证据与依据

- `apps/tracedraw/src/theme.rs`（Tokens/Palette/Theme）
- `apps/tracedraw/src/ui/brand.rs`（品牌色）
- `apps/tracedraw/src/ui/chrome.rs`（对话框形态）
- `apps/tracedraw/src/ui/bars.rs`（工具栏）
- `apps/tracedraw/src/ui/assistant_docker.rs`（AI 面板）
- `apps/tracedraw/src/ui/btn_icons.rs`（图标）

## 与任务表衔接

- H02 状态更新为 **DOING**（规范草案完成，待 G10 评测后细化，可先供后续 UI 使用），证据路径：本文档。
- H03 依赖 H02 + G10；G10 未完成期间，H02 草案可作为 UI 实现基准先行落地。
