/**
 * 文案域：**Trae 产品线 · 组件**（中文，键的权威之一）。
 *
 * 归属文件：
 * `src/components/trae-account-card.tsx`、`src/components/trae-oauth-login-dialog.tsx`、
 * `src/components/trae-import-accounts-dialog.tsx`、`src/components/trae-export-accounts-dialog.tsx`、
 * `src/components/gateway/trae-{model-list,request-log,integration-guide,account-pool-card,api-key-table}.tsx`
 *
 * ⚠️ 命名空间用 `trae`（不是 `traeComponents`）：与页面域共用前缀、靠二级段区分
 * （`trae.page.*` / `trae.comp.*`），因为两者本就是同一产品的文案。
 *
 * 键前缀：`trae.comp.`
 */
export const zh = {
  // =====================================================================
  // trae-types.ts —— 程序位 / 标识的展示名
  // =====================================================================
  // 品牌名中英同形，仍走词表：新增程序位时 `TranslationKey` 会编译期提醒补英文条目。
  //
  // ★★ 命名规则（用户确认，2026-10-13 更正）：**国内版带 ` CN` 后缀、国际版不带后缀**。
  // 六个名字**逐字等于客户端自己的字符串**（`nameAlias` / `nameShort`，本机 `product.json`
  // 实测）⇒ 一个都不是我们编的：
  //
  //   | 程序位 | 国内版 | 国际版 |
  //   |:---|:---|:---|
  //   | TraeWork | `TraeWork CN` | `TraeWork` |
  //   | TraeCode | `TraeCode CN` | `TraeCode` |
  //   | Trae（合并版） | `Trae CN` | `Trae` |
  //
  // ⚠️ 更正前的约定是「国际版带 `AI` 后缀」—— 那是**错的**：它凭空造了
  // `Trae AI` / `TraeWork AI` 这类客户端根本不用的名字，而且 `Trae AI` 会同时指
  // 国际 TraeCode 与国际合并版（Key 归属下拉里两个同名选项）。
  // 六个名字两两不同有两条护栏：Rust `region::tests::六个程序位的展示名两两不同`
  // + 跨语言门禁（本表兜底值 vs `region.rs` 的 `display_name`）。
  //
  // ⚠️ `traeWork` / `traeCode` / `trae` 三个**区域无关**的键（`traeProgramLabel` 用）
  // 保持不带区域后缀的家族名；带区域的那几个键见下。
  // 合并后的客户端（issue #20）：客户端自己就叫 `Trae CN` / `Trae`。
  // 两者是**各自独立的变体**（`trae_merged` / `global_trae_merged`），
  // 标识与快照目录都与 `traeCode*` 不同。
  "trae.program.trae": "Trae",
  "trae.program.traeCn": "Trae CN",
  "trae.program.traeGlobal": "Trae",

  // =====================================================================
  // Trae 侧的**区域名**（用户 2026-10-13 定：用客户端自己的产品名）
  // =====================================================================
  // 取客户端在该区域的 `nameShort`：国内版客户端叫 `Trae CN`、国际版叫 `Trae`。
  //
  // ⚠️ 与 `shared.region.version.*`（`国内版` / `国际版`）**分工不同**，别混：
  //   - `shared.region.version.*` 是**跨平台**的区域**词**，用于**组合**标签
  //     （作用域芯片 = 平台 + 区域词，见 `scope-chip.tsx` ⇒「Trae 国内版」）。
  //     它也被 WorkBuddy 读（`region.ts`），所以**不能**改成 Trae 产品名
  //     （会变成「Trae Trae CN」与「WorkBuddy Trae CN」）。
  //   - `trae.region.*` 是 Trae 侧**单独**说「哪个区域」时用的**名**（Key 归属提示、
  //     后端文案、`env_status.variantLabel`）—— 与后端 `TraeRegion::display_name` 同源。
  //
  // ⚠️ 它与 `trae.program.traeCn` / `trae.program.traeGlobal`（合并版程序位）
  // **逐字相同**（`Trae CN` / `Trae`）—— 客户端的产品名本就同时指这两件事，
  // 用户明确选择如此。两者分属**区域轴**与**程序位轴**，别去重。
  "trae.region.cn": "Trae CN",
  "trae.region.global": "Trae",

  // =====================================================================
  // trae-account-card.tsx —— Trae 账号卡片
  // =====================================================================
  // ---- 时长 / JWT 状态 ----
  "trae.comp.card.hours.unknown": "未知",
  "trae.comp.card.hours.expired": "已过期",
  "trae.comp.card.hours.minutes": "{count} 分钟",
  "trae.comp.card.hours.hours": "{count} 小时",
  "trae.comp.card.hours.days": "{count} 天",
  "trae.comp.card.jwt.valid": "有效 {hours}",
  "trae.comp.card.jwt.warn": "临期 {hours}",
  "trae.comp.card.jwt.expired": "已过期",
  "trae.comp.card.jwt.unparsable": "无法解析",

  // ---- 到期 ----
  "trae.comp.card.expiry.permanent": "长期有效",
  "trae.comp.card.expiry.short": "到期 {date}",
  // ⚠️ 2026-10-12：卡片按原型删掉「大数字行 + 近期到期逐包列表」后，
  // `expiry.cooldownUntil` / `expiry.earliest` / `expiry.none` / `expiry.noneShort`
  // 与 `section.expiring` / `package.tip` / `package.remaining` / `package.empty`
  // 均已无引用，一并删除。

  // ---- 正文行标签 ----

  // ---- 状态标签 ----
  "trae.comp.card.chip.checked": "今日已签到",
  // ★ 2026-10-12：与 WorkBuddy 卡片**同一组槽位**（原型对两个平台用同一个渲染器）。
  "trae.comp.card.chip.toolsInUse": "使用中 {n} 个工具",
  "trae.comp.card.chip.expired": "凭据已过期",
  "trae.comp.card.chip.needRelogin": "需重新登录",
  // issue #274：RefreshDead（换票失效）但 JWT 未过期 —— 用「可用至」替代「需重新登录」。
  "trae.comp.card.chip.refreshDeadUntil": "换票失效 · 可用至 {time}",
  "trae.comp.card.chip.refreshDeadUsable": "换票失效 · 本机仍可用",
  // 「最近到期 {days}天 · 此后 20 小时内共 {amount} 积分」—— 时间取**最快到期那一批**，金额取该批起 20 小时内的总和。
  // ★ 文案里的「此后 20 小时内共」是必须的：少了它，读者会把金额当成「第一批的金额」或「全部立刻作废」。
  // 不把 7 天窗口总量和某一批的天数拼在一起：那是两批积分，怎么拼都有半句假话。
  "trae.comp.card.chip.expiring": "最近到期 {days}天 · 此后 20 小时内共 {amount} 积分",
  /* < 1 小时说分钟：与 `summarizeExpiring.soonestUnit` 同源；
     1 分钟以内向下取整到 0 分钟（刻意不设秒档）。 */
  "trae.comp.card.chip.expiringMinutes": "最近到期 {minutes}分钟 · 此后 20 小时内共 {amount} 积分",
  /* ≤ 48 小时用小时：与 `summarizeExpiring.soonestUnit` 同源。 */
  "trae.comp.card.chip.expiringHours": "最近到期 {hours}小时 · 此后 20 小时内共 {amount} 积分",
  /* 徽章浮层的逐批明细 —— **与 WB / Qoder 同一形状**（一行一批、按到期时刻合并、不带包名）。
     金额前是**绝对时刻**（`YYYY-MM-DD HH:mm`），可与账号页 / 抽屉的日期直接对照。
     ★ 包名不是 Trae 的特色：WB 的 `CreditResource` 本来就有 `packageName`，只是从未放进
       tooltip。包名去抽屉的「资源包明细」表看（三平台都有那张表）。 */
  "trae.comp.card.expiringTipTitle": "按到期时间分批（共 {n} 批）",
  "trae.comp.card.expiringTipLine": "{time} · {amount} 积分",
  /* 「优先」——与 WB 同语义（来自 `lib/credit-priority.ts` 的排序结果）。 */
  "trae.comp.card.chip.priority": "优先",
  "trae.comp.card.chip.priorityTip": "建议优先使用",
  "trae.comp.card.chip.unchecked": "今日未签到",
  "trae.comp.card.chip.cooling": "冷却中",
  /* JWT 续期能力**不做徽章**：它属于长期属性而非「需要用户注意的状态」，做徽章只会
     挤占到期/签到这些时效性槽位。该信息在抽屉的指标行里已完整体现
     （`trae.comp.card.detail.jwtAuto*` 四态）——故此处不保留 chip 词条。 */
  "trae.comp.card.cooldown.until": " · 至 {time}",
  "trae.comp.card.cooldown.fallback": "冷却中（{type}）",
  "trae.comp.card.chip.authRejected": "凭据被拒（可自愈）",
  // ---- 冷却态 → 用户动作（唯一口径，见 src/lib/trae-cooldown.ts） ----
  "trae.comp.card.cooldown.hint.sessionDead":
    "上游已作废这个会话（12153）。请重新登录；凭据换新后这条标记会自动消失，也可在菜单里「解除冷却」",
  "trae.comp.card.cooldown.hint.refreshDead":
    "续期凭据（refresh_token）已被上游作废，无法再自动换新 JWT —— 请重新登录。JWT 到期前签到与网关仍可用，但到期后账号会停用",
  // issue #274：RefreshDead 但 JWT 还没过期 —— 徽标要说「本机还能用到什么时候」，
  // 不再是那句会让人以为「现在就废了」的「需重新登录」。
  "trae.comp.card.cooldown.hint.refreshDeadUsable":
    "续期凭据已被上游作废，但 JWT 还没过期：本机客户端在此之前照常可用。到期前重新登录即可；也可用菜单里的「延长本机可用期」让客户端不再提前换票",
  "trae.comp.card.cooldown.refreshDeadUntil": "本机可用至 {time}（JWT 到期即硬上限）",
  "trae.comp.card.cooldown.hint.authRejected": "上游拒了这份 access token，但没有作废会话 —— 多半是过期，保活续期一轮后就会自己恢复（约 60 秒）",
  "trae.comp.card.cooldown.hint.planLimit": "套餐额度已用尽，等额度重置或换一个账号",
  "trae.comp.card.cooldown.hint.transient":
    "限流或上游抖动，冷却到期后自动恢复；到期后第一条成功请求会立刻清掉它",
  "trae.comp.card.cooldown.age.justNow": "刚刚",
  "trae.comp.card.cooldown.age.minutes": "{minutes} 分钟前",
  "trae.comp.card.cooldown.age.hours": "{minutes} 小时前",
  "trae.comp.card.cooldown.age.days": "{minutes} 天前",

  // ---- 程序切换控件 ----
  "trae.comp.card.currentOf": "{label} 当前账号",
  "trae.comp.card.switch.tip": "切换为 {label} 当前账号（会重启 {label}）",
  "trae.comp.card.switch.missing": "未检测到 {label}",
  // 「装了但没数据目录」是第三种形态，与「没装」的下一步动作**完全不同**：
  // 装了要去启动一次，没装要去安装。合成一句话会让用户按错的指引操作。
  "trae.comp.card.switch.noDataDir": "{label} 还没有客户端数据目录 —— 先启动一次 {label} 并登录，再保存登录态",
  "trae.comp.card.switch.aria": "切换到 {label}",
  "trae.comp.card.switch.ariaBusy": "正在切换到 {label}",
  "trae.comp.card.switch.busy": "切换中…",
  // ⚠️ 2026-10-10：原「跨区域程序位引导切区域」两条文案（`regionHint` / `guideRegion`）已删除。
  //    用户要求**国内版不显示国际版的程序位** ⇒ `programsFor` 只返回本区域程序位，
  //    跨区域按钮永远不出现，那两条文案再无引用（`guideRegion` 在此之前就已无引用）。

  // ---- 操作菜单 ----
  "trae.comp.card.manage.aria": "管理账号 {name}",
  "trae.comp.card.manage.title": "更多账号操作",
  "trae.comp.card.selectAria": "选择账号 {name}",
  "trae.comp.card.menu.save": "保存登录态",
  "trae.comp.card.menu.refreshJwt": "换取新 JWT",
  "trae.comp.card.menu.extendAvailability": "延长本机可用期",
  "trae.comp.card.menu.refreshCredits": "重新查询积分",
  "trae.comp.card.menu.checkin": "手动签到",
  "trae.comp.card.menu.thaw": "解除冷却",
  "trae.comp.card.menu.remark": "编辑备注",
  "trae.comp.card.menu.delete": "删除账号",

  // ---- 积分区 ----
  "trae.comp.card.credits.remaining": "剩余积分",
  // issue #44：原文案让用户「点右上角菜单『刷新积分』」，而菜单里根本没有这一项 ——
  // 现在提示只说事实，出口是同一行右侧那枚真的能点的按钮。
  "trae.comp.card.credits.notQueried": "尚未查询到积分",
  "trae.comp.card.credits.refresh": "重新查询积分",
  "trae.comp.card.package.fallback": "积分包",
  // P4：抽屉 `DetailPack` 的「已用 / 到期」文本（与 WorkBuddy 抽屉同形，各平台自持文案）。
  "trae.comp.card.package.expired": "已到期",

  // ---- 操作说明（作为「更多」菜单项的 `title`）----
  // P4：卡片瘦身把页脚的「保存登录态 / 刷新 JWT」两枚按钮收回菜单（菜单本就有同名项），
  // 原来的说明文案改挂在菜单项的 `title` 上 —— 不可用时的**原因**不能一起丢掉。
  // ★ 必须说明「会先关客户端」：备份是文件拷贝，客户端运行时 Cookie / leveldb / SQLite WAL
  //   被独占锁定，此时拷出来的快照是坏的（切过去会变成未登录）。用户得知道客户端会重启一次。
  "trae.comp.card.action.saveTip": "把客户端此刻的登录态保存到该账号名下（切换时用它恢复）；会先关闭并重新打开客户端",
  // 保存的目标只能是「该账号此刻登录着的那个程序位」—— 一个都没有时后端守卫也会拒绝，
  // 所以就地禁用并说明，别让用户点了再吃一句看不懂的拒绝。
  "trae.comp.card.action.saveNoLogin": "该账号当前没有登录在任何 Trae 客户端上 —— 先在客户端里登录它，再保存",
  "trae.comp.card.action.refreshJwtTip": "用 refresh_token 换取新 JWT",
  "trae.comp.card.action.extendAvailabilityTip":
    "换票已失效，但 JWT 还没过期：把本机登录态的有效期元数据续写到「现在」，让客户端别再尝试换票（上限仍是 JWT 的真实到期时间）",
  // issue #44：这条说明挂在两个入口上（积分提示行的按钮 / 菜单项）—— 要写清「只动这一个账号」，
  // 否则用户仍会以为必须全选账号才能刷。
  "trae.comp.card.action.refreshCreditsTip": "只重新查询该账号的剩余积分，不必全选账号批量查询",
  "trae.comp.card.footer.updatedTip": "该账号在本地账号库中的最近更新时间",

  // ---- 卡片头部与指标行（原型 `.acct-top` / `.acct-metrics`）----
  // ★ 与 WorkBuddy 卡片**同名同义**（`wbAccounts.card.currentLogin` / `.metric.*`）：
  //   两个产品分区的卡片是同一套结构，文案也不该各写一版。
  "trae.comp.card.currentLogin": "当前登录",
  "trae.comp.card.metric.credits": "积分",

  // ---- 详情抽屉的信息区块（由 TraeAccountsPage 装配后注入）----
  "trae.comp.card.detail.section.account": "账号信息",
  "trae.comp.card.detail.section.credits": "积分",
  "trae.comp.card.detail.section.credential": "凭据",

  // ---- 详情（P4 起由共享抽屉 `account-detail-drawer.tsx` 承载）----
  "trae.comp.card.detail.open": "查看账号详情",
  "trae.comp.card.detail.subtitle": "{name} · UID {uid}",
  "trae.comp.card.detail.accountId": "账号 ID",
  "trae.comp.card.detail.creditsExpiry": "积分到期",
  "trae.comp.card.detail.jwtStatus": "JWT 状态",
  "trae.comp.card.detail.jwtAutoRefresh": "自动换取新 JWT",
  "trae.comp.card.detail.deviceId": "设备标识",
  "trae.comp.card.detail.cooldown": "冷却",
  "trae.comp.card.detail.deviceBound": "设备绑定",
  "trae.comp.card.detail.deviceBound.yes": "已绑定（续期用登录时的设备私钥）",
  "trae.comp.card.detail.deviceBound.no": "未绑定 —— 续期会回落当前设备私钥，可能被上游判设备不匹配（20403/20405）。重新从客户端导入账号可重建绑定。",
  "trae.comp.card.detail.none": "无",
  "trae.comp.card.detail.notQueried": "未查询",
  "trae.comp.card.detail.jwtAutoOn": "本次将续期",
  "trae.comp.card.detail.jwtAutoOff": "到期前自动续期",
  "trae.comp.card.detail.jwtAutoDisabled": "已关闭（仅可手动换取新 JWT）",
  "trae.comp.card.detail.noRefreshToken": "无 refresh_token",

  // =====================================================================
  // trae-oauth-login-dialog.tsx —— OAuth 网页登录
  // =====================================================================
  "trae.comp.oauth.title": "OAuth 网页登录 · {variant}",
  "trae.comp.oauth.desc.lead": "在浏览器中登录",
  "trae.comp.oauth.desc.mid": "并授权，应用会自动接住回调并把账号采集到",
  "trae.comp.oauth.desc.tail": "的账号库，无需粘贴任何令牌。",
  "trae.comp.oauth.error.fallback": "登录失败",
  "trae.comp.oauth.error.timeout": "等待授权超时（{seconds} 秒）。请确认浏览器里已完成授权；若已授权但仍超时，通常是授权页没有把回调打回本机监听端口（端口见下方）。可先关闭弹窗后重试；若反复超时，请确认本机 17388 端口未被其它程序占用。也可改用「从客户端导入」。",
  "trae.comp.oauth.start": "开始 {variant} 网页登录",
  "trae.comp.oauth.startBusy": "正在为 {variant} 发起登录…",
  "trae.comp.oauth.callback": "本机回调监听：",
  "trae.comp.oauth.result": "已添加账号：{name}",
  "trae.comp.oauth.close": "关闭",
  "trae.comp.oauth.done": "完成",
  "trae.comp.oauth.retry": "重新发起登录",
  "trae.comp.oauth.retryBusy": "正在发起登录…",
  "trae.comp.oauth.launch": "启动 {variant} 客户端",
  "trae.comp.oauth.launchBusy": "正在启动 {variant} 客户端…",
  // ---- 远程 / 无客户端部署（issue #62）：授权页要探 127.0.0.1:17388 ----
  "trae.comp.oauth.tunnel.title": "远程部署要多一步：授权页会探本机 {port}",
  "trae.comp.oauth.tunnel.desc": "Trae 授权页停在「认证中」时会去探 127.0.0.1:{port} 确认客户端在线。服务器上没有这个端口，而你点授权的浏览器在自己电脑上 —— 先在自己电脑开一条端口转发接过去，转发后别关终端：",
  "trae.comp.oauth.tunnel.copy": "复制命令",
  "trae.comp.oauth.tunnel.copied": "已复制",
  "trae.comp.oauth.pasteCallback.title": "回调没打回来？把地址栏整串贴进来",
  "trae.comp.oauth.pasteCallback.hint": "授权完成后浏览器会跳向 127.0.0.1:{port}/authorize?… 并打不开 —— 把那一整串地址复制到这里，由服务端补完兑换。",
  "trae.comp.oauth.pasteCallback.placeholder": "http://127.0.0.1:{port}/authorize?authCodeInfo=…",
  "trae.comp.oauth.pasteCallback.submit": "提交回调",
  "trae.comp.oauth.pasteCallback.busy": "正在兑换…",
  "trae.comp.oauth.keyNote": "另外：Trae 的换取新 JWT 与续期都用客户端 storage.json 里的 icube 设备私钥。本机没有客户端就没有这把钥匙 —— 把装了客户端那台机器的 storage.json 拷到服务器同一路径，或改用「导入备份」（备份不含私钥，续期会失败，只能用到 access_token 过期）。",
  "trae.comp.oauth.launchOk": "已启动 {variant} 客户端。等它写完设备凭证（首次启动还会弹出登录页，按提示登录一次），再点「重新发起登录」。",

  // =====================================================================
  // trae-import-accounts-dialog.tsx —— 导入账号
  // =====================================================================
  "trae.comp.import.title": "导入账号",
  "trae.comp.import.desc": "选择 Trae 账号备份 JSON，勾选要导入的账号。",
  "trae.comp.import.uid": "UID · {uid}",
  "trae.comp.import.item": "第 {index} 项",
  "trae.comp.import.chooseFile": "选择文件",
  "trae.comp.import.parsing": "正在解析…",
  "trae.comp.import.summary": "共 {total} 个账号，已选 {count} 个",
  "trae.comp.import.selectAll": "全选",
  "trae.comp.import.deselectAll": "取消全选",
  "trae.comp.import.missingJwt": "缺少 JWT",
  "trae.comp.import.cancel": "取消",
  "trae.comp.import.busy": "导入中…",
  "trae.comp.import.submit": "导入勾选账号",

  // =====================================================================
  // trae-export-accounts-dialog.tsx —— 导出账号
  // =====================================================================
  "trae.comp.export.title": "导出账号",
  "trae.comp.export.desc": "勾选要导出的 Trae 账号，导出为 JSON 文件。",
  "trae.comp.export.uid": "UID · {uid}",
  "trae.comp.export.reveal.windows": "在资源管理器中显示",
  "trae.comp.export.reveal.linux": "在文件管理器中显示",
  "trae.comp.export.reveal.mac": "在 Finder 中显示",
  "trae.comp.export.saveTitle": "导出 Trae 账号",
  "trae.comp.export.warningTitle": "安全提示",
  "trae.comp.export.warningBody": "导出文件含 Cloud-IDE-JWT，等同密码，请勿上传网盘或发送给他人。",
  "trae.comp.export.empty": "暂无账号可导出。",
  "trae.comp.export.summary": "共 {total} 个账号，已选 {count} 个",
  "trae.comp.export.selectAll": "全选",
  "trae.comp.export.deselectAll": "取消全选",
  "trae.comp.export.successTitle": "导出成功",
  "trae.comp.export.done": "完成",
  "trae.comp.export.cancel": "取消",
  "trae.comp.export.submit": "导出勾选账号",
} as const;
