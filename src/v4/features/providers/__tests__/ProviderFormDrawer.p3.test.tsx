// @vitest-environment jsdom
// P3：供应商抽屉 5 段重组 + manifest 驱动扩展字段 + 生效预览 + Key 池编辑器渲染。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { useState } from "react";

import type { GatewayProvider } from "@/lib/api/providers";
import { ProviderFormDrawer } from "../ProviderFormDrawer";
import { emptyForm, formFromProvider, type ProviderFormValues } from "../providers-logic";

vi.mock("@/lib/api/providers", () => ({
  listCustomIcons: vi.fn().mockResolvedValue([]),
  upsertCustomIcon: vi.fn(),
  deleteCustomIcon: vi.fn(),
}));

const resolvedFixture = {
  limits: {
    maxConcurrency: 12,
    maxRpm: 0,
    accountConcurrency: 4,
    accountMaxRpm: 0,
    queueWaitMs: 30000,
    stickyTtlMs: 1800000,
    firstTokenTimeoutMs: null,
    limitRestOff: false,
    overridden: ["maxConcurrency"],
  },
  failover: { fallback: ["backup-provider"], sink: null, useFirst: false, noStandIn: false, affinityTtlMs: 1800000 },
  catalog: {
    listOff: false,
    models: ["gpt-4o"],
    unlisted: [],
    picked: ["gpt-4o"],
    delisted: [],
    freeOnly: false,
    bestInFamily: false,
    aliases: {},
    contexts: {},
    families: {},
    effortOverrides: {},
    priceOverrides: {},
  },
  proxy: null,
  renameChain: ["旧名字", "示例供应商"],
  accountPoolAgentId: null,
} as unknown as GatewayProvider["resolved"];

const providerFixture = {
  id: "p_fixture",
  name: "示例供应商",
  baseUrl: "https://api.example.com/v1",
  apiKey: "sk-***",
  apiFormat: "openai-chat",
  models: ["gpt-4o"],
  enabled: true,
  meta: { website: "https://example.com" },
  catalog: { picked: ["gpt-4o"] },
  limits: { maxConcurrency: 12 },
  keys: [{ apiKey: "sk-***", id: "k1", name: "主 Key" }],
  resolved: resolvedFixture,
} as unknown as GatewayProvider;

function renderDrawer(options: { initialForm?: ProviderFormValues; editingId?: string | null } = {}) {
  const onSubmit = vi.fn();
  const initial = options.initialForm ?? formFromProvider(providerFixture);
  function Wrapper() {
    const [form, setForm] = useState<ProviderFormValues>(initial);
    return (
      <ProviderFormDrawer
        editingId={options.editingId === undefined ? "p_fixture" : options.editingId}
        editingProvider={providerFixture}
        form={form}
        formError={null}
        saving={false}
        formFetching={false}
        presetGroups={[]}
        onClose={vi.fn()}
        onUpdate={(key, value) => setForm((prev) => ({ ...prev, [key]: value }))}
        onPresetChange={vi.fn()}
        onSubmit={onSubmit}
        onFetchModels={vi.fn()}
      />
    );
  }
  const utils = render(<Wrapper />);
  const dialog = document.querySelector('[data-role="providers-form-drawer-dialog"]') as HTMLElement;
  return { ...utils, dialog, onSubmit };
}

beforeEach(() => vi.clearAllMocks());
afterEach(() => cleanup());

describe("ProviderFormDrawer · P3 五段重组", () => {
  it("按 ①–⑤ 段渲染分区标题，且各段挂载 manifest 驱动的扩展字段", () => {
    const { dialog } = renderDrawer();
    const text = dialog.textContent ?? "";
    for (const label of ["① 基础与身份", "② 模型与目录", "③ 密钥与代理", "④ 账号池（可选）", "⑤ 路由 · 限额 · 额度 · 请求 · 定价（可选）"]) {
      expect(text).toContain(label);
    }
    for (const key of [
      "meta.website", // ① identity
      "catalog.picked", // ② catalog
      "transport.proxy", // ③ keys 段（transport 域）
      "accountPool.agentId", // ④ accountPool
      "limits.maxConcurrency", // ⑤ routing
      "quota.alerts", // ⑤ routing（P5 徽标）
    ]) {
      expect(dialog.querySelector(`[data-capability-key="${key}"]`), key).not.toBeNull();
    }
    // keys.* 由 ProviderKeysEditor 渲染，不得重复出现在通用字段区。
    expect(dialog.querySelector('[data-capability-key="keys.id"]')).toBeNull();
    expect(dialog.querySelector('[data-role="pv-keys-editor"]')).not.toBeNull();
  });

  it("编辑既有供应商时展示后端 resolved 的 4 段生效预览（含改名链）", () => {
    const { dialog } = renderDrawer();
    const previews = dialog.querySelectorAll('[data-role="pv-resolved-preview"]');
    expect(previews.length).toBe(4);
    const joined = Array.from(previews).map((p) => p.textContent ?? "").join("\n");
    expect(joined).toContain("改名链");
    expect(joined).toContain("旧名字 ← 示例供应商");
    expect(joined).toContain("生效模型");
    expect(joined).toContain("最大并发");
  });

  it("新建时不渲染生效预览（无 resolved 可读）", () => {
    const { dialog } = renderDrawer({ editingId: null, initialForm: emptyForm() });
    expect(dialog.querySelectorAll('[data-role="pv-resolved-preview"]').length).toBe(0);
  });

  it("Key 池：既有 Key 回填；点「添加 Key」追加一行空 Key 编辑器", () => {
    const { dialog } = renderDrawer();
    const keyInput = dialog.querySelector('input[aria-label="Key 1 密钥"]') as HTMLInputElement;
    expect(keyInput.value).toBe("sk-***");
    const nameInput = dialog.querySelector('input[aria-label="Key 1 名称"]') as HTMLInputElement | null;
    // 扩展属性折叠在 Collapsible 内，展开后可见。
    if (!nameInput) {
      fireEvent.click(dialog.querySelector('[data-role="pv-key-advanced-toggle"]') as HTMLElement);
    }
    expect((dialog.querySelector('input[aria-label="Key 1 名称"]') as HTMLInputElement).value).toBe("主 Key");
    fireEvent.click(dialog.querySelector('[data-role="pv-add-key"]') as HTMLElement);
    expect(dialog.querySelector('input[aria-label="Key 2 密钥"]')).not.toBeNull();
  });

  it("扩展字段非法时点保存：错误摘要出现并指向对应 manifest 字段", () => {
    const initial = formFromProvider(providerFixture);
    initial.extensions = { ...initial.extensions, meta: { website: "not-a-url" } };
    const { dialog } = renderDrawer({ initialForm: initial });
    fireEvent.click(dialog.querySelector('button.btn.primary') as HTMLElement);
    const summary = dialog.querySelector('[data-role="pv-error-summary"]') as HTMLElement;
    expect(summary).not.toBeNull();
    expect(summary.textContent).toContain("官网必须是 http(s) URL");
    const website = dialog.querySelector('[data-capability-key="meta.website"]') as HTMLElement;
    expect(website.getAttribute("aria-invalid")).toBe("true");
  });

  it("P6：6 个新字段渲染在对应段、带 P6 徽标，编辑后按正确类型写回表单状态", () => {
    const keys = [
      "transport.resolve",
      "transport.addresses",
      "pricing.topUpRate",
      "pricing.keyPriceRates",
      "pricing.keyRateFactors",
      "pricing.endpointPriceRates",
    ];
    function Probe() {
      const [form, setForm] = useState<ProviderFormValues>(() => formFromProvider(providerFixture));
      return (
        <>
          <ProviderFormDrawer
            editingId="p_fixture"
            editingProvider={providerFixture}
            form={form}
            formError={null}
            saving={false}
            formFetching={false}
            presetGroups={[]}
            onClose={vi.fn()}
            onUpdate={(key, value) => setForm((prev) => ({ ...prev, [key]: value }))}
            onPresetChange={vi.fn()}
            onSubmit={vi.fn()}
            onFetchModels={vi.fn()}
          />
          <pre data-role="p6-form-probe">
            {JSON.stringify({ pricing: form.extensions.pricing, transport: form.extensions.transport })}
          </pre>
        </>
      );
    }
    render(<Probe />);
    const dialog = document.querySelector('[data-role="providers-form-drawer-dialog"]') as HTMLElement;
    for (const key of keys) {
      expect(dialog.querySelector(`[data-capability-key="${key}"]`), key).not.toBeNull();
      const row = dialog.querySelector(`[data-capability-row="${key}"]`);
      expect(row?.querySelector('[data-phase="P6"]'), key).not.toBeNull();
    }

    fireEvent.change(dialog.querySelector('[data-capability-key="pricing.topUpRate"]') as HTMLElement, {
      target: { value: "1.5" },
    });
    fireEvent.change(dialog.querySelector('[data-capability-key="pricing.keyPriceRates"]') as HTMLElement, {
      target: { value: "k1=0.8\nk2=1.25" },
    });
    fireEvent.change(dialog.querySelector('[data-capability-key="pricing.keyRateFactors"]') as HTMLElement, {
      target: { value: "k1=0.5" },
    });
    fireEvent.change(dialog.querySelector('[data-capability-key="pricing.endpointPriceRates"]') as HTMLElement, {
      target: { value: "chat=1.1\nresponses=0.9" },
    });
    fireEvent.change(dialog.querySelector('[data-capability-key="transport.resolve"]') as HTMLElement, {
      target: { value: "api.example.com=1.2.3.4, 127.0.0.1:8443, dns:api.example.com" },
    });
    fireEvent.change(dialog.querySelector('[data-capability-key="transport.addresses"]') as HTMLElement, {
      target: { value: "https://backup1.example.com/v1\nhttps://backup2.example.com/v1" },
    });

    const probe = JSON.parse(document.querySelector('[data-role="p6-form-probe"]')!.textContent!);
    expect(probe.pricing).toEqual({
      topUpRate: 1.5,
      keyPriceRates: { k1: 0.8, k2: 1.25 },
      keyRateFactors: { k1: 0.5 },
      endpointPriceRates: { chat: 1.1, responses: 0.9 },
    });
    expect(probe.transport).toEqual({
      resolve: { "api.example.com": ["1.2.3.4", "127.0.0.1:8443", "dns:api.example.com"] },
      addresses: ["https://backup1.example.com/v1", "https://backup2.example.com/v1"],
    });
  });
});