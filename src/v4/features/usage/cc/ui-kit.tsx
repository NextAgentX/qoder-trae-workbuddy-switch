// cc-switch 用量移植 —— feature 内共享 UI 小工具（自包含，不依赖共享文件改动）。
import { useEffect, useRef, type ReactNode } from "react";
import { X } from "lucide-react";

export type NotifyFn = (type: "success" | "error" | "warning" | "info", message: string) => void;

/** 点击元素外部 / Esc 时关闭弹层。 */
export function useOutsideClose<T extends HTMLElement>(onClose: () => void, active = true) {
  const ref = useRef<T | null>(null);
  useEffect(() => {
    if (!active) return;
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose, active]);
  return ref;
}

/** 居中模态（定价编辑 / models.dev 选择器 / 重建确认）。 */
export function Modal({
  open,
  onClose,
  title,
  children,
  footer,
  wide,
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="cc-modal-overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={`cc-modal${wide ? " cc-modal-wide" : ""}`} role="dialog" aria-modal="true" aria-label={title}>
        <div className="cc-modal-head">
          <h3>{title}</h3>
          <button type="button" className="cc-icon-btn" aria-label="关闭" onClick={onClose}>
            <X size={16} />
          </button>
        </div>
        <div className="cc-modal-body">{children}</div>
        {footer ? <div className="cc-modal-foot">{footer}</div> : null}
      </div>
    </div>
  );
}

export function Field({ label, children, hint }: { label: string; children: ReactNode; hint?: string }) {
  return (
    <label className="cc-field">
      <span className="cc-field-label">{label}</span>
      {children}
      {hint ? <span className="cc-field-hint">{hint}</span> : null}
    </label>
  );
}

export function Spinner({ size = 14 }: { size?: number }) {
  return <span className="cc-spinner" style={{ width: size, height: size }} aria-hidden="true" />;
}

export function EmptyHint({ children }: { children: ReactNode }) {
  return <div className="cc-empty-hint">{children}</div>;
}
