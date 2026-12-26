# E41 敏感内容提示与导出前确认

在把文字发出去（交给助手或模型）或导出（校样 PDF、页面导出）之前，先在本地扫一遍文本里疑似密钥、危险指令和隐私信息的位置，给出脱敏提示，并判断这次动作是否需要用户先确认。

- 实现：`apps/tracedraw/src/assistant/content_hint.rs`（纯逻辑，仅依赖 `std`；由主理人在 `apps/tracedraw/src/assistant/mod.rs` 注册为 `pub mod content_hint;`，按字母序放在 `capability_panel` 与 `follow_up` 之间）。
- 范围：只做本地文本扫描、结构化提示和确认决策；不联网、不读写文件、不启动进程、不弹界面、不改动发送与导出模块。界面接线和 `outbound` / `proof` 的调用由后续接入负责。
- 危险指令规则只识别、只提示，绝不执行、展开或访问命中的内容。

## 1. 对外接口

| 项 | 作用 |
|---|---|
| `scan(text)` / `scan_with(text, &config)` | 扫描文本，返回 `ScanReport { hints, scanned_bytes, truncated }` |
| `HintConfig { rules, confirm_send, confirm_export }` | 规则开关与发送/导出确认策略；`Default` 为全部规则开启、两类动作都按全部类别要求确认 |
| `RuleSet` | 规则位集合：`RuleSet::ALL`、`NONE`、`with(rule)`、`without(rule)`、`without_category(category)`、`contains(rule)` |
| `CategoryMask` | 类别集合：`NONE`、`SECRET`、`COMMAND`、`PRIVACY`、`ALL`，支持 `\|` 合并、`contains(category)` |
| `ContentHint` | 单条提示：`rule`、`category`、`start`、`end`（原文字节范围，均在 UTF-8 字符边界上）、`masked`（脱敏摘要）、`advice`（建议动作） |
| `ScanReport` | `hints` 按位置排序且互不重叠；`is_clean()`、`count(category)`、`categories()`、`summary()`（只有类别计数） |
| `needs_confirmation(&ConfirmContext)` | 对 `ConfirmAction::Send` / `Export` 返回 `ConfirmationDecision { required, action, categories, hints, summary }` |
| `HintConfig::scan` / `HintConfig::needs_confirmation` | 上述两者的便捷方法 |

`ConfirmContext { action, text, config }` 由调用方组装，`needs_confirmation` 用 `config` 扫描 `text`，再按动作取 `confirm_send` 或 `confirm_export` 掩码：

- 某个命中提示的类别在掩码内 → `required = true`，该类别进入 `categories`（顺序固定为密钥/凭据、危险指令、隐私信息），`summary` 给出 `"发送前需要确认：检测到 密钥/凭据 1 处、隐私信息 1 处，共 2 处。"` 这类只有计数的摘要。
- 掩码内没有任何命中 → `required = false`、`categories` 与 `summary` 为空；`hints` 仍返回本次扫描到的全部脱敏提示，便于界面决定是否显示提示条。
- 被 `rules` 关闭的规则不会产生提示，也就不会触发确认。

## 2. 规则清单

共 11 条规则，分三族。`RuleId` 的声明顺序即同一位置起点的优先级。

### 2.1 密钥/凭据（`HintCategory::Secret`）

| 规则 | 命中形态 | 边界/阈值（压误报） | 脱敏摘要 `masked` |
|---|---|---|---|
| `ApiKeyPrefix` | `sk-` 开头的长串 | 前一字符不是 `[A-Za-z0-9_-]`；`sk-` 之后至少 16 个 `[A-Za-z0-9_-]` 字符，且同时含数字与字母 | `sk-***（N 字符）` |
| `CloudTokenPrefix` | AWS `AKIA`/`ASIA` + 16 位大写字母数字（共 20）；GitHub `github_pat_` + ≥20 位、`ghp_`/`gho_`/`ghu_`/`ghs_`/`ghr_` + ≥20 位；Slack `xoxb-`/`xoxp-`/`xoxa-`/`xoxr-`/`xoxs-` + ≥12 位且含数字；Google `AIza` + ≥20 位 | 前一字符不是 `[A-Za-z0-9_-]`；AWS 结束位不是字母数字或 `_`；GitHub 结束位不是字母数字或 `_` | 只保留公开前缀：`AKIA***（20 字符）`、`ghp_***（40 字符）`、`xoxb-***（N 字符）` 等 |
| `BearerToken` | `Bearer <token>`（`Bearer` 不区分大小写，词边界） | `Bearer` 后必须有空格/制表符；令牌至少 16 个 `[A-Za-z0-9._~+/=-]` 字符，且同时含数字与字母（排除 “Bearer token”“Bearer authentication” 这类说明文字）；句末句点不计入 | `Bearer ***（N 字符）` |
| `KeyValueAssignment` | `api_key=`、`password:`、`token =`、`client_secret='...'` 等赋值形态 | 键名共 15 个：`client_secret`、`refresh_token`、`access_token`、`private_key`、`secret_key`、`access_key`、`auth_token`、`api_key`、`api-key`、`apikey`、`password`、`passwd`、`pwd`、`token`、`secret`，长名优先；键名前一字符不能是字母数字（允许 `_`，因此 `OPENAI_API_KEY=` 会按 `api_key` 命中）；键名后不能紧跟字母数字（`tokenizer=` 不算）；分隔符 `=` 或 `:`，可有空格；`==` 比较不算；值可带引号；无引号值到空白、`,`、`;`、`&`、括号、引号、`<`、`>`、反引号、`\|` 或非 ASCII 字符为止；最短长度 `password`/`passwd`/`pwd` 为 4，其余为 6；占位值跳过：全为 `* x . - _ ? #`、以 `$ { % < @` 开头、包含 `none`/`null`/`nil`/`todo`/`example`/`changeme`/`redacted`/`placeholder`/`undefined`/`your` | `api_key=***（N 字符）`，带引号时为 `password="***"（N 字符）`，N 为值的字符数 |

### 2.2 危险指令形态（`HintCategory::DangerousCommand`，仅提示不执行）

| 规则 | 命中形态 | 细节 |
|---|---|---|
| `RecursiveDelete` | `rm` 带递归+强制标志且目标为根级路径；Windows `del /s`、`rd /s`、`rmdir /s`；`Remove-Item -Recurse -Force` | `rm` 接受 `-rf`、`-fr`、`-r -f`、`--recursive --force`、`--no-preserve-root` 等组合，目标以 `/`、`~`、`*`、`$HOME` 开头才会命中（`rm -rf ./build`、`rm -rf target` 不命中）；`del`/`rd`/`rmdir` 必须带 `/s` 标志（可与其他 `/` 标志并列）；`Remove-Item` 须在同一行 160 字节内同时出现 `-Recurse` 与 `-Force` |
| `DiskFormat` | `format C:`、`mkfs.ext4`、`diskpart ... clean`、`Format-Volume` | `format` 与盘符之间必须有空格且形如 `<字母>:`；`mkfs` 允许 `.ext4` 等后缀；`diskpart` 须同一行 200 字节内出现 `clean` |
| `DownloadExecute` | PowerShell/IEX 下载执行、管道执行、`certutil` 下载 | 逐行扫描：`powershell`/`pwsh` 之后 240 字节内出现 `downloadstring`/`downloadfile`/`invoke-webrequest`/`net.webclient`；或 `iex`/`invoke-expression` 之后 160 字节内出现上述关键字；或 `curl`/`wget` 后经单个 `\|`（`\|\|` 不算）接 `bash`/`sh`/`zsh`/`dash`/`python`/`python3`/`iex`/`powershell`/`pwsh`；或 `certutil` 之后 200 字节内出现 `-urlcache` |

三种命令提示的 `masked` 都只写通用描述（如 `递归删除类指令（仅提示，不执行）`），不回显命令全文、URL 或参数；`advice` 明确写出“不会执行”。英文关键字按 ASCII 小写比较，不改变原文字节偏移。

### 2.3 隐私信息（`HintCategory::Privacy`）

| 规则 | 命中形态 | 边界/校验 | 脱敏摘要 |
|---|---|---|---|
| `Mobile` | 11 位大陆手机号 `1[3-9]` + 9 位数字 | 前后相邻字符不能是字母数字（排除更长数字串内部） | `1***（11 位）` |
| `ResidentId` | 18 位身份证号：`[1-8]` 开头 + 出生年 `19xx`/`20xx` + 月 `01–12` + 日 `01–31` + ISO 7064 MOD 11-2 校验位（数字或 `X`） | 前后相邻字符不能是字母数字；校验位不符不命中 | `1***（18 位）` |
| `Email` | `local@domain.tld` | 本地部分最多 64 字符，不能以 `.` 开头/结尾或含 `..`；域名须含点、各标签 1–63 字符且不以 `-` 开头/结尾，末级为至少 2 位纯字母；总长不超过 253 | 首字符 + `***@***`，不显示域名 |
| `BankCard` | 16–19 位连续数字 | 前后相邻字符不能是字母数字；必须通过 Luhn 校验 | `4***（16 位）` |

手机号、身份证、银行卡、邮箱之间的重叠由第 4 节的去重规则消解：例如 18 位合法身份证号只产生一条 `ResidentId` 提示，不会再被当作银行卡号。

## 3. 脱敏要求

- 任何字段都不回显命中的完整敏感值：`ContentHint` 只有 `start`/`end` 偏移，没有原文片段；`masked` 按上表生成；`Debug` 输出也只含偏移、规则、类别与 `masked`。
- 密钥/令牌只保留公开前缀（`sk-`、`AKIA`、`ghp_`、`xoxb-` 等，这些前缀本身不构成凭据）和长度；`KeyValueAssignment` 只保留字段名与长度，不保留值；隐私值只保留首字符和长度；邮箱连域名也不显示。
- `ScanReport::summary()` 与 `ConfirmationDecision::summary` 只包含类别、计数和“发送前/导出前需要确认”字样，不含任何命中片段。
- 单元测试 `masks_never_contain_the_full_match` 对全部 11 条规则逐一断言：`masked`、`Debug` 输出与 `summary` 都不包含原文命中片段。
- 调用方写日志或上报时也只应记录 `rule`、`category`、`start`、`end` 和 `masked`，不要记录 `text[start..end]`。

## 4. 误报控制与优先级

- 边界：密钥与隐私规则检查前后相邻字符，普通单词里的 `sk-`（`task-runner`、`risk-free`、`desk-lamp`）、更长的数字串、`xghp_...` 等不会命中；`Bearer token`、`Bearer authentication` 等说明文字不会命中。
- 形态阈值：`sk-` 至少 16 位键体且同时含数字与字母；`Bearer` 令牌至少 16 位且同时含数字与字母；`del`/`rd`/`rmdir` 必须带 `/s`；`rm` 目标必须是根级路径；`Remove-Item` 须同时带 `-Recurse` 与 `-Force`。
- 校验：身份证号校验出生日期与校验位；银行卡号做 Luhn 校验；邮箱检查域名标签与纯字母 TLD。
- 占位符：`api_key=your_api_key_here`、`password=****`、`token: none`、`secret_key=${{ ... }}` 等示例/模板值不命中。
- 按需关闭：误报仍可通过 `RuleSet` 逐条关闭（如 `RuleSet::ALL.without(RuleId::Email)`）或按族关闭（`RuleSet::ALL.without_category(HintCategory::Privacy)`），也可用 `RuleSet::NONE.with(RuleId::Mobile)` 只留一条规则。
- 重叠去重：候选按 `(start, RuleId 声明顺序)` 排序，起点最早者优先，同起点时声明在前的规则优先；与已接受范围重叠的后续候选直接丢弃。因此 `OPENAI_API_KEY=sk-...` 只报一条 `KeyValueAssignment`，`Authorization: Bearer ghp_...` 只报一条 `BearerToken`，一条敏感值不会产生两条提示。
- 提示范围：只提示文本，不修改文本、不阻止保存，也不做自动替换。

## 5. 性能与长度限制

- 只扫描前 `MAX_SCAN_BYTES = 64 KiB`；截断位置回退到 UTF-8 字符边界，`scanned_bytes` 为实际扫描字节数，`truncated = true` 表示原文更长、后半段未扫描。
- 最多返回 `MAX_HINTS = 64` 条提示；超过时停止收集并置 `truncated = true`。
- 所有规则都是对扫描缓冲区的单次线性扫描（密钥、命令、隐私各自若干趟），无正则回溯、无递归、无分配爆炸；中间候选使用 `Vec` 并在排序后截断到 64 条。输入为空或只有标点时返回干净报告，不报错。

## 6. 与发送/导出确认流程的衔接

建议的调用顺序（本次未修改 `outbound`、`proof` 或界面代码，仅约定接口）：

1. **发送前**（对应 B05 出站预览 / `outbound::may_send` 通过之后、真正发起请求之前）：
   - 对实际要发出的文字（用户指令，以及已获准携带的选中文字/页面文字）调用 `config.needs_confirmation(ConfirmAction::Send, text)`。
   - `required == true` 时，在发送确认框里展示 `summary` 与逐条 `hints`（`category`、`masked`、`advice`），用户确认后才构造并发送请求；取消则保持离线、不发送。
   - 用户可在设置里用 `confirm_send` 只让某一类（如仅 `CategoryMask::SECRET`）触发确认，或设为 `CategoryMask::NONE` 关闭发送确认。
2. **导出前**（对应 B09 校样/页面导出，选择目标路径之后、写出文件之前）：
   - 对将进入导出文件的文字（页面文本、校样附带内容）调用 `config.needs_confirmation(ConfirmAction::Export, text)`。
   - `required == true` 时用同样的确认框展示 `summary` 与脱敏提示，确认后继续导出，取消则不出文件；`confirm_export` 可独立配置类别。
3. **纯提示**：即使 `required == false`，`decision.hints` 非空时界面也可显示提示条（例如只用 `CategoryMask::NONE` 关闭确认、仍保留提示）。
4. **日志**：如需记录，只写类别计数与规则名，不写原文片段、不写 `masked` 之外的任何值。

## 7. 测试覆盖

`content_hint.rs` 内置 15 个单元测试：

- `empty_text_is_clean`：空文本、空白、纯标点。
- `ordinary_drawing_text_has_no_hints`：中文绘图指令、会议纪要、含 `sk-` 的普通单词、占位值、带空格手机号、`rm -rf ./build`、`curl -o`、`format` 普通词等不误报。
- `api_key_prefix_is_detected_and_never_echoed`：`sk-` 命中、范围、脱敏与 `Debug` 不回显。
- `cloud_token_prefixes_are_detected`：AWS/GitHub（含 `github_pat_`）/Slack/Google 令牌及近似反例。
- `bearer_token_is_detected_and_prose_is_not`：JWT 命中，`Bearer token` 等说明文字不命中，句末句点不进入范围。
- `key_value_assignments_are_detected_and_placeholders_skipped`：引号/无引号、空格、`=`/`:`、`OPENAI_API_KEY=` 去重、11 类占位/非赋值反例。
- `dangerous_command_forms_are_detected_as_hints_only`：13 种删除/格式化形式 + 4 种下载执行形式命中；`masked` 不回显命令与 URL；`advice` 写明不执行；13 个近似命令不命中。
- `privacy_shapes_are_detected_and_masked`：手机号、身份证、邮箱、银行卡命中与脱敏；校验位错误、Luhn 失败、非手机号段、坏邮箱等 13 个反例；合法身份证不会重复报银行卡。
- `rule_switches_disable_rules_one_by_one_and_by_family`：单条关闭、按族关闭、全部关闭、只留一条规则。
- `hints_are_sorted_non_overlapping_and_carry_categories`：排序、不重叠、类别计数与摘要。
- `long_text_is_truncated_at_a_character_boundary`：超长中文的字符边界截断、限制之后的密钥不扫描、命中数封顶、未超限不标截断。
- `masks_never_contain_the_full_match`：11 条规则逐一验证 `masked`、`Debug`、摘要均不含原文命中。
- `confirmation_policy_for_send_and_export`：发送/导出默认确认、类别顺序、摘要文案与不回显、干净文本不确认、便捷方法与函数一致。
- `confirmation_masks_narrow_which_categories_ask`：自定义掩码、`NONE`、`|` 合并、关闭规则后不确认、危险指令默认需确认。
- `ranges_hold_on_chinese_and_full_width_boundaries`：全角标点包围下的范围与值截断。

验证方式（按任务约束未在本机运行 `cargo build/test/clippy`）：`rustfmt --edition 2021 --check` 通过；将纯 `std` 模块单独复制到仓库外以 `rustc --edition 2021 --crate-type lib` 与 `rustc --edition 2021 --test` 编译运行，无警告，15 项测试全部通过。仓库内集成编译与 `cargo test -p tracedraw --lib -- assistant::content_hint` 由主理人注册模块后统一执行。

## 8. 已知局限

- 这是面向文档文本的启发式提醒，不是完整的 DLP：Base64/分段拼接/图片里的密钥、带分隔符的手机号与银行卡号、中文全角字符的邮箱、非 ASCII 本地部分的邮箱不会命中。
- `password=user_input` 这类不含占位词的代码变量赋值仍可能命中 `KeyValueAssignment`，可用规则开关关闭。
- 危险指令识别基于命令形态关键字，同形文字（例如技术文档里讨论“PowerShell Invoke-WebRequest”）可能触发提示，同样可关闭 `DangerousCommand` 族或对应单条规则。
- 只扫描调用方传入的文本；不读取文档元数据、文件名或图片内容。
