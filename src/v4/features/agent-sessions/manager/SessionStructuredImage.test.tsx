// @vitest-environment jsdom
// 工作流 B2 · 结构化图片按需加载 + 灯箱交互单测。
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  getAgentSessionImage: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  getAgentSessionImage: apiMocks.getAgentSessionImage,
}));

import { SessionStructuredImage } from "./SessionStructuredImage";

const image = {
  source: { kind: "local_file" as const, path: "C:/tmp/a.png" },
  mediaType: "image/png",
  size: 10,
};

describe("SessionStructuredImage", () => {
  beforeEach(() => {
    apiMocks.getAgentSessionImage.mockReset();
  });
  afterEach(() => cleanup());

  it("进入视口后调用后端取 dataUrl 并渲染缩略图", async () => {
    apiMocks.getAgentSessionImage.mockResolvedValue({
      ok: true,
      dataUrl: "data:image/png;base64,AAAA",
      mediaType: "image/png",
      size: 10,
    });
    render(<SessionStructuredImage providerId="claude" sourcePath="C:/x.jsonl" image={image} alt="截图" />);
    await waitFor(() => expect(apiMocks.getAgentSessionImage).toHaveBeenCalledTimes(1));
    const img = await screen.findByRole("img", { name: "截图" });
    expect(img.getAttribute("src")).toBe("data:image/png;base64,AAAA");
  });

  it("点击缩略图打开灯箱，Esc 关闭", async () => {
    apiMocks.getAgentSessionImage.mockResolvedValue({
      ok: true,
      dataUrl: "data:image/png;base64,AAAA",
    });
    render(<SessionStructuredImage providerId="claude" sourcePath="C:/x.jsonl" image={image} alt="截图" />);
    const thumb = await screen.findByRole("button", { name: "查看大图：截图" });
    fireEvent.click(thumb);
    expect(await screen.findByRole("dialog")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("加载失败的本地图片降级为可复制路径 chip", async () => {
    apiMocks.getAgentSessionImage.mockResolvedValue({ ok: false, error: "文件不存在" });
    render(<SessionStructuredImage providerId="claude" sourcePath="C:/x.jsonl" image={image} />);
    await waitFor(() => expect(screen.getByText(/a\.png/)).toBeTruthy());
  });
});
