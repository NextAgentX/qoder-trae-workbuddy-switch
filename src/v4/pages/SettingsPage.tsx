import { useShallow } from "zustand/react/shallow";
import { useState } from "react";
import { toast } from "sonner";

import { PageHead } from "../ui";
import { useV4Store } from "../store";

export function SettingsPage() {
  const store = useV4Store(useShallow((s) => ({
    theme: s.theme, sidebarCollapsed: s.sidebarCollapsed, companion: s.companion,
    readonly: s.readonly, addAudit: s.addAudit, set: s.set,
  })));
  const [prefs, setPrefs] = useState({ compact: false, autoStart: true, autoUpdate: true, tray: true });
  const [backupExported, setBackupExported] = useState(false);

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
    <>
      <PageHead
        eyebrow="系统"
        title="全局设置"
        subtitle="设置只保留应用级项；平台与项目配置回到所属功能页，由页内平台分类与继承条显示生效来源。"
        actions={<span className="chip outline">应用级 · 对全部平台生效</span>}
      />
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head"><h3>外观</h3></div>
          <div className="kv"><span className="k">主题</span><span className="v"><button type="button" className="btn sm" data-act="toggle-theme" onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}>{store.theme === "dark" ? "深色" : "浅色"} · 点击切换</button></span></div>
          <div className="kv"><span className="k">界面语言</span><span className="v">简体中文</span></div>
          {prefRow("compact", "紧凑模式", "缩小间距与行高，一屏显示更多信息")}
          <div className="kv"><span className="k">左侧导航</span><span className="v"><button type="button" className="btn sm" data-write="" data-act="toggle-sidebar" onClick={() => { if (guard()) store.set({ sidebarCollapsed: !store.sidebarCollapsed }); }}>{store.sidebarCollapsed ? "展开侧栏" : "折叠为图标栏"}</button></span></div>
          {prefRow("companion", "桌面悬浮窗", "显示网关状态 / 今日请求 / 临期积分的小卡片")}
        </section>
        <section className="card">
          <div className="card-head"><h3>启动与更新</h3></div>
          {prefRow("autoStart", "开机自启", "登录系统后自动启动网关与托盘")}
          {prefRow("autoUpdate", "自动检查更新", "只检查并提示，不静默安装")}
          {prefRow("tray", "最小化到托盘", "关闭主窗口时保留后台网关")}
        </section>
        <section className="card">
          <div className="card-head"><h3>平台 / 项目配置设置去哪了</h3><span className="card-sub">从「设置里翻」改为「在对象旁边改」；平台不再是顶栏全局上下文</span></div>
          <div className="kv"><span className="k">账号与登录</span><span className="v">账号页（页内平台筛选 / 分组）· 操作旁</span></div>
          <div className="kv"><span className="k">签到与积分</span><span className="v">概览行动 + 账号页 + 自动化页内平台 tab</span></div>
          <div className="kv"><span className="k">网关 / 路由 / 中间件</span><span className="v">网关 · 路由（全局统一，平台差异用规则条件）</span></div>
          <div className="kv"><span className="k">项目配置（.buddy/profile.json）</span><span className="v">配置与接入 › 通用能力 › 项目配置</span></div>
          <div className="kv"><span className="k">客户端接入 / 内容库 / 预设包</span><span className="v">配置与接入 › 通用能力</span></div>
          <div className="kv"><span className="k">平台专属配置</span><span className="v">配置与接入 › 页内平台 tab（WorkBuddy / Trae / Qoder）</span></div>
          <div className="kv"><span className="k">通知渠道 / 自动化</span><span className="v">自动化 › 平台 tab（WorkBuddy 通知中心）+ 通用能力（规则 / 运行历史）</span></div>
          <div className="kv"><span className="k">平台诊断 / 日志 / 存储</span><span className="v">隐私与安全 › 页内平台分组（只列有能力的平台）</span></div>
          <div className="kv"><span className="k">边界说明</span><span className="v"><button type="button" className="btn sm ghost" data-act="open-axes" onClick={() => store.set({ drawer: { type: "axes" } })}>平台、配置与扩展有什么区别？</button></span></div>
        </section>
        <section className="card" data-role="settings-plugins">
          <div className="card-head"><h3>平台功能插件</h3><span className="card-sub">功能归平台插件，对象与权限归内核；页内分类，不再全局切换</span><span className="grow" /><button type="button" className="btn sm ghost" data-act="open-design-notes" onClick={() => store.set({ drawer: { type: "design-notes" } })}>查看边界</button></div>
          <div className="kv"><span className="k">WorkBuddy 平台插件</span><span className="v"><span className="chip ok">已注册</span>17 项 · 配置与接入 / 自动化 / 隐私与安全页内平台 tab</span></div>
          <div className="kv"><span className="k">Trae 平台插件</span><span className="v"><span className="chip ok">已注册</span>10 项 · 配置与接入 / 自动化 / 隐私与安全页内平台 tab</span></div>
          <div className="kv"><span className="k">Qoder 平台插件</span><span className="v"><span className="chip ok">已注册</span>6 项 · 配置与接入 / 自动化（无隐私分区，不出现占位）</span></div>
          <div className="kv"><span className="k">豆包（外部平台）</span><span className="v"><span className="chip warn">未注册</span>不进入配置 / 自动化 / 隐私平台 tab；只在账号与额度聚合显示</span></div>
          <div className="v4-note" style={{ padding: "8px 0 0" }}>平台插件不持有凭据、不直接操作账号库；内部型平台插件只经宿主代理访问 API，外部插件不能注入任意 UI。平台筛选只作用于所在功能页，不接管整个目的地。</div>
        </section>
        <section className="card">
          <div className="card-head"><h3>备份与关于</h3><span className={`chip ${backupExported ? "ok" : ""}`}>{backupExported ? "已导出备份" : "加密备份就绪"}</span></div>
          <div className="kv"><span className="k">加密备份</span><span className="v"><span className="plugin-foot"><button type="button" className="btn sm" data-write="" data-act="export-backup" onClick={() => { if (guard()) { setBackupExported(true); store.addAudit("诊断", "导出加密备份 .buddy-backup", "成功"); toast("已导出加密备份 .buddy-backup（PBKDF2 + AES-256-GCM）"); } }}>导出 .buddy-backup</button><button type="button" className="btn sm" data-write="" data-act="open-backup-import" onClick={() => { if (guard()) toast("选择 .buddy-backup 文件：先预览变更，再事务导入"); }}>导入备份…</button></span></span></div>
          <div className="kv"><span className="k">版本</span><span className="v">v2026.12.18 · 原型 v4</span></div>
          <div className="kv"><span className="k">设计稿</span><span className="v">docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md</span></div>
        </section>
      </div>
    </>
  );
}
