# MiniMax Code 网页版协议（逆向）

> 状态：现行。本文是 `crates/buddy-switch-gateway/src/minimax/` 与 Tauri 网页授权收割的实现依据；改动上游调用前先读本文，勿凭直觉改签名与指纹参数。来源：网页 bundle 逆向 + 真机抓包实测（2026-12-16）。

## 凭据四元组

```json
{ "token": "...", "uuid": "...", "deviceId": "...", "userId": "..." }
```

- `token`：登录态，来自 Cookie `_token`（网页 JS 读 `document.cookie`；2026-12-17 真机校准），也出现在 localStorage `user_detail_agent` 里。JWT 形态，有效期长（月级）。
- `uuid` / `deviceId` / `userId`：设备与用户指纹。**真机校准过的取值来源**：
  - `userId` ← `user_detail_agent.realUserID`（纯数字）。注意 `user_detail_agent.userID`（如 `l43Om9JxdBy1`）**不是**它，那是账号别名；两个键同名异义，是最容易踩的坑。
  - `deviceId` ← `sessionStorage.tab_device_id`（每个浏览器实例一个；上游不严格绑定，但四元组要自洽）。
  - `uuid` ← localStorage `UNIQUE_USER_ID`（2026-12-17 真机校准；`user_detail_agent.uuid` 不是实际生效来源）。
- 上游对指纹的校验是**宽松自洽**型：换一台机器复用同一套四元组能跑；但 `deviceId`/`userId` 填错字段（比如拿别名 userID 当 userId）会导致会话建在错误的用户上下文上，表现为下游 401/402 而不是参数错误。

## 请求签名与设备指纹

- `x-timestamp`：**秒级** Unix 时间。
- `x-signature = md5("{ts}I*7Cf%WZ#S&%1RlZJ&C2{body}")`，盐硬编码于网页 bundle；`body` 是**原始 JSON 串**，GET 空 body 用 `""`。服务端强校验，错 → 400 `{"error":"invalid signature"}`。
- 网页还有 `yy` 头，服务端不校验，**不发**。
- 每个 API 调用的 query 必须带**全套设备指纹参数**（`device_query()`，见 `sign.rs`）：`device_platform=web&biz_id=3&app_id=3001&version_code=22201&unix={ms}&timezone_offset=28800&…&uuid=&device_id=&user_id=&token=&client=web&region=cn&timezone_id=Asia%2FShanghai`。缺参 → **401 空 body**（没有错误信息，第一嫌疑就是 query 缺参，其次才是签名和 token）。
- reqwest（rustls）直连可过 WAF，无需浏览器指纹/TLS 伪装。

## 端点与会话生命周期

| 步骤 | 方法 | URL | 说明 |
|:--|:--|:--|:--|
| 建会话 | POST | `https://agent.minimax.cn/minimax-cloud/api/v1/agent/406639346660257/session?{指纹}` | body `{}`；头带 `token` + 签名；成功回 `{"session_id": "...", "base_resp":{"status_code":0}}` |
| 发消息 | POST | `https://agent-stream.minimax.cn/minimax-cloud/api/v1/session/{session_id}/message?{指纹}` | body 见下；响应 `text/event-stream` |

`406639346660257` 是网页版固定 agent id。注意双域：控制面在 `agent.minimax.cn`，SSE 在 `agent-stream.minimax.cn`。

发消息 body：

```json
{
  "content": "用户输入全文（多轮展平成一段）",
  "model": {
    "provider_id": "minimax",
    "model_id": "MiniMax-M3.1-Flash",
    "reasoning": true,
    "thinking": { "effort": "default" },
    "context_limit": 512000
  }
}
```

**`model_id` 必须用大写驼峰 `MiniMax-M3.1-Flash`**。小写 `m3.1-flash` 会被拒：400 `1406010011 explicit model is not registered`（已实测）。

## SSE 事件

- `type:6` `agent_message_chunk`：`msg_content` 正文增量，`thinking_content` 思考增量（网关 v0 丢弃）。
- `type:2` `agent_message`：role=assistant 的**完整**消息，含 `usage`，以它为准覆盖增量拼接（防重复/缺块）。
- usage 中 cache read 映射为 OpenAI `prompt_tokens_details.cached_tokens`。
- 注意：prompt_tokens 有 ~17k–20k 的固定底数（云端 harness 系统提示，走 cache），发一句「hi」也是这个量级，不是 bug。
- 伪流式：网关 v0 一次收完 SSE 再翻译成 OpenAI 响应/单 chunk 流。

## 错误语义速查（实测）

| 现象 | 含义 | 排查顺序 |
|:--|:--|:--|
| 401，空 body | 指纹 query 缺参 | 数 `device_query` 参数是否全套 |
| 400 `invalid signature` | 签名错（时间戳秒/毫秒、body 原文） | 核对 `md5(ts+盐+body)` |
| 401 + `base_resp.status_code` 非零 | token 无效/过期 | 换 token |
| 402 `insufficient_balance (1008)` | 计费拒绝。**不一定是真没钱**：四元组自洽性坏（userId/deviceId 错字段）导致会话建在无额度上下文时也报这个 | 先换一套已知好的四元组对照 |
| 400 `1406010011 explicit model is not registered` | `model_id` 拼写/大小写错 | 用 `MiniMax-M3.1-Flash` |
| 200 空 SSE（无 `agent_message`） | 上游偶发空回 | 不当成功，重试 |

## 凭据收割（Tauri 网页授权）

- 打开 `https://agent.minimax.cn`，用户登录后注入 JS 读：`localStorage.user_detail_agent.realUserID`（→ `userId`）、`localStorage.UNIQUE_USER_ID`（→ `uuid`）、Cookie `_token`（→ `token`）、`sessionStorage.tab_device_id`（→ `deviceId`，缺失则现造 8 位数字）。
- 桥接用 `location.hash = 'mmcreds=' + encodeURIComponent(JSON)`（GTK 上 `document.title` 信号无人消费，不可靠；Rust 侧轮询 `window.url()`）。
- 校验入库前确认四字段齐全且 `userId` 是纯数字（防拿别名 userID 入库）。

## 网关接入要点（本项目实现）

- 对外模型面：统一网关命名空间 `minimax` 下 `minimax/MiniMax-M3.1-Flash`（统一聚合器给裸 id 加 `minimax/` 前缀）；独立家族网关 `/v1/models` 报裸 id `MiniMax-M3.1-Flash`，入站请求的 `model` 写裸名或 `minimax/m3.1-flash` slug 都接受，最终一律映射到上游大写模型 id。
- 凭据从外部账号库（`external_credit_accounts.json`，provider `minimax`）取启用账号，路由判定走 `external_credits::gateway_account_routable`（跳过 needs_login / 未恢复的 needs_verification / 冷却中的 rate_limited）；**取号必须跳过不可路由的坏号**——只看「启用」会让一只坏号拖死整个命名空间（本次联调实际踩坑）。
- 多轮对话 v0 简化为单条展平文本（网页 agent 会话本身有上下文，跨请求不保会话）；会话级保活/复用放 v1。
