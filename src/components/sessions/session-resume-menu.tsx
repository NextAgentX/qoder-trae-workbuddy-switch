/**
 * WS-26 / X2「终端一键续会话」—— 会话行的「复制恢复命令」菜单入口（只读）。
 *
 * ## 行为边界（硬约束）
 * - 只把 `claude --resume <id>` / `codex resume <id>` **复制到剪贴板**
 *   （复用 `@/lib/clipboard` 的 `copyText`，成功 / 失败提示都在那里）；
 * - **不自动执行、不代开终端、不新增 invoke/IPC、不新增模型调用**；
 * - 客户端无法判定（未知 / 缺失）时 `resolveSessionResume` 返回 `null`，
 *   本组件直接渲染 `null` —— 不摆假控件（判定依据见 `@/lib/session-resume.ts` 头注释）。
 *
 * 入口放在既有会话行 / 操作区（`SessionGraphSheet` 副本行、`SessionGroupActions` 成员卡），
 * 样式与可访问性沿用账号卡「更多」菜单（Radix DropdownMenu + 图标按钮 aria-label）。
 */
import { Terminal } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { copyText } from "@/lib/clipboard";
import { useT } from "@/lib/i18n";
import { resolveSessionResume, type ResumeClient } from "@/lib/session-resume";

export interface SessionResumeMenuProps {
  /** 只读会话索引里的会话 id（原样进命令文本，不做转义）。 */
  sessionId: string;
  /** 会话行上的原始客户端标识；无法识别时组件不渲染（fail-closed，不猜）。 */
  client?: unknown;
  /** 嵌入紧凑行操作区时使用更小的触发器（与账号卡更多菜单同一口径）。 */
  compact?: boolean;
}

/** 客户端规范 id → 展示名词条键（品牌名在两种语言下均保持原文，仍走词表）。 */
function clientLabelKey(client: ResumeClient): "sessions.resume.claudeCode" | "sessions.resume.codex" {
  return client === "claude-code" ? "sessions.resume.claudeCode" : "sessions.resume.codex";
}

export function SessionResumeMenu({ sessionId, client, compact = false }: SessionResumeMenuProps) {
  const t = useT();
  const resume = resolveSessionResume({ sessionId, client });
  // 未知 / 缺失客户端 ⇒ 不渲染入口（无数据不渲染，§3.4 规则 1）。
  if (!resume) return null;

  const clientName = t(clientLabelKey(resume.client));
  const itemLabel = t("sessions.resume.copyCommand", { client: clientName });

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className={compact ? "!size-7 !px-0" : undefined}
          aria-label={t("sessions.resume.menuAria", { client: clientName, id: sessionId })}
          title={t("sessions.resume.menuTitle", { client: clientName })}
        >
          <Terminal className="size-4" aria-hidden="true" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-60">
        <DropdownMenuItem
          data-session-resume-item="true"
          onSelect={() => void copyText(resume.command, t("sessions.resume.copied", { client: clientName }))}
        >
          <Terminal className="size-4" aria-hidden="true" />
          {itemLabel}
        </DropdownMenuItem>
        <p className="px-2 py-1.5 text-[11px] leading-4 text-muted-foreground" data-session-resume-note>
          {t("sessions.resume.note")}
        </p>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
