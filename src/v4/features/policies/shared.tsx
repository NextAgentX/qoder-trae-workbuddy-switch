// v4 策略面板共享的轻量 UI 小部件：与 RealPages.tsx 同款 class，不引入新样式。
import type { ReactNode } from "react";

/** 加载 / 失败状态行（与 RealPages 的 LoadState 行为一致；error 时可选重试）。 */
export function PolicyState({ loading, error, onRetry }: { loading: boolean; error: string | null; onRetry?: () => void }) {
  if (loading) return <div className="notice">正在读取 v4-policies…</div>;
  if (error) {
    return (
      <div className="notice bad" role="alert" style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
        <span>读取失败：{error}</span>
        {onRetry ? <button type="button" className="btn sm" onClick={onRetry}>重试</button> : null}
      </div>
    );
  }
  return null;
}

/** 开关（与 RealPages 本地 Switch 同款 markup）。 */
export function PolicySwitch({
  on,
  label,
  onChange,
  disabled,
}: {
  on: boolean;
  label: string;
  onChange: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className={`switch ${on ? "on" : ""}`}
      data-write=""
      role="switch"
      aria-label={label}
      aria-checked={on}
      disabled={disabled}
      onClick={onChange}
    />
  );
}

/** 表单字段包装。 */
export function PolicyField({ label, children, hint }: { label: string; children: ReactNode; hint?: string }) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
      {hint ? <span className="tiny" style={{ fontWeight: 400 }}>{hint}</span> : null}
    </label>
  );
}

/** 面板底部的诚实边界说明。 */
export function PolicyNote({ children }: { children: ReactNode }) {
  return <div className="v4-note" style={{ padding: "8px 0 0" }}>{children}</div>;
}

/** 空表格占位。 */
export function PolicyEmpty({ children }: { children: ReactNode }) {
  return (
    <div className="empty" style={{ padding: 18 }}>
      <p>{children}</p>
    </div>
  );
}
