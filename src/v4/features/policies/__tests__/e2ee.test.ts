// 三.7：e2ee.ts 客户端加密纯函数测试（WebCrypto AES-GCM + PBKDF2）。
import { describe, expect, it } from "vitest";

import { decryptWithPassphrase, encryptJson, isEncryptedEnvelope, type EncryptedEnvelope } from "../e2ee";

const PASSPHRASE = "correct-horse-battery-staple";

function flipLastB64Byte(b64: string): string {
  const binary = atob(b64);
  const bytes = Uint8Array.from(binary, (c) => c.charCodeAt(0));
  bytes[bytes.length - 1] ^= 0xff;
  return btoa(String.fromCharCode(...bytes));
}

describe("e2ee 客户端加密", () => {
  it("加解密往返：嵌套对象 + 中文/Unicode 原样恢复", async () => {
    const payload = {
      schemaVersion: 1,
      routing: { rules: [{ id: "r1", name: "中文路由", then: ["wb-cn/deepseek-chat"] }] },
      note: "敏感配置 · 🔐",
      n: 42,
    };
    const env = await encryptJson(payload, PASSPHRASE);
    expect(isEncryptedEnvelope(env)).toBe(true);
    expect(env.alg).toBe("AES-GCM");
    expect(env.kdf.name).toBe("PBKDF2-SHA256");
    expect(env.kdf.iterations).toBeGreaterThan(100_000);

    const decrypted = await decryptWithPassphrase(env, PASSPHRASE);
    expect(decrypted).toEqual(payload);
  });

  it("错误口令解密失败并抛明确错误", async () => {
    const env = await encryptJson({ secret: 1 }, PASSPHRASE);
    await expect(decryptWithPassphrase(env, "wrong-passphrase")).rejects.toThrow(/口令错误|篡改/);
  });

  it("篡改密文 ct（GCM tag 校验）失败", async () => {
    const env = await encryptJson({ secret: 1 }, PASSPHRASE);
    const tampered: EncryptedEnvelope = { ...env, ct: flipLastB64Byte(env.ct) };
    await expect(decryptWithPassphrase(tampered, PASSPHRASE)).rejects.toThrow(/篡改|认证/);
  });

  it("篡改 IV 失败（nonce 被改导致 GCM 认证不通过）", async () => {
    const env = await encryptJson({ secret: 1 }, PASSPHRASE);
    const tampered: EncryptedEnvelope = { ...env, iv: flipLastB64Byte(env.iv) };
    await expect(decryptWithPassphrase(tampered, PASSPHRASE)).rejects.toThrow(/篡改|认证/);
  });

  it("isEncryptedEnvelope 对合法信封为 true，对 null/残缺/错误算法为 false", async () => {
    const env = await encryptJson({ a: 1 }, PASSPHRASE);
    expect(isEncryptedEnvelope(env)).toBe(true);
    expect(isEncryptedEnvelope(null)).toBe(false);
    expect(isEncryptedEnvelope(undefined)).toBe(false);
    expect(isEncryptedEnvelope({ v: 1, alg: "AES-GCM" })).toBe(false);
    expect(isEncryptedEnvelope({ ...env, alg: "RSA" })).toBe(false);
    expect(isEncryptedEnvelope({ ...env, kdf: { ...env.kdf, name: "SHA256" } })).toBe(false);
    expect(isEncryptedEnvelope({ ...env, kdf: { ...env.kdf, iterations: 0 } })).toBe(false);
  });

  it("相同明文+口令两次加密：salt/iv/密文均不同（随机化）", async () => {
    const payload = { id: "same" };
    const a = await encryptJson(payload, PASSPHRASE);
    const b = await encryptJson(payload, PASSPHRASE);
    expect(a.kdf.salt).not.toBe(b.kdf.salt);
    expect(a.iv).not.toBe(b.iv);
    expect(a.ct).not.toBe(b.ct);
    // 两者都能被同一口令解密。
    await expect(decryptWithPassphrase(a, PASSPHRASE)).resolves.toEqual(payload);
    await expect(decryptWithPassphrase(b, PASSPHRASE)).resolves.toEqual(payload);
  });

  it("残缺/非法信封解密抛明确错误，空口令被拒绝", async () => {
    await expect(decryptWithPassphrase({ v: 1 }, PASSPHRASE)).rejects.toThrow(/合法的加密信封/);
    const env = await encryptJson({ a: 1 }, PASSPHRASE);
    await expect(decryptWithPassphrase(env, "")).rejects.toThrow(/口令不能为空/);
    await expect(encryptJson({ a: 1 }, "")).rejects.toThrow(/口令不能为空/);
  });
});
