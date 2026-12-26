# E25 插件安装管理（Issue #195）

- 日期：2026-12-26
- 基线：`origin/main` `586a15d`
- 分支：`feat/e25-plugin-install`
- 实现：`apps/tracedraw/src/assistant/plugin_install.rs`（纯逻辑，不依赖界面、网络、时钟或文件系统）
- 规格来源：Issue #195「插件安装管理」与任务书

## 范围与边界

为插件安装提供可校验的数据结构与规则：从本地目录描述符或导入包描述符发起安装，
在安装前展示清单与所请求的权限，确认后提交，支持启用、停用、卸载，拒绝路径穿越、
清单不匹配、重复安装和超大包，并提供有界、带版本号的 JSON 状态导出与导入。

模块只做判断与状态维护，不调用 `std::fs`、`std::env`、`std::process`、`SystemTime::now`
或 `Instant`，不联网、不开线程，因此在 wasm32 下同样安全。宿主负责按校验后的相对路径
在插件根目录下解析真实目录、读写磁盘、解包导入包并传入毫秒时间戳。

本次不做界面，因此没有截图、没有 24 套语言包键，也未改 `docs/features.md`、
`DesignTasks-v1.1.csv` 或其他模块行为。导入包的字节仅作有界不透明负载处理，
具体解包与包内校验由宿主完成；清单摘要是内容自洽校验，不是带私钥的签名。

## 路径安全规则

`validate_relative_path` 返回规范化后的安全相对路径，宿主只能在其插件根目录下解析该路径。
接受的分段字符集为 ASCII 字母、数字和 `_ - .`，段首尾不能是 `.`，段内不能含 `..`。
规则如下：

- 总长不超过 `MAX_PATH_LEN = 256` 字节，最多 `MAX_PATH_SEGMENTS = 8` 段，
  每段不超过 `MAX_SEGMENT_LEN = 64` 字节；超限返回 `PathTooLong`。
- 空串、绝对路径（`/` 开头）、反斜杠、`~` 开头、盘符前缀（`C:`、任意含 `:` 的路径）、
  `.` 与 `..` 段、空段（`a//b`、`a/`）、隐藏点段（`.hidden`、`a/.hidden`）、
  末尾点段（`a.`）、控制字符（含 NUL）、空格、非 ASCII 字符一律返回 `UnsafePath`。
- 规范化只保留合法的 `/` 分段并重新以 `/` 连接；不做大小写折叠或平台路径转换。

导入包描述符 `ImportPackage { name, bytes }` 的 `name` 复用了
`plugin_manifest::valid_name`，`bytes` 非空且不超过 `MAX_PACKAGE_BYTES = 256 KiB`。
其校验后的相对路径即 `name` 单段；本地目录描述符的相对路径末段必须等于清单名称，
导入包的 `name` 也必须等于清单名称，否则返回 `ManifestMismatch`。

## 安装、启用、停用与卸载流程

1. `propose(source, manifest_text)` 不修改注册表：先限制清单文本长度
   （`MAX_MANIFEST_BYTES = 4096`），再复用 `PluginManifest::parse` 做 schema 1 严格校验
   与摘要核对，随后校验来源、清单名称匹配以及插件 id 与相对路径重复。
   返回的 `InstallProposal` 含解析后的清单、取自 `Permission::ALL` 的声明权限列表、
   有界权限摘要（`MAX_SUMMARY_BYTES = 256`，需要用户单独授权的项以 `*` 标注）与
   校验后的相对路径，供宿主展示给用户确认。
2. `commit(proposal, timestamp_ms)` 再次核对来源与清单一致性、重复 id/路径和数量上限
   （`MAX_INSTALLATIONS = 32`），通过后**默认以停用状态安装**。此设计让安装动作与授权动作
   分离：用户看清清单和权限后再由宿主显式调用 `set_enabled(id, true, timestamp_ms)` 启用。
3. `set_enabled` 将状态设为目标值并记录 `Enabled` 或 `Disabled`；传入当前已有状态是空操作，
   不写入变更日志。未知插件返回 `UnknownPlugin`。
4. `uninstall(id, timestamp_ms)` 删除安装记录并释放 id 与相对路径，允许之后重新安装；
   卸载后 `get`、`permissions_of` 返回 `None`，`is_enabled` 返回 `false`。

每次真正发生变化的提交、启用、停用、卸载都会追加一条 `Change` 到内存变更日志
（`timestamp_ms`、事件类型、插件 id、相对路径），最多保留 `MAX_CHANGE_LOG = 512` 条，
超出时丢弃最旧条目，日志按从旧到新排列。所有时间戳由调用方传入。

## 持久化格式

`export_json()` 输出有界版本 1 JSON 文档，只包含注册表，不含内存变更日志，也不含
导入包字节或任意绝对路径：

```json
{"version":1,"installations":[{"id":"batch-export","manifest":{"schema":1,"name":"batch-export","version":"1.2.0","entry":"dist/main.js","permissions":["local_edit","local_read","write_disk"],"description":"批量导出助手","digest":"sha256:bf36a630f55bd84ecc214c22578b347223a02fc3f3e58f718e9965b79a8052d6"},"relative_path":"plugins/batch-export","enabled":true,"installed_at_ms":1700000000000,"source_kind":"local_directory"}]}
```

顶层仅允许 `version`（必须为 `1`，否则 `UnsupportedVersion`）与 `installations`；
每条记录仅允许 `id`、`manifest`、`relative_path`、`enabled`、`installed_at_ms`、
`source_kind` 六个字段。未知字段、缺字段、类型错误、非法 id、非法清单、清单名称与 `id`
不符、不安全路径、路径与来源类型不符、重复 id/路径、数量超限以及文档超过
`MAX_EXPORT_BYTES = 64 KiB` 全部拒绝。文档里的 `manifest` 会被重新序列化并交给
`PluginManifest::parse` 严格校验，因此摘要被篡改同样会被发现。

`import_export` 先完整解析到临时注册表，全部通过后才替换当前状态；任何失败都保持原注册表
不变，且失败信息不回显不可控的输入文本。

## 接口

| 项 | 说明 |
|---|---|
| `STATE_VERSION` | 持久化格式版本，固定为 `1` |
| `MAX_INSTALLATIONS` / `MAX_CHANGE_LOG` | 已安装数量上限 `32` / 变更日志上限 `512` |
| `MAX_PACKAGE_BYTES` / `MAX_MANIFEST_BYTES` / `MAX_EXPORT_BYTES` | 导入包 `256 KiB` / 清单 `4096` 字节 / 导出文档 `64 KiB` |
| `MAX_PATH_LEN` / `MAX_PATH_SEGMENTS` / `MAX_SEGMENT_LEN` / `MAX_SUMMARY_BYTES` | 路径 `256` 字节 / `8` 段 / `64` 字节每段 / 权限摘要 `256` 字节 |
| `InstallSource` | `LocalDirectory { relative_path }`、`ImportPackage { name, bytes }`；`kind()` |
| `SourceKind` | `LocalDirectory`、`ImportPackage`；`ALL`、`name()`、`parse()` |
| `validate_relative_path(&str)` | 校验并返回规范化安全相对路径 |
| `summarize_permissions(&[Permission])` | 生成有界英文权限摘要 |
| `InstallProposal` | 私有字段，只读访问器：`source()`、`source_kind()`、`relative_path()`、`manifest()`、`permissions()`、`permission_summary()` |
| `ChangeKind` / `Change` | `Installed`、`Enabled`、`Disabled`、`Uninstalled`；`ALL`、`name()`；`Change` 含 `timestamp_ms`、`kind`、`plugin`、`relative_path` |
| `Installation` | `id`、`manifest`、`relative_path`、`source_kind`、`enabled`、`installed_at_ms` |
| `PluginInstallations` | `new()`、`propose()`、`commit()`、`set_enabled()`、`uninstall()`、`get()`、`all()`、`len()`、`is_empty()`、`is_enabled()`、`permissions_of()`、`changes()`、`export_json()`、`from_export()`、`import_export()` |
| `InstallError` | 稳定短码 `code()`、英文 `Display`、`std::error::Error` |

```rust
use crate::assistant::plugin_install::{InstallSource, PluginInstallations};

let mut plugins = PluginInstallations::new();
let source = InstallSource::LocalDirectory {
    relative_path: "plugins/batch-export".to_string(),
};
// 宿主先展示清单和权限摘要，用户确认后再提交并启用。
let proposal = plugins.propose(source, &manifest_text)?;
let summary = proposal.permission_summary().to_string();
plugins.commit(proposal, 1_700_000_000_000)?;
plugins.set_enabled("batch-export", true, 1_700_000_000_001)?;
let saved = plugins.export_json();
```

## 错误码

`InstallError::code()` 共 20 个唯一蛇形短码，Display 均为英文且不含未受控输入：

| 变体 | 短码 | 触发条件 |
|---|---|---|
| `PathTooLong` | `path_too_long` | 路径总长、段长或段数超限 |
| `UnsafePath` | `unsafe_path` | 绝对路径、穿越、反斜杠、盘符、隐藏点段、控制字符或非法字符 |
| `PackageTooLarge` | `package_too_large` | 导入包超过 `256 KiB` |
| `EmptyPackage` | `empty_package` | 导入包为空 |
| `InvalidPackageName` | `invalid_package_name` | 导入包名不是合法插件标识 |
| `ManifestTooLarge` | `manifest_too_large` | 清单文本超过 `4096` 字节 |
| `InvalidManifest(&'static str)` | `invalid_manifest` | 清单解析或摘要校验失败，括号内为静态 `PluginError::code` |
| `ManifestMismatch` | `manifest_mismatch` | 导入包名或本地目录末段与清单名称不符；持久化记录 `id` 与清单或路径不符 |
| `DuplicateInstall` | `duplicate_install` | 插件 id 或相对路径已安装 / 持久化记录重复 |
| `InstallationLimit` | `installation_limit` | 达到 `32` 个安装上限或持久化记录超限 |
| `UnknownPlugin` | `unknown_plugin` | 启用、停用或卸载了未安装的插件 |
| `ExportTooLarge` | `export_too_large` | 持久化文档超过 `64 KiB` |
| `InvalidJson` | `invalid_json` | 持久化文档不是合法 JSON |
| `NotObject` | `not_object` | 持久化文档或记录不是 JSON 对象 |
| `UnsupportedVersion(u64)` | `unsupported_version` | 持久化版本号不是 `1` |
| `UnknownField` | `unknown_field` | 持久化文档或记录含未知字段 |
| `MissingField(&'static str)` | `missing_field` | 缺少必填字段 |
| `WrongType(&'static str)` | `wrong_type` | 字段类型错误 |
| `InvalidSourceKind` | `invalid_source_kind` | `source_kind` 不是两种已知来源之一 |
| `InvalidPluginId` | `invalid_plugin_id` | 持久化记录 `id` 不是合法插件标识 |

## 测试

`assistant::plugin_install::tests` 共 20 项，全部为纯内存测试，不联网、不读时钟、不访问文件。

| 测试 | 覆盖点 |
|---|---|
| `safe_relative_paths_are_normalized_and_exposed` | 合法单段与多段路径规范化、提案暴露路径与来源 |
| `unsafe_paths_are_refused` | 穿越、绝对路径、反斜杠、盘符、`~`、隐藏点段、控制字符、NUL、空段、空格、非 ASCII 均拒绝 |
| `oversized_paths_are_refused` | 路径总长、单段长、段数上限及边界通过 |
| `package_size_and_name_bounds_are_enforced` | 空包、超 256 KiB、边界通过、非法包名 |
| `malformed_and_oversized_manifests_are_refused` | 非法 JSON、摘要失配、清单超长 |
| `propose_does_not_mutate_and_exposes_display_data` | 提案不修改状态、权限列表取自 `Permission::ALL`、权限摘要有界、可重复提案 |
| `manifest_mismatch_is_refused_for_both_sources` | 导入包名与本地目录末段和清单不符均拒绝 |
| `commit_installs_disabled_by_default_and_records_the_change` | 默认停用安装、记录 `Installed`、安装时间与路径 |
| `duplicate_id_and_source_path_are_refused` | `propose` 与 `commit` 均拒绝重复 id 或路径 |
| `installation_limit_is_enforced` | 达到 32 个后拒绝新安装 |
| `enable_disable_and_no_op_handling` | 启用、停用、重复状态空操作、未知插件 |
| `uninstall_and_reinstall_are_allowed` | 卸载释放 id 与路径、可按另一种来源重新安装 |
| `change_log_is_ordered_bounded_and_skips_no_ops` | 变更日志从旧到新、512 条上限丢弃最旧、空操作不入日志 |
| `accessors_report_installed_permissions` | `get`、`all`、`len`、`is_empty`、`permissions_of` |
| `export_round_trip_preserves_enabled_permissions_and_manifest` | 导出导入保留启用状态、权限、清单、来源、时间与相对路径；变更日志不持久化 |
| `strict_export_parsing_refuses_unknown_fields_versions_and_types` | 未知字段、版本不符、缺字段、类型错误、非法 JSON、非对象、超长文档 |
| `strict_export_parsing_refuses_duplicates_unsafe_paths_and_bad_manifests` | 重复 id、不安全路径、坏摘要、id 与清单不符、来源非法、路径与来源不符、记录超限 |
| `failed_import_preserves_the_existing_registry` | 导入失败后原注册表与启用状态、变更日志完全保留 |
| `error_codes_are_unique_snake_case_and_display_is_english` | 20 个短码唯一蛇形且英文 Display 非空 |
| `source_kinds_and_change_kinds_have_stable_names` | 名称表稳定与权限摘要边界 |

## 接入方式

`apps/tracedraw/src/assistant/mod.rs` 在 `plugin_audit` 与 `plugin_manifest` 之间新增一行：

```rust
pub mod plugin_install;
```

本次未接入界面：宿主尚未调用本模块，界面与磁盘 I/O 由后续任务接线。建议接法：

- 宿主提供本地目录或导入包字节时，先调用 `propose`，把 `manifest.name`、
  `manifest.version`、`manifest.description`、`permission_summary()` 和相对路径展示给用户；
  用户确认后才调用 `commit`，再由用户单独确认授权并调用 `set_enabled(id, true, ts)`。
- 磁盘路径由宿主在插件根目录下拼接 `relative_path()`，不得自行拼接用户原始路径。
- 宿主把 `export_json()` 写入本地持久化位置，启动时读取并调用 `import_export()`；
  读取失败或解析失败时以空注册表启动并提示用户，不得覆盖已有文件。
- 可与 `plugin_audit` 配合，在安装、启用、停用、卸载时记录短代码事件。

云端可运行以下命令验证：

```sh
cargo test -p tracedraw --lib assistant::plugin_install
cargo clippy --workspace --tests
cargo build -p tracedraw
```

## 本地验证结果与未验证项

本地环境没有 Rust 工具链（无 `cargo`、`rustfmt`、`clippy`、`rustc`），因此：

- 已完成：对照真实源码逐项复核 `plugin_manifest::PluginManifest::parse`、
  `PluginManifest::to_json`、`valid_name`、`Permission::ALL`、`Permission::name`、`grant`，
  以及 `serde_json` 在 `apps/tracedraw` 中的既有用法；以编译器视角逐段检查所有权、借用、
  部分移动、临时值生命周期、类型与测试断言；确认非测试代码没有 `unwrap`、`expect`、
  `panic!`、`todo!`、`unimplemented!` 或对数据的裸索引，没有 `std::fs`、时钟或网络调用，
  没有新增依赖，没有 em dash，未改动其他模块。
- 未验证：真实编译与 `cargo test` 运行结果、`cargo clippy --tests` 告警、`rustfmt` 格式检查、
  wasm32 构建；以上均以云端 CI 为准。

## 可回退方法

删除 `apps/tracedraw/src/assistant/plugin_install.rs`、
`docs/fangcun/e25-plugin-install.md`，并移除 `apps/tracedraw/src/assistant/mod.rs` 中的
`pub mod plugin_install;` 一行即可。该模块自包含，没有其他模块引用，也没有界面或语言包改动，
回退不影响插件清单、工具契约、沙箱或审计日志。

## 降级方案

若宿主暂未接线，插件安装功能保持关闭，用户仍可正常使用既有绘图与助手功能；
本模块不注册任何全局状态，不自动读写磁盘，因此缺失或禁用不会造成启动失败或数据迁移问题。
