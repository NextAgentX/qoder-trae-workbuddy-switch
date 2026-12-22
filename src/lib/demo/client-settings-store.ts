// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import type { Region, SkillListResponse, ClientSettingsSlotsResponse, ClientSettingsSlot, ClientSettingsFingerprint, ClientSettingsReadResponse, ClientSettingsBackupsResponse, ClientSettingsDiffResponse, ClientSettingsProxyGroup } from "../types";
export function demoSkills(region: Region): SkillListResponse {
  return {
    region,
    skills: [
      {
        dirName: "design-router",
        name: "design-router",
        description: "根据需求自动路由到合适的设计工具。",
        version: "1.2.0",
        enabled: true,
        inconsistent: false,
        agentCreated: false,
        hasFrontmatter: true,
      },
      {
        dirName: "ardot-poster",
        name: "ardot-poster",
        description: "生成营销海报。",
        version: "0.9.3",
        enabled: false,
        inconsistent: false,
        agentCreated: false,
        hasFrontmatter: true,
      },
      {
        dirName: "my-notes",
        name: "my-notes",
        description: "把会话要点整理成笔记。",
        version: null,
        enabled: true,
        inconsistent: true,
        agentCreated: true,
        hasFrontmatter: true,
      },
      {
        dirName: "raw-scratch",
        name: "raw-scratch",
        description: "",
        version: null,
        enabled: true,
        inconsistent: false,
        agentCreated: false,
        hasFrontmatter: false,
      },
    ],
  };
}

// ---------------------------------------------------------------------------
// 上游客户端 settings.json 托管（演示数据，只读）
// ---------------------------------------------------------------------------
//
// ⚠️ 管的是**被代理的上游客户端**自己的 `settings.json`（不是本工具的 `~/.buddy-switch/**`）。
// 演示数据**虚构**，但刻意覆盖几个真实分支：**未安装**（仍在列表）、**运行中**（写被拒）、
// 四种排版风格（2 空格 / 无缩进 / Tab / CRLF），便于一次截图核对面板各状态。

/** 演示槽位：6 个齐列，其中两个**未安装**（覆盖「未安装仍在列表」）。 */
export function demoClientSettingsSlots(): ClientSettingsSlotsResponse {
  const slots: ClientSettingsSlot[] = [
    {
      key: "workbuddy-cn",
      displayKey: "clientSettings.slot.workbuddyCn",
      product: "workbuddy",
      installed: true,
      path: "C:\\Users\\demo\\.workbuddy\\settings.json",
    },
    {
      key: "workbuddy-global",
      displayKey: "clientSettings.slot.workbuddyGlobal",
      product: "workbuddy",
      installed: false,
      path: "C:\\Users\\demo\\.workbuddy-ai\\settings.json",
    },
    {
      key: "trae-code-cn",
      displayKey: "clientSettings.slot.traeCodeCn",
      product: "trae",
      installed: true,
      path: "C:\\Users\\demo\\AppData\\Roaming\\Trae CN\\User\\settings.json",
    },
    {
      key: "trae-code-global",
      displayKey: "clientSettings.slot.traeCodeGlobal",
      product: "trae",
      installed: true,
      path: "C:\\Users\\demo\\AppData\\Roaming\\Trae\\User\\settings.json",
    },
  ];
  return { slots };
}

/** 演示键值（虚构）：形状与真机同为「顶层键 → 值」，嵌套对象供点号路径编辑演示。 */
export function demoClientSettingsValues(slotKey: string): Record<string, unknown> {
  if (slotKey.startsWith("workbuddy")) {
    return {
      claw: {
        channels: { wechatmp: { enabled: false }, feishu: { enabled: true } },
        users: { default: "demo-user" },
        legacyOwnerUid: null,
      },
      http: { proxy: "", proxySupport: "on" },
      sandbox: { extraAllowWrite: [] },
      enabledPlugins: ["claw"],
      autoLaunchDesired: true,
      enableModelOptimization: { enabled: true },
    };
  }
  return {
    trae: { network: { proxy: { effectiveMode: "system" } } },
    window: { autoDetectColorScheme: true },
    update: { mode: "default", enableWindowsBackgroundUpdates: true },
    AI: {
      rules: { importClaudeMd: true },
      agent: { v2: { browserChromeEnabled: false } },
      toolcall: { v2: { ide: { command: { mode: "auto" } }, solo: { command: { mode: "auto" } } } },
    },
  };
}

/** 各槽位演示排版指纹（覆盖真机实测的四种风格）。 */
export function demoClientSettingsFingerprint(slotKey: string): ClientSettingsFingerprint {
  if (slotKey === "trae-code-cn") return { indent: "", newline: "\n" };
  if (slotKey === "trae-work-cn") return { indent: "\t", newline: "\r\n" };
  if (slotKey.startsWith("workbuddy")) return { indent: "  ", newline: "\r\n" };
  return { indent: "  ", newline: "\n" };
}

/** 演示读取：未安装 ⇒ `installed:false` 且三件套为空（**不伪造**成功）。 */
export function demoClientSettingsRead(slotKey: string): ClientSettingsReadResponse {
  const all = demoClientSettingsSlots().slots;
  const slot = all.find((entry) => entry.key === slotKey) ?? all[0];
  if (!slot.installed) {
    return {
      slot: slot.key,
      displayKey: slot.displayKey,
      product: slot.product,
      path: slot.path ?? "",
      installed: false,
      running: false,
      text: null,
      values: null,
      keyOrder: [],
      fingerprint: null,
    };
  }
  const values = demoClientSettingsValues(slot.key);
  const fingerprint = demoClientSettingsFingerprint(slot.key);
  return {
    slot: slot.key,
    displayKey: slot.displayKey,
    product: slot.product,
    path: slot.path ?? "",
    installed: true,
    // 运行态：Trae CN 演示为「运行中」（写入会被后端拒绝），其余为「未运行」。
    running: slot.key === "trae-code-cn",
    text: JSON.stringify(values, null, fingerprint.indent ?? undefined),
    values,
    keyOrder: Object.keys(values),
    fingerprint,
  };
}

/** 演示备份点（虚构，两条，覆盖「有历史备份」列表形态）。 */
export function demoClientSettingsBackups(slotKey: string): ClientSettingsBackupsResponse {
  const all = demoClientSettingsSlots().slots;
  const slot = all.find((entry) => entry.key === slotKey) ?? all[0];
  const dir = `C:\\Users\\demo\\.buddy-switch\\backups\\client-settings\\${slot.key}`;
  return {
    slot: slot.key,
    displayKey: slot.displayKey,
    dir,
    backups: [
      { id: "2026-10-07T09:12:30Z", path: `${dir}\\2026-10-07T09:12:30Z\\settings.json`, size: 1675 },
      { id: "2026-10-05T21:40:02Z", path: `${dir}\\2026-10-05T21:40:02Z\\settings.json`, size: 1650 },
    ],
  };
}

/** 拍平嵌套对象为点号路径（与 core `client_settings::flatten` 同语义）。 */
export function flattenDemo(value: unknown, prefix: string, out: Map<string, unknown>): void {
  if (value && typeof value === "object" && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      flattenDemo(child, prefix ? `${prefix}.${key}` : key, out);
    }
    return;
  }
  if (prefix) out.set(prefix, value);
}

/** 演示用的代理语义映射（与 core `client_settings::PROXY_FIELDS` 同口径）。 */
export const DEMO_PROXY_FIELDS: Record<string, string[]> = {
  workbuddy: ["http.proxy", "http.proxySupport"],
  trae: ["trae.network.proxy.effectiveMode"],
};

/**
 * 演示比对：按 core `diff_flat` + `merge_proxy_fields` 的口径现算，
 * 避免写死一份「对不上」的假结果。
 */
export function demoClientSettingsDiff(slotA: string, slotB: string): ClientSettingsDiffResponse {
  const all = demoClientSettingsSlots().slots;
  const a = all.find((entry) => entry.key === slotA) ?? all[0];
  const b = all.find((entry) => entry.key === slotB) ?? all[0];
  const aFlat = new Map<string, unknown>();
  const bFlat = new Map<string, unknown>();
  if (a.installed) flattenDemo(demoClientSettingsValues(a.key), "", aFlat);
  if (b.installed) flattenDemo(demoClientSettingsValues(b.key), "", bFlat);

  // 跨产品：代理字段按映射表归并成一组（同产品两侧路径本就相同，不做归并）。
  const proxyGroups: ClientSettingsProxyGroup[] = [];
  if (a.product !== b.product) {
    const aPaths = DEMO_PROXY_FIELDS[a.product] ?? [];
    const bPaths = DEMO_PROXY_FIELDS[b.product] ?? [];
    if (aPaths.length > 0 && bPaths.length > 0) {
      const fields = (flat: Map<string, unknown>, paths: string[]) =>
        paths.map((path) => ({
          path,
          present: flat.has(path),
          value: flat.has(path) ? flat.get(path) : null,
        }));
      const aFields = fields(aFlat, aPaths);
      const bFields = fields(bFlat, bPaths);
      const valuesOf = (list: { present: boolean; value: unknown }[]) =>
        JSON.stringify(list.filter((field) => field.present).map((field) => field.value));
      proxyGroups.push({
        semantic: "proxy",
        a: aFields,
        b: bFields,
        same: valuesOf(aFields) === valuesOf(bFields),
      });
      // 归并进来的路径不再出现在三类里。
      for (const path of aPaths) aFlat.delete(path);
      for (const path of bPaths) bFlat.delete(path);
    }
  }

  const onlyA: ClientSettingsDiffResponse["onlyA"] = [];
  const onlyB: ClientSettingsDiffResponse["onlyB"] = [];
  const different: ClientSettingsDiffResponse["different"] = [];
  let same = 0;
  for (const [path, value] of aFlat) {
    if (!bFlat.has(path)) onlyA.push({ path, value });
    else if (JSON.stringify(bFlat.get(path)) === JSON.stringify(value)) same += 1;
    else different.push({ path, a: value, b: bFlat.get(path) });
  }
  for (const [path, value] of bFlat) {
    if (!aFlat.has(path)) onlyB.push({ path, value });
  }

  return {
    onlyA,
    onlyB,
    different,
    counts: { onlyA: onlyA.length, onlyB: onlyB.length, different: different.length, same },
    proxyGroups,
    slotA: { key: a.key, displayKey: a.displayKey, path: a.path ?? "", installed: a.installed },
    slotB: { key: b.key, displayKey: b.displayKey, path: b.path ?? "", installed: b.installed },
  };
}

// ---------------------------------------------------------------------------
// Trae 分区（演示数据，只读）
// ---------------------------------------------------------------------------
//
// 形状刻意与 `webui` 的 HTTP 响应**逐字段一致**（含 snake_case 的网关字段）：
// 前端页面在两种模式下走同一套归一化逻辑，形状不一致会让「演示站好看、真实站崩」
// 这类差异在打包后才暴露。数值与 `.qa-tmp/mock_api.py` 对齐，两种模式的截图可比。

/**
 * 演示账号的**用户名 / 分组名 / 套餐名 / 冷却原因**一律走 `t()`。
 *
 * ⚠️ `userId`（`7481920`）是**身份**，中英共用、永不翻译 —— 它是几个假数据块
 * （账号列表、签到结果、登录态快照、网关账号池）**互相指向**的键，翻译了就会
 * 让「名字与账号列表对不上」。同理 `cooldownType`（`SoftRate`/`SessionDead`）
 * 是协议值，只有 `cooldownReason` 是给人看的文案。
 */
