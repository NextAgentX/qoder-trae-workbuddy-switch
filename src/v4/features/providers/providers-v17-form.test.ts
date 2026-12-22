import { describe, expect, it } from "vitest";

import {
  buildSavePayload,
  emptyForm,
  formFromProvider,
  validateProviderFormFields,
} from "./providers-form";

// V17 O5 modelsUrl / O6 logoDataUrl 表单端到端纯逻辑（不依赖 DOM）。
describe("O5 modelsUrl · 表单字段", () => {
  it("emptyForm 默认空；formFromProvider 回填后端字段", () => {
    expect(emptyForm().modelsUrlText).toBe("");
    const form = formFromProvider({
      id: "p1",
      name: "n",
      baseUrl: "https://api.x.com/v1",
      apiKey: "",
      apiFormat: "openai-chat",
      models: [],
      enabled: true,
      modelsUrl: "https://custom.example.com/models",
    });
    expect(form.modelsUrlText).toBe("https://custom.example.com/models");
  });

  it("非法 modelsUrl 就地报错；合法 https / 留空通过", () => {
    const base = { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1" };
    expect(validateProviderFormFields({ ...base, modelsUrlText: "ftp://x/m" }).modelsUrl).toBeTruthy();
    expect(
      validateProviderFormFields({ ...base, modelsUrlText: "https://u:p@x.com/m" }).modelsUrl,
    ).toBeTruthy();
    expect(
      validateProviderFormFields({ ...base, modelsUrlText: "http://192.168.1.10/m" }).modelsUrl,
    ).toBeTruthy();
    expect(
      validateProviderFormFields({ ...base, modelsUrlText: "https://api.x.com/v1/models" }).modelsUrl,
    ).toBeUndefined();
    expect(validateProviderFormFields({ ...base, modelsUrlText: "" }).modelsUrl).toBeUndefined();
  });

  it("buildSavePayload：填写提交 trim 值；空白提交 null（清除覆写）", () => {
    const filled = buildSavePayload(
      { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", modelsUrlText: "  https://x/models  " },
      "p1",
    );
    expect(filled.modelsUrl).toBe("https://x/models");

    const cleared = buildSavePayload(
      { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", modelsUrlText: "   " },
      "p1",
    );
    expect(cleared.modelsUrl).toBeNull();
  });
});

describe("O6 logoDataUrl · 表单字段", () => {
  const dataUrl = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

  it("formFromProvider 回填；buildSavePayload 提交 data URL", () => {
    const form = formFromProvider({
      id: "p1",
      name: "n",
      baseUrl: "https://api.x.com/v1",
      apiKey: "",
      apiFormat: "openai-chat",
      models: [],
      enabled: true,
      logoDataUrl: dataUrl,
    });
    expect(form.logoDataUrl).toBe(dataUrl);

    const payload = buildSavePayload(
      { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", logoDataUrl: dataUrl },
      "p1",
    );
    expect(payload.logoDataUrl).toBe(dataUrl);
  });

  it("留空提交 null（清除自定义 Logo，回退品牌瓦片）", () => {
    const payload = buildSavePayload(
      { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", logoDataUrl: "" },
      "p1",
    );
    expect(payload.logoDataUrl).toBeNull();
  });
});
