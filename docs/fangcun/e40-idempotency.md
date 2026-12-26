# E40 失败重试与幂等键

助手请求共用的纯逻辑：由请求内容算出一个稳定的幂等键，按请求类别与失败类别决定是否自动重试、等待多久，并用一个跟踪器让同一逻辑请求的所有重试复用同一个键、成功只记一次。实现见 `apps/tracedraw/src/assistant/idempotency.rs`，合入时在 `apps/tracedraw/src/assistant/mod.rs` 注册 `pub mod idempotency;`（按字母序放在 `pub mod guard;` 与 `pub mod input;` 之间）。

范围：只含键计算、重试策略与单请求跟踪三个纯函数式部件，不访问网络、磁盘、时钟或随机数，不依赖 `ProviderError` 或任何传输实现，不接界面，不改既有模块行为，不改 `DesignTasks-v1.1.csv`。本分支只新增模块文件与本文档。

依赖：只用 `apps/tracedraw` 已有的 `sha2 = "0.10"`，未新增第三方包。

## 1. 幂等键

### 1.1 输入字段（`KeyInput`）

| 字段 | 必填 | 说明 | 清洗后长度上限（字符） |
|---|---|---|---|
| `operation` | 是 | 操作类型，如 `image.generate`、`edit.move`、`models.list` | 64（`MAX_OPERATION_CHARS`） |
| `model` | 否 | 目标模型 id；不适用时为 `None`；出现则清洗后不能为空 | 128（`MAX_MODEL_CHARS`） |
| `scope` | 否 | 作用域，建议填服务 Base URL 或文档/会话 id；出现则清洗后不能为空 | 256（`MAX_SCOPE_CHARS`） |
| `content` | 否 | 精确载荷的 SHA-256（`content_digest`）；载荷本身不进键 | 固定 32 字节摘要 |
| `params` | 否 | 小型参数 `(name, value)` 对，顺序无关 | 最多 32 对（`MAX_PARAMS`）；名称 64，值 1024 |

`content_digest(bytes)` 直接返回 `SHA-256(bytes)`，不做任何规范化。图片字节、文档快照、超过 1024 字符的指令原文应走 `content`。

### 1.2 清洗规则与长度限制

`idempotency_key(&KeyInput) -> Result<IdempotencyKey, KeyError>` 按以下顺序清洗每个文本字段：

1. 含非空白控制字符（NUL、ESC、DEL 等）的字段被拒绝：`KeyError::ControlChar(field)`。Tab、换行、回车属于空白，允许并参与第 2 步折叠。
2. 去掉首尾空白；内部连续空白（空格、Tab、换行等任意 Unicode 空白）折叠为一个 ASCII 空格。
3. `operation`、`model`、`scope`、参数名做 ASCII 小写化；参数值保留大小写（只做空白规范化）。
4. `operation`、出现的 `model`、出现的 `scope` 与参数名清洗后不能为空，否则 `KeyError::Empty(field)`；参数值允许为空（空串与纯空白清洗后同为 `""`）。
5. 长度按清洗后的字符数（`chars().count()`）计算，超限返回 `KeyError::TooLong(field, limit)`；首尾空白和重复空白不计入长度。
6. 参数超过 32 对返回 `KeyError::TooManyParams`；按名称排序后同名（大小写与空白清洗后比较，如 `"Size"` 与 `" size "`）返回 `KeyError::DuplicateParam`。

`KeyError` 的字段名固定为 `"operation"`、`"model"`、`"scope"`、`"parameter name"`、`"parameter value"`，并提供 `Display` 与 `std::error::Error`。

注意：空白折叠和大小写规则只适用于请求标识与小参数。语义上对空白、大小写或字节敏感的内容（例如要写入图稿的文本、图片数据）必须用 `content_digest` 放进 `content`，该摘要是逐字节精确的。

### 1.3 规范化哈希输入（v1）

输出的 32 字节是下列字节流的 SHA-256：

1. 固定域分隔串 `tracedraw/idempotency-key/v1`（无长度前缀），保证键不会等于其他用途的摘要（upscale 缓存、交换清单、插件摘要、裸内容摘要）。
2. `operation`：清洗后的 UTF-8 字节，加 `u64` 大端长度前缀。
3. `model`：存在写 `0x01` 再写长度前缀字段；缺省写 `0x00`。
4. `scope`：同 `model`。
5. `content`：存在写 `0x01` 再写 32 字节摘要；缺省写 `0x00`。
6. 参数个数：`u64` 大端。
7. 按名称排序后的每个参数：名称长度前缀字段、值长度前缀字段。

长度前缀（`u64` 大端长度 + 字节）保证相邻字段不会拼成一个更长的字段，例如 `[("a", "bc")]` 与 `[("ab", "c")]` 键不同。

`IdempotencyKey` 提供 `as_bytes() -> &[u8; 32]`、`to_hex() -> String`（64 位小写十六进制）与 `Display`；十六进制形式用作 `Idempotency-Key` 头值或任务记录中的请求键。哈希算法、字段顺序与标记一旦随版本发布不得更改；需要变更时改用新的域分隔串（`.../v2`）。

### 1.4 固定样例

样例 A（单元测试 `a_documented_input_has_a_fixed_key` 的基准输入）：

| 字段 | 值 |
|---|---|
| `operation` | `image.generate` |
| `model` | `img-v1` |
| `scope` | `https://api.example.test` |
| `content` | `content_digest("a red circle on white")` = `8f73bcb82205def127868634531678ea12e34085adc69afc094d958bd3abb5c5` |
| `params` | `size=1024 x 1024`、`count=2`、`transparent=false` |

键：`d5c254264c1cd7ed2f14b934ffb6c750aa4dadf99b0a3a1954c1bb28bae3e82b`。

等价噪声输入（`operation` 写成 `"  Image.Generate "`、`model` 写成 `" IMG-V1 "`、`scope` 写成 `"HTTPS://API.EXAMPLE.TEST"`、参数顺序打乱、参数名带空格或大写、值内出现多个空格与 Tab，如 `"1024   x\t1024"`）得到同一个键。

样例 B（`a_minimal_input_has_a_fixed_key`）：`operation = edit.move`，`model`、`scope`、`content` 缺省，`params = [("dx_mm", "3"), ("dy_mm", "0")]`，键为 `73828d1bebe6244e6df3f8d7b0a52982810c566692045d28485970bf28d55330`。

内容摘要已知向量（`content_digest_is_sha256_of_the_exact_bytes`）：`"abc"` = `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`，空串 = `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`。

### 1.5 稳定性与敏感性

| 变化 | 键 |
|---|---|
| `params` 传入顺序不同 | 不变 |
| 任意字段首尾空白不同 | 不变 |
| 字段内部空白数量或种类不同（`"a b"`、`"a   b"`、`"a\tb"`、`"a\nb"`） | 不变（所有文本字段均折叠） |
| `operation`、`model`、`scope`、参数名的 ASCII 大小写不同 | 不变 |
| 参数值为空串与纯空白 | 不变 |
| `operation` 改值（含仅加后缀，如 `image.generate2`） | 改变 |
| `model` 有无或改值 | 改变 |
| `scope` 有无或改值 | 改变 |
| `content` 有无或摘要改变 | 改变 |
| 参数名、参数值、参数个数改变 | 改变 |
| 参数值大小写改变（如 `fast` 与 `Fast`） | 改变 |
| 相邻字段的字符重新切分（`("a","bc")` 与 `("ab","c")`、`model="x"` 与 `scope="x"`） | 改变 |

`any_change_of_meaning_changes_the_key` 覆盖上表 12 种改变情形；`parameter_order_and_whitespace_do_not_change_the_key`、`parameter_value_case_still_changes_the_key` 与 `length_prefixes_keep_field_boundaries_apart` 覆盖不变情形与字段边界。

### 1.6 安全边界

- 键只输出 SHA-256 摘要：不含参数明文、载荷全文、模型或作用域原文，`content` 只以摘要参与。密钥、令牌、口令一律不得放进 `KeyInput` 的任何字段；调用方的出站请求另由 `outbound`/`provider` 的脱敏规则保护。
- 键是请求身份，不是认证令牌，也不是带密钥的 MAC：可以写入日志、任务记录或请求头；防伪与防篡改由 HTTPS 与鉴权头负责。
- 键不做加盐或随机化：同一请求必须稳定同键才能去重；键不含个人身份信息，不应被用作跨站追踪标识。
- 低熵输入（如 `count=2`）可被持有键的一方穷举验证，这属于请求键的正常性质，不用于保密。

## 2. 重试策略

### 2.1 请求类别（`RequestKind`）

| 变体 | 含义 | 例子 | 自动重试 |
|---|---|---|---|
| `ReadOnly` | 只读查询，无副作用 | 列模型、能力探测、查询任务状态 | 超时、网络失败、限流、服务错误均可 |
| `Edit` | 普通编辑或计划请求，按次不计费，用户本地确认后才生效 | 指令解析、模型生成计划、非计费文本编辑 | 网络失败、限流、服务错误可；超时不可 |
| `PaidGeneration` | 按次计费的生成 | AI 生图、放大/超分 | 一律不自动重放 |
| `LocalWrite` | 持久写入 | 保存稿、导出文件、提交持久远端任务 | 一律不自动重放 |

### 2.2 失败类别（`FailureKind`）

| 变体 | 含义 | 建议来源映射 |
|---|---|---|
| `Timeout` | 时限内没有答复，请求可能已被处理，结果未知 | `ProviderError::Timeout`（`TransportError::TimedOut`）、`ProviderError::Http { status: 408 }` |
| `Network` | 连接失败：拒绝、重置、不可达、TLS、DNS | `ProviderError::Transport(_)`（`TransportError::Failed`） |
| `RateLimited` | HTTP 429，未被处理 | `ProviderError::RateLimited { .. }`（`classify_status` 已归并 429）、`ProviderError::Http { status: 429 }` |
| `ServiceError` | 服务失败或暂不可用，HTTP 5xx | `ProviderError::Http { status: 500..=599 }` |
| `Rejected` | 明确拒绝或不可用答复：408/429 之外的 4xx、401/403、404、坏配置 | `ProviderError::Unauthorized`、`NotFound`、`Config(_)`、其余 `Http { status: 4xx }` |
| `Unknown` | 无法分类，结果未知 | `ProviderError::BadResponse` 或调用方未识别的新错误 |

`BadResponse`（答复形状不对）保守归入 `Unknown`：不自动重放，交人工决定；若某调用方确认该答复可安全重发，可自行映射为 `ServiceError` 并保持键不变。

### 2.3 决策（`RetryDecision`）

| 变体 | 含义 | 调用方动作 |
|---|---|---|
| `Auto { delay_secs }` | 可自动重试 | 等待 `delay_secs` 秒后，用同一键再次 `begin_attempt` 并发送 |
| `Manual` | 不自动重放，可人工重试 | 停止自动循环，提示“结果未知/未自动重试”；用户点重试时调 `manual_retry`，仍用同一键 |
| `Final` | 不重试 | 显示失败原因；修正设置或请求后，用同一键新建跟踪器再试 |

### 2.4 重试矩阵

`RetryPolicy::DEFAULT.decide(kind, failure, attempts_done = 1)` 的结果（`Auto` 后的秒数为默认退避；次数未用尽时）：

| 请求类别 \ 失败类别 | `Timeout` | `Network` | `RateLimited` | `ServiceError` | `Rejected` | `Unknown` |
|---|---|---|---|---|---|---|
| `ReadOnly` | `Auto` 1s | `Auto` 1s | `Auto` 1s | `Auto` 1s | `Final` | `Manual` |
| `Edit` | `Manual` | `Auto` 1s | `Auto` 1s | `Auto` 1s | `Final` | `Manual` |
| `PaidGeneration` | `Manual` | `Manual` | `Manual` | `Manual` | `Final` | `Manual` |
| `LocalWrite` | `Manual` | `Manual` | `Manual` | `Manual` | `Final` | `Manual` |

要点：

- **付费生图与写盘在任何失败下都不自动重放**，包括 429 与 5xx；第一次请求可能已扣费或已写盘，只能人工确认后重试。
- **普通编辑超时不自动重放**：服务端可能仍在处理第一次请求，重发会让同一编辑排队两次。普通编辑的网络失败、429、5xx 自动重试。
- **只读查询连超时也可自动重试**：没有副作用，重查结果无害；这也是设计文档“超时默认 30 秒、只读解析最多重试一次”的安全基础。
- **`Rejected` 一律 `Final`**：401/403、404、坏参数、坏配置下原样重发必然同样失败。
- **`Unknown` 一律 `Manual`**：结果未知，交给人判断。

`automatic_attempts_stop_at_the_limit`、`paid_generation_is_never_retried_automatically`、`disk_writes_are_never_retried_automatically`、`a_timed_out_edit_is_not_replayed_automatically` 与矩阵整表测试共同覆盖 4 × 6 = 24 格。

### 2.5 退避与次数（`RetryPolicy`）

字段：`max_attempts`（一个周期内自动尝试总次数，含首次）、`base_delay_secs`、`max_delay_secs`。

- 退避公式：`backoff_secs(attempts_done) = min(max_delay_secs, base_delay_secs * 2^(attempts_done - 1))`；`attempts_done = 0` 返回 0。指数封顶 63，乘法与移位饱和，任何基数与次数都不溢出、不 panic。
- 默认 `RetryPolicy::DEFAULT`：`max_attempts = 3`、`base_delay_secs = 1`、`max_delay_secs = 30`。即失败后等待 1s、2s；第 3 次仍失败则次数用尽，返回 `Manual`。
- `max_attempts` 为 0 或 1 等价于关闭自动重试；`decide` 把 `attempts_done = 0` 当作 1 次处理。
- 与 `ai_retry.rs` 的关系：既有的绘图 HTTP 自动重试为 2/4/8 秒、最多 4 次、`Retry-After` 最长 30 秒，面向 `ai_image` 等直接发出的请求。本模块是助手请求分类策略，默认更保守，**不替换 `ai_retry`**；需要对齐时用 `RetryPolicy { max_attempts: 4, base_delay_secs: 2, max_delay_secs: 30 }`。
- 设计文档第 88 行“最多重试一次只读解析”：该请求用 `RetryPolicy { max_attempts: 2, ..RetryPolicy::DEFAULT }`。
- `Retry-After`：策略不携带该提示。调用方收到 429 的 `retry_after_secs` 时，可在 `Auto` 的等待上取 `max(delay_secs, retry_after_secs)` 并封顶到 `max_delay_secs`；超过上限的等待应展示给用户而不是静默重试。`decide` 本身只依赖请求类别、失败类别与已尝试次数，结果可离线复现。

### 2.6 单请求跟踪（`RequestTracker`）

`RequestTracker::new(key, kind, policy)` 从首次尝试开始跟踪一个逻辑请求，内部状态为 `Open`、`ManualOnly`、`Closed`、`Succeeded`：

| 方法 | 行为 |
|---|---|
| `key()` / `key_hex()` | 构造时固定的键；所有自动与人工重试都复用它 |
| `kind()`、`attempts()`、`succeeded()`、`awaiting_manual()` | 只读查询；`attempts` 是当前周期内已开始的尝试数 |
| `begin_attempt() -> Option<u32>` | 仅 `Open` 时允许；次数加一并返回序号。`Succeeded`、`Closed`、`ManualOnly` 返回 `None`，因此自动与直接调用都不可能超过次数上限 |
| `on_failure(failure) -> RetryDecision` | 按当前次数询问策略：`Auto` 保持 `Open`；`Manual` 进入 `ManualOnly`；`Final` 进入 `Closed`。未开始尝试就报告失败时按 1 次计。非 `Open` 状态下重复回报不改变状态：`ManualOnly` 返回 `Manual`，其余返回 `Final` |
| `manual_retry() -> Option<u32>` | 仅 `ManualOnly` 时允许：同键开始新周期（`attempts` 重置为 1，`Open`），返回 `Some(1)`；其余状态返回 `None` |
| `record_success() -> bool` | 只有第一次返回 `true`；之后均为 `false` 且不改变任何状态，迟到或重复的成功不会重复应用、重复入账或覆盖已记录结果。成功后 `begin_attempt` 与 `manual_retry` 都返回 `None`，迟到的失败返回 `Final` 且不重开请求 |

`Final` 之后跟踪器关闭（`Closed`）：要重试必须先改变请求或设置，然后用**同一键**新建 `RequestTracker::new(tracker.key(), kind, policy)` 开始新周期；直接修改参数会得到不同的键，属于新请求，需按新请求重新确认费用与发送范围。

推荐流程：

```rust
let key = idempotency_key(&KeyInput { /* operation, model, scope, content, params */ })?;
let mut tracker = RequestTracker::new(key, RequestKind::Edit, RetryPolicy::DEFAULT);
loop {
    let Some(_attempt) = tracker.begin_attempt() else { break };
    match send_with_key(tracker.key_hex()) {
        Ok(reply) => {
            if tracker.record_success() {
                apply_once(reply);
            }
            break;
        }
        Err(failure) => match tracker.on_failure(failure) {
            RetryDecision::Auto { delay_secs } => wait_secs(delay_secs),
            RetryDecision::Manual => { show_manual_retry(tracker.key_hex()); break; }
            RetryDecision::Final => { show_final_error(); break; }
        },
    }
}
// 人工重试按钮：if tracker.manual_retry().is_some() { 重新进入上面的循环 }
```

## 3. 接入建议

### 3.1 `ProviderError` 到 `FailureKind` 的映射

模块不依赖 `ProviderError`；接入处在调用边界做一次映射即可（建议放在请求控制器或 B07 的请求层，不修改 `provider.rs`）：

```rust
use crate::assistant::idempotency::FailureKind;
use crate::assistant::provider::ProviderError;

fn failure_kind(error: &ProviderError) -> FailureKind {
    match error {
        ProviderError::Timeout => FailureKind::Timeout,
        ProviderError::Transport(_) => FailureKind::Network,
        ProviderError::RateLimited { .. } => FailureKind::RateLimited,
        ProviderError::Http { status: 408 } => FailureKind::Timeout,
        ProviderError::Http { status: 429 } => FailureKind::RateLimited,
        ProviderError::Http { status: 500..=599 } => FailureKind::ServiceError,
        ProviderError::Http { .. } => FailureKind::Rejected,
        ProviderError::Unauthorized
        | ProviderError::NotFound
        | ProviderError::Config(_) => FailureKind::Rejected,
        ProviderError::BadResponse => FailureKind::Unknown,
    }
}
```

`ProviderError` 新增变体时编译器会提示补全此映射。

### 3.2 各接入点

| 接入点 | 建议 |
|---|---|
| B04/B07/Q07 模型规划与请求取消 | 列模型、测试连接、读任务状态用 `ReadOnly`；向模型要计划（返回 JSON 计划、不改服务端状态）用 `Edit`，超时 `Manual`，不自动重发。与 `request.rs` 现有规则一致：切文档、换页、按停止后的迟到回包一律丢弃；迟到成功也不得绕过会话/修订校验。 |
| Q08 AI 生图面板 | 生图用 `PaidGeneration`，提交前展示提示词、比例、张数、费用与发送范围；取消时不发请求；任何失败（含超时与 429）只 `Manual`，提示“结果未知，未自动重发”。人工重试用 `manual_retry()` 复用同一键；超时后迟到的成功只由 `record_success()` 接纳一次，避免重复出图或重复计费。不确定价格时必须先确认再发送（R05 规则）。 |
| R03 异步任务（`upscale_job.rs`） | 现有 `request_key`（Base URL、document_id、asset_sha256、factor、model 的 SHA-256）继续作为 `Idempotency-Key` 与持久记录键，**不要直接改它的算法**，否则已保存的 `JobRecord::request_key` 失配。外层用 `RequestTracker`（`PaidGeneration` 或 `LocalWrite`）包裹提交：提交超时保持“记录无 task_id、不重发 POST、等待查询对账”的既有行为；人工重试复用记录里的键。若后续新接口要统一键格式，可用 `KeyInput { operation: "upscale.submit", model, scope: base_url, content: Some(asset_sha256_bytes), params: [("document_id", ..), ("factor", ..)] }` 生成同风格键，但需新版本记录格式并存。 |
| R05 预算确认 | 结果未知不自动重发：付费请求超时即 `Manual`；预算检查与发送前确认仍在调用方完成，`RetryPolicy` 不会代替授权。`Manual` 提示必须让用户知道第一次尝试可能已扣费。 |
| E07 检查报告 | 本地检查不联网，失败直接呈现阻断/警告/未知条目即可，不需要网络重试；若报告需要调用远端模型或服务，只读部分按 `ReadOnly` 处理；分级与定位行为不受本模块影响。 |
| F09 任务队列 | 只对未完成或失败项人工重试。每条任务记录自己的键与 `RequestTracker`：`succeeded()` 后不再 `begin_attempt`；同一输入重试复用旧键，配方或参数变化生成新键并按新请求重新确认。 |
| B08 面板与状态提示 | `Manual` 时显示“结果未知，已停止自动重试”与“手动重试”按钮，并保留请求号（`key_hex` 前 8 位可用于界面简短展示）；`Rejected` 按 401/404 等显示原有提示；429 显示建议等待秒数；不得静默重发付费或写盘请求。 |

### 3.3 边界与不做的事

- 本模块不解析 HTTP、不读取 `Retry-After`、不执行等待；等待由调用方在合适的线程或帧循环中完成。
- 本模块不持久化：跨重启去重由 R03/R09/任务记录保存键与状态完成；键本身可安全写入记录与日志。
- 不自动重放付费、写盘与结果未知的请求；不因重试而改变键；不因重复成功而二次应用结果。
- 不修改 `provider.rs`、`ai_retry.rs`、`request.rs`、`upscale_job.rs` 的现有行为，只在接入处映射错误类别并调用本模块。
- 密钥、令牌、口令、明文全文不得进入 `KeyInput`；需要参与键的精确内容只以 `content_digest` 摘要形式传入。

## 4. 测试与验证

合入注册后，定向运行（云端 CI 或本地有构建环境时）：

```bash
cargo test -p tracedraw --lib assistant::idempotency::
```

模块内联 26 项单元测试：

| 范围 | 测试 |
|---|---|
| 键确定性与固定向量 | `a_documented_input_has_a_fixed_key`、`a_minimal_input_has_a_fixed_key` |
| 顺序、空白、大小写 | `parameter_order_and_whitespace_do_not_change_the_key`、`parameter_value_case_still_changes_the_key` |
| 敏感性与字段边界 | `any_change_of_meaning_changes_the_key`、`length_prefixes_keep_field_boundaries_apart` |
| 不泄露明文、内容摘要 | `the_key_is_a_digest_and_never_the_input_text`、`content_digest_is_sha256_of_the_exact_bytes` |
| 输入校验 | `empty_and_control_fields_are_refused`、`length_limits_are_counted_in_characters_after_cleaning`、`parameter_count_and_duplicates_are_refused`、`key_errors_explain_themselves` |
| 重试矩阵全部 24 格与各类别 | `the_retry_matrix_matches_the_documented_table`、`read_only_lookups_retry_timeouts_automatically`、`a_timed_out_edit_is_not_replayed_automatically`、`paid_generation_is_never_retried_automatically`、`disk_writes_are_never_retried_automatically` |
| 次数上限与退避上限 | `automatic_attempts_stop_at_the_limit`、`backoff_doubles_from_the_base_and_stops_at_the_cap` |
| 跟踪器：同键复用、成功只记一次、手工重试、超时不自动 | `retries_reuse_the_same_key_and_record_success_once`、`automatic_attempts_cannot_exceed_the_limit`、`a_paid_timeout_is_not_retried_automatically`、`a_manual_retry_restarts_the_cycle_with_the_same_key`、`a_manual_retry_on_an_edit_gets_a_fresh_automatic_budget`、`a_final_failure_closes_the_tracker`、`a_failure_without_a_begun_attempt_counts_as_one` |

已做的检查：`rustfmt --edition 2021 --emit stdout apps/tracedraw/src/assistant/idempotency.rs > /dev/null` 退出码 0，纯语法解析通过；按团队约束未在本机运行 `cargo build` / `cargo test` / `cargo clippy`，编译与测试结果以合入后的云端 CI 为准。固定向量由独立的 SHA-256 计算交叉核对，用于发现规范化字节流的任何偏差。
