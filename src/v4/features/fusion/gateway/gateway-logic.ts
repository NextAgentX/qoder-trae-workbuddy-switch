// 诊断只展示协议元数据，不回显 jsonEquivalent、原始响应或输入正文。
export function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i += 8192) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
  }
  return btoa(binary);
}

// 本地样本：hello → world，14 字节的 zstd 帧；仅试解码，非发布者验签。
export const SAMPLE_BASE = "68656c6c6f";
export const SAMPLE_PATCH = "28b52ffd2005290000776f726c64";
const base = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
const target = "486ea46224d1bb4fb680f34f7c9ad96a8f24ec88be73ea8e5a6c65260e9cb8a7";
const asset = "sample.txt";
export const SAMPLE_PLAN = {
  manifestJson: JSON.stringify({
    version: "1.1.0",
    patches: [{ asset, from: "1.0.0", file: "sample.txt.from-1.0.0.zst", base, target, size: SAMPLE_PATCH.length / 2 }],
  }),
  asset,
  currentSha256: base,
  manifestVersion: "1.1.0",
};

function response(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object") throw new Error("缺少诊断数据");
  const r = value as Record<string, unknown>;
  if (r.demo === true) throw new Error("演示模式：未执行真实诊断。");
  if (r.ok === false || r.error) throw new Error(typeof r.error === "string" && r.error ? r.error : "诊断失败");
  return r;
}

function bytes(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) throw new Error("缺少有效字节数");
  return value;
}

export function summarizeCompression(result: unknown): string {
  const r = response(result);
  if (r.plan !== "compress-zstd" && r.plan !== "send-plain") throw new Error("缺少有效压缩计划");
  const reason = typeof r.reason === "string" && r.reason ? r.reason : "未提供原因";
  return `${r.plan === "compress-zstd" ? "使用 zstd 压缩" : "不额外压缩"} · ${bytes(r.bodyLen)} B · ${reason}`;
}

export function summarizeWireDecode(result: unknown): string {
  const r = response(result);
  if (r.ok !== true || !Array.isArray(r.encodingChain) || !r.encodingChain.every((item) => typeof item === "string" && item.trim())) {
    throw new Error("缺少解码状态或编码链");
  }
  return `${r.encodingChain.join(" → ") || "明文直通"} · 解码后 ${bytes(r.plainSize)} B`;
}

export function summarizeDeltaPlan(result: unknown): string {
  const r = response(result);
  if (typeof r.reason !== "string" || !r.reason) throw new Error("缺少升级计划原因");
  if (r.action === "whole" && r.found === false) return `全量升级 · ${r.reason}`;
  if (r.action !== "patch" || r.found !== true || typeof r.file !== "string" || !r.file) throw new Error("缺少有效补丁计划");
  return `候选补丁 ${r.file} · ${r.reason}`;
}

export function summarizePatchVerify(result: unknown): string {
  const r = response(result);
  if (r.ok !== true || typeof r.sha256 !== "string" || !/^[a-f0-9]{64}$/i.test(r.sha256)) throw new Error("缺少试解码状态或输出摘要");
  return `试解码 ${bytes(r.decodedSize)} B · SHA-256 ${r.sha256}（未验证发布者）`;
}

export function selfCheckSummary(compression: unknown, catalog: unknown): string {
  const plan = summarizeCompression(compression);
  const r = response(catalog);
  if (!Array.isArray(r.entries) || !Array.isArray(r.conflicts)) throw new Error("缺少目录条目或冲突数据");
  return `${plan} · 模型目录 ${r.entries.length} 项，冲突 ${r.conflicts.length} 项`;
}
