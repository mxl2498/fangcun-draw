# A02 诊断旧插件（TraceDraw 0.61.0 上实测记录）

> 旧插件：一个 Tauri 2 + Vue 3 独立工具箱（内部名称已隐去），经 MCP stdio 连接 TraceDraw。
> 取样环境：Windows 10.0.26300 x64，TraceDraw 0.61.0（Windows 安装版），2026-12-17/18 实测。
> 标记：**[实测]** = 本机真实运行得到；**[构造]** = 人工构造的样本/模拟，未在真机复现。

## 1. 独立会话看不到当前图稿（目标绑定失败）

- **[实测]** `tracedraw --mcp` 是无窗口隔离会话，无法读写用户当前打开的图稿；只有 `--mcp-window` 才桥接当前图稿窗口。
- **[实测]** 未在 选项 → 通用 开启"允许本机 AI 代理编辑"时，每个 `--mcp-window` 请求返回 JSON-RPC `-32000`，能力探测全 false，写入被禁用。
- **[构造]** 若以 `--mcp` 会话直接执行矩阵复制脚本，改动落在隔离会话的新文档，不会反映到用户画布。
- 归类：**会话/目标不一致**，不是权限不足。

## 2. MCP `export` 工具格式受限，且无导出选项

- **[实测]** `tools/list` 的 `export` 入参只有 `{path, dpi?, page_index?, selection?}`；扩展名决定格式：svg/pdf/eps/ps/prn/dxf/emf/wmf/plt/psd/html/png。
- **[实测]** 用 `.jpg/.jpeg/.tif/.tiff/.bmp/.webp/.gif` 调用 `export` 均返回 `isError=true` + `unsupported export format: xxx`，不生成文件。
- **[实测]** 导出 dpi 只对 png/psd 生效（96→341x250，300→1064x781）；PNG 不写 DPI 元数据（读回 96）。
- **[实测]** `export(selection:true)` 只按当前选区外接范围出一张，不支持按群组/逐对象/逐页批量。
- **[实测]** 脚本对象模型 `ActiveDocument.Export(path, filter, selection)`（3 参数）可写 jpg/jpeg/tif/tiff/bmp/gif/webp/png，但固定 96 dpi、RGB，第三参只能是"仅选区"布尔；无色彩模式、缩放、压缩、转曲等参数。
- 归类：**宿主能力缺口**（菜单能做、MCP/脚本接口没暴露）。

## 3. 脚本对象模型接口不完整 / 签名易错

- **[实测]** `ActiveSelection.Item(i)` 为 1-based（`Item(0)` 为 undefined）；`ActivePage.Shapes.Item(i)` 不存在但 `ActivePage.Shapes.All.Item(i)` 可用。
- **[实测]** `ActivePage.Shapes.Item`、`ActivePage.Shapes(1)` 报 `not a callable function`。
- **[实测]** `Fill.ApplyUniformFill()` 需传 `new Application.CreateColor({model:'rgb', r,g,b})`；不 `new` 报 class constructor 错误，缺 `model` 报 `missing field model`。
- **[实测]** `Outline.Style` 不存在（赋值不生效），虚线线型无法设置；只有 `Outline.Width`、`Outline.Color`、`SetNoOutline()`、`SetProperties(width)`。
- **[实测]** `ActiveDocument.ExportBitmap`/`ExportEx`/`PublishToPDF` 均未实现；`ActiveDocument` 仅枚举出 `Pages`（原型上另有 Export/SaveAs 等）。
- 归类：**脚本 API 缺失/易误用**。

## 4. 整批写入非原子、失败状态难判别

- **[实测]** 整个 `run_script` 是一次撤销步；脚本中途抛异常时 `isError=true`，已执行的步骤是否保留需读回文档确认（无法从返回文本判断部分成功）。
- **[实测]** 超时/传输错误后结果未知，禁止自动重放；工具箱将该状态标记为"结果未知，请人工核对"。
- **[构造]** 批量条幅/多行生成时若第 2 步注入错误，前 1 步可能已落地（未做真机注入验证，标构造）。
- 归类：**原子性/未知结果**。

## 5. 插件侧问题：主线程阻塞导致"未响应"

- **[实测]** 旧工具箱最初把会调 MCP bridge 的 Tauri 命令写成同步命令，导出（≥数秒）期间主线程阻塞，Windows 将窗口标题标记为"未响应"；现象为导出实际成功但窗口失去响应。
- 处理：全部 bridge 命令改 `async`，问题消失（提交 7625991）。
- 归类：**插件实现问题（非宿主）**。

## 6. 导出选项与页面字段名实不符（旧插件界面）

- **[实测]** 旧插件导出面板的 模式(CMYK/RGB)、缩放%、压缩/叠黑/光滑/透明/转曲/防黑、宽/高 等控件在 0.61.0 上无对应宿主参数；曾只保存到预设而不影响输出。
- **[实测]** 真实导出后用户发现：JPG 96dpi、RGB、带约 8px 白边（白边来自选区/页面边界本身，宿主不自动裁切）。
- 归类：**界面承诺 > 宿主能力**；需在原生实现里补齐本地后处理或隐藏不可用项。

## 7. 其余（构造样本）

- **[构造]** 空选区、多选、锁定图层的返回均为 `document_info` 的 `selection` 数组/对象标志；旧插件对"多选/锁定/旋转/非矩形"直接禁用预览，原因文案见 `eligibility_reason`。
- **[构造]** 未授权（`-32000`）、进程退出、非 JSON 文本、超时均由 probe/单元测试模拟覆盖（`src-tauri` 测试 24 项通过）。

## 结论（对应 A02 完成标准）

共 7 类记录，其中 1–6 含真机实测证据，7 为构造样本；覆盖"改错文件/隔离会话""菜单可做脚本不可做""对象可写性""返回成功数量错/部分失败""导出失败/格式受限"五类以上失败原因，均未简单归为权限不足。
