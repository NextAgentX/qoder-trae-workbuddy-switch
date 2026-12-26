// 工作流 B3 · 阅读器页内查找与 j/k 导航的纯逻辑（对照 cc-switch reader/SessionReader.tsx
// 中 findSearchHits / findMatchPositionForMessage / isEditableTarget 的等价能力）。
// 本仓阅读器按消息（reader-msg-{index}）渲染，因此命中粒度为消息内字符区间；
// 高亮由 SessionMarkdown 的 highlight 属性负责，滚动定位由 SessionReader 执行。

import type { NormalizedMessage } from "../blocks";

export interface ReaderFindMatch {
  /** 命中所在消息在 messages 数组中的下标。 */
  messageIndex: number;
  /** 在该消息可搜索文本中的起止偏移（UTF-16 码元，与 String.indexOf 一致）。 */
  start: number;
  end: number;
}

/** 汇总一条消息中可被页内查找匹配的文本：正文 + 文本/思考/工具块的可见文本。 */
export function messageSearchableText(message: NormalizedMessage): string {
  const parts: string[] = [];
  if (message.text) parts.push(message.text);
  for (const block of message.blocks ?? []) {
    if (block.kind === "text" || block.kind === "thinking" || block.kind === "tool_result") {
      if (block.text) parts.push(block.text);
    } else if (block.kind === "tool_call") {
      if (block.inputText) parts.push(block.inputText);
      if (block.title) parts.push(block.title);
    }
  }
  return parts.join("\n");
}

/** 大小写不敏感、非重叠地在已加载消息中收集全部命中（按消息顺序、位置顺序）。 */
export function findReaderMatches(
  messages: readonly NormalizedMessage[],
  query: string,
): ReaderFindMatch[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [];
  const matches: ReaderFindMatch[] = [];
  messages.forEach((message, messageIndex) => {
    const haystack = messageSearchableText(message).toLowerCase();
    if (!haystack) return;
    let at = haystack.indexOf(needle);
    while (at >= 0) {
      matches.push({ messageIndex, start: at, end: at + needle.length });
      at = haystack.indexOf(needle, at + needle.length);
    }
  });
  return matches;
}

/**
 * 从正文搜索结果进入阅读器时，把全局查找序号（1 起）定位到目标消息上的命中：
 * 优先该消息内第一处；该消息无命中时取其后第一条命中；再没有则返回 1。
 */
export function findMatchPositionForMessage(
  matches: readonly ReaderFindMatch[],
  messageIndex: number,
): number {
  if (matches.length === 0) return 1;
  const exact = matches.findIndex((m) => m.messageIndex === messageIndex);
  if (exact >= 0) return exact + 1;
  const after = matches.findIndex((m) => m.messageIndex > messageIndex);
  if (after >= 0) return after + 1;
  return 1;
}

/** j/k 在消息之间移动：j 下一条、k 上一条；越界返回 null（调用方不 preventDefault）。 */
export function nextMessageIndex(
  current: number,
  total: number,
  direction: 1 | -1,
): number | null {
  if (total <= 0) return null;
  const next = current + direction;
  if (next < 0 || next >= total) return null;
  return next;
}

/** 输入控件 / 菜单 / 对话框聚焦时不响应 j/k（与 cc-switch isEditableTarget 同口径）。 */
export function isEditableTarget(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element || typeof element.closest !== "function") return false;
  return Boolean(
    element.closest(
      'input, textarea, select, [contenteditable="true"], [role="menu"], [role="dialog"], [role="alertdialog"]',
    ),
  );
}

/**
 * j/k 导航的输入守卫：输入控件 / 菜单 / 非阅读器自身的模态对话框聚焦时不响应。
 * 阅读器根节点本身带 role="dialog"（全屏覆盖层），需要排除，否则 j/k 永远被挡。
 */
export function isReaderNavigationTarget(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element || typeof element.closest !== "function") return false;
  if (element.closest('input, textarea, select, [contenteditable="true"], [role="menu"]')) {
    return true;
  }
  const dialog = element.closest('[role="dialog"], [role="alertdialog"]');
  return Boolean(dialog && !dialog.classList.contains("sm-reader-overlay"));
}

/** 从滚动容器位置推断当前可见消息下标（最后一个顶部越过视口上沿的消息）。 */
export function currentMessageIndexFromScroll(
  container: HTMLElement,
  total: number,
): number {
  if (total <= 0) return 0;
  const containerTop = container.scrollTop;
  let current = 0;
  for (let i = 0; i < total; i += 1) {
    const el = document.getElementById(`reader-msg-${i}`);
    if (!el) continue;
    if (el.offsetTop - container.offsetTop - 80 <= containerTop) current = i;
  }
  return current;
}
