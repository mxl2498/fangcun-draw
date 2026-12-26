# E38 出站网关域名白名单策略（GitHub Issue #208）

模块：`apps/tracedraw/src/assistant/egress.rs`（纯逻辑，不联网、不依赖其他业务模块）
测试：同文件 `mod tests`，17 个单元测试
注册：由主理人在 `apps/tracedraw/src/assistant/mod.rs` 增加 `pub mod egress;`（本分支不改 `mod.rs`，不改 `DesignTasks-v1.1.csv`）

## 目标

出站网关在请求离开本机前回答一个问题：这个 URL 能否放行？

- **默认拒绝**：空策略（`EgressPolicy::default()` / `EgressPolicy::new()` / 无规则文本）拒绝所有 URL，原因是 `DenyReason::NoRules`。
- **只放行列明的目标**：仅 `https`，且主机与端口命中某条生效规则才 `Allow`。
- **重定向同样受控**：每一跳 `Location` 都要解析并重新校验，不能跳出白名单、不能降级到 `http`、不能借 userinfo 换主机。

## 规则格式

一条规则是 `host[:port]`，`host` 可为精确域名或最左一级通配：

| 写法 | 含义 | 示例 |
|---|---|---|
| `api.example.com` | 精确主机，仅默认 HTTPS 端口 443 | 允许 `https://api.example.com/v1`，不允许 `https://api.example.com:8443/` |
| `api.example.com:8443` | 精确主机，仅端口 8443 | 允许 `https://api.example.com:8443/v1`，不允许不带端口的同主机 |
| `*.example.com` | 任意深度子域，仅端口 443 | 允许 `https://a.example.com/`、`https://a.b.example.com/`；**不允许**裸根 `https://example.com/` |
| `*.example.com:8443` | 任意深度子域，仅端口 8443 | 允许 `https://img.cdn.example.com:8443/` |

规则解析与归一化：

- 域名只接受 ASCII 标签（`A-Z a-z 0-9 -`），每段 1..=63 字节、总长不超过 253，标签不得以 `-` 开头或结尾。
- 大小写不敏感；规则与 URL 主机都转小写。末尾**一个** `.`（FQDN 根点）会被去掉；`api.example.com..` 视为非法。
- 显式 `:443` 与省略端口等价，规范文本（`rule_texts()`）不写 `:443`；其余端口 `1..=65535`。
- 拒绝：空项（`EmptyRule`）；裸 `*`、`*.com` 这类只覆盖单标签的过宽通配（`WildcardTooBroad`，通配基域至少两段）；`*` 出现在非最左标签前、`*.` 空基域；scheme（`https://`）、路径 `/`、`?`、`#`、userinfo `@`、空白/控制字符/反斜杠；IP 字面量或纯数字主机（`127.0.0.1`、`127.1`、`12345`、`[::1]`）；端口为空、`0`、`>65535`、非数字、多个冒号（`BadRule`）。
- 单标签精确规则（如 `localhost`）可显式列出，但 `*.localhost` 被拒绝；是否允许回环/内网地址由 Q09 `validate_public_url` 另行把关。

规则来源两种：

- `EgressPolicy::parse(text)`：按行解析，每行可用逗号分隔多条规则；`#` 起到行尾为注释；空行/纯注释行跳过；行内空项（如 `a.com,,b.com`、行尾逗号 `a.com,`）返回 `EmptyRule`。纯注释或空文本得到空策略（拒绝全部），不是错误。
- `EgressPolicy::from_rules(iter)`：`Vec<String>` 或 `&[&str]` 等，每项一条规则；空字符串/空白项返回 `EmptyRule`。

## 匹配语义

1. URL 必须是绝对 `https://host[:port]...`。scheme 大小写不敏感，但 `http`、`ftp`、`ws` 等一律 `Err(NotHttps)`，不做自动升级。
2. 先整体拒绝：空（去首尾空白后）→ `EmptyUrl`；字符数超过 2048、无 `://`、scheme 非法、主机为空/含空标签/非 ASCII、端口非 `1..=65535` → `BadUrl`；userinfo（authority 含 `@`）→ `UserInfoNotAllowed`；控制字符、内部空白、反斜杠 `\` → `InvalidCharacter`。URL 首尾空白会被 trim 掉。
3. 提取主机：小写、去末尾一个 `.`。路径、查询串、片段不参与匹配；片段先被剥掉，`https://evil.net/#@api.example.com` 的主机是 `evil.net`。
4. 有效端口：URL 未写端口时为 443。
5. 按规则声明顺序取第一条“主机模式命中且端口相等”的规则，返回 `Decision::Allow { host, port, rule }`（`rule` 为规范文本）。
6. `port` 不同但主机模式命中：`Ok(Decision::Deny { host, port, reason: DenyReason::PortNotAllowed { allowed_ports } })`，`allowed_ports` 升序去重。
7. 无任何主机模式命中：`HostNotListed`；策略本身为空：`NoRules`。

边界语义（均有测试）：

- 精确规则 `example.com` 不匹配 `a.example.com`、`example.com.evil.net`、`evil-example.com`、`example.org`。
- 通配规则 `*.example.com` 不匹配裸根 `example.com`、`evil-example.com`、`aexample.com`、`example.com.evil.net`、`sub.example.com.evil.net`；匹配 `a.example.com` 与任意深度 `a.b.example.com`。
- 带 IPv4 或方括号 IPv6 的 URL 可正常解析，但任何域名规则都不会命中它们（`HostNotListed`）；规则里也不允许写 IP。

## API 摘要

| 项 | 说明 |
|---|---|
| `EgressPolicy::parse(&str)` | 解析配置文本 |
| `EgressPolicy::from_rules(iter)` | 解析规则列表 |
| `EgressPolicy::allows(&str) -> Result<Decision, EgressError>` | 校验绝对 URL；URL 不合法/非 https/userinfo 为 `Err`，合规但未列入为 `Ok(Decision::Deny { .. })` |
| `EgressPolicy::is_allowed(&str) -> bool` | 仅 `Allow` 为真 |
| `EgressPolicy::allows_redirect(current, location)` | 解析重定向目标并重新校验 |
| `resolve_redirect(current, location) -> Result<String, EgressError>` | 只做解析/拼出下一跳绝对 `https` URL，不套策略 |
| `EgressPolicy::rule_texts()` / `len()` / `is_empty()` | 规范规则文本与计数 |

## 重定向复核

`allows_redirect(current, location)` 假定 `current` 是此前已放行的 URL；它先按 `resolve_redirect` 解析 `location`，再对下一跳调用 `allows`。

- 绝对目标 `https://host/path`：直接校验并套策略。
- 协议相对 `//host/path`：补 `https:` 后校验；`//evil.net` 会被拒绝，`//user@host` 为 `UserInfoNotAllowed`，`///host`、`//` 为 `BadUrl`。
- 根相对 `/path`：保留 `current` 的主机与端口。
- 相对路径 `next`、`./next`、`../next`：与 `current` 所在目录拼接（不做 `..` 规范化，也不影响主机）。
- 仅查询 `?q`、仅片段 `#f`：保留 `current` 的主机、端口与路径。
- 其他 scheme（`http://`、`http:host`、`ftp://`、`javascript:`、`data:`）：`Err(NotHttps)`，不做升级或跟随；`https:host`（缺少 `//`）为 `BadRedirect`；空/纯空白 `Location` 为 `BadRedirect`。
- 每跳都必须重新调用；不要只在首个 URL 上调用 `allows`。真实跟随实现应把重定向策略设为手动（不自动跟随），拿到 `Location` 后逐跳复核。

## 与既有模块的衔接

- **B04 `assistant::provider::BaseUrl`**：`BaseUrl::parse` 允许 `https`，并为了本地开发放行 `http://localhost`、`http://127.0.0.1`、`http://[::1]`；本模块只接受 `https`，因此上述回环 `http` 基础地址在出站网关会得到 `NotHttps`。调用方可用 `base.endpoint(path)` 得到完整端点 URL 后交给 `allows`，或仅校验 `base.origin()`；端口取自 `BaseUrl` 的 origin（默认 443 / 显式端口），与规则端口语义一致。
- **Q09 `ai_image_result::validate_public_url`**：Q09 管“公网地址安全”（拒绝回环、私网、链路本地、组播、数字/十六进制主机、单标签主机等），本模块管“是否在出站白名单”，两者职责不同、应叠加而不是互相替代。图片抓取保留 Q09 的初始 URL 与每一跳 `Location` 校验，同时用 `EgressPolicy::allows` + `allows_redirect`（或等价逐跳校验）限制目标；即使误配了 `localhost` 精确规则，Q09 仍会拦住。Q09 的 `resolve_location` 与本模块的 `resolve_redirect` 语义接近但不完全等同，接入时二选一或对同一跳同时校验，避免解析差异被利用。
- `allows` 只返回策略结论，不发起 DNS、不建连接、不读配置；规则热加载、按连接/按任务选择策略、日志记录由宿主负责。

## 未覆盖与风险点

- 不做 DNS 解析、CNAME 展开、IP 归属判断，也不防 DNS 重绑定；应结合 Q09 与传输层校验，并在解析后固定目标，减少 TOCTOU。
- 不做 IDNA/Punycode 转换：规则与 URL 主机只接受 ASCII（含 `xn--` 形式的已编码域名）；含原始 Unicode 的主机返回 `BadUrl`。
- 不限制路径、查询串、HTTP 方法、请求体；网关若需路径级限制需另行实现。
- 通配 `*.domain` 有意覆盖任意深度子域，且不匹配裸根；需要裸根时必须另写精确规则。
- 重定向解析是精简版 RFC 3986，不规范化 `.`/`..` 段、不处理编码绕过（`%2f` 等）；匹配只看主机与端口，因此不影响主机判定，但若未来引入路径规则需补规范化。
- 规则顺序只影响“命中的第一条规则”文本；重复规则被接受，不报错。
- 顶层规则文本中的空项严格报错（含行尾逗号）；若配置由用户手工编辑，宿主应把 `EgressError` 显示为可读提示并保持旧策略或默认拒绝，切勿在解析失败时回退到放行。

## 测试与验证

17 个单元测试覆盖：默认拒绝；精确匹配与近似域名边界；通配子域任意深度但不匹配裸根/相似域；精确与通配独立；端口默认 443、显式端口、多端口、`PortNotAllowed` 列表；大小写与尾随点归一化；非 `https`；空/畸形 URL、端口越界、超长 URL；userinfo/空白/控制字符/反斜杠/片段与查询不影响主机；IP 与 IPv6 主机不命中域名规则、IP 规则被拒；空项、裸 `*`、`*.com`、非法字符/格式规则；单标签精确规则；配置文本（行/逗号/注释/空行/CRLF/空项）；重定向解析与重新校验（相对/绝对/协议相对/根相对/查询/片段、跨域、通配根、端口变化、`http` 降级、userinfo、`javascript:`、`https:` 无 `//`、`///`）；`resolve_redirect` 路径规则；`from_rules` 持有 `String` 与重复规则。

本地验证（本分支约束：未运行 `cargo build` / `cargo test` / `cargo clippy`，未联网）：

- `rustfmt --edition 2021 --emit stdout apps/tracedraw/src/assistant/egress.rs >/dev/null`：通过（退出码 0），文件已用 `rustfmt --edition 2021` 就地格式化。
- 独立单文件类型检查 `rustc --edition 2021 --crate-type lib --emit=metadata`：通过，无警告。
- 独立单文件测试 `rustc --edition 2021 --test` 后直接运行测试程序：`17 passed; 0 failed`。
- 未在仓库内注册模块、未运行整仓构建与测试；整仓 `cargo test` 与 clippy 结论以主理人集成分支为准。
