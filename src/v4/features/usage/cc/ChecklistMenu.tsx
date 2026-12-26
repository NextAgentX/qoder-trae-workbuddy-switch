// 下拉勾选清单（等价 cc-switch ChecklistMenu）：按钮上写当前摘要，点开逐项勾选，
// 勾一项菜单不关闭可连续勾；勾满上限时未勾项禁用；有 note 时底部写说明；
// 有 onReset 时底部给「恢复默认」。quiet/icon 形态用于表格工具栏。
import { useState, type ReactNode } from "react";
import { Check, ChevronDown } from "lucide-react";
import { useOutsideClose } from "./ui-kit";

export interface ChecklistItem {
  id: string;
  label: string;
  checked: boolean;
  /** 勾满上限时没勾的项灰掉 */
  disabled?: boolean;
}

export function ChecklistMenu({
  label,
  summary,
  items,
  onToggle,
  onReset,
  note,
  className = "",
  quiet = false,
  icon,
}: {
  label: string;
  summary: string;
  items: ChecklistItem[];
  onToggle: (id: string) => void;
  onReset?: () => void;
  note?: string;
  className?: string;
  /** 透明按钮样式（表格工具栏里），默认是表单字段样式 */
  quiet?: boolean;
  /** 纯图标按钮（配合 quiet）：名字放 aria-label */
  icon?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const ref = useOutsideClose<HTMLDivElement>(() => setOpen(false), open);

  return (
    <div className={`cc-checklist${open ? " open" : ""} ${className}`} ref={ref}>
      {icon ? (
        <button
          type="button"
          className="cc-checklist-icon-btn"
          aria-label={label}
          title={label}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          {icon}
        </button>
      ) : (
        <button
          type="button"
          className={quiet ? "cc-checklist-trigger cc-checklist-trigger-quiet" : "cc-checklist-trigger"}
          aria-label={summary === label ? label : `${label}：${summary}`}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <span className="cc-checklist-summary">{summary}</span>
          <ChevronDown size={14} className="cc-checklist-chevron" aria-hidden="true" />
        </button>
      )}
      {open && (
        <div className="cc-checklist-panel" role="menu" aria-label={label}>
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitemcheckbox"
              aria-checked={item.checked}
              disabled={item.disabled}
              className="cc-checklist-item"
              onClick={(e) => {
                e.preventDefault();
                onToggle(item.id);
              }}
            >
              <Check size={14} strokeWidth={1.75} className={item.checked ? "" : "cc-checklist-check-hidden"} aria-hidden="true" />
              <span>{item.label}</span>
            </button>
          ))}
          {note && <p className="cc-checklist-note">{note}</p>}
          {onReset && (
            <button
              type="button"
              className="cc-checklist-reset"
              onClick={() => {
                onReset();
                setOpen(false);
              }}
            >
              <span className="cc-checklist-reset-spacer" aria-hidden="true" />
              恢复默认
            </button>
          )}
        </div>
      )}
    </div>
  );
}
