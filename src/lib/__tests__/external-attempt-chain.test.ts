import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import {
  attemptChainLabel,
  attemptChainTitle,
  ExternalRequestLogTable,
  type ExternalUsageRequest,
} from "@/components/external-usage-views";
import { t } from "@/lib/i18n";

function row(partial: Partial<ExternalUsageRequest>): ExternalUsageRequest {
  return {
    id: "r1",
    protocol: "openai",
    model: "deepseek-v4.1-flash-1214",
    status: 200,
    completedAt: 1_700_000_000_000,
    ...partial,
  };
}

describe("外部网关账本切号链路展示", () => {
  it("单次尝试或无 attempts 时不额外占行，保持原有表格简洁", () => {
    expect(attemptChainLabel(row({ status: 429 }), t)).toBeNull();
    expect(attemptChainLabel(row({ attempts: [{ status: 200 }] }), t)).toBeNull();
  });

  it("多次尝试时显示完整状态链，悬停含每个账号的名称/状态/耗时", () => {
    const item = row({
      status: 200,
      attempts: [
        { accountId: "a1", accountName: "Loomy 186****9033", status: 402, latencyMs: 210 },
        { accountId: "a2", accountName: "Loomy 166****8046", status: 200, latencyMs: 530 },
      ],
    });
    expect(attemptChainLabel(item, t)).toBe("尝试 2 次：402→200");
    const title = attemptChainTitle(item);
    expect(title).toContain("1. Loomy 186****9033: HTTP 402 · 210ms");
    expect(title).toContain("2. Loomy 166****8046: HTTP 200 · 530ms");
  });

  it("表格在状态单元格内渲染切号链，且不改变请求行数（统计口径不变）", () => {
    const html = renderToStaticMarkup(
      createElement(ExternalRequestLogTable, {
        rows: [
          row({
            status: 429,
            error: "HTTP 429: 模型服务当前繁忙，请稍候",
            attempts: [
              { accountName: "Loomy 166****8046", status: 402 },
              { accountName: "Loomy 150****4725", status: 429 },
            ],
          }),
        ],
      }),
    );
    expect(html).toContain("尝试 2 次：402→429");
    expect(html).toContain("HTTP 429: 模型服务当前繁忙，请稍候");
    expect(html).toContain("<tbody");
    // 共 2 个 <tr>：1 行表头 + 1 行数据（若切号尝试被错误拆成独立行，这里会变成 3）。
    expect((html.match(/<tr>/g) ?? []).length).toBe(2);
  });
});
