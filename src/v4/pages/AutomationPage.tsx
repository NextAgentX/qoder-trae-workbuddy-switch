import { useShallow } from "zustand/react/shallow";
import { toast } from "sonner";

import { PlatformDestinationTabs, type GenericSection } from "../PlatformDestinationTabs";
import { NotifyTable } from "../PlatformSections";
import { Icon } from "../ui";
import { useV4Store } from "../store";

function nowTime() {
  const d = new Date();
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

export function AutomationPage() {
  const store = useV4Store(useShallow((s) => ({
    autoRules: s.autoRules, autoRuns: s.autoRuns, addAudit: s.addAudit, notifyChannels: s.notifyChannels,
    readonly: s.readonly, set: s.set,
  })));

  const guard = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };
  const openNew = () => { if (guard()) store.set({ drawer: { type: "auto-new" } }); };

  const rules = store.autoRules;
  const body = (
    <>
      <div className="notice">动作白名单：发送通知 / 切换默认账号 / 暂停自动任务 / 生成诊断包。<b>不做任意脚本 / HTTP 回调</b>（§6 明确不做）；每条执行写入运行历史与审计。</div>
      <div className="stack" style={{ marginTop: 12 }}>
        {rules.length ? rules.map((r) => (
          <section className="card" data-auto={r.id} key={r.id}>
            <div className="card-head">
              <h3>{r.name}</h3>
              {r.on ? <span className="chip ok">启用</span> : <span className="chip">已关闭</span>}
              <span className="mono tiny">{r.id}</span>
              <span className="grow" />
              <button
                type="button"
                className={`switch ${r.on ? "on" : ""}`}
                data-write=""
                data-act={`auto-toggle|${r.id}`}
                role="switch"
                aria-label={`切换规则 ${r.name}`}
                aria-checked={r.on}
                onClick={() => {
                  if (!guard()) return;
                  store.set({ autoRules: store.autoRules.map((x) => (x.id === r.id ? { ...x, on: !x.on } : x)) });
                  store.addAudit("自动化", `${r.on ? "关闭" : "启用"}规则 ${r.name}`, "成功");
                  toast(`规则「${r.name}」已${r.on ? "关闭" : "启用"}`);
                }}
              />
            </div>
            <div className="rule-line"><span className="lbl">当</span><span className="cond">{r.when}</span><span className="rule-arrow">→</span><span className="lbl">则</span><span className="cond">{r.action}</span></div>
            <div className="rule-foot">
              <span className="meta">最近运行：{r.last}</span><span className="anno">X7</span>
              <span className="grow" />
              <button type="button" className="btn sm" data-write="" data-act={`open-auto-edit|${r.id}`} onClick={() => { if (guard()) store.set({ drawer: { type: "auto-edit", payload: r.id } }); }}>编辑</button>
              <button type="button" className="btn sm primary" data-write="" data-act={`auto-run|${r.id}`} onClick={() => {
                if (!guard()) return;
                const run = { time: nowTime(), rule: r.name, result: "已执行 · 已发送通知" };
                store.set({
                  autoRuns: [run, ...store.autoRuns].slice(0, 50),
                  autoRules: store.autoRules.map((x) => (x.id === r.id ? { ...x, last: `刚刚 · ${run.time}` } : x)),
                });
                store.addAudit("自动化", `立即运行规则 ${r.name}`, "成功");
                toast(`规则「${r.name}」已运行`);
              }}><Icon name="play" size={12} /> 立即运行</button>
            </div>
          </section>
        )) : (
          <section className="card"><div className="empty"><h3>还没有自动化规则</h3><p>新建一条规则，把「什么时候该做什么」交给本地引擎。</p><button type="button" className="btn primary" data-write="" data-act="open-auto-new" onClick={openNew}>新建规则</button></div></section>
        )}
      </div>
      <div className="grid cols-2" style={{ marginTop: 12 }}>
        <section className="card">
          <div className="card-head"><h3>通知渠道</h3><span className="card-sub">本地存储（notify.json）· 默认关闭 · 不进诊断包</span><span className="grow" /><span className="anno">第二波 J</span></div>
          <NotifyTable />
          <div className="tiny" style={{ marginTop: 8 }}>密钥只存在本机 keychain；测试发送会写审计但不进入诊断包。</div>
        </section>
        <section className="card">
          <div className="card-head"><h3>运行历史</h3><span className="card-sub">最近 {store.autoRuns.length} 条 · 只保留最近 50 条</span></div>
          {store.autoRuns.length ? (
            <div className="tbl-wrap"><table className="tbl"><thead><tr><th>时间</th><th>规则</th><th>结果</th></tr></thead><tbody>
              {store.autoRuns.map((r, i) => (
                <tr key={`${r.time}-${i}`}><td className="mono" style={{ fontSize: 11 }}>{r.time}</td><td>{r.rule}</td><td><span className={`chip ${(r.result || "").includes("已发送") ? "ok" : "warn"}`}>{r.result}</span></td></tr>
              ))}
            </tbody></table></div>
          ) : <div className="empty" style={{ padding: 20 }}><p>还没有运行记录。点击任意规则的「立即运行」或等待触发条件。</p></div>}
          <div className="notice" style={{ marginTop: 10 }}>运行结果会同时出现在概览「最近行动」与审计日志；失败的规则不会重试超过 1 次。</div>
        </section>
      </div>
    </>
  );

  const generic: GenericSection[] = [
    { id: "rules", label: "自动化规则", node: body },
    { id: "runs", label: "运行历史", node: body },
  ];

  return (
    <PlatformDestinationTabs
      dest="automation"
      eyebrow="配置 · 条件 → 动作 · 页内平台 tab"
      anno="X7 · 第二波 J · 页内平台分类"
      title="自动化"
      subtitle="页内按平台 tab 查看各自插件的计划任务 / 签到 / 通知中心（只列有贡献的平台）；下方「通用能力」常驻：通用规则、通知渠道与运行历史。外部平台不产生自动化占位，也不提供假开关。"
      actions={<button type="button" className="btn primary" data-write="" data-act="gen-auto-new" onClick={openNew}><Icon name="plus" size={14} /> 新建规则</button>}
      generic={generic}
    />
  );
}
