// 适配层：把 cc-switch reader 依赖的后端接口对接到本项目的 agent-sessions API。
import { exportAgentSessionMarkdownDesktop } from "@/lib/api/agent-sessions";

/** cc-switch 侧的应用 id 联合类型；本项目 providerId 为宽松字符串。 */
export type AppId = string;

export const sessionsApi = {
  /**
   * 导出 Markdown：桌面端走后端「另存为」；用户取消返回 null；非桌面/命令不可用时降级为浏览器下载。
   */
  async exportMarkdown(name: string, content: string): Promise<string | null> {
    const result = await exportAgentSessionMarkdownDesktop({
      defaultName: name,
      content,
    });
    if (result.saved) return result.path ?? name;
    if (result.supported) return null;
    const blob = new Blob([content], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = name;
    anchor.style.display = "none";
    document.body.appendChild(anchor);
    anchor.click();
    document.body.removeChild(anchor);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    return name;
  },
};