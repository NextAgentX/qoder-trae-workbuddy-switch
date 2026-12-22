// 用量总览 tab —— 分页纯逻辑（通用内存分页 / 服务端分页页码夹取）。
// 从 ./derive.ts 纯搬移拆分；符号仍由 ./derive barrel 统一 re-export。

export interface PageResult<T> {
  data: T[];
  total: number;
  page: number;
  pageSize: number;
  totalPages: number;
}

/** 通用内存分页（page 从 1 开始；越界自动夹到最后一页）。 */
export function paginate<T>(items: T[], page: number, pageSize: number): PageResult<T> {
  const size = Math.min(200, Math.max(1, Math.floor(pageSize) || 1));
  const total = items.length;
  const totalPages = Math.max(1, Math.ceil(total / size));
  const current = Math.min(Math.max(1, Math.floor(page) || 1), totalPages);
  const start = (current - 1) * size;
  return {
    data: items.slice(start, start + size),
    total,
    page: current,
    pageSize: size,
    totalPages,
  };
}

/** 服务端分页下把当前页夹到合法范围（total 变化后用）。 */
export function clampLogPage(page: number, total: number, pageSize: number): number {
  const totalPages = Math.max(1, Math.ceil(total / Math.max(1, pageSize)));
  return Math.min(Math.max(1, page), totalPages);
}
