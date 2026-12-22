import { describe, expect, it } from "vitest";

import {
  connectionOf,
  normalizeSpec,
  parseJsonText,
  recognizePaste,
  specOf,
  summaryOf,
  transportOf,
  uniqueId,
  validateDraft,
  type McpDraftConnection,
} from "../mcpDraft";

function stdioDraft(): McpDraftConnection {
  return {
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-filesystem"],
    env: [{ key: "FOO", value: "bar" }],
    url: "",
    headers: [],
  };
}

describe("transportOf / summaryOf", () => {
  it("按 transport 与有无 url 归一传输类型", () => {
    expect(transportOf({ transport: "http" })).toBe("http");
    expect(transportOf({ transport: "sse" })).toBe("sse");
    expect(transportOf({ url: "https://example.com" })).toBe("http");
    expect(transportOf({ command: "npx" })).toBe("stdio");
  });

  it("stdio 显示命令 + 参数，http 去掉协议头", () => {
    expect(summaryOf({ command: "npx", args: ["-y", "x"] })).toBe("npx -y x");
    expect(summaryOf({ transport: "http", url: "https://example.com/sse" })).toBe("example.com/sse");
  });

  it("只有 url、没有命令时，即便标 stdio 也归为 http", () => {
    expect(transportOf({ transport: "stdio", url: "https://example.com/mcp" })).toBe("http");
    expect(transportOf({ url: "https://example.com/mcp" })).toBe("http");
    expect(transportOf({ transport: "stdio", command: "npx" })).toBe("stdio");
  });
});

describe("connectionOf ↔ specOf 往返", () => {
  it("键值行与对象互相转换，凭据可被占位符覆盖", () => {
    const draft = stdioDraft();
    const spec = specOf(draft);
    expect(spec.command).toBe("npx");
    expect(spec.args).toEqual(["-y", "@modelcontextprotocol/server-filesystem"]);
    expect(spec.env).toEqual({ FOO: "bar" });

    const masked = specOf(draft, true);
    expect(masked.env.FOO).toBe("••••••••");

    const back = connectionOf({
      transport: "stdio",
      command: "npx",
      args: spec.args,
      env: spec.env,
      url: "",
      headers: spec.headers,
    });
    expect(back.env).toEqual([{ key: "FOO", value: "bar" }]);
  });
});

describe("normalizeSpec 兼容外部写法", () => {
  it("streamable-http 归一为 http", () => {
    const spec = normalizeSpec({ type: "streamable-http", url: "https://x.com/mcp" });
    expect(spec.transport).toBe("http");
    expect(spec.url).toBe("https://x.com/mcp");
  });

  it("OpenCode local：command 数组 + environment", () => {
    const spec = normalizeSpec({
      type: "local",
      command: ["node", "server.js"],
      environment: { TOKEN: "t" },
    });
    expect(spec.transport).toBe("stdio");
    expect(spec.command).toBe("node");
    expect(spec.args).toEqual(["server.js"]);
    expect(spec.env).toEqual({ TOKEN: "t" });
  });

  it("http_headers 归一到 headers", () => {
    const spec = normalizeSpec({ type: "http", url: "https://x.com", http_headers: { Authorization: "Bearer t" } });
    expect(spec.headers).toEqual({ Authorization: "Bearer t" });
  });

  it("显式 stdio 但只有 url 时归为 http（不投影成空 stdio）", () => {
    const spec = normalizeSpec({ type: "stdio", url: "https://x.com/mcp" });
    expect(spec.transport).toBe("http");
    expect(spec.url).toBe("https://x.com/mcp");
    expect(spec.command).toBe("");
  });
});

describe("recognizePaste", () => {
  it("识别 mcpServers 映射", () => {
    const result = recognizePaste(JSON.stringify({
      mcpServers: {
        fs: { command: "npx", args: ["-y", "fs"] },
      },
    }));
    expect(result).toEqual({
      ok: true,
      format: "mcpServers",
      items: [{ name: "fs", spec: expect.objectContaining({ command: "npx" }) }],
    });
  });

  it("识别单个服务器对象与命名映射", () => {
    const single = recognizePaste(JSON.stringify({ command: "npx", args: [] }));
    expect(single?.ok).toBe(true);

    const named = recognizePaste(JSON.stringify({
      a: { command: "npx" },
      b: { url: "https://x.com" },
    }));
    expect(named?.ok).toBe(true);
    if (named?.ok) expect(named.items.map((i) => i.name)).toEqual(["a", "b"]);
  });

  it("空文本返回 null，损坏 JSON 返回 ok:false", () => {
    expect(recognizePaste("")).toBeNull();
    const broken = recognizePaste("{not json");
    expect(broken?.ok).toBe(false);
  });
});

describe("parseJsonText", () => {
  it("解析合法 JSON 并把占位符换回原值", () => {
    const draft = stdioDraft();
    const text = JSON.stringify({ type: "stdio", command: "npx", args: ["-y", "fs"], env: { FOO: "••••••••" } });
    const result = parseJsonText(text, draft);
    expect(result.ok).toBe(true);
    if (result.ok) expect(result.spec.env.FOO).toBe("bar");
  });

  it("占位符对应未知键时报 maskedUnknown", () => {
    const draft = stdioDraft();
    const text = JSON.stringify({ type: "stdio", command: "npx", env: { NEW: "••••••••" } });
    const result = parseJsonText(text, draft);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.kind).toBe("maskedUnknown");
  });

  it("语法错误返回 syntax", () => {
    const result = parseJsonText("{oops", stdioDraft());
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.kind).toBe("syntax");
  });
});

describe("validateDraft", () => {
  const base = { checkName: true, existingIds: ["fs"] };

  it("名称必填 / 禁空格 / 不可重复", () => {
    expect(validateDraft("", stdioDraft(), base).name).toBe("nameRequired");
    expect(validateDraft("my server", stdioDraft(), base).name).toBe("nameSpaces");
    expect(validateDraft("fs", stdioDraft(), base).name).toBe("nameExists");
  });

  it("stdio 必须有命令，http 必须有合法 URL", () => {
    const stdio = validateDraft("ok", stdioDraft(), base);
    expect(stdio.command).toBeUndefined();

    const missingCmd = { ...stdioDraft(), command: "" };
    expect(validateDraft("ok", missingCmd, base).command).toBe("commandRequired");

    const noUrl: McpDraftConnection = { transport: "http", command: "", args: [], env: [], url: "", headers: [] };
    expect(validateDraft("ok", noUrl, base).url).toBe("urlRequired");

    const badUrl: McpDraftConnection = { ...noUrl, url: "ftp://x" };
    expect(validateDraft("ok", badUrl, base).url).toBe("urlScheme");
  });
});

describe("uniqueId", () => {
  it("无冲突返回原名，冲突递增后缀", () => {
    expect(uniqueId("fs", [])).toBe("fs");
    expect(uniqueId("fs", ["fs", "fs-1"])).toBe("fs-2");
  });
});
