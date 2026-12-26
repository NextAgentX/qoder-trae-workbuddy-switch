// 只走 WebView 剪贴板：cc-switch 原生命令 `copy_text_to_clipboard` 在本项目后端不存在，
// 本项目的等价实现也是 `navigator.clipboard.writeText`（见 `@/lib/clipboard` 的 copyText）。
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch (error) {
    throw error instanceof Error ? error : new Error(String(error));
  }
}
