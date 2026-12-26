// v20 W1：绑定抽屉「目标 Agent」可搜索 Combobox。
// 语义：role=combobox + aria-expanded/aria-controls/aria-activedescendant；
// 输入过滤 14 个目标（名称 / id / 安装状态 / 不可写原因）；选项 role=option；
// ↑↓ 移动高亮（跳过不可选项）、Enter 选中、Esc 先关浮层、点击选中；无匹配空态 + 清空。
// 未安装 / 静态标记不可写的目标诚实标注且不可选（aria-disabled + 不响应选择）。
// 注意：V4Drawer 在 document 捕获阶段拦截 Esc 关闭抽屉；本组件在挂载时注册同阶段
// 监听（子组件 effect 先于 V4Drawer 父组件 effect 注册），浮层打开时用
// stopImmediatePropagation 先消费 Esc，实现「Esc 先关浮层、再按才关抽屉」。
import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";

import type { AgentBindingTarget } from "@/lib/api/agent-bindings";
import { wiringTargetMeta } from "@/lib/agent-wiring";
import { agentTargetOptionLabel } from "./agent-binding-logic";

interface AgentTargetComboboxProps {
  targets: AgentBindingTarget[];
  value: string;
  disabled?: boolean;
  invalid?: boolean;
  describedBy?: string;
  inputId?: string;
  onChange: (agentId: string) => void;
}

function targetSelectable(target: AgentBindingTarget): boolean {
  if (!target.installed) return false;
  return wiringTargetMeta(target.agentId)?.disabled !== true;
}

function targetOptionLabel(target: AgentBindingTarget): string {
  const meta = wiringTargetMeta(target.agentId);
  if (meta?.disabled === true) {
    return `${target.label}（不可写：${meta.disabledReason?.trim() || "当前不支持安全写入"}）`;
  }
  if (!target.installed) {
    return `${target.label}（未检测到配置文件 · 不可选）`;
  }
  return agentTargetOptionLabel(target);
}

export function AgentTargetCombobox({
  targets,
  value,
  disabled = false,
  invalid = false,
  describedBy,
  inputId = "ag-form-agent",
  onChange,
}: AgentTargetComboboxProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const openRef = useRef(open);
  openRef.current = open;

  const selected = useMemo(
    () => targets.find((target) => target.agentId === value) ?? null,
    [targets, value],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return targets;
    return targets.filter((target) => {
      const meta = wiringTargetMeta(target.agentId);
      const haystack = [
        target.label,
        target.agentId,
        target.installed ? "已安装" : "未检测到配置文件",
        meta?.disabledReason ?? "",
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [targets, query]);

  const selectableIndexes = useMemo(
    () => filtered.map((target, index) => (targetSelectable(target) ? index : -1)).filter((index) => index >= 0),
    [filtered],
  );

  // 浮层打开 / 过滤词变化时，高亮落到第一个可选选项。
  useEffect(() => {
    setActiveIndex(selectableIndexes[0] ?? -1);
  }, [open, query, selectableIndexes]);

  // 挂载即注册 document 捕获 Esc（先于 V4Drawer 的同名监听注册）。
  useEffect(() => {
    const onDocumentKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !openRef.current) return;
      if (document.activeElement !== inputRef.current) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      setOpen(false);
      setQuery("");
    };
    document.addEventListener("keydown", onDocumentKeyDown, true);
    return () => document.removeEventListener("keydown", onDocumentKeyDown, true);
  }, []);

  const activeOption = activeIndex >= 0 ? filtered[activeIndex] ?? null : null;
  const activeOptionId = open && activeOption ? `ag-target-option-${activeOption.agentId}` : undefined;
  const listboxId = "ag-target-listbox";

  const closeList = () => {
    setOpen(false);
    setQuery("");
  };

  const selectOption = (target: AgentBindingTarget) => {
    if (!targetSelectable(target)) return;
    onChange(target.agentId);
    closeList();
    // 不主动 focus：鼠标点选项时 onMouseDown 已 preventDefault 阻止失焦，
    // 键盘 Enter 时焦点本就在输入框；额外 focus 反而会触发 onFocus 把浮层重新打开。
  };

  const moveActive = (delta: number) => {
    if (selectableIndexes.length === 0) return;
    const currentPos = selectableIndexes.indexOf(activeIndex);
    const base = currentPos >= 0 ? currentPos : 0;
    const nextPos = (base + delta + selectableIndexes.length) % selectableIndexes.length;
    setActiveIndex(selectableIndexes[nextPos]);
  };

  const handleInputKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (disabled) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setOpen(true);
      moveActive(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setOpen(true);
      moveActive(-1);
    } else if (event.key === "Enter") {
      if (open && activeOption && targetSelectable(activeOption)) {
        event.preventDefault();
        selectOption(activeOption);
      }
    }
    // Escape 由 document 捕获监听统一处理（见上），此处不重复。
  };

  const displayValue = open ? query : selected ? targetOptionLabel(selected) : query;

  return (
    <div className="ag-combobox" data-role="ag-form-agent-combobox">
      <input
        ref={inputRef}
        id={inputId}
        data-role="ag-form-agent"
        type="text"
        role="combobox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        aria-activedescendant={activeOptionId}
        aria-autocomplete="list"
        aria-label="选择 Agent 目标"
        aria-required="true"
        aria-invalid={invalid}
        aria-describedby={describedBy}
        disabled={disabled}
        value={displayValue}
        placeholder="搜索 Agent 名称 / ID，如 claude、codex"
        autoComplete="off"
        onFocus={() => {
          if (disabled) return;
          setOpen(true);
          setQuery("");
        }}
        onClick={() => {
          if (!disabled) setOpen(true);
        }}
        onChange={(event) => {
          setQuery(event.target.value);
          setOpen(true);
        }}
        onKeyDown={handleInputKeyDown}
        onBlur={() => {
          // 选项 onMouseDown preventDefault 会阻止失焦；点外部时关闭并还原已选文案。
          window.setTimeout(() => {
            setOpen(false);
            setQuery("");
          }, 0);
        }}
      />
      {open ? (
        <div className="ag-combobox-listbox" id={listboxId} role="listbox" aria-label="可绑定 Agent 目标">
          {filtered.length === 0 ? (
            <div className="ag-combobox-empty" data-role="ag-form-agent-empty">
              <span>没有匹配「{query}」的 Agent 目标</span>
              <button
                type="button"
                className="btn sm"
                data-role="ag-form-agent-clear"
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => {
                  setQuery("");
                  inputRef.current?.focus();
                }}
              >
                清除搜索
              </button>
            </div>
          ) : (
            filtered.map((target, index) => {
              const selectable = targetSelectable(target);
              const optionId = `ag-target-option-${target.agentId}`;
              const isActive = index === activeIndex;
              const isSelected = target.agentId === value;
              return (
                <div
                  key={target.agentId}
                  id={optionId}
                  role="option"
                  aria-selected={isSelected}
                  aria-disabled={!selectable}
                  data-agent-id={target.agentId}
                  data-selectable={selectable ? "true" : "false"}
                  className={`ag-combobox-option${isActive ? " is-active" : ""}${isSelected ? " is-selected" : ""}${
                    !selectable ? " is-disabled" : ""
                  }`}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => selectOption(target)}
                >
                  <span className="ag-combobox-option-label">{targetOptionLabel(target)}</span>
                  {!selectable ? (
                    <span className="ag-combobox-option-tag" data-role="ag-form-agent-unavailable">
                      不可选
                    </span>
                  ) : isSelected ? (
                    <span className="ag-combobox-option-tag is-selected-tag">已选</span>
                  ) : null}
                </div>
              );
            })
          )}
        </div>
      ) : null}
    </div>
  );
}
