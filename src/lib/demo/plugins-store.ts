// v17 · V6 H1：插件目录 / 平台 manifest 的 demo 只读夹具。
//
// 形状对齐后端（camelCase 序列化）：
//  - list_plugins → core `plugins::PluginCatalog`（src/lib/types/plugins.ts 的 PluginCatalog）；
//  - list_platform_manifests → core `platform_manifest::PlatformManifest` 列表（PlatformManifestView）。
//
// 纪律：
//  1. 纯内存样本，不扫盘、不读真实 <store>/plugins 与 platforms 目录，demo 下零副作用；
//  2. 字段以 src/lib/types/plugins.ts 为准（前端消费面），数据取值参考仓库内置资产
//     plugins/minimax-code/manifest.json 与 platforms/<id>/manifest.json；
//  3. 本模块只导出 builder 函数（不使用 `"cmd": (` 形式的 handler map 键），
//     分发 switch 统一在 screenshot-demo.ts，门禁 6b 按 case 名双向核对。
import type { PlatformManifestView, PluginCatalog } from "../types";

/**
 * list_plugins 夹具：
 *  - 1 个内置实验级条目，对齐仓库 plugins/minimax-code/manifest.json（出厂默认停用、未信任）；
 *  - 1 个外部未授权样本 feishu-bridge，与 OverviewPage 演示收件箱「外部插件待授权」叙事一致。
 * state.enabled / state.order 与 plugins[].id 对齐，供 PluginsCenterPanel 排序与开关渲染。
 */
export function demoPluginCatalog(): PluginCatalog {
  return {
    plugins: [
      {
        id: "minimax-code",
        name: "MiniMax Code（实验级占位）",
        source: "bundled",
        level: "experimental",
        enabled: false,
        trusted: false,
        sha256: null,
        permissions: {
          readConfig: false,
          writeConfig: false,
          switchAccount: false,
          checkin: false,
          gatewayBody: false,
          gatewayStream: false,
          settings: false,
          network: [],
        },
        endpoints: [],
        note: "G 方向候选平台（issue #269 MiniMax Code）的实验级条目；出厂默认隐藏、不加载。演示夹具与仓库内置 manifest 同形。",
        decision: "disabled_by_default",
      },
      {
        id: "feishu-bridge",
        name: "飞书桥接（演示）",
        source: "external",
        level: "community",
        enabled: false,
        trusted: false,
        sha256: "demo-sha256-feishu-bridge-0001",
        permissions: {
          readConfig: true,
          writeConfig: false,
          switchAccount: false,
          checkin: false,
          gatewayBody: true,
          gatewayStream: false,
          settings: true,
          network: ["https://open.feishu.cn"],
        },
        endpoints: ["https://open.feishu.cn/open-apis"],
        note: "演示夹具：外部插件样本，未通过信任门；仅用于配置中心插件页与 Overview 扩展卡片渲染，不发起真实网络请求。",
        decision: "untrusted",
      },
    ],
    state: {
      enabled: { "minimax-code": false, "feishu-bridge": false },
      order: ["minimax-code", "feishu-bridge"],
    },
    loadError: null,
    scanErrors: [],
  };
}

/**
 * list_platform_manifests 夹具：6 个内置平台（workbuddy / trae / qoder / doubao / loomy / raccoon），
 * 字段取值对齐 platforms/<id>/manifest.json（仅保留前端 PlatformManifestView 消费面）。
 * 只读：真实后端叠加本地覆写，demo 直接返回内置样本。
 */
export function demoPlatformManifests(): PlatformManifestView[] {
  return [
    {
      id: "workbuddy",
      displayName: "WorkBuddy",
      slug: "wb",
      dirName: ".",
      scopes: ["wb-cn", "wb-global"],
      regions: ["cn", "global"],
      capabilities: ["checkin", "travel", "credits", "oauth", "gateway", "autoRotate", "sessionCopy"],
      processNames: [],
      compat: {
        versions: { min: "5.5.2", max: null },
        fingerprints: [".workbuddy", ".workbuddy-ai"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "wb", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
    {
      id: "trae",
      displayName: "Trae",
      slug: "trae",
      dirName: "trae",
      scopes: ["trae-cn", "trae-global"],
      regions: ["cn", "global"],
      capabilities: ["checkin", "credits", "oauth", "gateway"],
      processNames: [],
      compat: {
        versions: { min: null, max: null },
        fingerprints: ["trae"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "trae", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
    {
      id: "qoder",
      displayName: "Qoder",
      slug: "qoder",
      dirName: "qoder",
      scopes: ["qoder-cn", "qoder-global"],
      regions: ["cn", "global"],
      capabilities: ["checkin", "credits", "oauth", "gateway"],
      processNames: [],
      compat: {
        versions: { min: "1.1.64", max: null },
        fingerprints: ["qoder"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "qoder", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
    {
      id: "doubao",
      displayName: "豆包",
      slug: "doubao",
      dirName: null,
      scopes: ["doubao-cn"],
      regions: ["cn"],
      capabilities: ["checkin", "credits", "oauth", "gateway"],
      processNames: [],
      compat: {
        versions: { min: null, max: null },
        fingerprints: ["doubao"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "doubao", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
    {
      id: "loomy",
      displayName: "Loomy",
      slug: "loomy",
      dirName: null,
      scopes: ["loomy-cn"],
      regions: ["cn"],
      capabilities: ["credits", "oauth", "gateway"],
      processNames: [],
      compat: {
        versions: { min: null, max: null },
        fingerprints: ["loomy"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "loomy", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
    {
      id: "raccoon",
      displayName: "商汤小浣熊",
      slug: "raccoon",
      dirName: null,
      scopes: ["raccoon-cn"],
      regions: ["cn"],
      capabilities: ["credits", "oauth", "gateway"],
      processNames: [],
      compat: {
        versions: { min: null, max: null },
        fingerprints: ["raccoon"],
        refreshWindow: { kind: "preset", minutes: 30 },
      },
      gateway: { namespace: "raccoon", protocols: ["openai-compatible"] },
      riskLevel: "low",
      level: "official",
    },
  ];
}
