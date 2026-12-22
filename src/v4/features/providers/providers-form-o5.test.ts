// v17.2 阶段 2 · O5 表单纯逻辑测试：userAgent / requestHeaders 键值编辑器 / includeNonChatModels。
// 口径与 core providers.rs（parse_request_headers / validate_user_agent_value）对齐；
// 这里只测前端表单模型、回填、校验与保存载荷折叠，不碰 React / DOM。
import { describe, expect, it } from "vitest";

import type { GatewayProvider } from "@/lib/api/providers";
import {
  buildSavePayload,
  createHeaderEntry,
  emptyForm,
  formFromProvider,
  headerEntriesToRecord,
  presetToForm,
  recordToHeaderEntries,
  validateProviderForm,
  validateProviderFormFields,
  validateRequestHeaders,
  validateUserAgent,
} from "./providers-form";

function validBaseForm() {
  return { ...emptyForm(), name: "测试供应商", baseUrl: "https://api.example.com/v1" };
}

describe("O5 表单模型默认值与回填", () => {
  it("emptyForm 携带 O5 字段默认值（UA 空 / 头空数组 / 开关 false）", () => {
    const form = emptyForm();
    expect(form.userAgent).toBe("");
    expect(form.requestHeaders).toEqual([]);
    expect(form.includeNonChatModels).toBe(false);
  });

  it("formFromProvider 回填 UA / 请求头 / 非聊天开关；缺失字段回退默认", () => {
    const provider = {
      id: "p1",
      name: "x",
      userAgent: "ua-test/1.0",
      requestHeaders: { "X-Trace": "abc", "X-Another": "v2" },
      includeNonChatModels: true,
    } as unknown as GatewayProvider;
    const form = formFromProvider(provider);
    expect(form.userAgent).toBe("ua-test/1.0");
    expect(form.includeNonChatModels).toBe(true);
    // 按名排序回填，保证编辑态稳定。
    expect(form.requestHeaders.map((entry) => entry.name)).toEqual(["X-Another", "X-Trace"]);
    expect(form.requestHeaders[0]).toMatchObject({ name: "X-Another", value: "v2" });
    expect(form.requestHeaders[1]).toMatchObject({ name: "X-Trace", value: "abc" });

    const fallback = formFromProvider({ id: "p2", name: "y" } as unknown as GatewayProvider);
    expect(fallback.userAgent).toBe("");
    expect(fallback.requestHeaders).toEqual([]);
    expect(fallback.includeNonChatModels).toBe(false);
  });

  it("presetToForm 重置 O5 高级请求字段，避免套用预设残留上一次编辑", () => {
    const preset = {
      id: "preset-x",
      name: "X",
      baseUrl: "https://api.x.com/v1",
      apiFormat: "openai-chat" as const,
      defaultModels: ["m1"],
      category: "vendor" as const,
    };
    const form = presetToForm(preset);
    expect(form.userAgent).toBe("");
    expect(form.requestHeaders).toEqual([]);
    expect(form.includeNonChatModels).toBe(false);
  });
});

describe("O5 User-Agent 前端校验", () => {
  it("空值通过（可选）；合法 UA 通过", () => {
    expect(validateUserAgent("")).toBeNull();
    expect(validateUserAgent("   ")).toBeNull();
    expect(validateUserAgent("Mozilla/5.0 (WorkBuddy)")).toBeNull();
  });

  it("超过 512 字符报错；含 CR/LF 报错", () => {
    expect(validateUserAgent("a".repeat(513))).toMatch(/512/);
    expect(validateUserAgent("ua\r\nX-Inject: 1")).toMatch(/换行/);
    expect(validateUserAgent("ua\nX-Inject")).toMatch(/换行/);
    // 首尾空白（含尾部换行）会被 trim 掉，按 trim 后值校验。
    expect(validateUserAgent("  ua  ")).toBeNull();
  });
});

describe("O5 请求头键值编辑器校验", () => {
  it("空数组与全空行通过（保存时丢弃）", () => {
    expect(validateRequestHeaders([])).toBeNull();
    expect(validateRequestHeaders([createHeaderEntry("", ""), createHeaderEntry("  ", "  ")])).toBeNull();
  });

  it("超过 64 条有效行报错", () => {
    const entries = Array.from({ length: 65 }, (_, i) => createHeaderEntry(`X-${i}`, "v"));
    expect(validateRequestHeaders(entries)).toMatch(/64/);
  });

  it("有值无名报错；非法头名字符报错；重名（大小写不敏感）报错", () => {
    expect(validateRequestHeaders([createHeaderEntry("", "v")])).toMatch(/名称不能为空/);
    expect(validateRequestHeaders([createHeaderEntry("Bad Name", "v")])).toMatch(/非法字符/);
    expect(
      validateRequestHeaders([
        createHeaderEntry("X-Trace", "a"),
        createHeaderEntry("x-trace", "b"),
      ]),
    ).toMatch(/重复/);
  });

  it("值含换行 / 超过 16KB 报错", () => {
    expect(validateRequestHeaders([createHeaderEntry("X-T", "a\r\nb")])).toMatch(/换行/);
    expect(validateRequestHeaders([createHeaderEntry("X-T", "a".repeat(16 * 1024 + 1))])).toMatch(
      /16KB|16384/,
    );
  });

  it("合法请求头通过", () => {
    expect(
      validateRequestHeaders([
        createHeaderEntry("X-Trace-Id", "abc123"),
        createHeaderEntry("Authorization", "Bearer sk-x"),
      ]),
    ).toBeNull();
  });
});

describe("O5 请求头折叠与回填", () => {
  it("headerEntriesToRecord 丢弃空行、trim 名；无有效行返回 null", () => {
    const record = headerEntriesToRecord([
      createHeaderEntry("  X-Trace  ", "  abc  "),
      createHeaderEntry("", ""),
      createHeaderEntry("X-Empty", ""),
    ]);
    expect(record).toEqual({ "X-Trace": "abc", "X-Empty": "" });
    expect(headerEntriesToRecord([createHeaderEntry("", "")])).toBeNull();
  });

  it("recordToHeaderEntries 与 headerEntriesToRecord 往返一致（按名排序）", () => {
    const record = { "X-B": "2", "X-A": "1" };
    const entries = recordToHeaderEntries(record);
    expect(entries.map((e) => e.name)).toEqual(["X-A", "X-B"]);
    expect(headerEntriesToRecord(entries)).toEqual(record);
  });
});

describe("O5 保存载荷", () => {
  it("默认表单：UA 与请求头提交 null，开关显式 false", () => {
    const payload = buildSavePayload(validBaseForm(), null);
    expect(payload.userAgent).toBeNull();
    expect(payload.requestHeaders).toBeNull();
    expect(payload.includeNonChatModels).toBe(false);
  });

  it("填写后：UA trim、头折叠为对象、开关布尔化", () => {
    const form = {
      ...validBaseForm(),
      userAgent: "  ua-test/1.0  ",
      requestHeaders: [createHeaderEntry("X-Trace", "abc"), createHeaderEntry("", "")],
      includeNonChatModels: true,
    };
    const payload = buildSavePayload(form, "p1");
    expect(payload.id).toBe("p1");
    expect(payload.userAgent).toBe("ua-test/1.0");
    expect(payload.requestHeaders).toEqual({ "X-Trace": "abc" });
    expect(payload.includeNonChatModels).toBe(true);
  });

  it("编辑态清空 UA / 头时提交 null（后端据此清除旧值）", () => {
    const form = { ...validBaseForm(), userAgent: "   ", requestHeaders: [] };
    const payload = buildSavePayload(form, "p1");
    expect(payload.userAgent).toBeNull();
    expect(payload.requestHeaders).toBeNull();
  });
});

describe("O5 校验接入总表单", () => {
  it("UA / 请求头错误进入字段错误与 validateProviderForm 首错链", () => {
    const badUa = { ...validBaseForm(), userAgent: "a".repeat(513) };
    const fieldErrors = validateProviderFormFields(badUa);
    expect(fieldErrors.userAgent).toBeTruthy();
    expect(validateProviderForm(badUa)).toMatch(/User-Agent/);

    const badHeaders = {
      ...validBaseForm(),
      requestHeaders: [createHeaderEntry("", "v")],
    };
    expect(validateProviderFormFields(badHeaders).requestHeaders).toBeTruthy();
    expect(validateProviderForm(badHeaders)).toMatch(/请求头/);
  });

  it("O5 字段合法时不产生错误", () => {
    const form = {
      ...validBaseForm(),
      userAgent: "ua/1.0",
      requestHeaders: [createHeaderEntry("X-T", "v")],
      includeNonChatModels: true,
    };
    expect(validateProviderFormFields(form).userAgent).toBeUndefined();
    expect(validateProviderFormFields(form).requestHeaders).toBeUndefined();
    expect(validateProviderForm(form)).toBeNull();
  });
});
