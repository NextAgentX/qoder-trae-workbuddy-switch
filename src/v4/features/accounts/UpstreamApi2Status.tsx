// v15 R3：上游账本 2API 监听状态块（账号页卡片 / 表格共用）。
//
// 展示后端真实投影：已起端口则给出回环端点、模型数与就绪态；planned 适配位只显示
// 真实原因（不死按钮）；未就绪附后端返回的错误。端点 / 统一 Key 可复制。

import { useState } from "react";
import { toast } from "sonner";

import { listUnifiedApiKeys } from "@/lib/api/gateway";
import { copyText } from "@/lib/clipboard";
import { UPSTREAM_PROTOCOL_LABELS, getAgentPlugin } from "../plugins/agent-plugins";
import type { V4Account } from "../../useAccountsData";

async function copyUnifiedKey() {
  try {
    const { keys } = await listUnifiedApiKeys();
    const active = keys.find((key) => !key.revoked && key.plaintext);
    if (!active?.plaintext) {
      toast.error("统一网关 Key 未在本软件保存明文，请在 API 服务页查看 / 复制");
      return;
    }
    await copyText(active.plaintext, "已复制统一网关 Key");
  } catch {
    toast.error("读取统一网关 Key 失败，请在 API 服务页查看");
  }
}

export function UpstreamApi2Status({ account }: { account: V4Account }) {
  const [copyingKey, setCopyingKey] = useState(false);
  const agent = account.upstreamAgentId ? getAgentPlugin(account.upstreamAgentId) : undefined;
  const protocolLabel = agent?.upstreamProtocol
    ? UPSTREAM_PROTOCOL_LABELS[agent.upstreamProtocol]
    : null;

  if (account.upstreamDisabled) {
    return (
      <div className="tiny" data-role="upstream-api2" style={{ color: "var(--muted-fg)" }}>
        账号已停用 · 不参与 2API 上游
      </div>
    );
  }

  // planned 适配位：不呈现可用端点，只给真实原因与可执行替代路径。
  if (account.upstreamPlanned) {
    return (
      <div
        className="tiny"
        data-role="upstream-api2"
        style={{ display: "grid", gap: 2 }}
        title="该客户端 2API 转发尚未接线"
      >
        <span>
          <span className="chip outline">2API 待接线</span>{" "}
          {account.upstreamError ?? "适配位：缺少可用上游地址 / 协议，转发待接线"}
        </span>
        {account.upstreamAlternative ? (
          <span data-role="upstream-alternative" style={{ color: "var(--muted-fg)" }}>
            替代：{account.upstreamAlternative}
          </span>
        ) : null}
      </div>
    );
  }

  // config 位：base 按本地 CLI 配置或显式覆盖发现；未发现前不呈现可用端点，只给发现规则与替代路径。
  if (account.upstreamConfig && !account.upstreamReady) {
    return (
      <div
        className="tiny"
        data-role="upstream-api2"
        style={{ display: "grid", gap: 2 }}
        title="按本地 CLI 配置或显式覆盖发现上游"
      >
        <span>
          <span className="chip outline">2API 待配置</span>{" "}
          {account.upstreamError ?? "需在本机 CLI 配置或 upstream_adapters.json 提供 base 后接入"}
        </span>
        {account.upstreamConfigEvidence ? (
          <span data-role="upstream-config-evidence" style={{ color: "var(--muted-fg)" }}>
            {account.upstreamConfigEvidence}
          </span>
        ) : null}
        {account.upstreamAlternative ? (
          <span data-role="upstream-alternative" style={{ color: "var(--muted-fg)" }}>
            替代：{account.upstreamAlternative}
          </span>
        ) : null}
      </div>
    );
  }

  if (account.upstreamReady && account.upstreamEndpoint) {
    return (
      <div className="tiny" data-role="upstream-api2" style={{ display: "grid", gap: 4 }}>
        <span>
          <span className="chip ok">2API 已就绪</span>{" "}
          <span className="chip outline">{account.upstreamModelCount} 个模型</span>
          {protocolLabel ? <span className="chip outline">{protocolLabel}</span> : null}
        </span>
        <span className="mono" style={{ wordBreak: "break-all" }}>{account.upstreamEndpoint}</span>
        {agent?.upstreamBaseNote ? (
          <span className="tiny" style={{ color: "var(--muted-fg)" }}>{agent.upstreamBaseNote}</span>
        ) : null}
        <span style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
          <button
            type="button"
            className="btn sm ghost"
            data-act="upstream-api2-copy-endpoint"
            onClick={() => void copyText(account.upstreamEndpoint ?? "", "已复制 2API 端点")}
          >
            复制端点
          </button>
          <button
            type="button"
            className="btn sm ghost"
            data-act="upstream-api2-copy-key"
            disabled={copyingKey}
            onClick={() => {
              setCopyingKey(true);
              void copyUnifiedKey().finally(() => setCopyingKey(false));
            }}
          >
            复制 Key
          </button>
        </span>
      </div>
    );
  }

  return (
    <div className="tiny" data-role="upstream-api2" style={{ color: "var(--muted-fg)" }}>
      <span className="chip outline">2API 未就绪</span>{" "}
      {account.upstreamError ?? "监听端口尚未启动"}
    </div>
  );
}
