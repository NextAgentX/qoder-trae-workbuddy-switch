/**
 * 配置与接入中心（W7）整页重做。
 *
 * 主分区：MCP 服务器 / Skills / 插件 三个真实管理功能（移植自 cc-switch）；
 * 旧有通用能力（项目配置、客户端接入、内容库、预设包）收进「通用能力」子分区，不丢失。
 */
import { useEffect, useRef, useState } from "react";

import { useV4Store } from "../../store";
import { PageHead } from "../../ui";
import {
  ConfigLibrarySection,
  ConfigPresetsSection,
  ConfigProjectSection,
} from "../policies/ConfigProfilePanels";
import { ConfigWiringPanel } from "../policies/ConfigWiringPanel";
import { McpCenterPanel } from "./mcp/McpCenterPanel";
import { PluginsCenterPanel } from "./plugins/PluginsCenterPanel";
import { SkillsCenterPanel } from "./skills/SkillsCenterPanel";

type MainTab = "mcp" | "skills" | "plugins" | "general";
type GeneralTab = "project" | "wiring" | "library" | "presets";

const MAIN_TABS: { id: MainTab; label: string }[] = [
  { id: "mcp", label: "MCP 服务器" },
  { id: "skills", label: "Skills" },
  { id: "plugins", label: "插件" },
  { id: "general", label: "通用能力" },
];

const GENERAL_TABS: { id: GeneralTab; label: string }[] = [
  { id: "project", label: "项目配置" },
  { id: "wiring", label: "客户端接入" },
  { id: "library", label: "内容库" },
  { id: "presets", label: "预设包" },
];

export function ConfigCenterPage() {
  const [mainTab, setMainTab] = useState<MainTab>("mcp");
  const [generalTab, setGeneralTab] = useState<GeneralTab>("project");
  const configHighlight = useV4Store((s) => s.configHighlight);
  const configTab = useV4Store((s) => s.v4Tabs.config);
  const appliedConfigTab = useRef<string | null>(null);

  // 概览 open-diff 跳入：切到「通用能力 → 客户端接入」，滚动并高亮接线面板，再清掉信号。
  useEffect(() => {
    if (configHighlight !== "wiring") return;
    setMainTab("general");
    setGeneralTab("wiring");

    let cancelled = false;
    let tries = 0;
    let clearTimer: ReturnType<typeof setTimeout> | undefined;

    const locate = () => {
      if (cancelled) return;
      const el = document.querySelector<HTMLElement>('[data-role="config-wiring-panel"]');
      if (el) {
        if (typeof el.scrollIntoView === "function") {
          try { el.scrollIntoView({ behavior: "smooth", block: "start" }); } catch { /* 忽略不支持的参数 */ }
        }
        el.setAttribute("data-highlight", "diff");
        const prevOutline = el.style.outline;
        el.style.outline = "3px solid var(--rhea-warning, #f59e0b)";
        clearTimer = setTimeout(() => {
          el.removeAttribute("data-highlight");
          el.style.outline = prevOutline;
          useV4Store.getState().set({ configHighlight: null });
        }, 4000);
      } else if (tries < 25) {
        tries += 1;
        setTimeout(locate, 80);
      } else {
        useV4Store.getState().set({ configHighlight: null });
      }
    };

    const startTimer = setTimeout(locate, 80);
    return () => {
      cancelled = true;
      clearTimeout(startTimer);
      if (clearTimer) clearTimeout(clearTimer);
    };
  }, [configHighlight]);

  /* 深链 / 命令面板：v4Tabs.config 一次性落位（mcp|skills|plugins|general，或 gen:<sub>）。
     与 configHighlight 共存：wiring 高亮优先，避免旧的 gen:project 把高亮目标覆盖掉。 */
  useEffect(() => {
    if (!configTab || appliedConfigTab.current === configTab) return;
    appliedConfigTab.current = configTab;
    if (configHighlight === "wiring" && configTab !== "gen:wiring") return;
    if (configTab === "mcp" || configTab === "skills" || configTab === "plugins") {
      setMainTab(configTab);
      return;
    }
    if (configTab.startsWith("gen:")) {
      const sub = configTab.slice(4);
      setMainTab("general");
      if (GENERAL_TABS.some((tab) => tab.id === sub)) setGeneralTab(sub as GeneralTab);
      return;
    }
    if (configTab.startsWith("p:")) setMainTab("general");
  }, [configTab, configHighlight]);

  return (
    <div className="stack" data-role="config-center-page">
      <PageHead
        title="配置与接入"
        subtitle="MCP 服务器、Skills、插件的本地目录管理与各客户端同步"
      />

      <div className="tabs" role="tablist" aria-label="配置分区">
        {MAIN_TABS.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={mainTab === tab.id}
            className={`tab ${mainTab === tab.id ? "on" : ""}`}
            onClick={() => setMainTab(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {mainTab === "mcp" ? <McpCenterPanel /> : null}
      {mainTab === "skills" ? <SkillsCenterPanel /> : null}
      {mainTab === "plugins" ? <PluginsCenterPanel /> : null}

      {mainTab === "general" ? (
        <div className="stack">
          <div className="tabs" role="tablist" aria-label="通用能力分区">
            {GENERAL_TABS.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={generalTab === tab.id}
                className={`tab ${generalTab === tab.id ? "on" : ""}`}
                onClick={() => setGeneralTab(tab.id)}
              >
                {tab.label}
              </button>
            ))}
          </div>
          {generalTab === "project" ? <ConfigProjectSection /> : null}
          {generalTab === "wiring" ? <ConfigWiringPanel /> : null}
          {generalTab === "library" ? <ConfigLibrarySection /> : null}
          {generalTab === "presets" ? <ConfigPresetsSection /> : null}
        </div>
      ) : null}
    </div>
  );
}
