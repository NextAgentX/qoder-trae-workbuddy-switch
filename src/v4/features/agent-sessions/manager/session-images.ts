// 工作流 B · 阅读器内联图片提取（文本块降级方案）。
//
// 图片在本仓有两条路径（B2/B3 起）：
//   1. 结构化图片：消息块携带 providerId + sourcePath + ImageRef 时，由
//      SessionStructuredImage / SessionStructuredImageGrid 调后端 `agent_sessions_image`
//      按引用真实读取字节并支持灯箱（见 SessionStructuredImage.tsx）；
//   2. 本模块（文本提取降级）：从**现有文本块**里提取浏览器可直接显示的图片：
//      - data: URL（base64 内嵌）；
//      - Markdown 图片 `![alt](http(s)://…)`；
//      本地文件路径（Windows / POSIX）先收集为「路径引用」：调用方提供了 providerId +
//      sourcePath 时，SessionImageGallery 会把它交给 SessionStructuredImage →
//      `agent_sessions_image` 真读；缺少后端上下文时才降级为可复制的 LocalImageChip，
//      绝不伪造 <img src="file://…">。

export interface InlineImage {
  /** 可直接赋给 <img src>：data: 或 http(s): */
  src: string;
  alt: string;
  kind: "data_url" | "remote";
}

export interface ExtractedImages {
  inline: InlineImage[];
  /** 本地图片路径（无法直接渲染，仅可复制 / 待后端 get_session_image）。 */
  localPaths: string[];
}

const DATA_URL_RE = /data:image\/[a-zA-Z0-9.+-]+;base64,[A-Za-z0-9+/=]+/g;
const MD_IMAGE_RE = /!\[([^\]]*)\]\(\s*([^)\s]+)(?:\s+"[^"]*")?\s*\)/g;
const WIN_IMAGE_PATH_RE = /[A-Za-z]:\\[^\s"'<>|*?\])]+?\.(?:png|jpe?g|gif|webp|bmp|svg)/gi;
const POSIX_IMAGE_PATH_RE = /\/(?:Users|home|tmp|var|mnt|root|private\/tmp)\/[^\s"'<>|*?\])]+?\.(?:png|jpe?g|gif|webp|bmp|svg)/gi;
const IMAGE_EXT_RE = /\.(?:png|jpe?g|gif|webp|bmp|svg)(?:[?#].*)?$/i;

function isRemoteOrData(src: string): boolean {
  return /^data:/i.test(src) || /^https?:\/\//i.test(src);
}

function looksLikeLocalPath(src: string): boolean {
  return (
    IMAGE_EXT_RE.test(src) ||
    /^[A-Za-z]:[\\/]/.test(src) ||
    src.startsWith("/")
  );
}

/** 从一段块文本中提取可渲染内联图片与本地图片路径（去重、保序）。 */
export function extractInlineImages(text: string | null | undefined): ExtractedImages {
  if (!text) return { inline: [], localPaths: [] };

  const inlineMap = new Map<string, InlineImage>();
  const localSet = new Set<string>();

  const addInline = (src: string, alt: string) => {
    if (!inlineMap.has(src)) {
      inlineMap.set(src, {
        src,
        alt: alt.trim() || "会话图片",
        kind: /^data:/i.test(src) ? "data_url" : "remote",
      });
    }
  };

  // 1) data URL（可能同时出现在 Markdown 语法里，Map 去重）。
  for (const match of text.matchAll(DATA_URL_RE)) {
    addInline(match[0], "内嵌图片");
  }

  // 2) Markdown 图片。
  for (const match of text.matchAll(MD_IMAGE_RE)) {
    const alt = match[1] ?? "";
    const src = match[2].trim();
    if (!src) continue;
    if (isRemoteOrData(src)) {
      addInline(src, alt);
    } else if (looksLikeLocalPath(src)) {
      localSet.add(src);
    }
  }

  // 3) 裸本地图片路径（工具输出里常见的截图落盘路径）。
  for (const re of [WIN_IMAGE_PATH_RE, POSIX_IMAGE_PATH_RE]) {
    for (const match of text.matchAll(re)) {
      localSet.add(match[0]);
    }
  }

  return { inline: [...inlineMap.values()], localPaths: [...localSet] };
}

/** 本地路径的文件名（用于 chip 展示）。 */
export function baseNameOfPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || path;
}
