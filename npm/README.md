# Buddy Switch

**WorkBuddy / TraeWork 多账号管理工具**（WebUI 形态）：启动本地服务后用浏览器操作，桌面端的整包更新不适用于 CLI。

> 桌面 App（Tauri）请从 [GitHub Releases](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest) 下载安装包。
> 在线只读演示：<https://nextagentx.github.io/qoder-trae-workbuddy-switch/>

> npm 是可选分发渠道。请以对应版本的 Release 资产和 npm 实际可用的标签为准。

## 安装与运行

### 从 GitHub Releases 下载裸二进制

在[稳定版](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest)或[发布列表](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases)中标为 Pre-release 的具体版本下，选择对应平台的
`buddy-switch-cli-<platform>-<arch>`（Windows 带 `.exe`），直接运行即可：

```bash
# 以 macOS Apple Silicon 为例
chmod +x ./buddy-switch-cli-darwin-arm64
./buddy-switch-cli-darwin-arm64          # 启动本地服务 + 自动打开浏览器
./buddy-switch-cli-darwin-arm64 serve    # 只起服务，不开浏览器（--port 指定端口）
./buddy-switch-cli-darwin-arm64 status   # 终端查看当前账号
./buddy-switch-cli-darwin-arm64 version  # 版本号
```

> macOS 未签名会触发 Gatekeeper：先执行 `xattr -d com.apple.quarantine <二进制路径>`。
> Windows 会弹 SmartScreen，选「仍要运行」。

无参数启动会尝试打开浏览器；显式 `serve` 或 `--no-open` 只启动服务。`--help`、`--version` 不启动服务；未知子命令或无效的服务启动参数会打印用法并以退出码 2 结束。

### npm 安装（对应标签可用时）

```bash
npm i -g @nextagentx/buddy-switch@latest   # 稳定版
# npm i -g @nextagentx/buddy-switch@preview  # 预览版，二选一

buddy-switch              # 启动本地服务 + 自动打开浏览器
buddy-switch serve        # 只起服务，不开浏览器（--port 指定端口）
buddy-switch status       # 终端查看当前账号
buddy-switch version      # 版本号
```

默认监听 `127.0.0.1:57890`。安装时需保留 `optionalDependencies`，让 npm 拉取匹配的平台分包，再由 `postinstall` 复制二进制到 `bin/`。

发布流程要求 `PUBLISH_RELEASES=true` 且 GitHub Release 成功；另开 `PUBLISH_NPM=true` 才会先发平台分包、再发主包。预发版使用 `preview`，不覆盖 `latest`。是否开启 npm 都保留 Release 中的 CLI 二进制。

## 两个产品分区

侧栏顶部切换产品分区，两个分区**彼此独立**（独立账号库、独立客户端、独立配置）：

| 分区 | 管理的客户端 | 区域 |
| --- | --- | --- |
| **WorkBuddy** | WorkBuddy 桌面客户端、CodeBuddy CLI、CodeBuddy CN IDE | 国内版（WorkBuddy）/ 国际版（WorkBuddy AI） |
| **TraeWork** | Trae Work（`TRAE SOLO CN` / `TRAE SOLO`）、Trae IDE（`Trae CN` / `Trae`） | 国内版 / 国际版 |

两个分区下的页面结构逐条同构：账号管理、Token 统计、积分统计、API 服务、设置。

## 功能

| 模块 | 说明 |
| --- | --- |
| 账号管理 | OAuth 扫码 / 网页登录、从本机导入、从备份文件导入、手动添加 token、删除账号、导出账号备份 |
| 账号切换 | WorkBuddy：备份认证文件 → 关闭客户端 → 写入目标账号 → 重启；Trae：写入客户端登录态并重启，切换前自动保存快照 |
| 会话复制 | 将当前账号勾选的会话以新 id 复制给目标账号（仅 WorkBuddy） |
| 自动签到 | WorkBuddy 五类定时任务（签到 / 猫猫旅行 / 活跃地图 / token 保活 / 夜猫子）各自可开关与配置时点；Trae 支持一键签到、跳过已签到与自动续期 |
| 积分到期 | 查询各账号积分资源与到期时间，7 天内到期高亮并按紧迫程度排序 |
| 积分统计 | 官方请求用量、每日趋势、模型分布、账号消耗与请求明细；官方数据不可用时明确回退本地余额快照 |
| Token 统计 | WorkBuddy / CodeBuddy CLI / CodeBuddy IDE 与 Trae 分别统计输入、输出、缓存读写与调用次数 |
| Token 保活 | 惰性刷新 + 每日保活，避免 refresh token 过期（仅 WorkBuddy） |
| CodeBuddy CLI | macOS/Linux 走 `apiKeyHelper`，Windows 走 `settings.json` 的 `env.CODEBUDDY_AUTH_TOKEN`；可配置自动轮换 |
| API 网关 | 把模型额度以 OpenAI / Anthropic 兼容接口暴露给本机其它工具；多 Key、按区域隔离、请求日志 |
| 自动更新 | 检查 GitHub Releases 新版本（桌面 App 支持签名校验整包更新） |

## 数据与隐私

- 所有数据保存在本机 `~/.buddy-switch/`，不上传到任何第三方服务
- 切换账号前会先备份原认证文件；Trae 切换登录态前会先保存快照
- 网关 API Key 只保存前缀与哈希，明文仅在创建时返回一次

## 参与贡献

**欢迎 PR 与 Issue** —— 报 Bug、补文档、适配新版客户端、改进界面都可以。提交前的检查项与几条硬性要求（不要提交本地数据与来源不明的代码、贡献按同一许可分发）见[贡献指南](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/blob/main/CONTRIBUTING.md)。

## 许可

[PolyForm Noncommercial License 1.0.0](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/blob/main/LICENSE) —— **个人非商业使用许可，商业使用不被授权**；白话说明与常见问题见[许可说明](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/blob/main/docs/policies/LICENSING.md)；如需商业授权，请通过主仓库 Issues 联系作者。
