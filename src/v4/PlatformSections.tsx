import { useShallow } from "zustand/react/shallow";
import { useState, type ReactNode } from "react";
import { toast } from "sonner";

import { Icon } from "./ui";
import { useV4Store } from "./store";
import { useV4AccountsShared as useV4Accounts } from "./useAccountsData";
import { DemoBadge } from "./features/shared/DemoBadge";

function useV4Set() {
  const s = useV4Store(useShallow((x) => ({
    v4Settings: x.v4Settings, set: x.set, addAudit: x.addAudit, readonly: x.readonly, anno: x.anno,
    notifyChannels: x.notifyChannels, maskOn: x.maskOn, mcpServers: x.mcpServers,
  })));
  const get = (key: string) => !!s.v4Settings[key];
  const val = (key: string) => String(s.v4Settings[key] ?? "");
  const guard = () => {
    if (s.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };
  const toggle = (key: string, label: string) => {
    if (!guard()) return;
    const next = !get(key);
    s.set({ v4Settings: { ...s.v4Settings, [key]: next } });
    s.addAudit(label, `${next ? "启用" : "关闭"} ${label}`, "成功");
    toast(`${label}已${next ? "启用" : "关闭"}`);
  };
  const save = (key: string, value: string, label: string) => {
    if (!guard()) return;
    s.set({ v4Settings: { ...s.v4Settings, [key]: value } });
    s.addAudit(label, `保存配置 ${key} = ${value}`, "成功");
    toast(`已保存：${label}`);
  };
  const toastAction = (msg: string) => {
    if (!guard()) return;
    s.addAudit("插件", msg, "成功");
    toast(msg);
  };
  return { ...s, get, val, guard, toggle, save, toastAction };
}

function PSwitch({ k, label, desc }: { k: string; label: string; desc: string }) {
  const ctx = useV4Set();
  const on = ctx.get(k);
  return (
    <div className="v4-field" data-setting={k}>
      <div style={{ display: "flex", alignItems: "flex-start", gap: 12 }}>
        <div style={{ flex: 1, minWidth: 0 }}><div className="v4-label">{label}</div><div className="v4-help">{desc}</div></div>
        <button
          type="button"
          className={`switch ${on ? "on" : ""}`}
          role="switch"
          aria-checked={on}
          aria-label={label}
          data-write=""
          data-act={`v4-toggle|${k}`}
          onClick={() => ctx.toggle(k, label)}
        />
      </div>
    </div>
  );
}

function PField({ k, label, desc, placeholder }: { k: string; label: string; desc: string; placeholder?: string }) {
  const ctx = useV4Set();
  const [value, setValue] = useState(ctx.val(k));
  return (
    <div className="v4-field" data-setting={k}>
      <label className="v4-label" htmlFor={`v4-${k}`}>{label}</label>
      <div className="v4-help">{desc}</div>
      <div className="v4-input-row">
        <input id={`v4-${k}`} data-v4-input={k} value={value} placeholder={placeholder ?? ""} onChange={(e) => setValue(e.target.value)} />
        <button type="button" className="btn sm" data-write="" data-act={`v4-save|${k}`} onClick={() => ctx.save(k, value, label)}><Icon name="check" size={12} /> 保存</button>
      </div>
    </div>
  );
}

function wbAccount() {
  const { accounts } = useV4Accounts();
  const cn = accounts.find((a) => a.scope === "wb-cn" && a.current) ?? accounts.find((a) => a.scope === "wb-cn");
  const gl = accounts.find((a) => a.scope === "wb-global" && a.current) ?? accounts.find((a) => a.scope === "wb-global");
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>账号库与切换</h3><span className="chip ok">内核托管</span></div>
        <PField k="wbAccountPath" label="账号库路径" desc="插件只声明路径字段，读写与凭据仍归内核账号库。" placeholder="~/.buddy-switch/accounts" />
        <PSwitch k="wbSwitchConfirm" label="切号前存活确认" desc="刷新凭据 → 上游 200 存活 → 登录态生效，三步通过后才提交默认账号。" />
        <PSwitch k="wbAutoFallback" label="失败自动换行" desc="当前账号 429 / 失效时自动切到下一个健康账号，事务写入审计。" />
        <div className="v4-note">覆盖 WorkBuddy 插件 17 项功能中的账号库与切换行为。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>版本账号管理</h3><span className="chip outline">VersionAccounts</span></div>
        <div className="kv"><span className="k">国内版</span><span className="v">{cn ? cn.name : "jackey@example.com"} <span className="chip ok">当前</span></span></div>
        <div className="kv"><span className="k">国际版</span><span className="v">{gl ? gl.name : "jackey-global@example.com"} <span className="chip">{gl?.current ? "当前" : "已保存"}</span></span></div>
        <div className="kv"><span className="k">隔离规则</span><span className="v">国内版 / 国际版账号库互不混用</span></div>
        <div className="v4-note">账号库与凭据归内核；Agent 插件只贡献账号设置界面与字段声明。</div>
      </section>
    </div>
  );
}

function wbClient() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>客户端检测</h3><span className="chip ok">已检测</span></div>
        <div className="kv"><span className="k">安装</span><span className="v">已安装 · v3.8.2 <span className="chip ok">运行中</span></span></div>
        <div className="kv"><span className="k">可执行文件</span><span className="v mono">C:\Program Files\WorkBuddy\WorkBuddy.exe</span></div>
        <div className="kv"><span className="k">数据目录</span><span className="v mono">%APPDATA%\WorkBuddy</span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>外部 Agent 会话监听</h3><span className={`chip ${ctx.get("wbAgentWatch") ? "ok" : ""}`}>{useV4Set().get("wbAgentWatch") ? "监听中" : "已关闭"}</span></div>
        <PSwitch k="wbAgentWatch" label="监听 Agent 会话" desc="只读发现外部 Agent 会话并接入「会话」页；不写客户端文件。" />
        <div className="v4-note">会话事件进入连续性视图，是否续跑仍由内核按客户端能力 fail-closed 判定。</div>
      </section>
    </div>
  );
}

function wbCli() {
  const ctx = useV4Set();
  const mode = String(ctx.v4Settings.wbCliMode ?? "env");
  return (
    <section className="card">
      <div className="card-head"><h3>CodeBuddy CLI 接入方式</h3><span className="chip outline">环境变量 / 配置文件</span></div>
      <div style={{ padding: "12px 14px" }} className="v4-radio-grid">
        <button type="button" className="v4-radio" aria-pressed={mode === "env"} data-write="" data-act="v4-cli-mode|env" onClick={() => ctx.save("wbCliMode", "env", "CLI 接入方式")}><b>环境变量模式（推荐）</b><small>通过 <span className="mono">CODEBUDDY_BASE_URL</span> 指向本机网关，不修改已有配置文件。</small></button>
        <button type="button" className="v4-radio" aria-pressed={mode === "file"} data-write="" data-act="v4-cli-mode|file" onClick={() => ctx.save("wbCliMode", "file", "CLI 接入方式")}><b>配置文件模式</b><small>写入受管配置块并做回读校验；保留外部条目与注释。</small></button>
      </div>
      <div style={{ padding: "0 14px 14px" }}>
        <div className="v4-code">{`$env:CODEBUDDY_BASE_URL="http://127.0.0.1:57892"; $env:CODEBUDDY_API_KEY="bs_live_••••"\ncodebuddy --help`}</div>
        <div className="plugin-foot" style={{ marginTop: 10 }}>
          <button type="button" className="btn sm" data-write="" data-act="v4-copy-cli" onClick={() => { try { void navigator.clipboard?.writeText('$env:CODEBUDDY_BASE_URL="http://127.0.0.1:57892"').catch(() => {}); } catch { /* ignore */ } ctx.toastAction("已复制 CLI 环境变量命令"); }}><Icon name="copy" size={12} /> 复制命令</button>
          <button type="button" className="btn sm" data-write="" data-act="v4-test-cli" onClick={() => ctx.toastAction("CLI 测通：HTTP 200 · 网关可达")}>测通</button>
          <span className="tiny">当前：{mode === "env" ? "环境变量模式" : "配置文件模式"}</span>
        </div>
      </div>
    </section>
  );
}

function wbSchedule() {
  const ctx = useV4Set();
  const tasks: [string, string, string, string][] = [
    ["wbTaskCheckin", "自动签到", "每日 08:30 · 随机延迟 0–10 分钟", "08:30"],
    ["wbTaskTravel", "自动旅行", "每日 09:00 · 仅在当前账号启用", "09:00"],
    ["wbTaskRotate", "自动轮换", "每 30 分钟检查 · 冷却 30 分钟", "每 30m"],
    ["wbTaskCredits", "积分领取", "每日 10:00 · 跳过今日已领取", "10:00"],
    ["wbTaskDigest", "每日摘要", "每日 21:00 · 推送到通知中心", "21:00"],
  ];
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>定时任务 · 5 类</h3><span className="card-sub">本地排程 · 失败不重试超过 1 次</span><span className="grow" /><button type="button" className="btn sm primary" data-write="" data-act="v4-run|schedule" onClick={() => ctx.toastAction("定时任务已立即运行 · 写入审计")}><Icon name="play" size={12} /> 立即运行</button></div>
        {tasks.map(([k, n, d, tm]) => (
          <div className="v4-task-row" key={k}>
            <div className="v4-task-main"><b>{n}</b><small>{d}</small></div>
            <span className="v4-time">{tm}</span>
            <button type="button" className={`switch ${ctx.get(k) ? "on" : ""}`} role="switch" aria-checked={ctx.get(k)} aria-label={n} data-write="" data-act={`v4-toggle|${k}`} onClick={() => ctx.toggle(k, n)} />
          </div>
        ))}
      </section>
      <section className="card">
        <div className="card-head"><h3>最近运行</h3><span className="chip ok">11:22:10 已运行</span></div>
        <div className="kv"><span className="k">自动签到</span><span className="v">今天 08:31 · +10 积分</span></div>
        <div className="kv"><span className="k">自动旅行</span><span className="v">今天 09:02 · 已检查，未触发</span></div>
        <div className="kv"><span className="k">自动轮换</span><span className="v">已关闭</span></div>
        <div className="v4-note">每次运行写入审计与运行历史；真正执行由客户端 / 平台适配器完成，插件不直接持凭据。</div>
      </section>
    </div>
  );
}

function wbCheckin() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>自动签到配置</h3><span className={`chip ${ctx.get("wbAutoCheckin") ? "ok" : ""}`}>{ctx.get("wbAutoCheckin") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="wbAutoCheckin" label="启用自动签到" desc="每日定时为当前账号签到；签到前检查是否已签到。" />
        <div className="kv"><span className="k">签到时间</span><span className="v"><span className="v4-time">08:30</span><button type="button" className="btn sm ghost" data-write="" data-act="v4-toast|时间编辑器在真实端点中打开" onClick={() => ctx.toastAction("时间编辑器在真实端点中打开")}>编辑时间</button></span></div>
        <div className="kv"><span className="k">失败处理</span><span className="v">最多重试 1 次 · 失败进通知中心</span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>自动旅行 / 自动轮换</h3><span className="chip outline">共享配置键 · 单一来源</span></div>
        <PSwitch k="wbAutoTravel" label="自动旅行" desc="旅行期间暂停定时签到，返回后自动补签。" />
        <PSwitch k="wbAutoRotate" label="自动轮换" desc="积分低于阈值或冷却时轮换到更健康的账号。" />
        <div className="kv"><span className="k">冷却 / 最小积分</span><span className="v"><span className="v4-time">30 分钟</span><span className="v4-time">≥ 100 积分</span></span></div>
        <div className="v4-note">与账号页工具栏读写同一份配置，避免两处设置漂移。</div>
      </section>
    </div>
  );
}

function NotifyTable() {
  const ctx = useV4Set();
  return (
    <>
      <div className="tbl-wrap">
        <table className="tbl">
          <thead><tr><th>渠道</th><th>状态</th><th>最近</th><th /></tr></thead>
          <tbody>
            {ctx.notifyChannels.map((n) => (
              <tr data-notify={n.id} key={n.id}>
                <td><b>{n.name}</b><div className="tiny mono">{n.url || "未配置 Webhook"}</div></td>
                <td><span className={`chip ${n.enabled ? "ok" : ""}`}>{n.enabled ? "已启用" : "未启用"}</span></td>
                <td className="tiny">{n.last}</td>
                <td className="nowrap">
                  <button type="button" className="btn sm ghost" data-write="" data-act={`open-notify-config|${n.id}`} onClick={() => ctx.toastAction(`通知渠道 ${n.name} 配置面板（仅本机 keychain）`)}>配置</button>
                  <button type="button" className="btn sm ghost" data-write="" data-act={`notify-test|${n.id}`} disabled={!n.enabled} onClick={() => ctx.toastAction(`已向 ${n.name} 发送测试通知`)}>测试</button>
                  <button type="button" className={`switch ${n.enabled ? "on" : ""}`} data-write="" data-act={`notify-toggle|${n.id}`} role="switch" aria-label={`切换通知渠道 ${n.name}`} aria-checked={n.enabled} onClick={() => {
                    if (!ctx.guard()) return;
                    ctx.set({ notifyChannels: ctx.notifyChannels.map((x) => (x.id === n.id ? { ...x, enabled: !x.enabled } : x)) });
                    ctx.addAudit("自动化", `${n.enabled ? "停用" : "启用"}通知渠道 ${n.name}`, "成功");
                  }} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="v4-note">与通用自动化共用通知渠道存储；WorkBuddy 插件提供通知中心入口与默认模板。</div>
    </>
  );
}

function wbNotifications() {
  return (
    <section className="card">
      <div className="card-head"><h3>通知中心</h3><span className="card-sub">本地存储（notify.json）· 默认关闭 · 不进诊断包</span></div>
      <NotifyTable />
    </section>
  );
}

function wbDiagnostics() {
  const ctx = useV4Set();
  const [doctorDone, setDoctorDone] = useState(false);
  const [diagDone, setDiagDone] = useState(false);
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>权限自检</h3><span className="chip ok">3 / 3 通过</span></div>
        <div className="v4-ok-list">
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>配置目录可写：%USERPROFILE%\.buddy-switch</span></div>
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>客户端数据目录可读：WorkBuddy</span></div>
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>凭据存储：系统钥匙串可用</span></div>
        </div>
        <div className="card-head" style={{ borderTop: "1px solid var(--border)" }}><h3>体检报告</h3><DemoBadge /><span className={`chip ${doctorDone ? "ok" : ""}`}>{doctorDone ? "已生成" : "未生成"}</span><span className="grow" /><button type="button" className="btn sm" data-write="" data-act="v4-action|doctor" onClick={() => { if (ctx.guard()) { setDoctorDone(true); ctx.addAudit("诊断", "生成 WorkBuddy 体检报告", "成功"); toast("体检报告已生成：3 / 3 通过"); } }}>生成体检报告</button></div>
        <div className="v4-note">报告只包含脱敏摘要；是否包含日志与配置由诊断包勾选项决定。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>危险操作</h3><DemoBadge /><span className="chip warn">写操作 · 需确认</span></div>
        <div className="v4-field"><div style={{ display: "flex", alignItems: "center", gap: 10 }}><div style={{ flex: 1 }}><div className="v4-label">导出脱敏诊断包</div><div className="v4-help">原值 0 落盘；可选日志 / 配置 / 运行状态，只写本地。</div></div><button type="button" className="btn sm" data-write="" data-act="v4-action|diag" onClick={() => { if (ctx.guard()) { setDiagDone(true); ctx.addAudit("诊断", "生成 WorkBuddy 脱敏诊断包", "成功"); toast("诊断包已生成到本地 · 原值 0 命中"); } }}>生成</button></div></div>
        <div className="v4-field"><div style={{ display: "flex", alignItems: "center", gap: 10 }}><div style={{ flex: 1 }}><div className="v4-label">重置客户端状态</div><div className="v4-help">不影响账号库；操作前二次确认并写入审计。</div></div><button type="button" className="btn sm danger" data-write="" data-act="v4-toast|危险操作需要二次确认" onClick={() => { if (ctx.guard()) { ctx.addAudit("诊断", "重置客户端状态需二次确认", "待确认"); toast("危险操作需要二次确认"); } }}>重置…</button></div></div>
        {diagDone ? <div className="v4-note"><span className="chip ok">诊断包已生成到本地</span> 仅含勾选项 · 原值 0 命中</div> : null}
      </section>
    </div>
  );
}

function wbLogs() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>凭据健康</h3><span className={`chip ${ctx.get("wbCredentialHealth") ? "ok" : ""}`}>{ctx.get("wbCredentialHealth") ? "检查中" : "已暂停"}</span></div>
        <PSwitch k="wbCredentialHealth" label="定时检查凭据健康" desc="只读探测 refresh token 是否仍有效；失效时进入行动收件箱。" />
        <div className="kv"><span className="k">jackey@example.com</span><span className="v"><span className="chip ok">健康 99.2%</span></span></div>
        <div className="kv"><span className="k">qa-bot@example.com</span><span className="v"><span className="chip warn">临期 6h</span></span></div>
        <div className="kv"><span className="k">old-acc@example.com</span><span className="v"><span className="chip bad">需重新登录</span></span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>本工具运行日志</h3><span className="chip outline">本地 · 保留 {ctx.val("wbLogRetention") || "30"} 天</span><span className="grow" /><button type="button" className="btn sm ghost" data-write="" data-act="v4-toast|已复制运行日志摘要" onClick={() => ctx.toastAction("已复制运行日志摘要")}>复制</button></div>
        <div className="v4-code">{`[11:24:08] gateway request 200 wb-cn/deepseek-chat 1.8s\n[11:23:41] route group coding → qa-bot@example.com\n[11:20:01] checkin qa-bot +10 credits\n[11:15:22] credential health ok 3/3`}</div>
        <div className="v4-note">日志只存元数据与引用；凭据原值不落盘、不进诊断包。</div>
      </section>
    </div>
  );
}

function wbStorage() {
  const ctx = useV4Set();
  const [cleared, setCleared] = useState(false);
  return (
    <section className="card">
      <div className="card-head"><h3>缓存与存储</h3><DemoBadge /><span className={`chip ${cleared ? "ok" : ""}`}>{cleared ? "已清理" : "占用 218 MB"}</span><span className="grow" /><button type="button" className="btn sm" data-write="" data-act="v4-action|cache" onClick={() => { if (ctx.guard()) { setCleared(true); ctx.addAudit("存储", "清理 WorkBuddy 缓存与过期日志", "成功"); toast("缓存已清理：释放 218 MB"); } }}>清理缓存</button></div>
      <div className="kv"><span className="k">运行日志</span><span className="v">46 MB · 保留 {ctx.val("wbLogRetention") || "30"} 天</span></div>
      <div className="kv"><span className="k">下载与更新缓存</span><span className="v">132 MB</span></div>
      <div className="kv"><span className="k">诊断包</span><span className="v">40 MB</span></div>
      <div className="v4-note">清理只影响缓存与过期日志，不删除账号库、凭据与审计记录。</div>
    </section>
  );
}

function traeAccount() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>登录态快照（Profiles）</h3><span className="chip ok">2 个快照</span></div>
        <div className="kv"><span className="k">默认快照</span><span className="v">jackey@example.com <span className="chip ok">已应用</span></span></div>
        <div className="kv"><span className="k">团队快照</span><span className="v">work@example.com <button type="button" className="btn sm ghost" data-write="" data-act="v4-toast|已应用快照 work@example.com" onClick={() => ctx.toastAction("已应用快照 work@example.com")}>应用</button></span></div>
        <div className="v4-note">快照管理只操作客户端登录态；凭据备份与恢复由内核代理完成。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>官网与账号入口</h3><span className="chip outline">不复制账号表单</span></div>
        <div className="kv"><span className="k">官网控制台</span><span className="v mono">console.trae.cn <Icon name="arrowRight" size={12} /></span></div>
        <div className="kv"><span className="k">账号与登录</span><span className="v"><button type="button" className="btn sm" data-act="nav|accounts" onClick={() => ctx.set({ drawer: null })}>去账号页</button></span></div>
      </section>
    </div>
  );
}

function traeClient() {
  return (
    <section className="card">
      <div className="card-head"><h3>客户端检测与路径</h3><span className="chip ok">已检测</span></div>
      <PField k="traePath" label="国内版客户端路径" desc="留空自动检测；路径失效时显示告警并保留已保存值。" placeholder="C:\Program Files\Trae CN\Trae.exe" />
      <div className="kv"><span className="k">运行状态</span><span className="v"><span className="chip ok">运行中</span><span className="chip outline">v1.8.4</span></span></div>
    </section>
  );
}

function traeNetwork() {
  return (
    <section className="card">
      <div className="card-head"><h3>端口与网络</h3><span className="chip outline">CN / Global 独立出站</span></div>
      <PField k="traeProxyPort" label="代理端口" desc="Trae 客户端使用的本地代理端口；保存后重启代理生效。" placeholder="8899" />
            <PField k="traeProxyDomains" label="代理域名" desc="逗号分隔的域名列表；默认仅同主机、最多 3 跳重定向。" placeholder="*.trae.ai, *.byteintlapi.com" />
    </section>
  );
}

function traeSchedule() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>自动签到排程</h3><span className={`chip ${ctx.get("traeAutoCheckin") ? "ok" : ""}`}>{ctx.get("traeAutoCheckin") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="traeAutoCheckin" label="启用自动签到排程" desc="每日按设置时间签到；随机延迟减少集中请求。" />
        <div className="kv"><span className="k">签到时间</span><span className="v"><span className="v4-time">08:45</span><span className="v4-time">20:15</span></span></div>
        <div className="kv"><span className="k">随机延迟</span><span className="v">0–15 分钟</span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>JWT 自动续期排程</h3><span className={`chip ${ctx.get("traeRefresh") ? "ok" : ""}`}>{ctx.get("traeRefresh") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="traeRefresh" label="启用自动续期排程" desc="在令牌过期前按排程刷新登录态；失败进入通知，不无限重试。" />
        <div className="kv"><span className="k">续期时间</span><span className="v"><span className="v4-time">每 6 小时</span></span></div>
      </section>
    </div>
  );
}

function traeCheckin() {
  return (
    <section className="card">
      <div className="card-head"><h3>签到策略</h3><span className="chip outline">失败不放大</span></div>
      <PSwitch k="traeSkipChecked" label="跳过今日已签到" desc="签到前先查询状态，避免重复请求。" />
      <PSwitch k="traeSkipExpired" label="跳过已过期活动" desc="仅参与当前有效活动，不尝试过期入口。" />
      <PField k="traeRetry" label="失败重试次数" desc="最多 1 次；重试仍失败写入审计。" placeholder="1" />
    </section>
  );
}

function traeDiagnostics() {
  const ctx = useV4Set();
  const [resetDone, setResetDone] = useState(false);
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>设备标识与重置</h3><DemoBadge /><span className={`chip ${resetDone ? "ok" : ""}`}>{resetDone ? "已重置" : "受保护"}</span></div>
        <div className="kv"><span className="k">设备标识层</span><span className="v">3 层 · 重置前自动备份索引</span></div>
        <div className="v4-field"><div style={{ display: "flex", alignItems: "center", gap: 10 }}><div style={{ flex: 1 }}><div className="v4-label">重置设备标识</div><div className="v4-help">只在能力矩阵声明支持时可用；不影响 WorkBuddy / Qoder。</div></div><button type="button" className="btn sm danger" data-write="" data-act="v4-action|reset" onClick={() => { if (ctx.guard()) { setResetDone(true); ctx.addAudit("诊断", "Trae 设备标识重置：2 / 3 层成功", "成功"); toast("设备标识已重置：2 / 3 层成功，第 3 层不支持"); } }}>重置…</button></div></div>
        {resetDone ? <div className="v4-note"><span className="chip ok">重置完成 · 2 / 3 层成功</span>第 3 层不支持，已跳过并记录原因。</div> : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>Agent 能力矩阵</h3><span className="chip outline">capabilities</span></div>
        <div className="v4-ok-list">
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>客户端检测 <span className="chip ok">支持</span></span></div>
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>进程控制 <span className="chip ok">支持</span></span></div>
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>定时任务 <span className="chip ok">支持</span></span></div>
          <div className="v4-ok-row"><span className="ico"><Icon name="check" size={12} /></span><span>机器标识重置 <span className="chip warn">仅 Trae CN</span></span></div>
        </div>
        <div className="v4-note">不支持的能力显示原因与适用 Agent，不提供假开关。</div>
      </section>
    </div>
  );
}

function traeLogs() {
  return (
    <section className="card">
      <div className="card-head"><h3>日志保留</h3><span className="chip outline">本地</span></div>
      <PField k="traeLogRetention" label="日志保留天数" desc="到期日志在下次启动时清理；审计记录不受影响。" placeholder="30" />
      <div className="v4-code">{`[11:22:17] trae gateway request 200 trae-global/kimi-k2 1.1s\n[10:30:00] trae checkin skipped (already checked)\n[10:00:00] trae refresh scheduled next in 6h`}</div>
      <div className="v4-note">Trae 客户端日志与本工具运行日志分开展示，避免混在一起排查。</div>
    </section>
  );
}

function qoderAccount() {
  const ctx = useV4Set();
  return (
    <section className="card">
      <div className="card-head"><h3>账号与登录</h3><span className="chip outline">入口卡片 · 不复制表单</span></div>
      <div className="v4-field"><div style={{ display: "flex", alignItems: "center", gap: 10 }}><div style={{ flex: 1 }}><div className="v4-label">Qoder 账号</div><div className="v4-help">账号登录、凭据与切换由账号页统一管理；本分区只保留诚实入口，避免两处表单不一致。</div></div><button type="button" className="btn sm primary" data-act="nav|accounts" onClick={() => ctx.set({ drawer: null })}>去账号页 <Icon name="arrowRight" size={12} /></button></div></div>
    </section>
  );
}

function qoderClient() {
  return (
    <section className="card">
      <div className="card-head"><h3>本地来源检测</h3><span className="chip ok">已检测</span></div>
      <div className="kv"><span className="k">凭据来源</span><span className="v">Qoder 本地状态 · 四态检测</span></div>
      <div className="kv"><span className="k">当前状态</span><span className="v"><span className="chip ok">可读取 · 登录态有效</span></span></div>
      <div className="kv"><span className="k">客户端版本</span><span className="v">Qoder 1.2.0 · 运行中</span></div>
      <div className="v4-note">只读检测本地来源；找不到时显示「未检测到」与排查提示，不自动改写客户端状态。</div>
    </section>
  );
}

function qoderNetwork() {
  return (
    <section className="card">
      <div className="card-head"><h3>出站代理</h3><span className="chip outline">CN / Global 分区</span></div>
      <PField k="qoderProxyCn" label="国内版出站代理" desc="只影响 Qoder 国内版上游请求；留空为直连。" placeholder="http://127.0.0.1:7890" />
      <PField k="qoderProxyGlobal" label="国际版出站代理" desc="与国内版独立；不改变其他 Agent 的代理设置。" placeholder="系统代理" />
    </section>
  );
}

function qoderSchedule() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>自动签到排程</h3><span className={`chip ${ctx.get("qoderCheckin") ? "ok" : ""}`}>{ctx.get("qoderCheckin") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="qoderCheckin" label="启用自动签到" desc="每日定时签到并记录本地台账。" />
        <div className="kv"><span className="k">签到时间</span><span className="v"><span className="v4-time">08:30</span><span className="v4-time">18:00</span></span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>令牌保活排程</h3><span className={`chip ${ctx.get("qoderKeepalive") ? "ok" : ""}`}>{ctx.get("qoderKeepalive") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="qoderKeepalive" label="启用令牌保活" desc="在令牌失效前刷新登录态，避免任务中途掉线。" />
        <div className="kv"><span className="k">本地台账</span><span className="v">最近 7 天 · 成功 7 / 7</span></div>
      </section>
    </div>
  );
}

function doubaoSchedule() {
  const ctx = useV4Set();
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>每日签到排程</h3><DemoBadge /><span className={`chip ${ctx.get("doubaoAutoCheckin") ? "ok" : ""}`}>{ctx.get("doubaoAutoCheckin") ? "已启用" : "已关闭"}</span></div>
        <PSwitch k="doubaoAutoCheckin" label="启用自动签到排程" desc="每日按设置时间为已导入的豆包账号签到；真实模式读写 external_doubao_checkin.json。" />
        <PField k="doubaoCheckinTime" label="签到时点" desc="本地时间 HH:MM；真实模式由后端归一化校验。" placeholder="09:30" />
        <div className="kv"><span className="k">随机延迟</span><span className="v">0–10 分钟，减少集中请求</span></div>
      </section>
      <section className="card">
        <div className="card-head"><h3>签到状态与记录</h3><span className="chip outline">真实模式读取后端快照</span></div>
        <div className="kv"><span className="k">账号台账</span><span className="v">账号在账号页导入；这里展示今日是否已签、尝试次数与最近记录。</span></div>
        <div className="kv"><span className="k">未签到处理</span><span className="v">可手动签到 / 重试；失败与需重新登录的账号进入通知。</span></div>
        <div className="v4-note">演示模式不展示伪造的账号台账与积分记录；切到真实模式后由后端数据填充。</div>
      </section>
    </div>
  );
}

const RENDERERS: Record<string, Record<string, Record<string, () => ReactNode>>> = {
  workbuddy: {
    config: { account: wbAccount, client: wbClient, cli: wbCli },
    automation: { schedule: wbSchedule, checkin: wbCheckin, notifications: wbNotifications },
    trust: { diagnostics: wbDiagnostics, logs: wbLogs, storage: wbStorage },
  },
  trae: {
    config: { account: traeAccount, client: traeClient, network: traeNetwork },
    automation: { schedule: traeSchedule, checkin: traeCheckin },
    trust: { diagnostics: traeDiagnostics, logs: traeLogs },
  },
  qoder: {
    config: { account: qoderAccount, client: qoderClient, network: qoderNetwork },
    automation: { schedule: qoderSchedule },
  },
  doubao: {
    automation: { schedule: doubaoSchedule },
  },
};

export function platformSectionNode(product: string, dest: string, sectionId: string): ReactNode | null {
  const key = product.split("-")[0];
  const Cmp = RENDERERS[key]?.[dest]?.[sectionId];
  return Cmp ? <Cmp /> : null;
}

export { NotifyTable };
