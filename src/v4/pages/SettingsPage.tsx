import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/api";
import { IFDIAN_URL } from "@/lib/donate";
import { RealSettingsPage } from "../RealPages";
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { Coffee } from "lucide-react";
import { toast } from "sonner";

import { PageHead } from "../ui";
import { useV4Store } from "../store";
import { useAccountsStore } from "@/stores/accounts";
import { setLocale, useLocale } from "@/lib/i18n";
import { DonateDialog } from "@/components/donate-dialog";
import { FusionLanguageSwitcher } from "../features/fusion/i18n/FusionLanguageSwitcher";
import { AutoCheckUpdateRow, UpdateCheckRow } from "../features/updates/UpdateSettingsRows";
import { DemoBadge } from "../features/shared/DemoBadge";
import "./v4-owned-pages.css";

function SettingsDemoPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    theme: s.theme, sidebarCollapsed: s.sidebarCollapsed, companion: s.companion,
    readonly: s.readonly, addAudit: s.addAudit, set: s.set,
  })));
  const appVersion = useAccountsStore((s) => s.status?.version ?? s.global.status?.version ?? "");
  const [prefs, setPrefs] = useState({ compact: false, autoStart: true, tray: true });
  const [backupExported, setBackupExported] = useState(false);
  const [donateOpen, setDonateOpen] = useState(false);
  const locale = useLocale();

  const guard = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };
  const prefOn = (key: string) => key === "companion" ? store.companion : Boolean(prefs[key as keyof typeof prefs]);
  const togglePref = (key: string, label: string) => {
    if (!guard()) return;
    if (key === "companion") {
      store.set({ companion: !store.companion });
    } else {
      setPrefs((p) => ({ ...p, [key]: !p[key as keyof typeof p] }));
    }
    store.addAudit("设置", `${prefOn(key) ? "关闭" : "开启"} ${label}`, "成功");
  };
  const prefRow = (key: string, label: string, desc: string) => (
    <div className="kv" key={key}>
      <span className="k">{label}<div className="tiny" style={{ fontWeight: 400 }}>{desc}</div></span>
      <span className="v"><button type="button" className={`switch ${prefOn(key) ? "on" : ""}`} data-write="" data-act={`pref-toggle|${key}`} role="switch" aria-label={`切换 ${label}`} aria-checked={prefOn(key)} onClick={() => togglePref(key, label)} /></span>
    </div>
  );

  return (
    <div data-role="settings-page">
      <PageHead
        eyebrow="系统"
        title="全局设置"
        subtitle="管理外观、启动等应用级偏好。"
        actions={<span className="chip outline">应用级 · 对全部 Agent 生效</span>}
      />
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head"><h3>外观</h3></div>
          <div className="kv"><span className="k">主题</span><span className="v"><button type="button" className="btn sm" data-act="toggle-theme" onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}>{store.theme === "dark" ? "深色" : "浅色"} · 点击切换</button></span></div>
          <div className="kv"><span className="k">界面语言</span><span className="v" style={{ display: "inline-flex", alignItems: "center", gap: 8 }}><button type="button" className={`btn sm ${locale === "zh" ? "primary" : ""}`} data-act="language-zh" aria-pressed={locale === "zh"} onClick={() => setLocale("zh")}>简体中文</button><button type="button" className={`btn sm ${locale === "en" ? "primary" : ""}`} data-act="language-en" aria-pressed={locale === "en"} onClick={() => setLocale("en")}>English</button><FusionLanguageSwitcher /></span></div>
          {prefRow("compact", "紧凑模式", "缩小间距与行高，一屏显示更多信息")}
          <div className="kv"><span className="k">左侧导航</span><span className="v"><button type="button" className="btn sm" data-write="" data-act="toggle-sidebar" onClick={() => { if (guard()) store.set({ sidebarCollapsed: !store.sidebarCollapsed }); }}>{store.sidebarCollapsed ? "展开侧栏" : "折叠为图标栏"}</button></span></div>
          {prefRow("companion", "桌面悬浮窗", "显示网关状态 / 今日请求 / 临期积分的小卡片")}
          <div className="v4-note" style={{ padding: "8px 0 0" }}>Agent 插件与功能插件的开关统一在「扩展」页，这里只保留应用级外观偏好。</div>
        </section>
        <section className="card">
          <div className="card-head"><h3>启动与更新</h3><DemoBadge /></div>
          {prefRow("autoStart", "开机自启", "登录系统后自动启动网关与托盘")}
          <AutoCheckUpdateRow />
          {prefRow("tray", "最小化到托盘", "关闭主窗口时保留后台网关")}
        </section>
        <section className="card">
          <div className="card-head"><h3>配置与扩展去哪了？</h3><span className="card-sub">从「设置里翻」改为「在对象旁边改」；Agent 不是顶栏全局上下文</span></div>
          <div className="kv"><span className="k">账号与登录</span><span className="v">账号页（Agent 筛选 / 分组）· 操作旁</span></div>
          <div className="kv"><span className="k">签到与积分</span><span className="v">概览行动 + 账号页 + 自动化 › Agent 分区</span></div>
          <div className="kv"><span className="k">网关 / 路由 / 中间件</span><span className="v">网关 · 路由（全局统一，Agent 差异用规则条件）</span></div>
          <div className="kv"><span className="k">项目配置（.buddy/profile.json）</span><span className="v">配置与接入 › 通用能力 › 项目配置</span></div>
          <div className="kv"><span className="k">客户端接入 / 内容库 / 预设包</span><span className="v">配置与接入 › 通用能力</span></div>
          <div className="kv"><span className="k">Agent 专属配置</span><span className="v">配置与接入 › 顶部 Agent 选择（WorkBuddy / Trae / Qoder）</span></div>
          <div className="kv"><span className="k">通知渠道 / 自动化</span><span className="v">自动化 › 通用能力（规则 / 通知渠道 / 运行历史）+ Agent 分区</span></div>
          <div className="kv"><span className="k">隐私诊断 / 日志 / 存储</span><span className="v">隐私与安全 › Agent 分区（只列有诊断 / 日志的 Agent）</span></div>
          <div className="kv"><span className="k">危险操作</span><span className="v">隐私与安全 › 通用能力 › 危险操作 <button type="button" className="btn sm" data-act="nav|trust-danger" onClick={() => { const st = useV4Store.getState(); st.set({ v4Tabs: { ...st.v4Tabs, trust: "gen:danger" } }); navigate("/v4/trust"); }}>前往安全页</button></span></div>
          <div className="kv"><span className="k">插件开关</span><span className="v">扩展页（20 个 Agent 插件 + 功能插件）</span></div>
          <div className="kv"><span className="k">边界说明</span><span className="v"><button type="button" className="btn sm ghost" data-act="open-axes" onClick={() => store.set({ drawer: { type: "axes" } })}>Agent、配置与扩展有什么区别？</button></span></div>
        </section>
        <section className="card" data-role="settings-plugins">
          <div className="card-head"><h3>Agent 插件与功能插件</h3><span className="card-sub">开关统一在「扩展」页</span><span className="grow" /><button type="button" className="btn sm ghost" data-act="open-design-notes" onClick={() => store.set({ drawer: { type: "design-notes" } })}>查看边界</button></div>
          <div className="kv"><span className="k">Agent 插件（20 个）</span><span className="v">WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊 等，按功能集贡献账号、配置、自动化与隐私分区 <button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>前往扩展页</button></span></div>
          <div className="kv"><span className="k">功能插件</span><span className="v">扩展网关与自动化能力；第三方插件先审阅权限再授权</span></div>
          <div className="v4-note" style={{ padding: "8px 0 0" }}>插件开关、权限与启停都在「扩展」页；设置页只保留应用级偏好。关闭 Agent 插件不会删除账号、配置、Key 或历史记录。</div>
        </section>
        <section className="card" data-role="settings-donate">
          <div className="card-head"><h3>支持 Buddy Switch</h3><span className="chip outline">自愿支持</span></div>
          <div className="tiny" style={{ lineHeight: 1.65 }}>如果本工具帮你节省了时间，欢迎扫码或通过爱发电请作者喝杯饮料；不打赏也完全不影响使用。</div>
          <div className="plugin-foot" style={{ marginTop: 10 }}>
            <button type="button" className="btn sm primary" data-act="open-donate" onClick={() => setDonateOpen(true)}>
              <Coffee aria-hidden="true" />
              请作者喝杯饮料
            </button>
            <a className="btn sm" href={IFDIAN_URL} target="_blank" rel="noreferrer">前往爱发电支持</a>
          </div>
          <DonateDialog open={donateOpen} onOpenChange={setDonateOpen} />
        </section>
        <section className="card">
          <div className="card-head"><h3>备份与关于</h3><DemoBadge /><span className={`chip ${backupExported ? "ok" : ""}`}>{backupExported ? "已导出备份" : "加密备份就绪"}</span></div>
          <div className="kv"><span className="k">加密备份</span><span className="v"><span className="plugin-foot"><button type="button" className="btn sm" data-write="" data-act="export-backup" onClick={() => { if (guard()) { setBackupExported(true); store.addAudit("诊断", "导出加密备份 .buddy-backup", "成功"); toast("已导出加密备份 .buddy-backup（PBKDF2 + AES-256-GCM）"); } }}>导出 .buddy-backup</button><button type="button" className="btn sm" data-write="" data-act="open-backup-import" onClick={() => { if (guard()) toast("选择 .buddy-backup 文件：先预览变更，再事务导入"); }}>导入备份…</button></span></span></div>
          <div className="kv"><span className="k">版本</span><span className="v">{appVersion ? `v${appVersion}` : "版本读取中"}</span></div>
          <UpdateCheckRow />
          <div className="kv"><span className="k">设计稿</span><span className="v">docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md</span></div>
        </section>
      </div>
    </div>
  );
}

export function SettingsPage() {
  return api.isDemoMode() ? <SettingsDemoPage /> : <RealSettingsPage />;
}
