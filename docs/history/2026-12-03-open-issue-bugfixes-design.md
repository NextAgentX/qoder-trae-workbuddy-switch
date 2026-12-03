> 状态：只读历史

> 记录日期：2026-12-03；未完成的平台验收与根因核查在对应 issue 项中列明。

# 可定位 GitHub 缺陷修复设计

范围来自用户选择的“先修可定位的缺陷”。[#253](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/253)、[#257](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/257)、[#258](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/258) 与当前代码路径相互印证。[#256](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/256) 有明确的数据损坏证据。修复前工作树的 `upsert_account_for` 将缺失 ID 当作空字符串匹配，因此 issue 所述持续追加不能由该代码单独解释；本轮改成非空 UID 兜底并加持久化去重，但实际运行版本和写入路径仍待确认，不能先宣称根因已查明。纯功能建议、讨论帖以及无法从现有证据定位根因的报告不纳入本轮。

## 目标与约束

- 不因网关内部软预算静默裁剪输入；保留既有协议转换规则，包括当前明确忽略的 Responses 项。
- 账号身份以非空 `uid` 兜底；修复现有坏数据前先留可恢复备份。
- 复用上游 Wry 对非法 IPC URI 的修复，不改变 Qoder 官方 OAuth 回调 URI。
- macOS 仅在激活策略或 Dock 显隐状态变化时触发系统转换，再显示窗口。
- 保留网关请求体硬上限、Responses 状态缓存的 TTL 和总量预算；超限必须对客户端给出明确错误。

## #253：移除静默历史裁剪

当前 `trim_input_history` / `trim_chat_messages` 按 JSON 序列化字节数选取最近历史；图片 Base64 也计入相同预算。Responses 入站转换、续接状态恢复和保存，以及 WorkBuddy、Trae、Qoder 的部分 Chat/Responses 路径会因此丢弃用户内容。

设计：

1. 移除 Chat / Responses 请求路径上的自动历史裁剪，使所有当前受支持并可映射的历史项完整进入上游请求；保留现有协议适配中有意的转换和忽略规则（例如 `compaction` 与 `additional_tools`）。删除或退役对应的软裁剪环境变量及过时注释。
2. 保留 HTTP 请求体硬上限（由网关 `max_body_mb` 配置控制，默认 8 MiB）；超过上限时返回现有明确 `413`，不以裁剪后转发伪装成功。
3. Responses 的 `previous_response_id` 状态保存完整 transcript，不再保存裁剪版本。将单条状态硬上限与输入软裁剪设置解耦；上限按现有内存估算系数、JSON 节点固定开销和单会话预算计算，保证单个条目本身能放入会话预算，并继续执行 TTL、会话/作用域/进程总内存预算。发起上游请求前先检查恢复历史与本轮输入合并后的 transcript 是否能存入单条状态；超限时明确拒绝且不发送上游请求。上游完成后若响应输出使整条状态仍超限，保存函数返回可处理错误；流式路径不得发送 `response.completed`，而应发失败事件，错误需说明本轮上游已生成、状态未保存并提示避免自动重试。非流式路径在把响应交给客户端前检查保存结果，失败时返回 Responses 协议错误。
4. 总缓存预算触发淘汰时，后续续接继续返回明确的 `previous_response_id` 不可用错误；不得重建或发送一个悄悄删短的 transcript。

不改变 Anthropic 图片转发开关或其他消息格式映射；本项只移除网关主动裁剪，不改变既有协议转换行为。

## #256：修复空 ID 账号与定位持续增长路径

[#256](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/256) 的数据证据表明 WorkBuddy CN CLI 账号同一 UID 已重复 1023 次，且记录的 `id` 都是空字符串；存量文件修复有明确依据。但报告推断“空 ID 导致按 ID 匹配失败”，与当前及 issue 所在版本源码不一致：`upsert_account_for` 将更新记录的缺失 ID 归一成 `""`，会匹配并替换已有 `id: ""` 记录。源码审查尚不能解释观测到的持续追加，因此不能仅靠 UID fallback 声称已修复增长根因。

设计：

1. 实施前先沿 WorkBuddy CN CLI 的真实刷新入口追到账号文件写入点，确认运行时传入的 `updated.id`、使用的账号文件路径，以及是否有并发/其他写入者。存量归并与持续增长根因作为两个验收项；若仍无法复现写入路径，不把 #256 标记为已彻底修复。
2. 对账号写入维持身份不变量：先按非空 `id` 精确匹配；无匹配时再按同一区域内非空 `uid` 匹配；UID 命中沿用稳定 ID，不追加。WorkBuddy CN 的写入边界执行安全归一：能确认是同一记录的重复项才归并；不同稳定 ID（如 KeepBoth）和新旧不明的冲突凭据继续保留，避免把数据安全误写成“一 UID 必须一行”。
3. WorkBuddy CN 账号库首次读取时经可返回错误的迁移入口执行幂等修复。读取必须区分文件不存在与 JSON 损坏；不得复用损坏时返回空数组的宽松读取结果来覆盖原文件。迁移与该区域账号库变更互斥；所有读改写通过同一个跨进程文件锁，从读取最新内容一直持有到原子替换；刷新网络请求不持有该锁，仍用现有按账号刷新闸门。整库导入/替换也必须遵守相同文件锁。
4. 对非空 UID 的重复记录，若行已有多个不同的非空 ID，视为多个独立账号行（包括用户通过 KeepBoth 明确保留的记录），不按 UID 合并。其余重复组若最高 `refreshedAt` 唯一，则该条凭据胜出；若最高时间戳并列或时间戳都缺失，且 `access_token`、`refresh_token`、`expiresAt`、`refreshExpiresAt`、`auth_raw` 全部一致，则可安全合并。候选凭据冲突且无法证明新旧时保留所有冲突记录，不以数组顺序猜测并丢弃凭据；若保留行重复使用同一个 ID，则保留首行 ID、为其余行生成新 UUID，确保每行可独立定位。只从其他记录补齐胜出项缺失的 ID 和本地标注字段（`createdAt`、`remark`、`groupName`、`lastUsedAt`）；不回填凭据字段。显式 `null` 不视为缺失。保留组内已有的非空 ID；若都没有则生成 UUID。无非空 UID 的记录不参与 UID 去重，各自生成空缺 ID。
5. 刷新写回前在同一文件锁内核对刷新开始时的身份与凭据版本，只更新刷新拥有的凭据/重登标记字段；并发导入、编辑或替换的新元数据不会被旧刷新快照覆盖，已删除账号不会被重新加入。备份分区导入也在锁内读取最新账号库并合并，避免并发新增被旧整表覆盖。
6. 只有确需迁移改写时才先把原始字节备份到现有私有备份目录，再原子替换账号文件。备份失败、JSON 损坏或原子写失败时不继续账号库写入；错误要返回到刷新/账号操作并向用户可见，不能只写运行日志。迁移失败时读取仍可展示原始记录供排查。
7. 不自动清理回收站记录；本轮只修复活动账号库。

验收时可判定新旧且没有多个不同稳定 ID 的同 UID 记录归并为一条，刷新不会改变其 ID，也不再增加重复记录；明确保留的多 ID 行不被迁移误删；时间戳不足且凭据冲突时保留候选供人工恢复，不得静默丢凭据；无法安全迁移时原文件保持不变，刷新/写入明确失败而不继续覆盖。

本轮代码复审确认：修复前的 `upsert_account_for` 会按空字符串 ID 匹配空 ID 记录，因此 #256 报告中的持续追加根因仍未被修复前源码解释。此次改动落实非空 UID 兜底、持久化去重、带备份的存量归并、刷新/导入读改写互斥和写入错误传播，属于存量修复与防增长措施；真实运行时写入者和 issue 所用构建版本仍需日志或复现确认，完成该确认前不把持续增长根因标为已查明。

## #257：升级到包含 Wry IPC 修复的兼容依赖

Qoder CN 的官方回调 `qoder-work-cn://` 会被 WebKitGTK 规范化为空 authority URI。当前锁定的 Wry 0.55.1 在处理该 URI 时于不可展开的 IPC 回调中 `unwrap()` 并终止进程。Wry 0.56.1 的发布说明已包含 #1772 修复；Tauri `tauri-runtime-wry` 2.12.5 使用 Wry 0.57.0。

设计：

1. 将依赖解析到包含上述修复的兼容发行线（Wry 至少 0.56.1；已核实基线为 Tauri 2.12.5 / `tauri-runtime-wry` 2.12.5 / Wry 0.57.0），更新工作区根目录 `Cargo.lock`。`src-tauri` 是根工作区成员，Cargo 使用根锁文件；不改写未被工作区使用的 `src-tauri/Cargo.lock`，也不顺带升级无关依赖。升级前确认受支持的 Windows 最低版本；Tauri 2.12 已不再支持 Windows 7，MSRV 提升到 Rust 1.90；当前仓库文档记录的 Rust 1.98.1 满足 MSRV。
2. 保留 `qoder-work-cn://` 和 OAuth 授权 URL 的现有构造；Linux 验收明确启用并使用嵌入式授权 WebView，确认没有回退到系统浏览器；授权仍由 HTTP 轮询确认。
3. 不添加仅拦截 Qoder CN 的导航补丁；依赖升级已经在 WebKitGTK IPC 层解决非法 URI panic。

上游依据：[Wry v0.56.1 发布说明](https://github.com/tauri-apps/wry/releases/tag/wry-v0.56.1)；[修复 PR #1772](https://github.com/tauri-apps/wry/pull/1772)；[Tauri runtime-wry v2.12.5 依赖清单](https://github.com/tauri-apps/tauri/blob/tauri-runtime-wry-v2.12.5/crates/tauri-runtime-wry/Cargo.toml)；[Tauri 2.12 对 Windows 7 与 Rust MSRV 的说明](https://v2.tauri.app/blog/tauri-2.12/)。

## #258：让 macOS 激活策略切换幂等并延迟显示

`apply_dock_visible` 每次显示都会调用 `set_dock_visibility(true)` 和 `set_activation_policy(Regular)`，随后 `show_main_window` 立即 `show`、`unminimize`、`set_focus`。Tao 的 Dock 显隐实现会调用异步 `TransformProcessType`，且没有完成回调；单缓存激活策略无法阻止重复 Dock 转换。Stage Manager 下过早显示可能留下 `onscreen=false` 的窗口。依据：[issue #258 的复现与诊断](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/258)；[当前 Tao 0.35.3 实现](https://github.com/tauri-apps/tao/blob/tao-v0.35.3/src/platform_impl/macos/dock.rs)；[锁定 Tao 0.37.3 实现](https://github.com/tauri-apps/tao/blob/tao-v0.37.3/src/platform_impl/macos/dock.rs)。

设计：

1. 分别跟踪期望的 Dock 显隐、Dock 显隐调用已被 API 接受的状态和激活策略。普通启动按 macOS/Tauri 默认的 `Regular + Dock visible` 初始化；静默启动与轻量模式按实际转换更新状态。每项系统调用成功后才更新对应缓存；失败项在下一次同方向请求时重试，避免一个共享布尔值把局部失败误记为成功。Tao 在 Dock 显示后一秒内会静默忽略隐藏请求，因此刚显示后收到隐藏意图时延后至 1.1 秒保护间隔后再尝试，并在执行前检查意图代次。
2. 需要恢复为 `Regular + Dock visible` 的真实转换时，按 issue 建议先等待约 120 ms，再通过 Tauri 主线程队列显示、取消最小化、聚焦窗口并发出可见事件。该等待是启发式值，不代表系统已确认转换完成；macOS 验收覆盖关窗回托盘后重开和冷启动。
3. 将统一的恢复显示逻辑用于 `show_main_window` 和 `exit_lightweight`。延迟回调携带代次/取消标记；在排入主线程队列前和队列闭包内都检查代次、隐藏意图及轻量模式。隐藏或切换模式一开始即使代次失效。
4. 显示后做一次有界的 `is_visible` 检查并重试；只有 show、unminimize 成功且 Tauri 报告可见才发出可见事件；重试前确认显示意图代次仍有效，不做无限轮询。当前 Tauri 抽象不能确认 issue 所述的 WindowServer `onscreen` 状态，因此真实 macOS 验收仍须检查窗口实际上屏，不能把 `is_visible` 当作该验收的替代。
5. 不使用悬浮置顶；仅当验证仍有前台激活问题时再评估原生 activate 调用。

## 验收条件

- #253：软预算不再删去当前支持的输入消息或图片；HTTP body 上限仍有效且错误清楚；Responses 状态可以完整续接，不能保存时不会返回假成功。
- #256：先定位真实持续写入路径；备份先于迁移；重复 UID 归并后保留最新刷新凭据和稳定 ID；后续刷新更新原记录，账号总数不再增长。
- #257：根工作区依赖树实际包含 Wry 0.56.1 或更新版本；Linux 验收明确走嵌入式授权 WebView，Qoder CN 授权完成且进程不因自定义回调 URI 崩溃，回调 URI 保持不变。
- #258：macOS Stage Manager 下冷启动、关窗回托盘重开和退出轻量模式后窗口最终可见；重复显示不再触发无谓 Dock 转换；隐藏或模式切换后不会被旧延迟回调反向显示。

## 明确不纳入本轮

本轮代码已实施；#256 的持续增长根因、#257 的 Linux OAuth 行为、#258 的 macOS 实际上屏仍未完成平台验收，不能以编译通过替代。其余 issue 按证据强度分流：#197 与 #249 已有较强故障证据，应优先复现并验证具体机制；#202 与 #207 的维护者核查已确认数据源/机器身份边界；#75 已重开并换成新的设置入口命名反馈。其余条目仍缺少区分根因所需的运行信息。

## 其他 Issue 初审与后续方案

以下建议来自当前仓库入口与 issue 描述的交叉核对。它们是下一轮排障方案，不表示这些问题已复现或根因已确认。

| Issue | 初审把握 | 建议方案 | 继续前需要的证据 |
|:--|:--|:--|:--|
| [#204](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/204) | 症状较明确，所述根因尚未证实 | 分开追查 Qoder CN 选号路径与 CN 11-128 请求路径；增加脱敏的账号选择结果和请求变换诊断。当前已有 `developer` → `system` 归一化，不能重复添加同一逻辑。 | 失败请求是否经过本地网关、脱敏入站/出站请求、选号池快照及对应版本 |
| [#197](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/197) | 影响 P0、6/6 对照复现；BuddySwitch 相关性强，直接因果未证实 | 当前有两条独立 60 秒刷新：WorkBuddy 状态 hook 通过筛选式 `tasklist` 查询 WorkBuddy；`useScopeStatus` 刷新 Trae/Qoder，Trae 查询参数形态是 `tasklist /NH`，Qoder 查询形态包含 `Qoder.exe`，与 issue 的 WMI 记录高度吻合。两个状态路径只读，当前后台用量扫描也没有关闭调用；旧安装版尚未与当前源码核对。已在 WorkBuddy 专用关闭入口增加调用来源、区域、超时和结果审计（账号切换 / 会话组重启分别标记），当前还需分别停用两个刷新 hook 做 A/B，并用 ETW/Sysmon 记录完整命令行、父子 PID 与 WorkBuddy 退出时间。若某个轮询与故障因果成立，再单独考虑复用 ToolHelp 快照；Job Object 是外部假设，只有确认 PID 的 Job 归属和 `KILL_ON_JOB_CLOSE` 限制后才追最后句柄关闭者。 | WorkBuddy 5.9.3、当前构建与 2026-11-08 安装版；逐项禁用两个轮询的 ≥30 分钟 A/B；完整进程/命令行事件；`token_daily` 文件访问与客户端存活时间线 |
| [#251](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/251) | 根路由成因已确认 | `/` 直接渲染 WorkBuddy 账号页，没有读取可见作用域来选启动页。现已改为：统一作用域开启时优先跳到仍可见的上次作用域；回滚开关关闭统一作用域时不读记忆，直接选注册表顺序首个可见作用域；旧 `?region=` 显式链接仍优先，已有 `/s/{scope}/{dest}` 深链也不变。 | 编译核验；确认只显示 Qoder CN 时根路由落到该作用域；显式旧链接和作用域深链保持有效 |
| [#249](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/249) | 设备绑定覆盖与登录态清除有本机日志证据；阈值推断待验证 | 根因链把设备 ID 漂移、旧会话的 20403、客户端清除登录态串联起来；现有模型没有服务端会话 ID，JWT/refresh token 变化不能单独证明会话换新。本机导入会在绑定缺失或冲突时拒绝覆盖；文件导入对已绑定账号的不同 JWT/refresh token 拒绝静默覆盖，并在完成提示里给出受保护计数和 OAuth 重新授权指引；手动替换已绑定账号的同 UID JWT 被要求改走 OAuth；兼容 refreshToken 回调钉住 OAuth 开始时捕获的设备身份，精确查找签名凭证，缺失则失败关闭。普通 JWT 自动刷新保留绑定（其 UID 校验通过）。24 小时提醒阈值及“1/3 剩余寿命”逻辑需另行验证后再改；历史上已被覆盖的绑定无法从当前 JSON 推回，需备份或重新授权恢复。 | Trae 2.3.108162 当前构建；脱敏设备 ID/绑定时间；本机导入遇到设备 ID 冲突/缺失时被阻止；文件导入与手动 JWT 更新保留已绑定凭据且用户收到 OAuth 提示；兼容回调的签名设备与最终绑定一致；续期响应与客户端启动日志；误覆盖历史账号的可信旧绑定来源 |
| [#202](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/202) | 数据源边界已确认，不是首页渲染缺陷 | 当前首页只聚合客户端 `projects/*.jsonl` 与本地网关日志。先确认 JetBrains 插件是否指向本机网关；若是，检查网关日志的 `accountUid` 归属；若插件直连上游，则请用户提供插件本地用量文件或 `idea.log` 样本后再评估新增采集源。 | 插件 API Base、插件版本、同一时段网关日志和客户端 Token 显示；不应把“没有来源数据”改成显示 0 |

以下 issue 先收集区分原因的环境证据；其中 #207 已知机器身份限制，不先伪造请求头：

- [#259](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/259)：补充账号类型、过期时间点和刷新错误，区分上游撤销、刷新失败和状态展示过期。
- [#242](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/242)：按 issue 维护者请求补齐版本、错误文本、运行日志、账号有效性和最近一次成功切换时间；不直接套用 #249 的设备绑定推断。
- [#248](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/248)：获取脱敏失败请求，与成功请求比较后再评估 Qoder 国际版的请求改写。
- [#207](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/207)：维护者已确认 Qoder 国际版签到需要官方组件生成的真实机器身份；当前实现无身份时有意不发送伪造的机器头，并已有结果台账。先确认本机是否安装官方组件、身份缓存是否可读；可读则追查身份发现路径，不存在则按已知限制说明。若身份有效而积分仍延迟，再单独采集签到结果和余额更新时间。
- [#44](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/44)：拆成具体的当前界面问题并确认过期时间计算；现有 issue 混合了多条反馈。

[#75](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/75) 的旧品牌图标问题已完成；issue 于 2026-11-28 重开后新增设置入口命名混淆。现已按评论方案统一四个设置页标题为带作用域名的“作用域设置”，将顶栏抽屉、齿轮可访问名称与提示统一称为“全局设置”，并从副标题移除重复作用域名。该改动不调整页面存储语义。 [#122](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/122) 是设置作用域讨论；[#83](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/83) 是已部分实现的 Trae 页面功能请求；[#132](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/132) 是维护者协作讨论。
