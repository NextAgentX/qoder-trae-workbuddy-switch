// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { atLocalTime } from "./_core-time";
import type { GatewayProvidersPayload, GatewayProvider, GatewayProviderPreset, DedicatedPortStatus } from "../api/providers";
import type { AgentBindingsPayload, AgentBindingTarget, AgentBinding } from "../api/agent-bindings";
import { WIRING_TARGETS } from "../agent-wiring";
export function demoGatewayProvidersPayload(): GatewayProvidersPayload {
  const hourAgo = (hours: number): number => Date.now() - hours * 3600 * 1000;
  // A3-17：lastTestedAt 契约为 ISO 字符串（见 api/providers.ts GatewayProvider），停用项给 null。
  const isoAgo = (hours: number): string => new Date(hourAgo(hours)).toISOString();
  const providers: GatewayProvider[] = [
    {
      id: "prov_demo_deepseek",
      name: "DeepSeek",
      baseUrl: "https://api.deepseek.com/v1",
      apiKey: "sk-demo-deepseek-0000000000000000",
      apiFormat: "openai-chat",
      models: ["deepseek-chat", "deepseek-reasoner"],
      presetId: "deepseek",
      enabled: true,
      notes: "演示数据：主力日常对话模型",
      createdAt: hourAgo(72),
      updatedAt: hourAgo(5),
      lastTestedAt: isoAgo(2),
    },
    {
      id: "prov_demo_openai",
      name: "OpenAI",
      baseUrl: "https://api.openai.com/v1",
      apiKey: "sk-demo-openai-0000000000000000",
      apiFormat: "openai-responses",
      models: ["gpt-5", "gpt-4o", "o3"],
      presetId: "openai",
      enabled: true,
      notes: "演示数据：Responses API",
      createdAt: hourAgo(60),
      updatedAt: hourAgo(26),
      lastTestedAt: isoAgo(7),
    },
    {
      id: "prov_demo_anthropic",
      name: "Anthropic",
      baseUrl: "https://api.anthropic.com",
      apiKey: "sk-ant-demo-0000000000000000",
      apiFormat: "anthropic",
      models: ["claude-sonnet-4-5", "claude-opus-4-6"],
      presetId: "anthropic",
      enabled: true,
      notes: "演示数据：Claude Code 直连",
      createdAt: hourAgo(48),
      updatedAt: hourAgo(12),
      lastTestedAt: isoAgo(1),
    },
    {
      id: "prov_demo_siliconflow",
      name: "SiliconFlow",
      baseUrl: "https://api.siliconflow.cn/v1",
      apiKey: "sk-demo-siliconflow-0000000000000000",
      apiFormat: "openai-chat",
      models: ["deepseek-ai/DeepSeek-V3.2", "Qwen/Qwen3-Coder-480B-A35B-Instruct"],
      presetId: "siliconflow",
      enabled: true,
      notes: "演示数据：国内中转",
      createdAt: hourAgo(40),
      updatedAt: hourAgo(40),
      lastTestedAt: isoAgo(20),
    },
    {
      id: "prov_demo_local",
      name: "本机 Ollama",
      baseUrl: "http://localhost:11434/v1",
      apiKey: "",
      apiFormat: "openai-chat",
      models: ["qwen3:32b", "llama3.3:70b"],
      presetId: "ollama",
      enabled: false,
      notes: "演示数据：停用态（本机离线）",
      createdAt: hourAgo(90),
      updatedAt: hourAgo(30),
      lastTestedAt: null,
    },
    {
      // A2：原型最小一致夹具——OpenRouter 专用网关端口 57893，运行中。
      id: "prov_demo_openrouter",
      name: "OpenRouter",
      baseUrl: "https://openrouter.ai/api/v1",
      apiKey: "sk-demo-openrouter-0000000000000000",
      apiFormat: "openai-chat",
      models: ["openai/gpt-5", "anthropic/claude-sonnet-4"],
      presetId: "openrouter",
      enabled: true,
      notes: "演示数据：专用网关端口 57893（运行中）",
      createdAt: hourAgo(30),
      updatedAt: hourAgo(2),
      lastTestedAt: isoAgo(1),
      dedicatedPort: 57893,
      dedicatedStatus: { running: true },
    },
  ];
  const presets: GatewayProviderPreset[] = [
    { id: "anthropic", name: "Anthropic", baseUrl: "https://api.anthropic.com", apiFormat: "anthropic", defaultModels: [], category: "vendor" },
    { id: "openai", name: "OpenAI", baseUrl: "https://api.openai.com/v1", apiFormat: "openai-chat", defaultModels: ["gpt-4o", "gpt-4o-mini"], category: "vendor" },
    { id: "google", name: "Google Gemini", baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "deepseek", name: "DeepSeek", baseUrl: "https://api.deepseek.com/v1", apiFormat: "openai-chat", defaultModels: ["deepseek-chat", "deepseek-reasoner"], category: "vendor" },
    { id: "xai", name: "xAI", baseUrl: "https://api.x.ai/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "moonshot", name: "Kimi", baseUrl: "https://api.moonshot.ai/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "moonshot-cn", name: "Kimi (China)", baseUrl: "https://api.moonshot.cn/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "zhipu", name: "Zhipu GLM", baseUrl: "https://open.bigmodel.cn/api/paas/v4", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "qwen", name: "Qwen", baseUrl: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "qwen-cn", name: "Qwen (China)", baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "minimax-cn", name: "MiniMax (China)", baseUrl: "https://api.minimaxi.com/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "volcengine", name: "Volcengine Ark", baseUrl: "https://ark.cn-beijing.volces.com/api/coding/v3", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "siliconflow", name: "SiliconFlow", baseUrl: "https://api.siliconflow.cn/v1", apiFormat: "openai-chat", defaultModels: [], category: "relay" },
    { id: "openrouter", name: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1", apiFormat: "openai-chat", defaultModels: [], category: "relay" },
    { id: "vercel", name: "Vercel AI Gateway", baseUrl: "https://ai-gateway.vercel.sh/v1", apiFormat: "openai-chat", defaultModels: [], category: "relay" },
    { id: "together", name: "Together AI", baseUrl: "https://api.together.xyz/v1", apiFormat: "openai-chat", defaultModels: [], category: "relay" },
    { id: "groq", name: "Groq", baseUrl: "https://api.groq.com/openai/v1", apiFormat: "openai-chat", defaultModels: [], category: "vendor" },
    { id: "ollama", name: "Ollama", baseUrl: "http://localhost:11434/v1", apiFormat: "openai-chat", defaultModels: [], category: "local" },
    { id: "lmstudio", name: "LM Studio", baseUrl: "http://localhost:1234/v1", apiFormat: "openai-chat", defaultModels: [], category: "local" },
    { id: "mlx-serve", name: "MLX-Serve", baseUrl: "http://localhost:11234/v1", apiFormat: "openai-chat", defaultModels: [], category: "local" },
    { id: "llamacpp", name: "llama.cpp", baseUrl: "http://localhost:9931/v1", apiFormat: "openai-chat", defaultModels: [], category: "local" },
    { id: "remote-magpie", name: "Remote magpie", baseUrl: "http://192.168.1.20:3425", apiFormat: "openai-chat", defaultModels: [], category: "local" },
  ];
  return { providers, presets };
}

/** A2 独立端口状态 demo：从供应商台账的 dedicatedPort/dedicatedStatus 投影（与后端 project_status 同形）。 */
export function demoDedicatedPortStatus(): Record<string, DedicatedPortStatus> {
  const statuses: Record<string, DedicatedPortStatus> = {};
  for (const provider of demoGatewayProvidersPayload().providers) {
    if (provider.dedicatedPort == null) continue;
    const port = Number(provider.dedicatedPort);
    statuses[provider.id] = {
      running: provider.dedicatedStatus?.running ?? true,
      port: Number.isFinite(port) ? port : undefined,
      ...(provider.dedicatedStatus?.error ? { error: provider.dedicatedStatus.error } : {}),
    };
  }
  return statuses;
}

/** 演示模式下已安装的接入目标（与接入面板 fixture 口径一致：旧 3 目标已装，其余未装）。 */
const INSTALLED_DEMO_AGENTS: ReadonlySet<string> = new Set(["claude-code", "codex", "opencode"]);

/** Agent 绑定演示：14 个接入目标（与 `WIRING_TARGETS` 同源）+ 4 条绑定（3 applied + 1 drift）。 */
export function demoAgentBindingsPayload(): AgentBindingsPayload {
  const targets: AgentBindingTarget[] = WIRING_TARGETS.map((meta) => ({
    agentId: meta.id,
    label: meta.name,
    installed: INSTALLED_DEMO_AGENTS.has(meta.id),
    configPath: `~/${meta.pathRel.join("/")}`,
    supportsModel: true,
  }));
  const bindings: AgentBinding[] = [
    {
      agentId: "claude-code",
      providerId: "prov_demo_anthropic",
      providerName: "Anthropic",
      model: "claude-sonnet-4-5",
      appliedAt: atLocalTime(0, 8, 15),
      status: "applied",
    },
    {
      agentId: "codex",
      providerId: "prov_demo_openai",
      providerName: "OpenAI",
      model: "gpt-5",
      appliedAt: atLocalTime(0, 8, 20),
      status: "applied",
    },
    {
      agentId: "opencode",
      providerId: "prov_demo_deepseek",
      providerName: "DeepSeek",
      model: "deepseek-chat",
      appliedAt: atLocalTime(1, 19, 40),
      status: "drift",
    },
    {
      agentId: "dsh",
      providerId: "prov_demo_siliconflow",
      providerName: "SiliconFlow",
      model: "deepseek-ai/DeepSeek-V3.2",
      appliedAt: atLocalTime(2, 11, 5),
      status: "applied",
    },
  ];
  return { targets, bindings };
}


// B6 物理拆分：入口 switch 需对模块级可变状态做赋值；跨模块导入绑定只读，经 setter 变更（语义不变）。
