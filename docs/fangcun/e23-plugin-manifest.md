# E23 插件清单格式与签名校验

插件随包携带一份 JSON 清单，声明名称、版本、入口、权限和内容摘要。宿主离线解析并校验清单，不联网、不加载也不执行插件代码。实现见 `apps/tracedraw/src/assistant/plugin_manifest.rs`，模块已在 `apps/tracedraw/src/assistant/mod.rs` 注册。

范围：只含 schema 1 的字段定义、解析、校验、摘要计算，以及权限名到工具契约授权的映射。不接界面，不改既有模块行为，也不改动 `DesignTasks-v1.1.csv`。授权门本身属 E24。

## 1. 格式（`schema = 1`）

```json
{
  "schema": 1,
  "name": "batch-export",
  "version": "1.2.0",
  "entry": "dist/main.js",
  "permissions": ["local_read", "local_edit", "write_disk"],
  "description": "批量导出助手",
  "digest": "sha256:bf36a630f55bd84ecc214c22578b347223a02fc3f3e58f718e9965b79a8052d6"
}
```

上例即单元测试 `documented_example_manifest_is_valid` 的样本，摘要由规范化正文算出，可直接通过校验。

| 字段 | 必填 | 允许的值 |
|---|---|---|
| `schema` | 是 | 只接受 `1`；其他整数返回 `UnsupportedSchema`（版本不兼容） |
| `name` | 是 | 插件标识：首字符小写字母，其后为小写字母、数字、`-`、`_`；长度 1 到 64 字节 |
| `version` | 是 | `MAJOR.MINOR.PATCH`，恰好三段十进制数字，无前导零（`0` 本身除外），每段为 `u32`，总长不超过 32 字节；不接受预发布或构建后缀 |
| `entry` | 是 | 安全相对路径：按 `/` 分段，每段非空且仅含 `[A-Za-z0-9._-]`，段首尾不能是 `.`；总长不超过 128 字节 |
| `permissions` | 是 | 权限名数组，元素取自下表 5 个名称；顺序无关，重复返回 `DuplicatePermission`，允许空数组 |
| `description` | 否 | 非空文本，最多 200 个字符，不含控制字符；省略或 `null` 都表示没有描述 |
| `digest` | 是 | `sha256:` 加 64 位小写十六进制，对应第 3 节的规范化正文 |

未知字段一律拒绝（`UnknownField`），与 H04 交换清单忽略未知字段的做法不同：插件清单是权限声明，多出来的字段不能被静默接受。顶层必须是 JSON 对象，数组、字符串、数字、布尔和 `null` 都返回 `NotObject`。

入口的拒绝规则：
- 绝对路径（以 `/` 开头）、盘符前缀（`C:/...`、`c:...`）、`~` 开头、任何反斜杠、`.` 或 `..` 段，返回 `PathInEntry`。
- 空串、超长、非 ASCII、空段（`a//b`、`a/`）、非法字符、段首尾为点，返回 `InvalidEntry`。

## 2. 权限名与工具契约的映射

`tool_registry` 的工具分 4 类，其中付费图像工具需要 `Paid` 与 `Outbound` 两个用户授权，导出工具需要 `WriteDisk`。清单权限名如下：

| 清单权限 | 含义 | 对应 `Grant` | 覆盖的工具类 |
|---|---|---|---|
| `local_read` | 读取图稿或简报，不改变文档 | 无 | `read_only`（`inspect`、`brief`、`preflight`） |
| `local_edit` | 在草稿副本上排版，用户确认后才提交 | 无 | `layout_draft`（`create_page`、`add_text`、`add_shape`、`place_image`、`impose`） |
| `paid` | 使用付费图像服务 | `Grant::Paid` | `paid_image`（`generate_image`，还需 `outbound`） |
| `outbound` | 把素材发送到本机之外 | `Grant::Outbound` | 同上 |
| `write_disk` | 把导出文件写入磁盘 | `Grant::WriteDisk` | `disk_output`（`export_batch`） |

`PluginManifest` 提供 5 个纯函数式查询，供 E24 授权门使用：

- `has_permission(p)`：清单是否声明某权限。
- `declared_grants()`：清单声明的用户授权上限（`Grants`），由 `paid`、`outbound`、`write_disk` 合成。
- `missing_grants(&required)`：工具所需授权中清单未声明的部分。
- `covers_tool(tool)`：工具类对应的权限已声明，且工具所需授权全部已声明。
- `effective_grants(&user_grants)`：清单上限与用户已给授权的交集。只有这一交集才交给 `tool_registry::validate_call`。

E24 授权门的推荐接法（不改变 `validate_call` 的名称、参数、预算检查）：

```rust
let manifest = plugin_manifest::PluginManifest::parse(text)?;
if !manifest.covers_tool(tool) {
    return Err(/* 清单未声明的权限 */);
}
let effective = manifest.effective_grants(&user_grants);
let call = tool_registry::validate_call(name, arguments, &effective, &mut budget)?;
```

即：清单只能收紧权限，不能替代用户授权；用户授权也不能扩大清单未声明的权限。`effective_grants` 不会凭空给授权，`Grants::none()` 时结果永远为空。

## 3. 摘要与规范化

摘要算法为 SHA-256，使用 `apps/tracedraw` 已有依赖 `sha2 = "0.10"`，未新增第三方包。该方案离线可复现，不依赖网络、时钟或随机数。

规范化正文为不含 `digest` 字段的对象：

1. 键按 UTF-8 字节序排列：`description`（仅当存在时）、`entry`、`name`、`permissions`、`schema`、`version`。
2. 输出紧凑 JSON，不保留字符串外的空白。
3. 字符串按 JSON 规则转义（`"`、`\` 及控制字符），非 ASCII 字符按 UTF-8 原样输出。
4. `permissions` 按权限名字节序排序后输出（`local_edit`、`local_read`、`outbound`、`paid`、`write_disk`）。
5. `description` 省略或为 `null` 时该键不出现在正文。
6. `schema` 固定为 `1`；`version` 输出为 `MAJOR.MINOR.PATCH` 文本。

`digest = "sha256:" + hex(SHA-256(规范化正文的 UTF-8 字节))`。因此键顺序、缩进、权限书写顺序和 `null` 描述不影响摘要；任何声明值（名称、版本、入口、权限集合、描述的有无与内容、schema）变化都会使摘要失配。

第 1 节示例的规范化正文为：

```json
{"description":"批量导出助手","entry":"dist/main.js","name":"batch-export","permissions":["local_edit","local_read","write_disk"],"schema":1,"version":"1.2.0"}
```

其 SHA-256 即 `bf36a630f55bd84ecc214c22578b347223a02fc3f3e58f718e9965b79a8052d6`。

限制说明：摘要是清单内容自洽的校验值，能发现清单被改、字段缺失或拼错、摘要格式错误，但不是带私钥的签名，不能证明发布者身份。若后续需要发布者身份，应由分发渠道或后续任务给出可信摘要/公钥签名；本任务按离线可复现选择 SHA-256 内容摘要，不引入密钥管理与网络。

## 4. 错误原因

`PluginError` 每个变体对应一个稳定的 `code()` 短码和独立的错误显示文本，便于测试与界面提示：

| 变体 | 短码 | 触发条件 |
|---|---|---|
| `InvalidJson` | `invalid_json` | 不是合法 JSON |
| `NotObject` | `not_object` | JSON 合法但不是对象 |
| `MissingField(f)` | `missing_field` | 缺少必填字段，带字段名 |
| `WrongType(f)` | `wrong_type` | 字段类型不对，带字段名 |
| `UnknownField(f)` | `unknown_field` | 出现 schema 1 未定义的字段 |
| `UnsupportedSchema(n)` | `unsupported_schema` | `schema` 不是 `1`，即版本不兼容 |
| `InvalidName` | `invalid_name` | 名称违反标识符规则 |
| `InvalidVersion` | `invalid_version` | 版本不是 `MAJOR.MINOR.PATCH` |
| `InvalidEntry` | `invalid_entry` | 入口路径格式不合法 |
| `PathInEntry` | `path_in_entry` | 入口是绝对路径、盘符、`~`、反斜杠或含 `.`/`..` 段 |
| `InvalidPermission(name)` | `invalid_permission` | 权限名不在允许集合中 |
| `DuplicatePermission(name)` | `duplicate_permission` | 同一权限重复声明 |
| `InvalidDescription` | `invalid_description` | 描述为空、超长或含控制字符 |
| `InvalidDigest` | `invalid_digest` | 摘要不是 `sha256:` 加 64 位小写十六进制 |
| `DigestMismatch` | `digest_mismatch` | 摘要与规范化正文不符，清单被改动 |

校验顺序：JSON 语法、顶层对象、`schema` 存在与类型、`schema == 1`、未知字段、字段缺失与类型、名称、版本、入口、权限、描述、摘要格式、摘要内容。`schema` 最先判定，因此更新 schema 的清单即使带新字段也返回 `UnsupportedSchema`，而不是 `UnknownField`。

## 5. 测试覆盖

文件内 `#[cfg(test)] mod tests` 共 13 项，覆盖：

- 合法清单往返、键顺序/空白/权限顺序不改变摘要、`null` 描述归一化；
- 非 JSON、非对象；
- 缺字段、未知字段、各字段类型错误；
- `schema` 不支持（版本不兼容）且先于未知字段判定；
- 坏名称、坏版本；
- 坏入口与路径穿越分别返回 `InvalidEntry` / `PathInEntry`；
- 权限名映射、重复权限、权限归一化与空权限；
- 描述可选、Unicode、长度与控制字符；
- 摘要格式错误与摘要失配、内容改动被检出、重新封签后通过；
- 权限到 `tool_registry` 授权的映射：`declared_grants`、`missing_grants`、`covers_tool`、`effective_grants` 与用户授权交集；
- 文档示例清单通过校验，错误短码互不重复。

按项目规则，本任务未在本机运行 `cargo build`、`cargo test` 或 `cargo clippy`；仅用 `rustfmt --edition 2021` 做语法解析与格式检查，并保留测试供云端 CI 执行。
