# H03 能力协商（草案，2026-12-24）

## 背景

- H01 已定宿主：**eframe/egui + Rust 位图核心**（不引入 Qt/QML 新宿主，见 `docs/fangcun/h01-host-investigation.md`）。
- H02 统一界面规范草案：`docs/fangcun/h02-ui-spec.md`。
- 最低验收：**宿主声明支持的动作，不支持的按钮给出原因**。
- 依赖：H02（草案完成）+ G10（模型评测，未开始）。本文件先定协议与界面约定，G10 完成后按评测结果细化动作清单。

## 1. 角色与范围

| 角色 | 职责 |
|---|---|
| 矢量宿主（方寸 Draw） | 发起来源、渲染按钮、执行矢量侧动作 |
| 位图侧（H07 的裁切/蒙版/调色等） | 声明自身能力，执行位图动作 |

协商发生在任务开始前（H04 交换清单之前），结果决定按钮可用性与原因提示。

## 2. 能力声明（HostCapabilities）

JSON 契约（`schema = 1`）：

```json
{
  "schema": 1,
  "host": "fangcun-draw",
  "version": "0.1.0",
  "actions": {
    "crop": { "supported": true },
    "mask": { "supported": true },
    "color_adjust": { "supported": false, "reason": "NotImplemented" }
  }
}
```

- **动作**（首版，对齐 H07 验收）：`crop`（裁切）、`mask`（蒙版）、`color_adjust`（调色）。
- **原因代码**：`NotImplemented` / `MissingDependency` / `LicenseRestricted` / `PlatformUnsupported` / `DisabledByConfig` / `Other`。
- **未知动作**：忽略（向前兼容）；**未知原因码**：降级为 `Other` 并保留原文。
- **缺失 `actions`**：全部按不支持处理，原因 `MissingDeclaration`。

## 3. 协商结果（ActionState）

对每个动作产出 `{ action, enabled, reason? }`：

- `supported: true` 且宿主自身校验通过 → `enabled = true`。
- `supported: false` 或未声明 → `enabled = false`，并给出 `reason`。
- 原因映射到 i18n 键 `assistant.capability.reason.<code>`；未知代码回退 `Other` 原文。

## 4. 界面规则（与 H02 一致）

- 不支持的按钮：**保留按钮但置灰**，不隐藏；悬停/聚焦时显示原因提示（文字，不只用图标）。
- 按钮尺寸/间距沿用 H02：字段高 28px、行距 33px、13px 正文。
- 原因文案走 i18n 语言包，不硬编码中文。
- 禁用按钮仍可键盘聚焦，读屏可读到原因。

## 5. 与 H04 交换清单衔接

- H04 清单携带 `capability_digest`（能力声明规范化 JSON 的 SHA-256）与任务号。
- 执行前复核摘要；能力变化（如宿主升级）→ 拒绝旧任务并给出 `CapabilityChanged`，不替换原图（H09）。

## 6. 失败与降级

- 声明解析失败 → 全部禁用，原因 `InvalidDeclaration`。
- 声明 supported 但执行返回不支持 → 执行侧报 `CapabilityChanged`，任务失败且保留原图。
- 离线/无位图宿主 → 全部禁用，原因 `NoHost`。

## 7. 测试计划

- 纯逻辑：合法声明解析、未知动作忽略、未知原因降级、缺失声明全禁用、digest 稳定性。
- 面板：不支持的按钮置灰且带原因提示；支持的动作可点击。

## 8. 证据与依赖

- `docs/fangcun/h01-host-investigation.md`
- `docs/fangcun/h02-ui-spec.md`
- H07 验收：裁切、蒙版和调色在副本中完成
