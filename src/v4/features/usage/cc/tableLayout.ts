// 用量表格布局 hooks（等价 cc-switch src/components/usage/usageTable.ts）：
// - useScrolledFromStart：横向滚动容器是否已向右滚过，决定 sticky 左列边缘阴影；
// - useElementWidth：ResizeObserver 量元素宽度，用于紧凑布局切换；
// 均用回调 ref，表格晚挂载 / 骨架后挂上也能接上监听。
import { useEffect, useLayoutEffect, useState } from "react";

/** 滚动容器是否已经往右滚过、左边有内容藏到固定列底下。 */
export function useScrolledFromStart<T extends HTMLElement>() {
  const [element, setElement] = useState<T | null>(null);
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    if (!element) return;
    const measure = () => setScrolled(Math.abs(element.scrollLeft) > 0);
    measure();
    element.addEventListener("scroll", measure, { passive: true });
    return () => element.removeEventListener("scroll", measure);
  }, [element]);
  return [setElement, scrolled] as const;
}

/** 元素宽度（ResizeObserver）；测量不到（jsdom）时返回 0。 */
export function useElementWidth<T extends HTMLElement>() {
  const [element, setElement] = useState<T | null>(null);
  const [width, setWidth] = useState(0);
  // 绘制前量：页面按宽度切紧凑布局，晚一帧会先闪一下宽布局。
  useLayoutEffect(() => {
    if (!element) return;
    const measure = () => setWidth(element.offsetWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [element]);
  return [setElement, width] as const;
}

/** 紧凑布局阈值（对齐 cc-switch UsageDashboard compact = 容器宽 < 720）。 */
export const COMPACT_WIDTH_THRESHOLD = 720;
