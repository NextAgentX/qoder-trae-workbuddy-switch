// 工作流 B2 · 兼容入口：增强版 Markdown 渲染已拆分到 ./SessionMarkdown.tsx
// （GFM 表格 / 删除线 / 任务列表 / 嵌套列表 / 代码高亮 / 安全链接 / 图片）。
// 保留 MiniMarkdown 具名导出，避免既有引用与测试改动。

export { SessionMarkdown as MiniMarkdown } from "./SessionMarkdown";
export { SessionMarkdown } from "./SessionMarkdown";
export type { SessionMarkdownProps, SessionMarkdownImageContext } from "./SessionMarkdown";
