import { describe, expect, it } from "vitest";

import { AGENT_LOGOS } from "../agent-logos";
import {
  AGENT_ACCOUNT_IDS,
  AGENT_CLIENT_IDS,
  AGENT_EXT_LEDGER_IDS,
  AGENT_FEATURES,
  AGENT_FEATURE_ORDER,
  AGENT_GATEWAY_IDS,
  AGENT_IDS,
  AGENT_PLUGINS,
  agentsWithApi2,
  agentsWithCheckin,
  plannedApi2Agents,
  agentFeatureLabels,
  agentFilterTitle,
  getAgentPlugin,
  isAgentPluginId,
  isAccountAgent,
  isClientAgent,
  isIndependentLedgerAgent,
  isLoginableAgent,
  loginableAgents,
} from "../agent-plugins";

// 原型依据：docs/prototype/iteration-2026-12-v13.html 第 10758–10813 行（V10_FEATURES / V10_AGENTS）
// 与第 11766–11787 行（V11_LOGOS）。
// 2026-12-21 用户指示：豆包 / Trae logo 改用官方应用图标 PNG，其余 18 个仍与 V11_LOGOS 一致。

describe("Agent 插件统一模型（v13 原型对齐）", () => {
  it("总数 20：6 个账号型 + 14 个接入/用量型", () => {
    expect(AGENT_PLUGINS).toHaveLength(20);
    expect(AGENT_ACCOUNT_IDS).toHaveLength(6);
    expect(AGENT_CLIENT_IDS).toHaveLength(14);
    expect(AGENT_IDS).toHaveLength(20);
    expect(new Set(AGENT_IDS).size).toBe(20);
  });

  it("顺序与原型一致：前 6 账号型，后 14 接入型", () => {
    expect(AGENT_ACCOUNT_IDS).toEqual([
      "workbuddy",
      "trae",
      "qoder",
      "doubao",
      "loomy",
      "raccoon",
    ]);
    expect(AGENT_CLIENT_IDS).toEqual([
      "claude",
      "codex",
      "opencode",
      "dsh",
      "kimi",
      "zcode",
      "codebuddy",
      "gemini",
      "copilot",
      "pi",
      "grokbuild",
      "mcode",
      "agy",
      "omp",
    ]);
    expect(AGENT_IDS.slice(0, 6)).toEqual(AGENT_ACCOUNT_IDS);
    expect(AGENT_IDS.slice(6)).toEqual(AGENT_CLIENT_IDS);
  });

  it("8 种功能集常量齐全且顺序固定", () => {
    expect(AGENT_FEATURE_ORDER).toEqual([
      "api2",
      "checkin",
      "quota",
      "config",
      "automation",
      "privacy",
      "bind",
      "usage",
    ]);
    expect(Object.keys(AGENT_FEATURES)).toHaveLength(8);
    expect(AGENT_FEATURES.api2.label).toBe("2API");
    expect(AGENT_FEATURES.checkin.label).toBe("签到");
    expect(AGENT_FEATURES.quota.label).toBe("额度");
    expect(AGENT_FEATURES.config.label).toBe("配置");
    expect(AGENT_FEATURES.automation.label).toBe("自动化");
    expect(AGENT_FEATURES.privacy.label).toBe("隐私");
    expect(AGENT_FEATURES.bind.label).toBe("接入");
    expect(AGENT_FEATURES.usage.label).toBe("用量");
  });

  it("每个插件的功能集都在 8 种之内，账号型含 2API；接入型含接入与用量（v14：可登录接入型另含 2API，有协议者含签到）", () => {
    const valid = new Set(AGENT_FEATURE_ORDER);
    for (const p of AGENT_PLUGINS) {
      expect(p.features.length).toBeGreaterThan(0);
      for (const f of p.features) expect(valid.has(f)).toBe(true);
      if (p.kind === "account") {
        expect(p.features).toContain("api2");
      } else {
        // v14（2026-12-21 用户指示）：14 个接入型全部含 bind；均有 usage。
        expect(p.features).toContain("usage");
        expect(p.features).toContain("bind");
      }
      // v14 meta 与 features 口径一致：api2 / checkin 的 **ready** 标志与功能集同步；
      // 客户端 api2 为 true 时状态为 ready（已接通）或 config（按本地配置/显式覆盖发现 base）；
      // 其余可登录客户端为「适配位（planned）」，api2=false、api2Status="planned"。
      expect(p.features.includes("checkin")).toBe(p.checkin);
      if (p.kind === "account") {
        expect(p.api2).toBe(true);
        expect(p.api2Status).toBe("ready");
      } else if (p.api2) {
        expect(["ready", "config"]).toContain(p.api2Status);
      } else if (p.loginable) {
        expect(p.api2).toBe(false);
        expect(p.api2Status).toBe("planned");
      }
    }
  });

  it("v13 功能集口径：网关型含 usage，独立账本型不含 usage（额度页 hasLedger 公式依赖）", () => {
    expect(getAgentPlugin("workbuddy")!.features).toContain("usage");
    expect(getAgentPlugin("trae")!.features).toContain("usage");
    expect(getAgentPlugin("qoder")!.features).toContain("usage");
    expect(getAgentPlugin("doubao")!.features).not.toContain("usage");
    expect(getAgentPlugin("loomy")!.features).not.toContain("usage");
    expect(getAgentPlugin("raccoon")!.features).not.toContain("usage");
  });

  it("账号型：3 个网关平台 + 3 个独立账本，端口与 scope 正确", () => {
    expect(AGENT_GATEWAY_IDS).toEqual(["workbuddy", "trae", "qoder"]);
    expect(AGENT_EXT_LEDGER_IDS).toEqual(["doubao", "loomy", "raccoon"]);

    const wb = getAgentPlugin("workbuddy")!;
    expect(wb.gateway).toBe(true);
    expect(wb.accountScopes).toEqual(["wb-cn", "wb-global"]);
    expect(wb.legacyPlatform).toBe("workbuddy");

    const trae = getAgentPlugin("trae")!;
    expect(trae.accountScopes).toEqual(["trae-cn", "trae-global"]);
    const qoder = getAgentPlugin("qoder")!;
    expect(qoder.accountScopes).toEqual(["qoder-cn", "qoder-global"]);

    const doubao = getAgentPlugin("doubao")!;
    expect(doubao.externalLedger).toBe(true);
    expect(doubao.port).toBe(57896);
    expect(doubao.accountScopes).toEqual(["doubao-cn"]);
    const loomy = getAgentPlugin("loomy")!;
    expect(loomy.port).toBe(57897);
    expect(loomy.accountScopes).toEqual(["loomy-cn"]);
    const raccoon = getAgentPlugin("raccoon")!;
    expect(raccoon.port).toBe(57898);
    expect(raccoon.accountScopes).toEqual(["raccoon-cn"]);
  });

  it("接入型：未登录客户端无账号 scope；可登录客户端各有一个作用域；后端 appType 映射只覆盖已知 4 个", () => {
    // 后端扫描器（crates/buddy-switch-core/src/modules/usage_stats_scan.rs）仅产出这 4 个 appType：
    // claude-code（~/.claude/projects）/ codex（~/.codex/sessions）/ gemini（~/.gemini/tmp）/
    // opencode（~/.local/share/opencode/opencode.db）；其余客户端无扫描器来源，必须保持 null。
    const KNOWN_APP_TYPES = ["claude-code", "codex", "opencode", "gemini"];
    for (const id of AGENT_CLIENT_IDS) {
      const p = getAgentPlugin(id)!;
      expect(p.kind).toBe("client");
      if (p.loginable) {
        expect(p.accountScopes).toHaveLength(1);
        expect(p.accountScopes[0]).toMatch(/-cn$/);
      } else {
        expect(p.accountScopes).toEqual([]);
      }
      expect(p.appType === null || KNOWN_APP_TYPES.includes(p.appType)).toBe(true);
    }
    expect(getAgentPlugin("claude")!.appType).toBe("claude-code");
    expect(getAgentPlugin("codex")!.appType).toBe("codex");
    expect(getAgentPlugin("opencode")!.appType).toBe("opencode");
    expect(getAgentPlugin("gemini")!.appType).toBe("gemini");
    expect(getAgentPlugin("dsh")!.appType).toBeNull();
    expect(getAgentPlugin("kimi")!.appType).toBeNull();
    expect(getAgentPlugin("zcode")!.appType).toBeNull();
    expect(getAgentPlugin("codebuddy")!.appType).toBeNull();
    expect(getAgentPlugin("copilot")!.appType).toBeNull();
    expect(getAgentPlugin("pi")!.appType).toBeNull();
    expect(getAgentPlugin("grokbuild")!.appType).toBeNull();
    expect(getAgentPlugin("mcode")!.appType).toBeNull();
    expect(getAgentPlugin("agy")!.appType).toBeNull();
    expect(getAgentPlugin("omp")!.appType).toBeNull();
  });

  it("按 id 查询与分组判定", () => {
    expect(getAgentPlugin("workbuddy")?.name).toBe("WorkBuddy");
    expect(getAgentPlugin("not-exist")).toBeUndefined();
    expect(isAgentPluginId("claude")).toBe(true);
    expect(isAgentPluginId("nope")).toBe(false);
    expect(isAccountAgent("doubao")).toBe(true);
    expect(isAccountAgent("claude")).toBe(false);
    expect(isClientAgent("omp")).toBe(true);
    expect(isClientAgent("trae")).toBe(false);
    expect(isIndependentLedgerAgent("loomy")).toBe(true);
    expect(isIndependentLedgerAgent("workbuddy")).toBe(false);
  });

  it("功能集中文标签按固定顺序输出（v13 口径）", () => {
    expect(agentFeatureLabels(getAgentPlugin("workbuddy")!)).toEqual([
      "2API",
      "签到",
      "额度",
      "配置",
      "自动化",
      "隐私",
      "用量",
    ]);
    expect(agentFeatureLabels(getAgentPlugin("qoder")!)).toEqual([
      "2API",
      "签到",
      "额度",
      "配置",
      "自动化",
      "用量",
    ]);
    expect(agentFeatureLabels(getAgentPlugin("doubao")!)).toEqual(["2API", "签到", "额度", "自动化"]);
    expect(agentFeatureLabels(getAgentPlugin("loomy")!)).toEqual(["2API", "额度"]);
    expect(agentFeatureLabels(getAgentPlugin("claude")!)).toEqual(["接入", "用量"]);
    expect(agentFeatureLabels(getAgentPlugin("kimi")!)).toEqual(["2API", "接入", "用量"]);
    expect(agentFeatureLabels(getAgentPlugin("mcode")!)).toEqual(["2API", "签到", "接入", "用量"]);
  });

  it("筛选条 title 含名称 / 功能集 / 账号数", () => {
    const title = agentFilterTitle(getAgentPlugin("doubao")!, 3);
    expect(title).toContain("豆包");
    expect(title).toContain("2API");
    expect(title).toContain("3 个账号");
    const clientTitle = agentFilterTitle(getAgentPlugin("claude")!);
    expect(clientTitle).toContain("Claude Code");
    expect(clientTitle).toContain("接入");
    expect(clientTitle).not.toContain("个账号");
  });

  it("v14 账号登录 / 2API / 签到元数据：6 账号型全部可登录；10 个接入客户端纳入账号体系", () => {
    const loginable = loginableAgents().map((p) => p.id);
    // 6 个账号型 + 图2 的 10 个客户端；claude/codex/opencode/dsh 仍只作下游接入。
    expect(loginable).toEqual([
      "workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon",
      "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild", "mcode", "agy", "omp",
    ]);
    expect(isLoginableAgent("kimi")).toBe(true);
    expect(isLoginableAgent("claude")).toBe(false);
    expect(isLoginableAgent("not-exist")).toBe(false);

    // 6 个账号型 + 6 个参考有固定上游事实的客户端 2API 已接通（ready）；codebuddy/grokbuild/omp 为
    // config 位（本地配置/显式覆盖发现 base）；agy 为合规阻断 planned。
    for (const p of loginableAgents()) {
      expect(p.upstreamProtocol).not.toBeNull();
      expect(p.loginKinds.length).toBeGreaterThan(0);
      if (p.api2) {
        expect(["ready", "config"]).toContain(p.api2Status);
      } else {
        expect(p.api2).toBe(false);
        expect(p.api2Status).toBe("planned");
      }
    }

    // 签到：现有 WB/Trae/Qoder/豆包 + MiniMax Code；其余客户端 magpie/cc-switch 未见签到协议。
    expect(agentsWithCheckin().map((p) => p.id).sort()).toEqual(
      ["doubao", "mcode", "qoder", "trae", "workbuddy"].sort(),
    );
    // 已接通 2API：6 个账号型 + 6 个客户端（kimi/zcode/gemini/copilot/pi/mcode）；
    // config 位：codebuddy/grokbuild/omp（api2=true，按本地配置发现 base）；
    // 合规阻断 planned：agy 一个。
    expect(agentsWithApi2()).toHaveLength(15);
    expect(plannedApi2Agents().map((p) => p.id)).toEqual(["agy"]);
    expect(
      AGENT_PLUGINS.filter((p) => p.api2Status === "config").map((p) => p.id).sort(),
    ).toEqual(["codebuddy", "grokbuild", "omp"].sort());

    // 签到真实状态：MiniMax Code 为 ready；其余 planned 客户端为 planned。
    expect(getAgentPlugin("mcode")!.checkinStatus).toBe("ready");
    for (const id of ["kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild", "agy", "omp"]) {
      expect(getAgentPlugin(id)!.checkinStatus).toBe("planned");
    }

    // 签到端点只在有协议时给出；MiniMax Code 端点与 magpie minimax_checkin.go 一致。
    const mcode = getAgentPlugin("mcode")!;
    expect(mcode.checkinEndpoint).toBe("https://agent.minimax.cn/minimax-cloud/api/v1/signin");
    expect(getAgentPlugin("kimi")!.checkinEndpoint).toBeNull();
  });

  it("20 个官方 logo 与模型 id 一一对应：14 SVG + 6 PNG（豆包 / Trae 为官方应用图标）", () => {
    expect(Object.keys(AGENT_LOGOS)).toHaveLength(20);
    for (const id of AGENT_IDS) {
      expect(AGENT_LOGOS[id], `缺少 logo: ${id}`).toBeTruthy();
      expect(AGENT_LOGOS[id].startsWith("data:image/")).toBe(true);
    }
    const svg = AGENT_IDS.filter((id) => AGENT_LOGOS[id].startsWith("data:image/svg+xml"));
    const png = AGENT_IDS.filter((id) => AGENT_LOGOS[id].startsWith("data:image/png"));
    expect(svg).toHaveLength(14);
    expect(png).toHaveLength(6);
    expect(png.sort()).toEqual(["loomy", "raccoon", "zcode", "omp", "doubao", "trae"].sort());
  });
});
