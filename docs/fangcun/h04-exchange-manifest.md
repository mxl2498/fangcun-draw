# H04 交换清单

矢量宿主与位图侧往返一张图片时，随图片传递的 JSON 清单。本文件定义格式与校验规则，实现见 `apps/tracedraw/src/exchange_manifest.rs`。

- 依赖：H03 能力协商（`docs/fangcun/h03-capability-negotiation.md`）。
- 范围：只含格式、解析与校验，不接真实位图宿主，不改动界面。

## 1. 格式（`schema = 1`）

```json
{
  "schema": 1,
  "task": "t17",
  "width_px": 1200,
  "height_px": 800,
  "alpha": "straight",
  "color": { "model": "rgb", "bits": 8 },
  "capability_digest": "312cb3fc621eb015d62eb5ab8f0f306f3c66593c3adecf3c6df38b795c631575",
  "image_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
}
```

| 字段 | 含义 | 允许的值 |
|---|---|---|
| `schema` | 清单版本 | `1` |
| `task` | 任务号 | 1 到 64 个可见 ASCII 字符，不含空格 |
| `width_px`、`height_px` | 目标尺寸（像素） | 正整数，总像素不超过 `tracedraw_render::MAX_PIXELS` |
| `alpha` | 透明度 | `none`（不透明）、`straight`（直通）、`premultiplied`（预乘） |
| `color.model` | 色彩模型 | `rgb`、`gray` |
| `color.bits` | 每通道位数 | `8`、`16` |
| `color.icc_sha256` | ICC 配置文件的 SHA-256 | 可选，省略或 `null` 表示未附带 |
| `capability_digest` | 能力声明的摘要 | 64 位小写十六进制 |
| `image_sha256` | 图片文件的校验值 | 64 位小写十六进制 |

未知字段忽略。新增可选字段不改变 `schema`；含义不兼容的改动才提升 `schema`。

## 2. 能力摘要

`capability_digest` 是能力声明规范化后的 SHA-256：

1. 对象的键按 UTF-8 字节序排列，数组保持原顺序。
2. 去掉字符串以外的空白，按 UTF-8 编码。
3. 数字只使用 64 位以内的整数。

因此键的顺序和缩进不影响摘要，值的变化会改变摘要。第 1 节示例中的摘要对应 H03 第 2 节的声明示例。

## 3. 校验与原因

返回结果先解析清单，再依次核对任务号、能力摘要和图片校验值。任一步失败都不得替换原图。

| 原因 | 含义 |
|---|---|
| `InvalidJson` | 不是有效的 JSON |
| `MissingField` | 缺少必填字段，并给出字段名 |
| `WrongType` | 字段类型不对，并给出字段名 |
| `InvalidValue` | 字段的值不允许，并给出字段名 |
| `UnsupportedSchema` | 不支持的清单版本 |
| `WrongTask` | 结果属于另一个任务 |
| `CapabilityChanged` | 能力声明在任务开始后有变化 |
| `ChecksumMismatch` | 图片与清单的校验值不符 |

## 4. 尚未覆盖

- 图片的实际像素尺寸与清单是否一致，由 H05 读取图片时核对。
- 原因的界面文案与语言包，随接入界面的任务添加。
