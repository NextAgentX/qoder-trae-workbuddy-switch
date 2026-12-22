/**
 * 配置中心共用小组件：开关（对齐 real-shared 的 `.switch` 样式与可访问性语义）。
 */
export function Switch({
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
