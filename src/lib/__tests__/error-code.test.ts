import { afterEach, describe, expect, it } from "vitest";

import { WIRE_SEP, decodeError, localizeCodedStrings, localizeError } from "@/lib/error-code";
import { setLocale } from "@/lib/i18n";

// issue #336：请求风控暂停账号的准入错误（`risk_control.rs` 的 Paused 分支）。
const REASON = "401 该账号的登录凭据被服务端拒绝";
const ZH_TEXT = `该账号已被请求风控暂停（原因：${REASON}）；请到「网关 → 账号池」点「解除暂停」，或重新登录 / 从客户端导入新凭据后自动恢复`;
const WIRE = `${ZH_TEXT}${WIRE_SEP}risk.account_paused${WIRE_SEP}${JSON.stringify({ reason: REASON })}`;
// 调用方（积分 / 刷新 / 签到等）会在前面拼「风控准入拦截：」。
const PREFIXED = `风控准入拦截：${WIRE}`;

afterEach(() => {
  setLocale("zh");
});

describe("error-code", () => {
  it("decodes the wire tail behind a caller-added prefix", () => {
    const decoded = decodeError(PREFIXED);
    expect(decoded.code).toBe("risk.account_paused");
    expect(decoded.params).toEqual({ reason: REASON });
    expect(decoded.text).toBe(`风控准入拦截：${ZH_TEXT}`);
  });

  it("renders the backend Chinese text as-is in zh", () => {
    setLocale("zh");
    expect(localizeError(PREFIXED)).toBe(`风控准入拦截：${ZH_TEXT}`);
  });

  it("renders the English template in en and interpolates the reason", () => {
    setLocale("en");
    const localized = localizeError(PREFIXED);
    expect(localized).toContain("paused by request risk control");
    expect(localized).toContain(`reason: ${REASON}`);
    expect(localized).toContain("Account pool");
    expect(localized).not.toContain(WIRE_SEP);
    expect(localized).not.toContain("风控准入拦截");
  });

  it("falls back to the Chinese text when a template parameter is missing", () => {
    setLocale("en");
    const broken = `${ZH_TEXT}${WIRE_SEP}risk.account_paused${WIRE_SEP}{}`;
    expect(localizeError(broken)).toBe(ZH_TEXT);
  });

  it("localizeCodedStrings rewrites nested strings in place", () => {
    setLocale("en");
    const payload = { credit: { code: -3, message: PREFIXED } };
    localizeCodedStrings(payload);
    expect(payload.credit.message).toContain("paused by request risk control");
    expect(JSON.stringify(payload)).not.toContain(WIRE_SEP);
  });
});