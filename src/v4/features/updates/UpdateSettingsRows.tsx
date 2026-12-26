/**
 * 设置页「启动与更新 / 备份与关于」里的两行真实更新控件：
 * - `AutoCheckUpdateRow`：localStorage 偏好开关（`useAutoCheckUpdate`，与壳层轮询同源）；
 * - `UpdateCheckRow`：手动检查入口 + 行内结果（有更新 → 打开升级说明弹窗；无更新 / 失败 → 文案）。
 *
 * 演示页与真实页共用，避免两套文案与行为漂移。`useV4Update()` 在页面脱离壳层单测时为 null，
 * 此时按钮降级为禁用，不触达 api。
 */
import type { ReactNode } from "react";
import { useAutoCheckUpdate } from "@/lib/update-preference";
import { useV4Update } from "./v4-updater";

export function AutoCheckUpdateRow() {
  const [autoCheck, setAutoCheck] = useAutoCheckUpdate();
  return (
    <div className="kv" data-role="settings-auto-update">
      <span className="k">
        自动检查更新
        <div className="tiny" style={{ fontWeight: 400 }}>每 30 分钟检查一次；关闭后仍可在下方手动检查</div>
      </span>
      <span className="v">
        <button
          type="button"
          className={`switch ${autoCheck ? "on" : ""}`}
          data-act="toggle-auto-update"
          role="switch"
          aria-label="自动检查更新"
          aria-checked={autoCheck}
          onClick={() => setAutoCheck(!autoCheck)}
        />
      </span>
    </div>
  );
}

export function UpdateCheckRow() {
  const updater = useV4Update();
  const info = updater?.info ?? null;
  const hasUpdate = Boolean(info?.ok && info.hasUpdate && info.latest);
  const manual = updater?.manual ?? { status: "idle" as const };
  const checking = manual.status === "checking";

  let result: ReactNode = null;
  if (hasUpdate) {
    result = (
      <>
        <span className="chip warn" style={{ marginLeft: 8 }}>发现新版本 v{info?.latest}</span>
        <button
          type="button"
          className="btn sm primary"
          data-act="open-update-notes"
          style={{ marginLeft: 8 }}
          onClick={() => updater?.openDialog()}
        >
          查看更新内容
        </button>
      </>
    );
  } else if (manual.status === "latest") {
    result = <span className="tiny" style={{ marginLeft: 8 }}>当前已是最新版本{manual.current ? ` v${manual.current}` : ""}</span>;
  } else if (manual.status === "error") {
    result = <span className="tiny" style={{ marginLeft: 8, color: "var(--destructive)" }}>检查失败：{manual.message}</span>;
  }

  return (
    <div className="kv" data-role="settings-update-check">
      <span className="k">检查更新</span>
      <span className="v">
        <button
          type="button"
          className="btn sm"
          data-act="check-update"
          disabled={!updater || checking}
          onClick={() => void updater?.checkNow()}
        >
          {checking ? "检查中…" : "检查更新"}
        </button>
        {result}
      </span>
    </div>
  );
}