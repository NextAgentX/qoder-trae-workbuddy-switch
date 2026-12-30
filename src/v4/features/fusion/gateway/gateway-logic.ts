// B8 · 网关面板纯逻辑：UTF-8 纯 TS base64 编码 + 预览结果摘要格式化。
// 不依赖 Node Buffer、不依赖浏览器 btoa / TextEncoder，SSR 与 vitest(node) 下均可运行。

const B64_TABLE =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** 把任意 JS 字符串按 UTF-8 编码为字节序列（正确处理代理对与 BMP 字符）。 */
function utf8Bytes(text: string): number[] {
  const bytes: number[] = [];
  for (let i = 0; i < text.length; i += 1) {
    const code = text.codePointAt(i) ?? 0;
    if (code > 0xffff) i += 1; // 跳过代理对低半
    if (code < 0x80) {
      bytes.push(code);
    } else if (code < 0x800) {
      bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
    } else if (code < 0x10000) {
      bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
    } else {
      bytes.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3f),
        0x80 | ((code >> 6) & 0x3f),
        0x80 | (code & 0x3f),
      );
    }
  }
  return bytes;
}

/** 纯 TS UTF-8 → Base64（与 `Buffer.from(s, "utf8").toString("base64")` 结果一致）。 */
export function utf8ToBase64(text: string): string {
  const bytes = utf8Bytes(text);
  let out = "";
  for (let i = 0; i < bytes.length; i += 3) {
    const b0 = bytes[i] ?? 0;
    const b1 = bytes[i + 1];
    const b2 = bytes[i + 2];
    const n = (b0 << 16) | ((b1 ?? 0) << 8) | (b2 ?? 0);
    out += B64_TABLE[(n >> 18) & 0x3f];
    out += B64_TABLE[(n >> 12) & 0x3f];
    out += b1 === undefined ? "=" : B64_TABLE[(n >> 6) & 0x3f];
    out += b2 === undefined ? "=" : B64_TABLE[n & 0x3f];
  }
  return out;
}

function pickNumber(r: Record<string, unknown>, keys: string[]): number | null {
  for (const k of keys) {
    const v = r[k];
    if (typeof v === "number") return v;
  }
  return null;
}

function pickString(r: Record<string, unknown>, keys: string[]): string | null {
  for (const k of keys) {
    const v = r[k];
    if (typeof v === "string" && v) return v;
  }
  return null;
}

export interface CompressionSummary {
  negotiated: string | null;
  bodyLen: number | null;
  ok: boolean;
  raw: unknown;
}

export function summarizeCompression(result: unknown): CompressionSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const ok = r.ok !== false;
  return {
    negotiated: pickString(r, ["contentEncoding", "encoding", "negotiated", "compression"]),
    bodyLen: pickNumber(r, ["bodyLen", "bodyBytes", "compressedBytes", "bytes"]),
    ok,
    raw: result,
  };
}

export interface WireDecodeSummary {
  encoding: string | null;
  decodedBytes: number | null;
  ok: boolean;
  raw: unknown;
}

export function summarizeWireDecode(result: unknown): WireDecodeSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const ok = r.ok !== false;
  return {
    encoding: pickString(r, ["contentEncoding", "encoding"]),
    decodedBytes: pickNumber(r, ["decodedBytes", "bytes", "length"]),
    ok,
    raw: result,
  };
}

export interface DeltaPlanSummary {
  mode: string | null;
  sizeBytes: number | null;
  raw: unknown;
}

export function summarizeDeltaPlan(result: unknown): DeltaPlanSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  return {
    mode: pickString(r, ["strategy", "mode", "delta", "plan"]),
    sizeBytes: pickNumber(r, ["sizeBytes", "bytes", "patchSize", "totalBytes"]),
    raw: result,
  };
}

export interface PatchVerifySummary {
  valid: boolean | null;
  detail: string | null;
  raw: unknown;
}

export function summarizePatchVerify(result: unknown): PatchVerifySummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const valid = typeof r.valid === "boolean" ? r.valid : typeof r.ok === "boolean" ? r.ok : null;
  return {
    valid,
    detail: pickString(r, ["detail", "message", "reason"]),
    raw: result,
  };
}

export interface SelfCheckSummary {
  compressionOk: boolean;
  members: number | null;
  raw: unknown;
}

/** 网关路由与压缩能力自检：组合出站压缩预览 + 聚合目录预览。 */
export function selfCheckSummary(compression: unknown, catalog: unknown): SelfCheckSummary {
  const c = summarizeCompression(compression);
  const r = (catalog ?? {}) as Record<string, unknown>;
  const members =
    typeof r.memberCount === "number" ? r.memberCount
    : Array.isArray(r.members) ? r.members.length
    : pickNumber(r, ["count", "models"]);
  return { compressionOk: c.ok, members, raw: { compression, catalog } };
}
