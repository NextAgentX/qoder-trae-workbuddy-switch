// 三.7：v4 策略 / 敏感配置的**客户端**加密（WebCrypto，纯函数无 DOM）。
//
// 算法：AES-GCM 256（认证加密，篡改即解密失败）+ PBKDF2-SHA256 口令派生（高迭代、随机 salt）。
// 信封为自描述 JSON（v/alg/kdf/iv/ct，均 base64），可离线导出 / 导入。
//
// 能力边界（如实）：
// - 这是「本机离线加密导出 v4_policies JSON」的能力，口令只在内存中参与派生，**不落盘、不上传**。
// - 它**不做跨设备网络同步**，也不替代 `EncryptedBackupCard` 的后端加密备份
//   （后者由 `export_encrypted_backup` 在服务端用 PBKDF2+AES-GCM 加密账号/配置/网关分区）。
// - 运行环境需提供 `globalThis.crypto.subtle`（Node 18+ / 现代浏览器 / jsdom 下的 Node webcrypto）。

/** 自描述加密信封（字段名固定，导入侧按此校验，勿随意改名）。 */
export interface EncryptedEnvelope {
  v: 1;
  alg: "AES-GCM";
  kdf: {
    name: "PBKDF2-SHA256";
    iterations: number;
    /** 随机 salt（base64）。 */
    salt: string;
  };
  /** 12 字节 GCM nonce（base64）。 */
  iv: string;
  /** 密文 + GCM tag（base64，WebCrypto 输出已含 tag）。 */
  ct: string;
}

const PBKDF2_ITERATIONS = 310_000;
const SALT_BYTES = 16;
const IV_BYTES = 12;

function getSubtle(): SubtleCrypto {
  const subtle = globalThis.crypto?.subtle;
  if (!subtle) {
    throw new Error("当前环境不支持 WebCrypto（crypto.subtle 不可用），无法进行客户端加密");
  }
  return subtle;
}

function bytesToB64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function b64ToBytes(b64: string): Uint8Array {
  const binary = atob(b64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) out[i] = binary.charCodeAt(i);
  return out;
}

async function deriveAesKey(passphrase: string, salt: Uint8Array, iterations: number): Promise<CryptoKey> {
  const subtle = getSubtle();
  const baseKey = await subtle.importKey("raw", new TextEncoder().encode(passphrase), "PBKDF2", false, ["deriveKey"]);
  return subtle.deriveKey(
    { name: "PBKDF2", salt, iterations, hash: "SHA-256" },
    baseKey,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}

/** 类型守卫：判断是否为本模块产出的加密信封（不抛错）。 */
export function isEncryptedEnvelope(value: unknown): value is EncryptedEnvelope {
  if (!value || typeof value !== "object") return false;
  const e = value as Record<string, unknown>;
  if (e.v !== 1 || e.alg !== "AES-GCM") return false;
  const kdf = e.kdf as Record<string, unknown> | undefined;
  if (!kdf || kdf.name !== "PBKDF2-SHA256") return false;
  if (typeof kdf.iterations !== "number" || !Number.isFinite(kdf.iterations) || kdf.iterations <= 0) return false;
  if (typeof kdf.salt !== "string" || kdf.salt.length === 0) return false;
  return typeof e.iv === "string" && e.iv.length > 0 && typeof e.ct === "string" && e.ct.length > 0;
}

/** 加密任意可 JSON 序列化对象；每次调用使用随机 salt/iv，相同明文+口令密文也不同。 */
export async function encryptJson(obj: unknown, passphrase: string): Promise<EncryptedEnvelope> {
  if (typeof passphrase !== "string" || passphrase.length === 0) {
    throw new Error("加密口令不能为空");
  }
  const subtle = getSubtle();
  const salt = globalThis.crypto.getRandomValues(new Uint8Array(SALT_BYTES));
  const iv = globalThis.crypto.getRandomValues(new Uint8Array(IV_BYTES));
  const key = await deriveAesKey(passphrase, salt, PBKDF2_ITERATIONS);
  const plaintext = new TextEncoder().encode(JSON.stringify(obj));
  const ciphertext = await subtle.encrypt({ name: "AES-GCM", iv }, key, plaintext);
  return {
    v: 1,
    alg: "AES-GCM",
    kdf: { name: "PBKDF2-SHA256", iterations: PBKDF2_ITERATIONS, salt: bytesToB64(salt) },
    iv: bytesToB64(iv),
    ct: bytesToB64(new Uint8Array(ciphertext)),
  };
}

/**
 * 解密信封并返回原始对象。
 * 错误口令 / GCM tag 校验失败（密文或 IV 被篡改）/ 字段缺失或非法 base64 均抛明确错误。
 */
export async function decryptWithPassphrase(envelope: unknown, passphrase: string): Promise<unknown> {
  if (!isEncryptedEnvelope(envelope)) {
    throw new Error("不是合法的加密信封：缺少 v/alg/kdf/iv/ct 字段或算法不匹配");
  }
  if (typeof passphrase !== "string" || passphrase.length === 0) {
    throw new Error("解密口令不能为空");
  }
  const subtle = getSubtle();
  let salt: Uint8Array;
  let iv: Uint8Array;
  let ct: Uint8Array;
  try {
    salt = b64ToBytes(envelope.kdf.salt);
    iv = b64ToBytes(envelope.iv);
    ct = b64ToBytes(envelope.ct);
  } catch {
    throw new Error("加密信封字段不是合法 base64，无法解密");
  }
  const key = await deriveAesKey(passphrase, salt, envelope.kdf.iterations);
  let plaintext: ArrayBuffer;
  try {
    plaintext = await subtle.decrypt({ name: "AES-GCM", iv }, key, ct);
  } catch {
    // AES-GCM 认证失败：口令错误，或 ct/iv/tag 被篡改。
    throw new Error("解密失败：口令错误或密文 / IV 已被篡改（AES-GCM 认证未通过）");
  }
  const text = new TextDecoder().decode(plaintext);
  try {
    return JSON.parse(text);
  } catch {
    throw new Error("解密成功但明文不是合法 JSON，可能不是本工具导出的信封");
  }
}
