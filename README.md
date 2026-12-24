<p align="center">
  <img src="assets/icon/tracedraw-256.png" alt="方寸 Draw" width="120">
</p>

<h1 align="center">方寸 Draw · FANGCUN</h1>

<p align="center">
  <b>一句中文，改到毫米。预览后，一次确认。</b><br>
  面向广告图文与标识制作的开源矢量设计软件 · Windows / macOS
</p>

**从门头招牌到展会背板，方寸 Draw 让你直接在矢量原稿上改字、调色、排版。** 我们正在把中文指令接入画布，让 AI 助手按你选中的对象和指定的尺寸改稿，改完仍能逐字、逐个图形继续编辑。

<p align="center">
  <img src="docs/images/tracedraw-hero.jpg" alt="湖景海报的标题处于选中状态，右侧显示图层列表" width="820"><br>
  <sub>矢量排版示例 · 选中海报标题，单独调整文字。图片来自上游 TraceDraw。</sub>
</p>

### 一句话，改两处

> 把主标题上移 3 毫米，字号加大 20%。

在测试中的中文指令面板里，选中一行 24 磅的标题，输入这句话，方寸会先展示预览。**上移 3 毫米，字号从 24 磅变为 28.8 磅**。确认后，两步修改一起生效，一次撤销就能回到原稿。改完的标题仍是可编辑的文字。

<p align="center">
  <img src="docs/fangcun/reports/img/assistant-panel.png" alt="方寸 Draw 画布右侧停靠的助手面板" width="820"><br>
  <sub>方寸 Draw 界面 · 右侧为早期助手面板，中文指令功能仍在测试。</sub>
</p>

### 为反复改稿而设计

- **精度落到画布上。** 基于 <a href="https://github.com/tracedraw/tracedraw">TraceDraw</a> 的矢量编辑能力，支持 CDR 文件读写、图文排版和 PDF 导出。复杂 CDR 文件的还原程度取决于版本与所用效果，交付前请核对版面。
- **修改范围由你选。** 先核对选中的对象，再预览修改。换页、换稿或更换选区后，旧预览失效，避免把上一版的指令用在下一版上。
- **图稿留在自己手里。** 常用中文指令可在本地解析。在线模型默认关闭，整份图稿不会随指令自动发送。需要专心排版时，也可以关掉助手。

## 开发进度 · 技术预览

截至 2026-12-24，主分支已完成 **17 / 130 项**，其中技术预览阶段完成 **17 / 20 项**。以下按开发任务统计，已发布安装包的功能以[版本说明](https://github.com/mxl2498/fangcun-draw/releases)为准。

| 阶段 | 进度 | 关键能力 |
|---|---|---|
| 原生编辑与撤销 | 10 / 10 | 面板停靠、选区保护、精确移动、隔离预览、批量应用与撤销 |
| 中文指令与校样 | 7 / 10 | 已完成指令解析、字号与颜色、计划校验、模型适配、数据发送控制、多步指令和请求取消 |
| 接下来 | 尚未计入完成数 | [中文指令面板正在测试](https://github.com/mxl2498/fangcun-draw/pull/46)，随后推进 PDF 校样另存和双页广告实测 |

[查看完整任务表](docs/fangcun/DesignTasks-v1.1.csv) · [查看开发交接记录](HANDOFF.md) · [参与项目](docs/fangcun/JOIN.md)

## 路线图（13 个阶段 / 130 项）

| 里程碑 | 阶段 | 内容 |
|---|---|---|
| 0.1 技术预览 | A、B | 原生接入与可回退编辑；从指令到可交付校样 |
| 0.1 首版 | Q、U、R、P | 快速开始与生图；新手与专业共用画布；高清放大；位图联动与生产出稿 |
| 0.2 首版增强 | C、D、V | 精确排版；中文文字与品牌样式；文件可靠性 |
| 0.3 生产增强 | E、F | 印前检查与副本输出；批量制作与节省材料 |
| 0.4 智能辅助 | G | 多方案与自动复查 |
| 0.5 双端验证 | H | 位图端深度集成 |

每个阶段 10 项任务，按依赖推进。

## 如何参与

**第一次来？请看[新朋友加入指南](docs/fangcun/JOIN.md)。** 不会写代码也能参加。复制指南里的指令，让 AI 帮你选任务、反馈问题或提交改动。

```sh
git clone https://github.com/mxl2498/fangcun-draw.git
cd fangcun-draw
cargo build -p tracedraw          # 构建桌面端
cargo test --workspace           # 全量测试
cargo run --release -p tracedraw # 运行
```

- 任务表：[`docs/fangcun/DesignTasks-v1.1.csv`](docs/fangcun/DesignTasks-v1.1.csv)（130 项，含依赖、完成标准、状态与证据）
- 开发规格：[`docs/fangcun/DesignSuite-v1.1.md`](docs/fangcun/DesignSuite-v1.1.md)
- 路线图与阻塞项：[`docs/fangcun/ROADMAP.md`](docs/fangcun/ROADMAP.md)
- 当前进度与交接：[`HANDOFF.md`](HANDOFF.md)
- 上游贡献约定：[`AGENTS.md`](AGENTS.md)（命令化修改、测试把关、毫米单位、英文代码与注释）
- 提交信息用英文并带 `Signed-off-by:`（DCO）；新增用户可见功能请同步更新 `docs/features.md`
- 认领任务、讨论方案请开 Issue；每完成一项请更新任务表状态与证据路径

## 与上游的关系

本仓库是 [TraceDraw](https://github.com/tracedraw/tracedraw) 的 fork（基线提交 `9795a6812705190a909c7eddc38ef402b6cb8165`）。
上游的文档、许可与归属声明保持原样，本仓库与上游各自独立维护。

本仓库以单个初始提交发布，未包含上游的提交历史。上游远端已配置为 `upstream`，合并上游更新时使用：

```sh
git fetch upstream
git merge --allow-unrelated-histories upstream/main
```

## 许可

MIT OR Apache-2.0（见 [`LICENSE-MIT`](LICENSE-MIT)、[`LICENSE-APACHE`](LICENSE-APACHE)、[`ATTRIBUTION.md`](ATTRIBUTION.md)）。

> 品牌名称与图标为概念稿，尚未完成商标检索与矢量规范制作。

---

<details>
<summary>上游 TraceDraw 原文档（点击展开）</summary>

> [!WARNING]
> **Holiday break:** from **December 21, 2026** until **early January 2027** (around January 4), new releases and replies to issues and pull requests may be slower than usual. Thanks for your patience, and happy holidays!

<p align="center">
  <img src="assets/icon/tracedraw-256.png" alt="TraceDraw" width="120">
</p>

<h1 align="center">TraceDraw</h1>

<p align="center">
  <b>Vector illustration, page layout and print; an open-source, clean-room vector editor written from scratch in pure Rust.</b><br>
  Pages and layers, curves and nodes, artistic and paragraph text, fills and outlines, live effects, symbols, PDF/X and real <code>.cdr</code> files,<br>
  in one native program for Windows, macOS and Linux, and in the browser.
</p>

<p align="center">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="Windows, macOS, Linux and the browser" src="https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux%20%C2%B7%20Web-native-1f6fc5?style=flat-square">
  <img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-444444?style=flat-square">
  <img alt="Status: alpha" src="https://img.shields.io/badge/status-alpha-d97706?style=flat-square">
  <img alt="21 interface languages" src="https://img.shields.io/badge/interface-21%20languages-7b5cff?style=flat-square">
</p>

<p align="center">
  <a href="https://github.com/tracedraw/tracedraw/releases"><b>Download</b></a> &middot;
  <a href="https://apps.microsoft.com/detail/9P50L12VHF33">Microsoft Store</a>* &middot;
  <a href="https://tracedraw.github.io/tracedraw/">Open it in the browser</a> &middot;
  <a href="docs/features.md">Feature status</a> &middot;
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="https://apps.microsoft.com/detail/9P50L12VHF33"><img src="https://get.microsoft.com/images/en-us%20dark.svg" alt="Get it from Microsoft" width="200"></a>
</p>

<p align="center">
  <sub>* The <a href="https://apps.microsoft.com/detail/9P50L12VHF33">Microsoft Store</a> version is signed and updates itself, but each version must pass the Store's certification first (hours to days), so it is often one or more releases behind the <a href="https://github.com/tracedraw/tracedraw/releases/latest">latest download</a>.</sub>
</p>

<p align="center">
  <sub>Alpha: expect bugs. A <code>.cdr</code> file that does not open right? <a href="https://github.com/tracedraw/tracedraw/issues/new?template=cdr_file.yml">Send it in an issue</a>: sample files are what improves the reader most.</sub>
</p>

<br>

<p align="center">
  <img src="docs/images/tracedraw-hero.jpg" alt="TraceDraw with an illustrated poster of a lake at dusk: the title is selected, the property bar shows its font, size and alignment, and the Objects panel lists the five layers and their named objects" width="100%">
  <br>
  <sub>A poster drawn on five layers, its title selected, every object named in the Objects panel.</sub>
</p>

<p align="center">
  <a href="#features">Features</a> &middot;
  <a href="#everything-in-the-box">Everything in the box</a> &middot;
  <a href="#cdr-files-read-and-written-independently">.cdr files</a> &middot;
  <a href="#made-to-be-automated">Automation</a> &middot;
  <a href="#under-the-hood">Under the hood</a> &middot;
  <a href="#get-started">Get started</a> &middot;
  <a href="#help-wanted">Help wanted</a> &middot;
  <a href="#downloads">Downloads</a>
</p>

<br>

<table>
  <tr>
    <td width="25%" valign="top">
      <h3>A full desktop workspace</h3>
      Menu bar, context-sensitive property bar, toolbox with flyouts, 49 dockable panels, colour palette, rulers, guides and a page navigator, all set out for long working sessions.
    </td>
    <td width="25%" valign="top">
      <h3>Native and light</h3>
      One program per platform built with egui, a CPU renderer for exact output and no runtime to install. No Electron, no web view; it runs on PCs from 2010 with OpenGL 2.1, and the same code runs in the browser as WebAssembly.
    </td>
    <td width="25%" valign="top">
      <h3>Opens your files</h3>
      A clean-room <code>.cdr</code> reader for format versions 1 to 27 and a writer for versions 7 to 27, plus SVG, PDF, AI, EPS and PostScript, DXF, PSD, EMF, WMF, HPGL, PMD, spreadsheets and text documents.
    </td>
    <td width="25%" valign="top">
      <h3>Ready for scripts and agents</h3>
      Every change is a command with undo, so the same engine answers the window, the command line, JavaScript and an MCP server.
    </td>
  </tr>
</table>

<br>

## Features

Every screenshot is TraceDraw itself, captured headless by
`scripts/visual/readme_shots.sh` from drawings made from scratch by
`apps/tracedraw-cli/examples/showcase.rs`. Some are in the Dark and
Medium Dark themes (Options &rsaquo; Customization &rsaquo; Appearance,
or the moon button at the right of the status bar).

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-curves.jpg" alt="A leaf drawn with smooth curves; the Shape tool has every node selected, showing the handles, and the property bar shows the node buttons" width="100%">
      <br>
      <sub>The Shape tool on a leaf, every node selected with its handles.</sub>
      <h3>Curves you can shape</h3>
      Draw with Freehand, Bezier, Pen, Curvature Pen, B-Spline, Polyline and 3-Point Curve, then work the nodes: cusp, smooth and symmetrical, add, delete, join, break, extract, reduce, align, line to curve and back, and an elastic mode that moves a whole run of nodes.
      <br><br>
      Shaping tools (weld, trim, intersect, simplify, front and back minus, and live combinations that stay editable), the Shape Builder (drag across overlapping parts to merge them, Alt to take them away), Join, Smear, Twirl, Attract, Repel and Roughen, Knife, Eraser, Crop and Segment Delete reshape the rest.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-effects.jpg" alt="A page of six live effects (Blend, Contour, Extrude, Drop Shadow, Envelope and Distort) with the blend selected and the Blend panel open on the right" width="100%">
      <br>
      <sub>Six live effects on one page; the blend's steps and accelerations in its panel.</sub>
      <h3>Effects that stay live</h3>
      Blend, Contour, Extrude, Drop Shadow, Inner Shadow, Block Shadow, Envelope, Distort, Perspective, Bevel, Symmetry, thirteen Lens types (one runs any bitmap effect over what lies beneath) and Transparency with merge modes. Each one is kept with its object and stays editable from its panel or the property bar: change the steps of a contour, send a blend along a path, move an envelope's nodes.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-type.jpg" alt="A page of type at 100 percent: a headline, two columns of justified paragraph text with drop caps and hyphenation, and the Text panel with character and paragraph settings" width="100%">
      <br>
      <sub>Two justified columns with drop caps and hyphenation, and the Text panel.</sub>
      <h3>Type that sets properly</h3>
      Artistic text for headlines and paragraph text in frames: columns, justification, hyphenation, indents, tabs, bullets, drop caps, leading and tracking, text wrapped round objects, fit to frame and text on a path. Shaping comes from the system's fonts, OpenType features included.
      <br><br>
      Spell check, find and replace, a glyph browser and a font manager that substitutes missing fonts keep long documents in order.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-fills.jpg" alt="Eight tiles filled with uniform, linear, radial, conical, square, pattern, texture and mesh fills; the Interactive Fill tool shows the gradient's handles on the linear tile" width="100%">
      <br>
      <sub>Eight fill types; the Interactive Fill tool editing a gradient on the object.</sub>
      <h3>Every kind of fill</h3>
      Uniform colour in RGB, CMYK, Gray, HSB, HSL, Lab and YIQ; gradient fills with any number of stops (linear, radial, conical, square); two-colour, bitmap and vector patterns; procedural textures; mesh fills; and Area Fill for closed regions. The Interactive Fill and Mesh Fill tools edit them right on the object.
      <br><br>
      Outlines take widths, dashes, arrowheads, calligraphic nibs, caps and corners.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-bitmaps.jpg" alt="The poster placed as a bitmap with the Swirl dialog open, showing the bitmap before and after the effect" width="100%">
      <br>
      <sub>Effects &rsaquo; Distort &rsaquo; Swirl, previewed before and after.</sub>
      <h3>Bitmaps, too</h3>
      Place PNG, JPEG, BMP, GIF, TIFF, WebP and JPEG XL images, or turn vectors into a bitmap, then use 111 bitmap effects in seventeen groups, each with its own dialog and a before and after preview. Effects stay in the object's list in the Properties panel, where they can be changed, hidden or removed.
      <br><br>
      Colour modes, a colour mask, background removal on this computer (no AI needed), straighten, crop and resample complete the set.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-trace.jpg" alt="The Trace Bitmap dialog with the Flat Colors preset: the bitmap before and its traced curves after, with the detail, smoothing and colour settings" width="100%">
      <br>
      <sub>Trace Bitmap with the Flat Colors preset: the bitmap and the curves it becomes.</sub>
      <h3>From pixels to curves</h3>
      Trace Bitmap turns images into editable curves: Automatic trace in one click, outline tracing in up to 256 colours with background removal, centreline tracing for drawings, eight presets from technical illustration to high quality image, and a Geometric shapes option that turns logo edges into exact straight lines, arcs and circles. The dialog previews the trace before it is made.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-export.jpg" alt="The Export dialog set to PNG at 300 dpi: a preview of the page, a transparent background option, the size in pixels and an estimated file size" width="100%">
      <br>
      <sub>Export as PNG with a preview, the size in pixels and an estimated file size.</sub>
      <h3>Out in any format</h3>
      SVG, PDF (with PDF/X-1a, X-3 and X-4 and bleed), EPS, PostScript, AI, DXF, EMF, WMF, HPGL, PSD and HTML, and PNG, JPEG, JPEG XL, WebP, GIF, BMP and TIFF at any resolution. The Export dialog previews the result and estimates its size.
      <br><br>
      Print goes through a PDF, with imposition, booklets, marks, separations and Preflight checks; Data Merge fills a design from a CSV or XLSX file.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-languages.jpg" alt="The page of type in TraceDraw with the interface in Japanese: menus, property bar, Text panel and status bar" width="100%">
      <br>
      <sub>The same page with the interface in Japanese.</sub>
      <h3>In your language</h3>
      English, Chinese (Simplified), Hindi, Spanish, French, Arabic with a right-to-left layout, Bengali, Russian, Portuguese (Brazil), Indonesian, German, Japanese, Chinese (Traditional), Italian, Dutch, Polish, Turkish, Czech, Lao, Vietnamese and Esperanto, with system fonts found for every script. Options &rsaquo; Global switches the language at once.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-templates.jpg" alt="The New from Template dialog: a search field, source and category lists, a grid of template thumbnails with the invoice picked, and a details pane with its category and page size" width="100%">
      <br>
      <sub>File &rsaquo; New From Template with the invoice picked.</sub>
      <h3>Start from a template</h3>
      Blank pages in the usual sizes and designed templates (business cards, flyers, a poster, a letterhead, a certificate, an invoice, a banner, a social post, a label), every part an ordinary editable object. Search them, filter by category, and keep your own: File &rsaquo; Save as Template puts a drawing in the list.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-ai.jpg" alt="The AI Generate docker in the dark theme with a prompt, the Watercolor style and the Warm palette picked, next to the poster" width="100%">
      <br>
      <sub>The AI Generate docker, in the dark theme.</sub>
      <h3>AI with your own keys</h3>
      Create pictures from a prompt with aspect ratio, style and palette presets, remix a selected picture, create vectors (a generated illustration traced into curves), remove a picture's background, and draw shapes from a request in words. TraceDraw has no AI of its own and no account: Tools &rsaquo; Options &rsaquo; AI connects the services you choose (Google Gemini, OpenAI or compatible APIs, local servers included), and nothing is sent until you ask.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-painterly.jpg" alt="A landscape painted with painterly brushes (watercolour sky, ink wash and dry brush hills, bristle and fur grass, speckled flowers) with the brush picker open on the property bar" width="100%">
      <br>
      <sub>The Painterly Brush tool and its brush picker.</sub>
      <h3>Paint with brushes</h3>
      Twelve painterly brushes in three groups (chalk, charcoal, pastel; ink wash, watercolour, dry brush; bristle, fur, spray, speckle, cloud, silk ribbon) paint freehand strokes or the outline of any object. A brushstroke stays a curve: reshape it with the Shape tool, recolour it from the palette, change its brush, size or transparency, and export it to SVG and PDF.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-perspective.jpg" alt="Draw in Perspective in the medium dark theme: a one-point grid over a room with checked floor tiles, windows and doors on the walls and lights on the ceiling" width="100%">
      <br>
      <sub>Draw in Perspective with a one-point grid.</sub>
      <h3>Draw in perspective</h3>
      One-, two- and three-point grids with vanishing points you drag. Whatever you draw with a drawing tool lands on the floor, a wall or the ceiling in perspective, as an exact perspective effect you can still edit. Variable-width outlines, focus mode, a multipage view, an export panel for many assets at once and review comments round out the drawing window.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-builder.webp" alt="The Shape Builder on the overlapping outlines of a weather icon: a drag across the cloud's circles and base lights up every part it crosses, and the Hints panel explains the tool with pictures" width="100%">
      <br>
      <sub>The Shape Builder: a drag lights up the parts it will merge.</sub>
      <h3>Build shapes from overlaps</h3>
      Select overlapping objects and the Shape Builder shows every part they cut each other into. Drag across parts to merge them into one new object, Alt+drag to take them away, click one to make it an object of its own. Guidelines can cut the parts too, and Combine Live keeps weld, intersect and the minus operations editable as a group.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-picture.webp" alt="The picture editing mode on the poster: a rectangle selection round the mountains with Hue/Saturation/Lightness previewed inside it, the image toolbox on the left and the Effects panel on the right" width="100%">
      <br>
      <sub>Image &rsaquo; Edit Inside: an adjustment previewed inside a selection.</sub>
      <h3>Edit pictures inside the drawing</h3>
      A double click turns the window into an image editor for that picture, with its own menus, toolbox and panels: layers with masks and 28 merge modes, rectangle, lasso, magic wand and quick mask selections, brushes, clone, heal, dodge, burn, liquify, gradients, adjustment layers, any bitmap effect inside the selection and its own undo. Finish puts it back as one undo step.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-generators.webp" alt="The Shape Generator panel set to Guilloche, with two rosettes of fine wavy lines made on the page, one inside the other in navy and magenta" width="100%">
      <br>
      <sub>Object &rsaquo; Create &rsaquo; Shape Generator: two guilloche rosettes.</sub>
      <h3>Patterns on demand</h3>
      The Shape Generator makes 24 kinds of vector pattern with a live preview: dot grids, Truchet tiles, tessellations, line waves, wavy rings, field lines, iso blocks, Voronoi cells, stippling, halftone, spirographs, guilloche, fractals, Penrose tilings, hatching and more. Each comes in as ordinary curves or as a pattern fill; Symbol Scatter, Frame Generator and 3D Revolve and Inflate sit beside it.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/tracedraw-tracecut.webp" alt="The TraceCut window on a sheet of stickers: CutContour with a 3 mm bleed and Merge overlaps, the red cut lines previewed round the badge, the star, the heart and the label" width="100%">
      <br>
      <sub>Tools &rsaquo; TraceCut: CutContour lines with a bleed, round each sticker.</sub>
      <h3>Ready for the cutter</h3>
      TraceCut prepares drawings for cutting plotters and CNC machines: plotter output in HPGL with knife offset and overcut, G-code toolpaths, CutContour lines that print-and-cut machines find by name, weeding, bridges, registration marks, shape nesting on sheets or rolls, cutting time and cost, eyelets, box makers and folded trays, all previewed before they are applied.
    </td>
  </tr>
</table>

<br>

## Everything in the box

<table>
  <tr>
    <td width="33%" valign="top">
      <h4>70 tools</h4>
      Pick &middot; Freehand Pick &middot; Free Transform &middot; Shape &middot; Smooth &middot; Smear &middot; Twirl &middot; Attract &middot; Repel &middot; Smudge &middot; Roughen &middot; Variable Outline &middot; Join &middot; Crop &middot; Knife &middot; Segment Delete &middot; Eraser &middot; Shape Builder &middot; Zoom &middot; Pan &middot; Freehand &middot; 2-Point Line &middot; Bezier &middot; Pen &middot; B-Spline &middot; Curvature Pen &middot; Polyline &middot; 3-Point Curve &middot; Shape Recognition &middot; Sketch &middot; Brush Strokes (preset, brush, sprayer, calligraphic, expression) &middot; Painterly Brush (twelve brushes) &middot; Rectangle and 3-Point Rectangle &middot; Ellipse and 3-Point Ellipse &middot; Polygon &middot; Star &middot; Spiral &middot; Common Shapes &middot; Action Lines &middot; Speech Balloon &middot; Graph Paper &middot; Shape Generator &middot; Text &middot; Table &middot; five dimension tools &middot; three connectors &middot; Edit Anchor &middot; Drop Shadow &middot; Inner Shadow &middot; Contour &middot; Blend &middot; Distort &middot; Envelope &middot; Extrude &middot; Block Shadow &middot; Transparency &middot; two eyedroppers &middot; Interactive Fill &middot; Area Fill &middot; Mesh Fill &middot; Outline Pen &middot; Outline Colour
    </td>
    <td width="33%" valign="top">
      <h4>50 panels</h4>
      Properties &middot; Objects &middot; Hints &middot; Transformations &middot; Undo &middot; Align and Distribute &middot; Combine Shapes &middot; Repeat Copies &middot; Text &middot; Glyphs &middot; Colour &middot; Colour Styles &middot; Object Styles &middot; Find and Replace &middot; Scripts &middot; Palettes &middot; Lens &middot; Blend &middot; Contour &middot; Envelope &middot; Extrude &middot; Bevel &middot; Brush Strokes &middot; Color Mask &middot; Object Data &middot; Links &middot; Symbols &middot; Pages &middot; Guidelines &middot; Fonts &middot; Font Sampler &middot; Corners &middot; Join Curves &middot; Fit Objects to Path &middot; Coordinates &middot; Vector Mosaic &middot; Picture Mosaic &middot; Shape Generator &middot; Math Shapes &middot; Symbol Scatter &middot; Frame Generator &middot; Mockup &middot; 3D Revolve and Inflate &middot; Shelf &middot; Effects &middot; Export &middot; Comments &middot; AI Generate (with Draw with words) &middot; Macro Manager &middot; Data Merge, plus eight more in the picture editing mode
    </td>
    <td width="33%" valign="top">
      <h4>Documents and pages</h4>
      Multi-page documents with a Page Overview, layers and master layers (all, odd or even pages), guides at any angle, grids, snapping to objects, page, grid, baseline, guidelines and pixels, dynamic guides, page backgrounds, bleed, tables, symbols, clip frames and metadata. Several drawings open in tabs; auto-backup keeps unsaved work.
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h4>Colour</h4>
      Colour models from RGB and CMYK to Lab, registration colour, colour styles and harmonies, palettes and a palette manager, a document palette, ICC colour management with rendering intents, proof colours, overprint simulation and separations.
    </td>
    <td width="33%" valign="top">
      <h4>Formats</h4>
      Open: <code>.tdraw</code>, <code>.cdr</code> (versions 1 to 27) and its templates, CMX, SVG and SVGZ, PDF and AI, EPS and PostScript (PS, PRN), DXF, PSD and PSB, EMF, WMF, HPGL (PLT), TXT, RTF and DOCX, XLSX, CSV and TSV as tables, desktop publishing PMD, PM6 and P65 (text and pictures), and bitmaps (JPEG XL too).
      <br><br>
      Save and export: <code>.tdraw</code> (compressed JSON; a file saved by TraceDraw 0.47 or newer opens only in 0.47 or newer), <code>.cdr</code> (versions 7 to 27), SVG, PDF, AI, EPS, PostScript (PS, PRN), DXF, EMF, WMF, PLT, PSD, HTML, PNG, JPEG, JPEG XL, WebP, GIF, BMP and TIFF.
    </td>
    <td width="33%" valign="top">
      <h4>The everyday essentials</h4>
      Undo and redo with a history panel &middot; duplicate, clone and repeat copies &middot; align, distribute and order &middot; object and colour styles &middot; find and replace &middot; customisable shortcuts and workspaces &middot; toolbars of your own &middot; an interface size setting &middot; Options with every preference &middot; a splash screen and a welcome screen with recent drawings and templates.
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h4>Cutting plotters and CNC</h4>
      TraceCut (Tools &rsaquo; TraceCut): plotter output in HPGL with knife offset, overcut and weeding, G-code toolpaths, CutContour lines kept in PDF, EPS and SVG, registration marks, shape and rectangle nesting, cutting time and cost, eyelets, box makers and folded trays.
    </td>
    <td width="33%" valign="top">
      <h4>Generators</h4>
      Shape Generator (24 generators, from dot grids and tilings to waves and iso blocks), Math Shapes (a Cartesian plane with the curves of your formulas, and figures from their measures), Symbol Scatter, Frame Generator, product mockups, 3D Revolve and Inflate, charts from data, formulas, QR codes, barcodes, light flares and page numbers, each an ordinary editable object.
    </td>
    <td width="33%" valign="top">
      <h4>Print and production</h4>
      Print preview of the imposed sheets, booklets with creep, crop and registration marks, separations, overprint, Preflight checks that locate each problem, PDF/X, PDF pictures compressed to a target file size, Data Merge from CSV or XLSX, and a Time Tracker per drawing.
    </td>
  </tr>
</table>

<br>

## .cdr files, read and written independently

TraceDraw's `.cdr` support lives in its own crates (`crates/cdr-format`
for the file structure, `crates/cdr` for reading and writing drawings), written
from public format notes and from files we own, never from decompiled
programs or other implementations. `CLEANROOM.md` records where each piece
of format knowledge comes from and when; `docs/cdr-format.md` records what
is confirmed and what is still assumed.

- **Containers of every generation:** the `WL` files of versions 1 and 2,
  RIFF files (versions 3 to 13, with
  compressed chunk streams from 7), ZIP packages (14 and 15) and the
  split streams of 16 and later. CMX exchange files open too.
- **What comes across:** pages, layers, master layers, guidelines,
  rectangles, ellipses, polygons and stars, curves with their node types,
  artistic and paragraph text (versions 1 to 3 and from 5; bold, italic
  and text on a path from 7), groups, clip containers, bitmaps (CMYK and cut-out), uniform,
  gradient, pattern, texture and vector pattern fills, outlines with
  arrowheads, uniform and graded transparency, embedded fonts and the
  document palette; what the reader cannot map yet is counted and
  reported, never silently dropped.
- **Writing back, in the version you need:** drawings save as `.cdr` in
  any version from 7 to 27, as well as in TraceDraw's own JSON format. A
  drawing opened from a `.cdr` saves in its own version unless you pick
  another. Save As offers every version from 7 to 27. From version 16 the file can carry the drawing's CMYK
  colour profile and the fonts its text uses (when their licence allows
  embedding).
- **Never crashes on a file:** `tracedraw-cli stress` runs mutation tests
  against the reader, opening any file always yields a document, and
  what a file may decompress to is capped.

## Made to be automated

Every menu item, tool and panel builds a command for one engine, with undo
and redo. The window, the command line, the JavaScript object model and the
MCP server all go through it, so anything a click can do, a script can do.

```sh
# Convert between any format TraceDraw opens and any it writes
tracedraw-cli convert poster.cdr poster.pdf
TRACEDRAW_DPI=300 tracedraw-cli convert poster.tdraw poster.png
TRACEDRAW_PAGE=2 tracedraw-cli convert brochure.cdr page2.png
TRACEDRAW_CDR_VERSION=15 tracedraw-cli convert logo.svg logo.cdr   # .cdr version 15 (7 to 27)

# A PDF with a bookmark per page that cannot be printed or copied
# without its permissions password
TRACEDRAW_PDF_BOOKMARKS=1 TRACEDRAW_PDF_OWNER_PASSWORD=boss \
  TRACEDRAW_PDF_DENY=print,copy tracedraw-cli convert brochure.cdr brochure.pdf

# Look inside a .cdr: the chunk tree, and what the reader made of it
tracedraw-cli inspect drawing.cdr
tracedraw-cli info drawing.cdr
TRACEDRAW_OBJECTS=1 tracedraw-cli info drawing.cdr   # every object
tracedraw-cli check saved.cdr   # what a reader would stumble on in a file TraceDraw wrote

# Serve the editor to an AI agent over the Model Context Protocol
tracedraw --mcp
# ... or let the agent edit the drawing open in the window (Options >
# Global > General > Let AI agents on this computer edit the open drawing)
tracedraw --mcp-window
```

The Scripts panel runs JavaScript against an object model of documents,
pages, layers and shapes, and records macros as scripts:

```js
// A fan of twelve rounded bars, each a little more orange.
for (let i = 0; i < 12; i++) {
  const bar = ActiveLayer.CreateRectangle(80, 120, 60, 12, 3);
  bar.Fill.ApplyUniformFill(Color.RGB(255, 60 + i * 15, 60));
  bar.Rotate(i * 15);
}
```

See [`docs/behavior/mcp.md`](docs/behavior/mcp.md) for the MCP tools.

**VBA macros** run inside the editor: open a macro project (`.gms`, or
`.bas`, `.cls` and `.frm` modules with their forms) in the Macro Manager,
run, step and edit it in the macro editor, on every platform and in the
browser. See [`docs/behavior/vba.md`](docs/behavior/vba.md).

**Draw with words** (a mode of the AI Generate docker) writes those scripts for you: describe
what to draw or change, and an AI service you set up with your own key
(the Messages API, any chat completions service, or a model server on
your own computer) writes the script, which runs as one undo step without
access to your files. TraceDraw has no AI service or account of its own;
see [`docs/behavior/ai-drawing.md`](docs/behavior/ai-drawing.md).

## Under the hood

- **Engine first:** a plain-data document model and a command engine in
  `crates/core`, with no interface code; the egui desktop app is a thin
  shell over it. The layering between crates is checked in review.
- **One renderer:** a CPU rasteriser on tiny-skia draws the canvas, the
  exports and the previews, so what is on screen is what comes out.
- **Old PCs welcome:** the window is drawn with Direct3D 12, Vulkan or
  Metal, then OpenGL, then a software adapter, whichever the computer
  can open. Cards with OpenGL 2.1 only (the Intel HD Graphics of 2010
  PCs, for example) get the fixed-function pipeline they were made for,
  and a start that comes up black or hangs restarts with the next
  renderer by itself.
- **Real text:** fonts from the system through fontdb, shaping with
  rustybuzz, a paragraph engine of its own.
- **Runs in the browser:** the whole editor compiles to WebAssembly.
- **Clean-room:** format support from public notes and owned files only;
  no proprietary code or assets.
- **Tested:** more than 6,000 tests, including format round trips,
  malformed-input tests, effect geometry and interface drawing, plus
  headless visual checks that drive the real app.

## Get started

```sh
git clone https://github.com/tracedraw/tracedraw
cd tracedraw
cargo run --release -p tracedraw                  # the editor
cargo run --release -p tracedraw -- drawing.cdr   # open a file
cargo test --workspace                            # the test suite
```

A recent stable Rust (1.95 or newer, as the window library the editor uses needs it; CI builds with 1.97). On Linux the
editor needs X11 or Wayland, libxkbcommon and Mesa.

### What it runs on

- **Windows 10 and 11** (x64; 32-bit Windows 10 with the `x86` files),
  **macOS 11 or later** (Apple silicon and Intel), **Linux** (x86_64 and arm64, glibc 2.35 or later: Ubuntu 22.04,
  Debian 12, Fedora 36 or newer) and any current browser. Older Linux
  distributions can use the browser version.
- **Older computers too:** a graphics card with OpenGL 2.1 is enough. An
  office PC from 2010 with Intel HD Graphics (Ironlake) under Windows 10
  runs TraceDraw with its own card since 0.19.8 (#616). Without a usable
  card, TraceDraw draws the window on the CPU.
- Minimum and recommended hardware and software, measured and
  estimated: [`docs/system-requirements.md`](docs/system-requirements.md).
- If the window still does not come up, start it with
  `tracedraw --renderer=gl` and send `tracedraw.log` (in the settings folder) in
  [an issue](https://github.com/tracedraw/tracedraw/issues/new?template=bug_report.yml).

New contributors and AI agents: start with [`AGENTS.md`](AGENTS.md), then
[`CONTRIBUTING.md`](CONTRIBUTING.md) and the pages in [`docs/`](docs/).

> [!IMPORTANT]
> **Status: alpha.** Most of what a vector editor is expected to do is in
> place and covered by tests, but TraceDraw is young and has barely met
> real users: expect bugs and rough edges,
> some formats and effects that are close in look rather than identical,
> and gaps listed in [`docs/blueprint-gaps.md`](docs/blueprint-gaps.md).
> [`docs/features.md`](docs/features.md) is the honest, row-by-row picture.
> Issues with a sample file and a screenshot are the most helpful; there
> are [templates](https://github.com/tracedraw/tracedraw/issues/new/choose)
> for bugs, `.cdr` files and feature requests.
>
> Issues are looked at every day, in the maintainer's spare time, so
> expect some delay; each one is answered and worked on as soon as
> possible.

## Help wanted

Anyone who wants to help is welcome, with or without writing code:

- **Try it on your own files.** A `.cdr` that does not open right, sent
  in [an issue](https://github.com/tracedraw/tracedraw/issues/new?template=cdr_file.yml),
  improves the reader more than anything else (only files you may share).
  Files of versions 4 and 6, and old files that use perspective,
  pattern or PostScript fills, with a picture of how they look, are the
  most wanted: those are the parts still read from few samples.
- **Open our test files in the program you use for `.cdr` files.** The
  [`interop` branch](https://github.com/tracedraw/tracedraw/tree/interop/bundles)
  holds small `.cdr` files saved by TraceDraw in versions 7 to 15; telling
  us which ones open (and which do not) is what lets TraceDraw save
  versions 7 to 13 again. Releases from 2021 on open version 15 and newer only,
  so versions 7 to 14 need a release from 2020 or older.
- **Report bugs** with the steps and a screenshot
  ([bug report](https://github.com/tracedraw/tracedraw/issues/new?template=bug_report.yml)).
- **Review a translation** in your language (`apps/tracedraw/lang/`):
  native speakers catch what no test does.
- **Pick a row** of [`docs/features.md`](docs/features.md) that is not
  "works" yet, or a gap in [`docs/blueprint-gaps.md`](docs/blueprint-gaps.md),
  and send a pull request.
- **Package it** for the system you use (Flatpak, Homebrew, winget, AUR).

**A contributors team is planned:** people who help regularly (fixes,
sample files, tests of `.cdr` files, translations) will
be invited into a team, with a ranking that shows who helped most. If
you would like to be part of it, say so in an issue.

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) first: clean-room rules, the
sign-off line and how pull requests are checked.

## Downloads

Each version gets a release with installers for every platform: take the
[latest release](https://github.com/tracedraw/tracedraw/releases/latest)
(what changed is in [`CHANGELOG.md`](CHANGELOG.md)). Every push to `main`
also refreshes the **Nightly build** pre-release. `<version>` in the file
names is the version number.

On Windows, TraceDraw is also in the
[Microsoft Store](https://apps.microsoft.com/detail/9P50L12VHF33): signed by the Store, no SmartScreen
warning, and updated by Windows on its own. Each version has to pass the
Store's certification first, which takes from a few hours to a few days,
so the Store version is usually one or more releases behind the
[latest release](https://github.com/tracedraw/tracedraw/releases/latest) here.
For the newest fixes, take the installer below.

| Platform | Files |
|---|---|
| Windows (x64) | [Microsoft Store](https://apps.microsoft.com/detail/9P50L12VHF33) (signed, may lag behind the latest release), `tracedraw-<version>-windows-x86_64-setup.exe` (installer), `tracedraw-<version>-windows-x86_64-portable.zip` (keeps its settings in the `tracedraw-settings` folder beside the program; not signed yet: if SmartScreen warns, More info > Run anyway); with Chocolatey, `choco install tracedraw` once the package is accepted in its community repository (the release carries `tracedraw.<version>.nupkg`) |
| Windows 10 (32-bit) | `tracedraw-<version>-windows-x86-setup.exe` (for 32-bit Windows; on 64-bit Windows it asks first and the x64 files are better), `tracedraw-<version>-windows-x86-portable.zip`. Not in the Microsoft Store. A 32-bit program can use at most 2 GB of memory, so very large drawings are better opened on 64-bit Windows |
| macOS (Apple silicon, Intel) | `tracedraw-<version>-macos-arm64.dmg`, `tracedraw-<version>-macos-x86_64.dmg` (signed ad hoc, not notarized: the first time, right-click the app in Applications > Open; on macOS 15 or later open it once, then System Settings > Privacy & Security > Open Anyway. If macOS says the app is damaged, run `xattr -dr com.apple.quarantine /Applications/TraceDraw.app` in Terminal once) |
| Linux (x86_64, arm64) | `.deb` (`_amd64` or `_arm64`), `.rpm` (`.x86_64` or `.aarch64`, for Fedora, openSUSE and RHEL: `sudo dnf install ./<file>` or `sudo zypper install ./<file>`), `tracedraw-<version>-linux-amd64.AppImage` or `-linux-arm64.AppImage`, `tracedraw-<version>-linux-x86_64.tar.gz` or `-linux-arm64.tar.gz`, `tracedraw-<version>-linux-x86_64.flatpak` (`flatpak install --user <file>`; the release also carries the Flathub manifest). The AppImage carries its update information, so AppImageUpdate and Gear Lever update it from the release's `.AppImage.zsync` file, downloading only what changed |
| Android (64-bit ARM; x86_64 Chromebooks) | `tracedraw-<version>-android-arm64-v8a-debug.apk` (`-x86_64-` for Chromebooks) in the releases and the nightly, signed with the project's fixed key once it is set up, so a newer one installs over the last (before that: signed with a debug key, remove the installed one before installing a build of another run); `scripts/android/build.sh` builds debug-signed APKs and an App Bundle for Google Play, and CI keeps them with each run as the `android-apk` and `android-aab` artifacts after starting the app on Android emulators (see [`docs/behavior/android.md`](docs/behavior/android.md) and [`docs/android-play.md`](docs/android-play.md)) |
| Web | no download: [open it in the browser](https://tracedraw.github.io/tracedraw/), nothing to install; on an Android tablet, an iPad or a desktop the browser can also install the page as an app that opens full screen and starts offline (see [`docs/behavior/web.md`](docs/behavior/web.md), Installing on a tablet) |

Each download includes `tracedraw-cli` next to the editor. Packaging sources
are in [`packaging/`](packaging/); the browser build is described in
[`docs/behavior/web.md`](docs/behavior/web.md).

## Code signing policy

Windows releases are built from this repository by GitHub Actions
([`build.yml`](.github/workflows/build.yml)) and nowhere else. The
downloads are not code-signed yet: if SmartScreen warns, More info > Run
anyway. The [Microsoft Store](https://apps.microsoft.com/detail/9P50L12VHF33) version is signed by the
Store. When a certificate is set up, a signing request is made only for a
version tag, and only after an approver accepts it; how the build signs
is described in [`docs/code-signing.md`](docs/code-signing.md).

| Role | Members |
|---|---|
| Committers and reviewers | the organization's `maintainers` and `reviewers` teams (see [Roles](CONTRIBUTING.md#roles)) |
| Approvers | the owners of the [`tracedraw`](https://github.com/tracedraw) organization |

Privacy policy: this program will not transfer any information to other
networked systems unless specifically requested by the user or the person
installing or operating it. TraceDraw opens web pages (help, the project's
pages) in your browser only when you choose to. The one automatic
connection is the update check: the first time TraceDraw starts it asks
whether to check for updates (Always check / Never check) and connects to
nothing before you answer; with Always check it asks GitHub
(`api.github.com`) once a day whether a newer release is out, sending no
data about you or your drawings. Turn it off at any time in Tools >
Options > Global > General, "Check for updates at start". The full policy is in
[`PRIVACY.md`](PRIVACY.md).

## Documentation

| Document | What it covers |
|---|---|
| [User Help](https://tracedraw.github.io/tracedraw/help/en/index.html) | the manual, with screenshots; every "?" button and F1 in the app open its page in the interface language |
| [`docs/features.md`](docs/features.md) | every capability and its status |
| [`docs/behavior/`](docs/behavior/) | defaults, shortcuts and formulas, tool by tool |
| [`docs/architecture.md`](docs/architecture.md) | crates, data flow, units, rendering, text |
| [`docs/decisions.md`](docs/decisions.md) | the choices behind the stack |
| [`docs/acceptance.md`](docs/acceptance.md) | measurable acceptance criteria |
| [`docs/cdr-format.md`](docs/cdr-format.md) | what the `.cdr` reader assumes and what is confirmed |
| [`docs/i18n.md`](docs/i18n.md) | interface languages |
| [`docs/roadmap.md`](docs/roadmap.md) | milestones |
| [`docs/code-signing.md`](docs/code-signing.md) | signing the Windows downloads and the Microsoft Store package |
| [`CLEANROOM.md`](CLEANROOM.md) | where the knowledge of every file format comes from |
| [`ATTRIBUTION.md`](ATTRIBUTION.md) | bundled assets and their licenses |
| [`CONTRIBUTORS.md`](CONTRIBUTORS.md) | the people who contributed code, tests and reports |
| [`MAINTAINING.md`](MAINTAINING.md) | how reviewers and maintainers triage issues, read attachments, review and merge |

---

## License and credits

TraceDraw is dual-licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
Copyright &copy; 2026 TraceDraw members and contributors.

Created by Ighor Toth, founder and lead maintainer. Written by the
TraceDraw maintainers with Claude Code, Anthropic's AI coding assistant,
as co-author: commits it helped write carry a `Co-Authored-By` line, and
the About box says so too.

Code contributed by others is listed, person by person, in
[CONTRIBUTORS.md](CONTRIBUTORS.md).

Bundled fonts, icons and other assets keep their own open licenses; each
is listed with its author, source and license in
[ATTRIBUTION.md](ATTRIBUTION.md). Every drawing in the screenshots was made
for TraceDraw.

## Star History

<a href="https://www.star-history.com/?repos=tracedraw%2Ftracedraw&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=tracedraw/tracedraw&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=tracedraw/tracedraw&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=tracedraw/tracedraw&type=date&legend=top-left" />
 </picture>
</a>

<sub>TraceDraw is an independent open-source project, not affiliated
with, endorsed by or sponsored by Corel Corporation, Alludo or any other
software vendor. CorelDRAW is a registered trademark of Corel Corporation.
<code>.cdr</code> support is implemented independently, from public format
notes and files the contributors own, for interoperability; no code,
documentation or content of any other product is used. Other trademarks and
product names belong to their owners; file format names such as
<code>.cdr</code>, <code>.ai</code>, <code>.psd</code> and <code>.pdf</code>
are used only to describe the files TraceDraw reads and writes. The
software is provided "as is", without warranty of any kind, as the
licenses state.</sub>

</details>
