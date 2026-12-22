// §C 供应商 tab · O6 自定义 Logo 上传（纯前端 canvas 压缩 → data URL，对齐 cc-switch
// src/utils/customIcon.ts 的「前端缩成 96×96 PNG，以 data:image/png;base64 写进记录」形态）。
//
// 安全口径：
// - 只接受 PNG/JPEG/WebP（类型 + 扩展名双校验），原图 ≤8MB；
// - 输出统一为 PNG data URI，字符串 ≤64KB（与 core `validate_logo_data_url` 上限一致）；
// - 不接受任意文件路径 / 不发网络请求；服务端保存时再做前缀 + base64 + magic + IHDR 校验。
//
// 注意：`fileToLogoDataUrl` 依赖浏览器 FileReader/Image/canvas，jsdom 无 canvas，
// 单测只覆盖 `validateLogoFile` / `isValidLogoDataUrl` 等纯函数。

export const LOGO_MAX_SOURCE_BYTES = 8 * 1024 * 1024;
export const LOGO_MAX_OUTPUT_BYTES = 64 * 1024;
export const LOGO_OUTPUT_SIZE = 96;
export const LOGO_ACCEPT = "image/png,image/jpeg,image/webp";

export interface LogoFileLike {
  name?: string;
  type: string;
  size: number;
}

/** 纯校验：MIME 类型 / 扩展名 / 非空 / 大小；返回中文错误，null 表示通过。 */
export function validateLogoFile(file: LogoFileLike): string | null {
  const type = (file.type || "").toLowerCase();
  const name = (file.name || "").toLowerCase();
  const extOk = /\.(png|jpe?g|webp)$/.test(name);
  const typeOk =
    type === "image/png" || type === "image/jpeg" || type === "image/webp";
  if (!typeOk && !extOk) {
    return "仅支持 PNG / JPEG / WebP 图片";
  }
  if (!file.size || file.size <= 0) {
    return "图片文件为空";
  }
  if (file.size > LOGO_MAX_SOURCE_BYTES) {
    return "原图不能超过 8MB";
  }
  return null;
}

/** 前端兜底校验 data URI 形态（与 core validate_logo_data_url 同口径的轻量版）。 */
export function isValidLogoDataUrl(dataUrl: string): boolean {
  const prefix = "data:image/png;base64,";
  if (!dataUrl.startsWith(prefix)) return false;
  if (dataUrl.length > LOGO_MAX_OUTPUT_BYTES) return false;
  const encoded = dataUrl.slice(prefix.length);
  // base64 字符集（允许空白，FileReader 输出一般无空白）。
  return /^[A-Za-z0-9+/=\s]+$/.test(encoded) && encoded.replace(/\s/g, "").length > 0;
}

/**
 * 读取图片 → canvas 等比缩放到 ≤96×96 → PNG data URL；
 * 若输出超过 64KB，逐级降尺寸（96→72→48→32）重试；仍超限则 reject。
 */
export function fileToLogoDataUrl(file: File): Promise<string> {
  const validationError = validateLogoFile(file);
  if (validationError) return Promise.reject(new Error(validationError));

  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error("读取图片失败"));
    reader.onload = () => {
      const img = new Image();
      img.onerror = () => reject(new Error("图片解析失败，请更换 PNG / JPEG / WebP"));
      img.onload = () => {
        try {
          const dataUrl = renderLogoToPng(img);
          if (!dataUrl) {
            reject(new Error("图片压缩后仍超过 64KB，请更换更简单的图片"));
          } else {
            resolve(dataUrl);
          }
        } catch (error) {
          reject(error instanceof Error ? error : new Error("图片压缩失败"));
        }
      };
      img.src = String(reader.result);
    };
    reader.readAsDataURL(file);
  });
}

/** 把已加载图片按候选尺寸逐级压缩为 PNG data URL；全部超限返回 null。 */
function renderLogoToPng(img: HTMLImageElement): string | null {
  const sizes = [LOGO_OUTPUT_SIZE, 72, 48, 32];
  for (const maxSize of sizes) {
    const scale = Math.min(1, maxSize / Math.max(img.naturalWidth, img.naturalHeight));
    const width = Math.max(1, Math.round(img.naturalWidth * scale));
    const height = Math.max(1, Math.round(img.naturalHeight * scale));
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.clearRect(0, 0, width, height);
    ctx.drawImage(img, 0, 0, width, height);
    const dataUrl = canvas.toDataURL("image/png");
    if (dataUrl.length <= LOGO_MAX_OUTPUT_BYTES) return dataUrl;
  }
  return null;
}
