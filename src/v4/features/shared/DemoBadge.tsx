/**
 * A1-18：demo 假动作统一诚实角标（纯展示，无交互、不写盘）。
 *
 * 仅在 demo 分支的卡片头使用：提示当前操作是前端模拟（toast 文案保留原型截图依赖），
 * 不会真正写入磁盘 / 后端。真实模式已接 API 的卡片不要加本组件。
 * 复用 v4 既有 `chip warn` token 样式，不新增 CSS、不改原有 class 与文案。
 */
export function DemoBadge({ label = "演示数据 · 不写盘", className }: { label?: string; className?: string }) {
  return (
    <span
      className={`chip warn${className ? ` ${className}` : ""}`}
      data-role="demo-badge"
      title="演示模式：该操作仅在前端模拟，不会写入磁盘或后端"
    >
      {label}
    </span>
  );
}

export default DemoBadge;
