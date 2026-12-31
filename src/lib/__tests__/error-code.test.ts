import { describe, expect, it } from "vitest";

import { decodeError, stripErrorCode, WIRE_SEP } from "@/lib/error-code";

/**
 * A3：Tauri `legacy_err` 的 `[code] message` 与核心 `AppError::to_wire` 的
 * `text␟code␟params` 必须解码出同一套 `{ code, text }` —— 否则英文界面只会在
 * 其中一条通道上本地化，另一条仍把 `[code]` 原样露出。
 */
describe("error-code 跨通道等价", () => {
  it("结构化尾与 legacy 前缀解码出同一 code / text", () => {
    const wire = `供应商不存在${WIRE_SEP}provider.not_found${WIRE_SEP}{}`;
    const legacy = "[provider.not_found] 供应商不存在";

    const fromWire = decodeError(wire);
    const fromLegacy = decodeError(legacy);

    expect(fromWire).toMatchObject({
      code: "provider.not_found",
      text: "供应商不存在",
      params: {},
      unrecognizedCode: null,
    });
    expect(fromLegacy).toMatchObject({
      code: "provider.not_found",
      text: "供应商不存在",
      params: {},
      unrecognizedCode: null,
    });
  });

  it("未知 legacy 码保留原串（旧行为）并记录 unrecognizedCode", () => {
    const decoded = decodeError("[foo.bar] 未知失败");
    expect(decoded.code).toBeNull();
    expect(decoded.unrecognizedCode).toBe("foo.bar");
    expect(decoded.text).toBe("[foo.bar] 未知失败");
  });

  it("未闭合 / 空码不误判为 legacy 错误", () => {
    expect(decodeError("[broken").text).toBe("[broken");
    expect(decodeError("[] 空码").text).toBe("[] 空码");
  });

  it("stripErrorCode 同时剥离两种载体", () => {
    expect(stripErrorCode("[policy.save_failed] 保存失败")).toBe("保存失败");
    expect(stripErrorCode(`保存失败${WIRE_SEP}policy.save_failed${WIRE_SEP}{}`)).toBe("保存失败");
  });
});
