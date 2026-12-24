import { describe, expect, it } from "vitest";

import { getAgentPlugin, AGENT_PLUGINS } from "../../plugins/agent-plugins";
import {
  QUOTA_LEDGERS,
  QUOTA_LEDGER_ORDER,
  coverageNote,
  gatewayUsageNotice,
  ledgersForAgent,
  quotaLedgerKind,
  unmappedAgentNote,
} from "../quota-ledger";

describe("quota-ledger 五本账元数据", () => {
  it("五本账齐全且每本都有 name / tag / unit / source / covers / note", () => {
    expect(QUOTA_LEDGER_ORDER).toEqual(["credit", "token", "session", "gateway", "independent"]);
    for (const id of QUOTA_LEDGER_ORDER) {
      const meta = QUOTA_LEDGERS[id];
      expect(meta.id).toBe(id);
      for (const field of ["name", "tag", "unit", "source", "covers", "note"] as const) {
        expect(meta[field].trim().length, `${id}.${field}`).toBeGreaterThan(0);
      }
    }
  });

  it("每本账的单位互不相同，不出现「一个数字两个单位」", () => {
    const units = QUOTA_LEDGER_ORDER.map((id) => QUOTA_LEDGERS[id].unit);
    expect(new Set(units).size).toBe(units.length);
  });

  it("统一 Token 账本标注「仅参考」，会话用量账本是 USD", () => {
    expect(QUOTA_LEDGERS.token.note).toContain("仅参考");
    expect(QUOTA_LEDGERS.session.unit).toBe("USD");
  });
});

describe("quotaLedgerKind：选中 Agent → 分支", () => {
  it("all / 未传 → all", () => {
    expect(quotaLedgerKind("all")).toBe("all");
    expect(quotaLedgerKind(null)).toBe("all");
    expect(quotaLedgerKind(undefined)).toBe("all");
  });

  it("WorkBuddy → credit；Trae / Qoder → gateway；豆包 / Loomy / 小浣熊 → independent", () => {
    expect(quotaLedgerKind("workbuddy")).toBe("credit");
    expect(quotaLedgerKind("trae")).toBe("gateway");
    expect(quotaLedgerKind("qoder")).toBe("gateway");
    expect(quotaLedgerKind("doubao")).toBe("independent");
    expect(quotaLedgerKind("loomy")).toBe("independent");
    expect(quotaLedgerKind("raccoon")).toBe("independent");
  });

  it("有 appType 的接入型 → session；无 appType → session-unmapped", () => {
    expect(getAgentPlugin("claude")?.appType).toBe("claude-code");
    expect(quotaLedgerKind("claude")).toBe("session");
    expect(quotaLedgerKind("codex")).toBe("session");
    expect(quotaLedgerKind("kimi")).toBe("session-unmapped");
    expect(quotaLedgerKind("zcode")).toBe("session-unmapped");
  });

  it("遍历全部 Agent：不抛错，kind 只落在 6 个枚举值里", () => {
    const allowed = new Set(["all", "credit", "gateway", "independent", "session", "session-unmapped"]);
    for (const plugin of AGENT_PLUGINS) {
      expect(allowed.has(quotaLedgerKind(plugin.id)), plugin.id).toBe(true);
    }
  });
});

describe("ledgersForAgent：命中哪几本账（未命中的不展示不相加）", () => {
  it("全部 → 五本全列（固定顺序）", () => {
    expect(ledgersForAgent("all")).toEqual(["credit", "token", "session", "gateway", "independent"]);
  });

  it("WorkBuddy → WB 积分 + 统一 Token + 网关流水（不含会话用量 / 独立账本）", () => {
    expect(ledgersForAgent("workbuddy")).toEqual(["credit", "token", "gateway"]);
  });

  it("Trae → 统一 Token + 网关流水；Qoder → 只有网关流水", () => {
    expect(ledgersForAgent("trae")).toEqual(["token", "gateway"]);
    expect(ledgersForAgent("qoder")).toEqual(["gateway"]);
  });

  it("豆包 / Loomy / 小浣熊 → 只有独立账本", () => {
    for (const id of ["doubao", "loomy", "raccoon"]) {
      expect(ledgersForAgent(id)).toEqual(["independent"]);
    }
  });

  it("接入型（Claude Code / Codex）→ 只有会话用量账本", () => {
    expect(ledgersForAgent("claude")).toEqual(["session"]);
    expect(ledgersForAgent("codex")).toEqual(["session"]);
  });

  it("无 appType 的接入型（Kimi 等）→ 一本都不命中（空数组，不出幽灵 chip）", () => {
    expect(ledgersForAgent("kimi")).toEqual([]);
    expect(ledgersForAgent("dsh")).toEqual([]);
  });
});

describe("覆盖条 / 提示文案", () => {
  it("coverageNote 随 Agent 变，全部时明确「不相加」", () => {
    expect(coverageNote("all")).toContain("不相加");
    expect(coverageNote("workbuddy")).toContain("三本账");
    expect(coverageNote("trae")).toContain("不进入会话用量账本");
    expect(coverageNote("doubao")).toContain("独立账本");
    expect(coverageNote("claude")).toContain("会话用量账本");
    expect(coverageNote("kimi")).toContain("未接入");
  });

  it("gatewayUsageNotice 点名 Agent 并说明走网关流水账本", () => {
    expect(gatewayUsageNotice("Trae")).toContain("Trae");
    expect(gatewayUsageNotice("Trae")).toContain("网关流水账本");
    expect(gatewayUsageNotice("Trae")).toContain("不进入会话用量账本");
  });

  it("unmappedAgentNote 给出网关请求日志这条去向", () => {
    expect(unmappedAgentNote("Kimi")).toContain("Kimi");
    expect(unmappedAgentNote("Kimi")).toContain("网关请求日志");
  });
});