import { describe, expect, it } from "vitest";

import {
  agentIdForLogScope,
  deriveLogScope,
  hasAnyPlatformScope,
  isKnownPlatformScope,
  logScopeFallbackLabel,
  scopeMatchesPlatform,
} from "../agent-scope";

describe("agentIdForLogScope（请求日志行 17px logo 映射）", () => {
  it("按 wb-/trae-/qoder-/doubao-/loomy-/raccoon- 前缀映射到官方 Agent id", () => {
    expect(agentIdForLogScope("wb-cn")).toBe("workbuddy");
    expect(agentIdForLogScope("wb-global")).toBe("workbuddy");
    expect(agentIdForLogScope("trae-cn")).toBe("trae");
    expect(agentIdForLogScope("trae-global")).toBe("trae");
    expect(agentIdForLogScope("qoder-cn")).toBe("qoder");
    expect(agentIdForLogScope("qoder-global")).toBe("qoder");
    expect(agentIdForLogScope("doubao-cn")).toBe("doubao");
    expect(agentIdForLogScope("loomy-cn")).toBe("loomy");
    expect(agentIdForLogScope("raccoon-cn")).toBe("raccoon");
  });

  it("大小写不敏感", () => {
    expect(agentIdForLogScope("WB-CN")).toBe("workbuddy");
    expect(agentIdForLogScope("Trae-Global")).toBe("trae");
  });

  it("unified / 未知前缀 / 空值一律返回 null（不猜、不渲染）", () => {
    expect(agentIdForLogScope("unified")).toBeNull();
    expect(agentIdForLogScope("unknown-scope")).toBeNull();
    expect(agentIdForLogScope("wb")).toBeNull(); // 无连字符边界，不做前缀猜测
    expect(agentIdForLogScope("")).toBeNull();
    expect(agentIdForLogScope(null)).toBeNull();
    expect(agentIdForLogScope(undefined)).toBeNull();
  });
});

describe("deriveLogScope（真实后端日志口径：keyScope 短名 + region/variant）", () => {
  it("显式完整 scope 优先（demo 夹具 / 未来后端显式字段）", () => {
    expect(deriveLogScope({ scope: "wb-cn", keyScope: "wb", region: "global" })).toBe("wb-cn");
    expect(deriveLogScope({ namespace: "trae-global", keyScope: "trae", region: "cn" })).toBe("trae-global");
    // 显式值不在已知表内时不采用，回落到 keyScope 推导
    expect(deriveLogScope({ scope: "bogus-xx", keyScope: "wb", region: "cn" })).toBe("wb-cn");
  });

  it("WB/Qoder：keyScope 短名 + region 拼回完整 scope（logging.rs / qoder/mod.rs）", () => {
    expect(deriveLogScope({ keyScope: "wb", region: "cn" })).toBe("wb-cn");
    expect(deriveLogScope({ keyScope: "wb", region: "global" })).toBe("wb-global");
    expect(deriveLogScope({ keyScope: "qoder", region: "cn" })).toBe("qoder-cn");
    expect(deriveLogScope({ keyScope: "qoder", region: "global" })).toBe("qoder-global");
  });

  it("Trae：无 region，按 variant 判别（trae/mod.rs + variant.rs）", () => {
    expect(deriveLogScope({ keyScope: "trae", variant: "trae_work" })).toBe("trae-cn");
    expect(deriveLogScope({ keyScope: "trae", variant: "trae_cn" })).toBe("trae-cn");
    expect(deriveLogScope({ keyScope: "trae", variant: "trae_merged" })).toBe("trae-cn");
    expect(deriveLogScope({ keyScope: "trae", variant: "global" })).toBe("trae-global");
    expect(deriveLogScope({ keyScope: "trae", variant: "global_trae_code" })).toBe("trae-global");
    expect(deriveLogScope({ keyScope: "trae", variant: "global_trae_merged" })).toBe("trae-global");
    // region 存在时优先于 variant（防御未来字段变化）
    expect(deriveLogScope({ keyScope: "trae", region: "global", variant: "trae_cn" })).toBe("trae-global");
  });

  it("keyScope=unified 落 unified（统一网关台账）", () => {
    expect(deriveLogScope({ keyScope: "unified", region: "cn" })).toBe("unified");
    expect(deriveLogScope({ keyScope: "unified" })).toBe("unified");
  });

  it("keyScope 本身已是完整 scope 时直接采用", () => {
    expect(deriveLogScope({ keyScope: "wb-global" })).toBe("wb-global");
    expect(deriveLogScope({ keyScope: "trae-cn" })).toBe("trae-cn");
  });

  it("区域缺失的旧日志回落裸台账（不擅自默认 cn/global）", () => {
    expect(deriveLogScope({ keyScope: "wb" })).toBe("wb");
    expect(deriveLogScope({ keyScope: "trae" })).toBe("trae");
    expect(deriveLogScope({ keyScope: "qoder" })).toBe("qoder");
  });

  it("无 keyScope（无 Key 本地直连 / 升级前老条目）返回空串而非伪装 unified", () => {
    expect(deriveLogScope({ region: "cn" })).toBe("");
    expect(deriveLogScope({})).toBe("");
    expect(deriveLogScope({ keyScope: null })).toBe("");
    expect(deriveLogScope({ keyScope: undefined })).toBe("");
  });

  it("未知非空 keyScope 原样返回，不吞成 unified", () => {
    expect(deriveLogScope({ keyScope: "some-new-ledger" })).toBe("some-new-ledger");
  });

  it("大小写与空白容错", () => {
    expect(deriveLogScope({ keyScope: "WB", region: "CN" })).toBe("wb-cn");
    expect(deriveLogScope({ keyScope: " Trae ", variant: " GLOBAL " })).toBe("trae-global");
  });
});

describe("deriveLogScope · §5.5 观测字段 namespace + sourceKind", () => {
  it("platform 来源沿用完整 scope 推导", () => {
    expect(deriveLogScope({ namespace: "wb-cn", sourceKind: "platform", keyScope: "wb", region: "cn" })).toBe("wb-cn");
  });

  it("external 的短名 namespace 补成已知 -cn scope", () => {
    expect(deriveLogScope({ namespace: "doubao", sourceKind: "external", keyScope: "unified" })).toBe("doubao-cn");
  });

  it("upstream / provider 原样用 namespace 作为行来源", () => {
    expect(deriveLogScope({ namespace: "relay-a", sourceKind: "upstream", keyScope: "unified" })).toBe("relay-a");
    expect(deriveLogScope({ namespace: "p-openai", sourceKind: "provider", keyScope: "unified" })).toBe("p-openai");
  });

  it("旧日志缺 namespace / sourceKind 时保持原行为", () => {
    expect(deriveLogScope({ keyScope: "unified", region: "cn" })).toBe("unified");
    expect(deriveLogScope({ keyScope: "wb", region: "cn" })).toBe("wb-cn");
  });
});

describe("scopeMatchesPlatform / hasAnyPlatformScope（筛选与计数）", () => {
  it("完整 scope 精确命中平台列表", () => {
    expect(scopeMatchesPlatform("wb-cn", "workbuddy")).toBe(true);
    expect(scopeMatchesPlatform("wb-global", "workbuddy")).toBe(true);
    expect(scopeMatchesPlatform("trae-cn", "trae")).toBe(true);
    expect(scopeMatchesPlatform("qoder-global", "qoder")).toBe(true);
    expect(scopeMatchesPlatform("doubao-cn", "external")).toBe(true);
    expect(scopeMatchesPlatform("wb-cn", "trae")).toBe(false);
    expect(scopeMatchesPlatform("unified", "workbuddy")).toBe(false);
    expect(scopeMatchesPlatform("", "workbuddy")).toBe(false);
    expect(scopeMatchesPlatform("wb-cn", "all")).toBe(true);
  });

  it("裸台账按平台前缀归并（区域缺失旧日志仍计入平台计数）", () => {
    expect(scopeMatchesPlatform("wb", "workbuddy")).toBe(true);
    expect(scopeMatchesPlatform("trae", "trae")).toBe(true);
    expect(scopeMatchesPlatform("qoder", "qoder")).toBe(true);
    expect(scopeMatchesPlatform("wb", "trae")).toBe(false);
    // external 没有台账短名，裸值不误归
    expect(scopeMatchesPlatform("doubao", "external")).toBe(false);
  });

  it("hasAnyPlatformScope 覆盖完整 scope 与裸台账，排除 unified / 空串", () => {
    expect(hasAnyPlatformScope("wb-cn")).toBe(true);
    expect(hasAnyPlatformScope("trae")).toBe(true);
    expect(hasAnyPlatformScope("qoder-global")).toBe(true);
    expect(hasAnyPlatformScope("doubao-cn")).toBe(true);
    expect(hasAnyPlatformScope("unified")).toBe(false);
    expect(hasAnyPlatformScope("")).toBe(false);
  });

  it("isKnownPlatformScope 只认 PLATFORM_SCOPES.all 内的完整 scope", () => {
    expect(isKnownPlatformScope("wb-cn")).toBe(true);
    expect(isKnownPlatformScope("qoder-global")).toBe(true);
    expect(isKnownPlatformScope("wb")).toBe(false);
    expect(isKnownPlatformScope("unified")).toBe(false);
  });

  it("logScopeFallbackLabel 给裸台账 / unified / 空串可读兜底文案", () => {
    expect(logScopeFallbackLabel("unified")).toBe("统一网关");
    expect(logScopeFallbackLabel("wb")).toBe("WorkBuddy");
    expect(logScopeFallbackLabel("trae")).toBe("Trae");
    expect(logScopeFallbackLabel("qoder")).toBe("Qoder");
    expect(logScopeFallbackLabel("")).toBe("未标注分区");
    expect(logScopeFallbackLabel("weird")).toBe("weird");
  });
});
