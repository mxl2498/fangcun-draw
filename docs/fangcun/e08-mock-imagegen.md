# E08 离线模拟生图（GitHub Issue #178）

分支：`feat/e08-mock-imagegen`
实现文件：`apps/tracedraw/src/ai.rs`、`apps/tracedraw/src/ai_image.rs`、`apps/tracedraw/src/ui/ai_generate_docker.rs`
语言包：`apps/tracedraw/lang/*.toml`（24 个，新增 `aigen.mock`、`aigen.mock_tip`、`aigen.mock_unsupported` 三键，插在 `aigen.privacy` 行后）
测试：`apps/tracedraw/src/ai_image.rs` 的 `mod tests` 新增 5 个单元测试
不改 `DesignTasks-v1.1.csv`，不改其它模块，不新增依赖。

## 目标与范围

- 无密钥、无网络也能跑通 生成 -> 结果 -> 置入 的完整模拟流程，输出可复现。
- 模拟开关默认真实模式关闭；开启后不向任何服务发送数据。
- 界面明确标注为模拟结果，不得误当真实付费结果。
- 单元与交互路径覆盖模拟成功与失败。

不在范围内：真实服务的请求格式、模型列表、抠图/重绘等其它图片任务；这些任务在模拟模式下明确报「不支持」。

## 开关

- 唯一开关是设置项 `Settings.ai.mock`（`AiPrefs.mock: bool`，`#[serde(default)]`，默认 `false`）。
- 开关在 AI Generate 面板顶部，位于「就绪才启用」的设置区之外，因此默认 Anthropic 服务（只能画图）或没有任何密钥时也能打开。
- 开关只依赖「AI 功能已开启」（`ai_features_on()`）；与 provider、endpoint、model、key 无关。
- 开启后，面板的模型行显示「离线模拟」，底部原来的「请求数 + 计费」提示和「会发送提示词」隐私说明换成模拟说明；设置区与结果区都显示同一条模拟说明（`aigen.mock_tip`）。

## 行为

`ai_image_send` 在 `remember_sent` 之前拦截模拟模式：不发网络，不进入 `sent`，不创建重试任务，直接调用 `ai_image_mock(job)` 同步完成当前任务。结果走与真实模式相同的 `ai_place_image` / `ai_place_svg` / `ai_keep_result`，所以置入、选中、撤销与真实生成一致。

| 任务 | 模拟结果 |
|---|---|
| Create image（Generate） | 固定种子 `0xF00D_CAFE` 的 512x384 示例 PNG；`auto_place` 或矢量追踪时置入页面，否则只进 Results；再保留一份到 Results。数量按面板的 count 逐个同步完成。 |
| Remix image（Remix） | 固定种子 `0xC0FF_EE` 的 512x384 示例 PNG，种子与 Generate 不同；`auto_place` 时以原图为来源置入，否则只进 Results 并计数。 |
| Create vectors（SVG 引擎） | 固定样稿 `MOCK_SVG`（320x240，蓝底、黄圆、绿矩形，原创且不变），`ai_place_svg` 导入为可编辑形状组，组名沿用 `aiimg.vector_name`。 |
| Cutout、Models 以及其它图片任务（Turn、Depth、Sketch、RemoveObject、EditArea） | 不生成内容，记 `aigen.mock_unsupported` 并置为 `Failed`，不发送任何请求。 |

面板入口也都在模拟模式下直接分流，不要求 `ai_image_prefs()` 非空：`ai_create`、`ai_create_svg`（先查 AI 开关、文档、提示词）、`ai_remix`、`ai_remove_background`、`ai_image_fetch_models`。

就绪判断：`ai_image_ready()` 在模拟模式下只要求 `ai_features_on()`；`ai_image_tip()` 返回 `None`；`ai_image_problem()` 只要求有文档（否则提示 `ai.need_document`）。面板在矢量 SVG 引擎且模拟开启时同样不要求图纸服务。

## 种子与可复现

示例 PNG 用简单线性同余像素生成：初值 `s = seed`，每个像素 `s = s * 6364136223846793005 + 1`，取 `v = (s >> 33) as u8`，再按坐标混合：

- `r = (v + x) * 3`（截断为 u8）
- `g = (v + y) * 5`
- `b = v * 7`
- 透明度 255

像素只依赖种子和坐标，同一版本下每次生成字节完全一致。示例 PNG 全部由本项目的 `bitmap_fx::encode` 编码，不依赖系统时间或随机源。矢量样稿是常量 SVG 字符串，输出也不变。

## 失败与边界

- 模拟模式下 AI 功能关闭：沿用 `aiimg.off`。
- 没有活动文档：面板与 `ai_create_svg` 提示 `ai.need_document`；`ai_image_problem()` 同样返回它。
- 提示词为空（Create / Create vectors / Remix）：沿用 `aiimg.need_prompt`；Remix 没有来源图沿用 `aiimg.need_bitmap`。
- 示例图片编码失败（`mock_png` 返回 `None`）：记 `aiimg.no_image` 并置 `Failed`，不 panic，非测试代码不含 `unwrap`/`expect`。
- 置入失败（`ai_place_image` / `ai_place_svg` 记下原因、`made` 为 0）：状态取 `errors` 的第一条置为 `Failed`，不假装完成。
- 模拟模式下其它图片任务（如 `ai_image_fetch_models`、移除背景）：统一 `Failed(aigen.mock_unsupported)`，不发送请求。

## 语言包

- 新键只放在 `aigen.*` 段，紧接 `aigen.privacy` 行后，不改整文件格式。
- en、zh-CN、zh-TW 为人工译文，其余 21 个语言包暂用英文源文本。
- `python3 scripts/ci/check_lang_keys.py` 结果：通过（exit 0，仅原有的 baseline 提示）。

## 离线测试

新增 5 个单元测试（`apps/tracedraw/src/ai_image.rs`）：

1. `mock_generate_needs_no_key_and_repeats_exactly`：默认服务（Anthropic）且清空密钥，模拟开启后 `ai_image_ready()` 为真、无提示无问题；生成得到 `Done(1)`、页面置入 1 张 512x384 位图、`sent` 为空；第二次运行字节完全相同；一次撤销后页面无位图。
2. `mock_remix_makes_its_own_fixed_sample`：带来源图的 Remix 得到 `Done(1)`、1 个结果、置入 1 张、`sent` 为空；字节与 Generate 样本不同。
3. `mock_svg_vector_draws_a_fixed_sample_group`：矢量模式选 SVG 引擎，生成得到 `Done(1)`、`sent` 为空、页面无位图；选中形状为组且组名等于 `aiimg.vector_name`；撤销后文档为空。
4. `mock_off_by_default_uses_the_normal_path`：默认 `mock` 为 `false`；设置 Gemini 与假响应后生成走真实发送路径，`sent` 非空，结果为假响应里的 8x8 图。
5. `mock_unsupported_job_fails_without_network`：`Job::Models` 与 `ai_image_fetch_models()` 都得到 `Failed(aigen.mock_unsupported)`，`sent` 为空。

验证命令（在仓库根执行）：

```sh
cargo test -p tracedraw ai_image::tests::mock_
python3 scripts/ci/check_lang_keys.py
cargo clippy --workspace --all-targets -- -D warnings
```

实际结果：

- 本机没有 Rust 工具链（无 cargo / rustc / rustfmt），以上编译、测试与 clippy 尚未在本地运行，结果以云端 CI 为准。
- `check_lang_keys.py` 已在本地运行通过。
- 代码为人工审读，未完成真实编译验证。

## 未验证项

- 面板开关在桌面与网页版的实机显示、键盘焦点、窄窗、100% 与 150% 缩放截图（待云端构建后补）。
- 24 个语言包中 21 个暂用英文源文本，未逐语言人工校对小语种措辞。
- 云端 CI 的完整 `cargo test --workspace` 与 clippy 结果。

## 回退方法

- 模拟开关默认关闭，不开启时行为与改动前完全一致。
- 如需整项回退：回退本分支的两个提交（源码与语言包），或合并后由主分支回退对应 PR；无需数据迁移，仅移除设置项 `ai.mock`（旧配置文件里的该字段会被忽略）。
