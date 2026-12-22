import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import { Icon } from "../../ui";

type Protocol = "openai" | "anthropic";

const TOOLS: Record<Protocol, ReadonlyArray<{ id: string; label: string }>> = {
  openai: [
    { id: "codex", label: "Codex CLI" },
    { id: "opencode", label: "OpenCode" },
    { id: "generic", label: "通用 / 环境变量" },
  ],
  anthropic: [
    { id: "claude-code", label: "Claude Code" },
    { id: "opencode", label: "OpenCode" },
    { id: "generic", label: "通用 / 环境变量" },
  ],
};

function guideSnippet(protocol: Protocol, tool: string, baseUrl: string, key: string, model: string): string {
  const k = key || "（先创建一个 Key）";
  if (protocol === "openai") {
    if (tool === "codex") {
      return `# ~/.codex/config.toml\nmodel = "${model}"\nmodel_provider = "buddy-switch"\n\n[model_providers.buddy-switch]\nname = "Buddy Switch"\nbase_url = "${baseUrl}/v1"\nenv_key = "BUDDY_SWITCH_API_KEY"`;
    }
    if (tool === "opencode") {
      return `// opencode.json\n{\n  "provider": {\n    "buddy-switch": {\n      "npm": "@ai-sdk/openai-compatible",\n      "options": { "baseURL": "${baseUrl}/v1", "apiKey": "${k}" },\n      "models": { "${model}": {} }\n    }\n  }\n}`;
    }
    return `export OPENAI_BASE_URL="${baseUrl}/v1"\nexport OPENAI_API_KEY="${k}"\nexport OPENAI_MODEL="${model}"`;
  }
  if (tool === "claude-code") {
    return `// ~/.claude/settings.json\n{\n  "env": {\n    "ANTHROPIC_BASE_URL": "${baseUrl}/anthropic",\n    "ANTHROPIC_AUTH_TOKEN": "${k}",\n    "ANTHROPIC_MODEL": "${model}"\n  }\n}`;
  }
  if (tool === "opencode") {
    return `// opencode.json\n{\n  "provider": {\n    "buddy-switch": {\n      "npm": "@ai-sdk/anthropic",\n      "options": { "baseURL": "${baseUrl}/anthropic", "apiKey": "${k}" },\n      "models": { "${model}": {} }\n    }\n  }\n}`;
  }
  return `export ANTHROPIC_BASE_URL="${baseUrl}/anthropic"\nexport ANTHROPIC_AUTH_TOKEN="${k}"\nexport ANTHROPIC_MODEL="${model}"`;
}

function guideCurl(protocol: Protocol, baseUrl: string, key: string, model: string): string {
  const k = key || (protocol === "openai" ? "$BUDDY_SWITCH_API_KEY" : "$ANTHROPIC_AUTH_TOKEN");
  if (protocol === "openai") {
    return `curl ${baseUrl}/v1/chat/completions \\\n  -H "Authorization: Bearer ${k}" \\\n  -H "Content-Type: application/json" \\\n  -d '{"model":"${model}","messages":[{"role":"user","content":"hi"}]}'`;
  }
  return `curl ${baseUrl}/v1/messages \\\n  -H "x-api-key: ${k}" \\\n  -H "anthropic-version: 2023-06-01" \\\n  -H "Content-Type: application/json" \\\n  -d '{"model":"${model}","max_tokens":64,"messages":[{"role":"user","content":"hi"}]}'`;
}

async function copyText(text: string, okMsg: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast.success(okMsg);
  } catch {
    toast.error("复制失败，请手动选择文本复制");
  }
}

export function IntegrationGuideCard({ baseUrl, modelOptions, keyHint }: { baseUrl: string; modelOptions: string[]; keyHint: string }) {
  const [protocol, setProtocol] = useState<Protocol>("openai");
  const [tool, setTool] = useState<string>("codex");
  const [model, setModel] = useState<string>("");
  const [key, setKey] = useState<string>(keyHint);

  /* 模型目录到达后默认选第一个；用户手动改过后不覆盖。 */
  useEffect(() => {
    if (!model && modelOptions.length) setModel(modelOptions[0]);
  }, [model, modelOptions]);

  useEffect(() => {
    if (keyHint && !key) setKey(keyHint);
  }, [keyHint, key]);

  const tools = TOOLS[protocol];
  const activeTool = tools.some((t) => t.id === tool) ? tool : tools[0].id;
  // A2-16：无候选模型时用 your-model 占位，不把「（先启用一个模型）」这类提示语写进可复制配置。
  const hasModel = Boolean(model.trim() || modelOptions.length > 0);
  const effectiveModel = model || (modelOptions[0] ?? "your-model");
  const snippet = useMemo(
    () => guideSnippet(protocol, activeTool, baseUrl, key, effectiveModel),
    [protocol, activeTool, baseUrl, key, effectiveModel],
  );
  const curl = useMemo(
    () => guideCurl(protocol, baseUrl, key, effectiveModel),
    [protocol, baseUrl, key, effectiveModel],
  );
  const entryUrl = protocol === "openai" ? `${baseUrl}/v1` : `${baseUrl}/anthropic`;

  function switchProtocol(next: Protocol) {
    setProtocol(next);
    setTool(TOOLS[next][0].id);
  }

  return (
    <section className="card" data-role="integration-guide">
      <div className="card-head">
        <h3>接入说明</h3>
        <span className="card-sub">按协议 × 客户端给出可直接粘贴的配置</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm"
          data-act="guide-copy"
          disabled={!hasModel}
          title={hasModel ? undefined : "请先选择或输入示例模型"}
          onClick={() => void copyText(snippet, "已复制配置片段")}
        >
          <Icon name="copy" size={12} /> 复制配置片段
        </button>
      </div>

      <div className="v4gw-guide-tabs" style={{ marginBottom: 10 }}>
        <div className="seg" data-role="guide-protocol">
          <button type="button" className={protocol === "openai" ? "on" : ""} data-act="guide-proto|openai" aria-pressed={protocol === "openai"} onClick={() => switchProtocol("openai")}>OpenAI 兼容</button>
          <button type="button" className={protocol === "anthropic" ? "on" : ""} data-act="guide-proto|anthropic" aria-pressed={protocol === "anthropic"} onClick={() => switchProtocol("anthropic")}>Anthropic 兼容</button>
        </div>
        <div className="seg" data-role="guide-tool">
          {tools.map((t) => (
            <button key={t.id} type="button" className={activeTool === t.id ? "on" : ""} data-act={`guide-tool|${t.id}`} aria-pressed={activeTool === t.id} onClick={() => setTool(t.id)}>{t.label}</button>
          ))}
        </div>
        <span className="chip outline" data-role="guide-tool-chip">{activeTool}</span>
      </div>

      <div className="v4gw-guide-fields" style={{ marginBottom: 10 }}>
        <div className="v4gw-guide-field">
          <label htmlFor="guide-model">示例模型</label>
          {modelOptions.length ? (
            <select id="guide-model" value={effectiveModel} onChange={(e) => setModel(e.target.value)}>
              {modelOptions.map((m) => <option key={m} value={m}>{m}</option>)}
            </select>
          ) : (
            <input id="guide-model" type="text" value={model} placeholder="先启用一个模型" onChange={(e) => setModel(e.target.value)} />
          )}
        </div>
        <div className="v4gw-guide-field">
          <label htmlFor="guide-key">鉴权 Key（可粘贴明文）</label>
          <input id="guide-key" type="text" value={key} placeholder="sk-…（留空则片段里放占位符）" onChange={(e) => setKey(e.target.value)} />
        </div>
      </div>

      <div className="tiny" style={{ marginBottom: 8 }}>
        入口地址：<span className="mono">{entryUrl}</span> · 示例模型：<span className="mono" data-role="guide-model">{effectiveModel}</span> · 鉴权：{protocol === "openai" ? "Authorization: Bearer <Key>" : "x-api-key: <Key> 或 ANTHROPIC_AUTH_TOKEN"} · 流式：SSE · 自动发现：<span className="mono">/v1/models</span>
      </div>

      <pre className="v4gw-guide-pre" data-role="guide-snippet">{snippet}</pre>

      <div className="v4gw-guide-tabs" style={{ marginTop: 8 }}>
        <span className="tiny">原始请求（curl）</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm ghost"
          data-act="guide-copy-curl"
          disabled={!hasModel}
          title={hasModel ? undefined : "请先选择或输入示例模型"}
          onClick={() => void copyText(curl, "已复制 curl")}
        >
          <Icon name="copy" size={12} /> 复制 curl
        </button>
      </div>
      <pre className="v4gw-guide-pre" data-role="guide-curl" style={{ marginTop: 6 }}>{curl}</pre>

      <div className="notice" style={{ marginTop: 8 }}>
        客户端配置由「配置与接入」统一管理：同一份 Agent 配置请勿手动重复维护。网关重启后地址不变；Key 停用后对应请求立即 401。
      </div>
    </section>
  );
}
