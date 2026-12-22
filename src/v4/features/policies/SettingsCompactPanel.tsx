// RealSettingsPage 的紧凑模式偏好（v4-policies.json 持久化）。
// 样式由 v4.css 的 `#v4-app.compact` 规则提供；V4App 自身会重写 #v4-app 的 className，
// 因此用 MutationObserver 在 class 被 React 重渲染抹掉时按持久化值补回（不改 V4App）。
import { useEffect } from "react";

import { PolicyState, PolicySwitch } from "./shared";
import { useV4Policies } from "./useV4Policies";

export function CompactModePanel() {
  const api = useV4Policies();
  const compact = api.policies?.ui.compact ?? false;

  useEffect(() => {
    const root = document.getElementById("v4-app");
    if (!root) return;
    const apply = () => root.classList.toggle("compact", compact);
    apply();
    const observer = new MutationObserver(apply);
    observer.observe(root, { attributes: true, attributeFilter: ["class"] });
    return () => observer.disconnect();
  }, [compact]);

  async function toggle(next: boolean) {
    if (!api.policies) return;
    await api.save({ ...api.policies, ui: { compact: next } }, next ? "紧凑模式已开启" : "紧凑模式已关闭");
  }

  return (
    <section className="card" data-role="compact-prefs">
      <div className="card-head"><h3>外观偏好</h3><span className="card-sub">读写 v4-policies.json · 本机持久化</span></div>
      <PolicyState loading={api.loading} error={api.error} onRetry={() => void api.reload()} />
      <div className="kv">
        <span className="k">紧凑模式<div className="tiny" style={{ fontWeight: 400 }}>压缩卡片间距与页头留白（#v4-app.compact）</div></span>
        <span className="v">
          <PolicySwitch on={compact} label="紧凑模式" disabled={api.saving || !api.policies} onChange={() => void toggle(!compact)} />
          <span className="tiny" style={{ marginLeft: 8 }}>{compact ? "已开启" : "已关闭"}</span>
        </span>
      </div>
      <div className="v4-note" style={{ padding: "8px 0 0" }}>
        偏好保存在本机 v4-policies.json，刷新 / 重启后回读；主题与侧栏折叠仍由 v4 本地 store 管理。
      </div>
    </section>
  );
}
