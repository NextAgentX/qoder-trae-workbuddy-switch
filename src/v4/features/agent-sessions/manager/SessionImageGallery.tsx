// 工作流 B · 阅读器内联图片画廊 + 灯箱（纯前端降级，对照 cc-switch SessionImage/SessionImageLightbox）。
// 仅渲染 extractInlineImages 能确认的 data:/http(s) 图片；本地路径显示为可复制 chip，不伪造图片。

import { memo, useEffect, useMemo, useState } from "react";
import { Icon } from "../../../ui";
import { baseNameOfPath, extractInlineImages, type InlineImage } from "./session-images";
import { SessionStructuredImage } from "./SessionStructuredImage";

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
      return true;
    } catch {
      return false;
    }
  }
}

function LocalImageChip({ path }: { path: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="sm-img-local"
      title={`本地图片无法在浏览器直接读取，点击复制路径：${path}`}
      onClick={async () => {
        const ok = await copyText(path);
        if (ok) {
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1400);
        }
      }}
    >
      <Icon name="file" size={13} />
      <span className="sm-img-local-name">{baseNameOfPath(path)}</span>
      <span className="tiny">{copied ? "已复制" : "复制路径"}</span>
    </button>
  );
}

function ImageLightbox({ image, onClose }: { image: InlineImage; onClose: () => void }) {
  const [actualSize, setActualSize] = useState(false);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div
      className="sm-lightbox-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={`图片大图：${image.alt}`}
      onClick={onClose}
    >
      <div className="sm-lightbox-bar" onClick={(event) => event.stopPropagation()}>
        <span className="sm-lightbox-title" title={image.alt}>
          {image.alt}
        </span>
        <button type="button" className="btn sm-btn-mini" onClick={() => setActualSize((v) => !v)}>
          {actualSize ? "适应窗口" : "原始大小"}
        </button>
        <button type="button" className="sm-icon-btn" aria-label="关闭大图" title="关闭" onClick={onClose}>
          ×
        </button>
      </div>
      <img
        className={actualSize ? "sm-lightbox-img sm-lightbox-actual" : "sm-lightbox-img"}
        src={image.src}
        alt={image.alt}
        onClick={(event) => event.stopPropagation()}
      />
    </div>
  );
}

export const SessionImageGallery = memo(function SessionImageGallery({
  text,
  providerId,
  sourcePath,
}: {
  text: string;
  /** 提供后端上下文时，本地图片路径走 agent_sessions_image 真实读取；否则降级为复制 chip。 */
  providerId?: string;
  sourcePath?: string;
}) {
  const { inline, localPaths } = useMemo(() => extractInlineImages(text), [text]);
  const [lightbox, setLightbox] = useState<InlineImage | null>(null);

  if (inline.length === 0 && localPaths.length === 0) return null;

  return (
    <div className="sm-img-grid">
      {inline.map((image, index) => (
        <button
          key={`${image.kind}-${index}`}
          type="button"
          className="sm-img-thumb"
          title={`点击查看大图：${image.alt}`}
          onClick={() => setLightbox(image)}
        >
          <img src={image.src} alt={image.alt} loading="lazy" decoding="async" />
        </button>
      ))}
      {localPaths.map((path, index) =>
        providerId && sourcePath ? (
          <SessionStructuredImage
            key={`local-${index}`}
            providerId={providerId}
            sourcePath={sourcePath}
            image={{ source: { kind: "local_file", path }, mediaType: "", size: 0 }}
            alt={baseNameOfPath(path)}
          />
        ) : (
          <LocalImageChip key={`local-${index}`} path={path} />
        ),
      )}
      {lightbox ? <ImageLightbox image={lightbox} onClose={() => setLightbox(null)} /> : null}
    </div>
  );
});
