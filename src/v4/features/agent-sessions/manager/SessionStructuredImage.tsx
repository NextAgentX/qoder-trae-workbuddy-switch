// 工作流 B2 · 结构化图片真实加载 + 灯箱（对齐 cc-switch reader/SessionImage.tsx + SessionImageLightbox.tsx）。
// 图片引用 ImageRef（inline ContentRef / local_file path）由后端 agent_sessions_image 读取为 dataUrl；
// 进入视口附近（rootMargin 200px）才请求；灯箱支持 Esc / 点遮罩关闭、适应窗口 / 原始大小切换。
// 加载失败时：本地文件降级为可复制路径 chip，内联图片显示失败占位。

import { memo, useEffect, useRef, useState } from "react";
import { getAgentSessionImage, type AgentSessionImageRef } from "@/lib/api/agent-sessions";
import { Icon } from "../../../ui";
import { baseNameOfPath } from "./session-images";

/* ---------------- 灯箱 ---------------- */

export function StructuredImageLightbox({
  src,
  alt,
  onClose,
}: {
  src: string;
  alt: string;
  onClose: () => void;
}) {
  const [actualSize, setActualSize] = useState(false);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  return (
    <div
      className="sm-lightbox-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={`图片大图：${alt}`}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="sm-lightbox-bar" onMouseDown={(event) => event.stopPropagation()}>
        <span className="sm-lightbox-title" title={alt}>
          {alt}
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
        src={src}
        alt={alt}
        onClick={(event) => event.stopPropagation()}
      />
    </div>
  );
}

/* ---------------- 本地路径降级 chip ---------------- */

function LocalPathChip({ path }: { path: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="sm-img-local"
      title={`图片读取失败，点击复制路径：${path}`}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(path);
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1400);
        } catch {
          /* 剪贴板不可用时静默 */
        }
      }}
    >
      <Icon name="file" size={13} />
      <span className="sm-img-local-name">{baseNameOfPath(path)}</span>
      <span className="tiny">{copied ? "已复制" : "复制路径"}</span>
    </button>
  );
}

/* ---------------- 缩略图 ---------------- */

export interface SessionStructuredImageProps {
  providerId: string;
  sourcePath: string;
  image: AgentSessionImageRef;
  alt?: string;
  /** thumb：提问贴图（高 96）；result：工具结果截图（宽随容器、最高 320）。 */
  variant?: "thumb" | "result";
}

export const SessionStructuredImage = memo(function SessionStructuredImage({
  providerId,
  sourcePath,
  image,
  alt,
  variant = "thumb",
}: SessionStructuredImageProps) {
  const [near, setNear] = useState(false);
  const [dataUrl, setDataUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLSpanElement | null>(null);
  const imageKey = JSON.stringify(image);
  const label = alt || image.alt || "会话图片";

  // 进入视口附近后保持 true（取过就留着）。
  useEffect(() => {
    if (near) return;
    const el = anchorRef.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      setNear(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setNear(true);
          observer.disconnect();
        }
      },
      { rootMargin: "200px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [near]);

  useEffect(() => {
    if (!near) return;
    let cancelled = false;
    setError(null);
    getAgentSessionImage({ providerId, sourcePath, image })
      .then((res) => {
        if (cancelled) return;
        if (res.ok && res.dataUrl) {
          setDataUrl(res.dataUrl);
        } else {
          setError(res.error || "图片加载失败");
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) setError(err instanceof Error ? err.message : "图片加载失败");
      });
    return () => {
      cancelled = true;
    };
    // image 以 JSON 键作为依赖，避免父级每次渲染新建对象触发重复请求。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [near, providerId, sourcePath, imageKey]);

  if (error) {
    if (image.source.kind === "local_file") {
      return <LocalPathChip path={image.source.path} />;
    }
    return (
      <span className="sm-img-failed" role="img" aria-label={`${label}（加载失败）`}>
        <Icon name="alert" size={14} />
        <span>图片加载失败</span>
      </span>
    );
  }

  if (!dataUrl) {
    return (
      <span
        ref={anchorRef}
        className={`sm-img-skeleton${variant === "result" ? " sm-img-skeleton-result" : ""}`}
        role="img"
        aria-label={label}
        aria-busy="true"
      />
    );
  }

  return (
    <>
      <button
        type="button"
        className={`sm-img-thumb${variant === "result" ? " sm-img-thumb-result" : ""}`}
        title={`点击查看大图：${label}`}
        aria-label={`查看大图：${label}`}
        onClick={() => setOpen(true)}
      >
        <img src={dataUrl} alt={label} loading="lazy" decoding="async" />
      </button>
      {open ? <StructuredImageLightbox src={dataUrl} alt={label} onClose={() => setOpen(false)} /> : null}
    </>
  );
});

/** 一组结构化图片（提问贴图 / 结果截图共用）。 */
export function SessionStructuredImageGrid({
  providerId,
  sourcePath,
  images,
  variant = "thumb",
}: {
  providerId: string;
  sourcePath: string;
  images: AgentSessionImageRef[];
  variant?: "thumb" | "result";
}) {
  if (images.length === 0) return null;
  return (
    <div className="sm-img-grid">
      {images.map((image, index) => (
        <SessionStructuredImage
          key={index}
          providerId={providerId}
          sourcePath={sourcePath}
          image={image}
          variant={variant}
          alt={image.alt || `图片 ${index + 1}`}
        />
      ))}
    </div>
  );
}
