# A03 命令映射表

基线提交 `9795a6812705190a909c7eddc38ef402b6cb8165`，分支 `fangcun-dev`。行号对应基线源码，后续改动后需复核。
本表说明：原生助手要复用宿主已有命令，不需要新增等价命令；模型只提交意图，宿主负责绑定对象与执行。

## 通用执行入口

| 入口 | 位置 | 说明 |
|---|---|---|
| `App::run(cmd)` | `apps/tracedraw/src/app.rs:7645` | 单条命令；UI 只构造命令，不直接改文档 |
| `Engine::run` / `run_with_label` | `crates/core/src/engine.rs:383,388` | 应用命令并写历史 |
| `Engine::run_batch(label, cmds)` | `crates/core/src/engine.rs:466` | 原子批处理，一步撤销 |
| `Engine::begin_group()` / `end_group(mark, label)` | `crates/core/src/engine.rs` | 把多条命令并成一个撤销步 |
| `Engine::revision()` | `crates/core/src/engine.rs` | 修订号，用于快照失效判断 |

## 1. 移动（mm）

调用链：

```
菜单/方向键/属性栏
  -> App::nudge(d: Vec2)                      apps/tracedraw/src/app.rs:10727
  -> App::transform_selection(Affine::translate(d))   app.rs:10693
       -> engine.begin_group()
       -> Command::TransformShapes { shapes, transform }   crates/core/src/command.rs:313
       -> App::run(cmd) -> Engine::run
       -> compensate_unlocked_clip_frames / apply_hinting / reflow_chains_of
       -> engine.end_group(mark, label)
```

- 单位：模型坐标为毫米；页面左上为原点，向右、向下为正（与规格第 4 页一致，需在适配层只转换一次）。
- 一次 `transform_selection` 对应一个撤销步（组内后续命令同属该步）。
- 其它入口同样落到 `Command::TransformShapes`：`app.rs:8545`、`app.rs:9490`。
- 精确移动（A07）建议直接构造 `Affine::translate((dx_mm, dy_mm))` 并调用 `transform_selection`，与方向键同一条链路。

## 2. 字号（pt）

调用链：

```
文字属性栏 / Ctrl+8 / Ctrl+2
  -> App::step_text_size(up)                  apps/tracedraw/src/app.rs:12761
       (改 App::text_size_pt，范围 1.0..=3000.0)
  -> App::apply_text_style()                  apps/tracedraw/src/ops2.rs:5141
       -> App::text_apply_style(f)            apps/tracedraw/src/text_editing.rs:1391
       -> Command::SetShapeKind { shape, kind: ShapeKind::Text { spans, origin, frame, align, para, on_path } }
       -> engine.run_batch("Text Style", &cmds)      crates/core/src/engine.rs:466
```

- 字号存在 `TextSpan.size_pt`（pt）；显示值 = `size_pt × text_scale(id)`，文字自身缩放需计入（`ops2.rs` 中 `/ scale` 的换算）。
- 24 pt 加 20% = 28.8 pt：直接令 `size_pt = 24 × 1.2`，不要用键盘步进（步进值来自设置 `text_increment_pt`）。
- 只改字号时 `apply_text_style` 只写入 `size_pt`，其余 span 字段保持不变。
- 脚本通道已有等价调用 `set_text_style`（`apps/tracedraw/src/scripting.rs:1926`），可作回归对照。

## 3. 填充

调用链：

```
对象 > 编辑填充 / 调色板左键 / 交互式填充栏
  -> Command::SetFill { shapes, fill: Fill }   crates/core/src/command.rs:324
  -> App::run(cmd)                             app.rs:8484, 8566, 10232, 10303
```

- 纯色填充保留透明度：透明度走 `Command::SetOpacity`（`command.rs:410`）或 `SetEffectsAndOpacity`，不要用填充色 alpha 代替。
- 描边对应 `Command::SetStroke`（`command.rs:328`）/ `PatchStroke`（`command.rs:335`）。
- 填充类型枚举在 `crates/core/src/style.rs`（`Fill`），单位与颜色模型见 `crates/core/src/color.rs`。

## 4. 撤销 / 重做

调用链：

```
编辑 > 撤销 / Ctrl+Z
  -> App::undo()                               apps/tracedraw/src/app.rs:10799
       -> 曲线步骤、文本编辑收尾、选择步骤等前置处理
       -> Engine::undo()                       crates/core/src/engine.rs:754
编辑 > 重做 / Ctrl+Shift+Z
  -> App::redo()                               apps/tracedraw/src/app.rs:10847
       -> Engine::redo()                       crates/core/src/engine.rs:763
```

- `run_batch` 或 `begin_group/end_group` 内的多条命令由一次撤销整体还原，满足"一次撤销还原整批"。
- 历史长度与标签：`Engine::undo_len()`（`engine.rs:938`）、`undo_label()`（`engine.rs:988`）、`redo_label()`（`engine.rs:998`）。
- 撤销只改文档，不触碰磁盘文件（导出是独立动作）。

## 5. 导出

调用链：

```
文件 > 导出 (menu.file.export -> Action::Export)   apps/tracedraw/src/ui/menus.rs:874
  -> Dialog::Export(ExportState)                   apps/tracedraw/src/ui/menus.rs:3945-3949
  -> export::prepare_export(app, path, st)         apps/tracedraw/src/export.rs:344
       -> export_document / export_page_indexes    export.rs:179, 253
  -> ExportWork::run()                             export.rs:314 (export() 为同步封装)
```

`ExportState`（`apps/tracedraw/src/ui/dialogs.rs:64`）可用字段（原生导出面板可直接复用）：

| 字段 | 含义 |
|---|---|
| `format` / `dpi` / `quality` / `web` | 格式、分辨率、JPEG 质量、Web 优化 |
| `all_pages` / `page_list` / `pages` / `spreads` / `separate_pages` / `page_names` | 页面范围与逐页输出 |
| `selection_only` / `all_objects` | 只导选中、导出全部对象 |
| `pdf_cmyk` / `pdf_standard` / `pdf_compress` / `pdf_quality` / `pdf_target` / `pdf_target_mb` | PDF 色彩与压缩 |
| `transparent` / `anti_alias` / `text_as_curves` / `svg_text` / `ai_version` / `bleed_mm` / `ico_size` | 透明、抗锯齿、转曲、SVG 文本、版本、出血 |

结论：旧 MCP 插件缺失的"模式 CMYK、缩放、压缩、转曲、透明、逐页/逐对象批量、宽高"等，在宿主原生导出里**已有对应字段**；原生助手应直接复用 `ExportState` 与 `prepare_export`，不要再造本地后处理。

## 复用建议（供 A04 及之后）

- 新面板的"精确移动、字号、填充"直接构造上述命令并走 `App::run` / `run_batch`；不新增核心命令。
- 预览（A08）在隔离副本上模拟：可复制 `Document` 后在副本引擎上 `run`，不触碰当前文档与历史。
- 原子批处理（A09）用 `engine.run_batch` 或 `begin_group/end_group`；失败时整批不生效。
- 目标守卫（A06）需读取锁定/隐藏/只读/组状态：`Command::SetLocked`、`SetVisible` 对应的文档字段在 `crates/core/src/document.rs`。
