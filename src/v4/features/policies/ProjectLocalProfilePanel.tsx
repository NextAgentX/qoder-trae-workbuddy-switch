// 第六轮 §7：项目级 `.buddy/profile.local.json` 后端落盘区块。
//
// 与「设置 › 个人覆写层」（store_dir/profile.local.json，全局个人层）不同：
// 本区块写入已绑定项目根目录内的 `<projectRoot>/.buddy/profile.local.json`，
// 由后端校验路径必须落在已登记项目根内（防穿越），损坏文件默认拒绝覆盖、force=true 才覆盖。
// 组件只负责 UI 与前端校验；API wrapper 见 @/lib/api/policies（demo 由 B4 内存 mock 承接）。
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import {
  getProjectLocalProfile,
  saveProjectLocalProfile,
  type ProjectLocalProfileSnapshot,
} from "@/lib/api/policies";
import { parseJsonObject } from "./config-profile-logic";

const MONO_TEXTAREA: React.CSSProperties = {
  width: "100%",
  fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
  fontSize: 12,
  lineHeight: 1.55,
};

export function ProjectLocalProfilePanel({ projectId }: { projectId: string }) {
  const [snapshot, setSnapshot] = useState<ProjectLocalProfileSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [forceAvailable, setForceAvailable] = useState(false);

  const load = useCallback(async (id: string) => {
    if (!id) return;
    setLoading(true);
    setLoadError(null);
    try {
      const snap = await getProjectLocalProfile(id);
      setSnapshot(snap);
      // 合法 / 缺失回填原文（缺失为空串）；损坏也回填原文，便于查看与修正后强制覆盖。
      setText(snap.content ?? "");
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  // 切换项目：先清空上一项目的快照 / 输入 / 错误，再按新项目重新加载。
  useEffect(() => {
    if (!projectId) return;
    let cancelled = false;
    setSnapshot(null);
    setText("");
    setSaveError(null);
    setForceAvailable(false);
    setLoadError(null);
    setLoading(true);
    void (async () => {
      try {
        const snap = await getProjectLocalProfile(projectId);
        if (cancelled) return;
        setSnapshot(snap);
        setText(snap.content ?? "");
      } catch (e) {
        if (!cancelled) setLoadError(e instanceof Error ? e.message : String(e));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [projectId]);

  async function handleSave(force: boolean) {
    if (!projectId) return;
    // 前端先校验必须是 JSON 对象；语法错 / 数组 / 标量都不调后端，且保留输入。
    const parsed = parseJsonObject(text);
    if (!parsed.ok) {
      setSaveError(parsed.error);
      setForceAvailable(false);
      return;
    }
    setSaving(true);
    setSaveError(null);
    try {
      const snap = await saveProjectLocalProfile(projectId, text, { force });
      setSnapshot(snap);
      setText(snap.content ?? text);
      setForceAvailable(false);
      toast.success(`已写入项目目录：${snap.path}`);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      // 后端在「已有文件损坏且未 force」时拒绝（corrupt_existing）；展示强制覆盖入口。
      setSaveError(msg);
      setForceAvailable(true);
      toast.error(`保存失败：${msg}`);
    } finally {
      setSaving(false);
    }
  }

  if (!projectId) return null;

  const corrupt = Boolean(snapshot && snapshot.exists && !snapshot.valid);
  const absent = Boolean(snapshot && !snapshot.exists);

  const statusChip = loading ? (
    <span className="chip outline">读取中…</span>
  ) : loadError ? (
    <span className="chip warn">读取失败</span>
  ) : corrupt ? (
    <span className="chip warn">已存在 · 损坏（无法解析为 JSON 对象）</span>
  ) : absent ? (
    <span className="chip outline">尚未创建（保存后写入项目目录）</span>
  ) : (
    <span className="chip ok">已存在 · 合法 JSON</span>
  );

  return (
    <section className="card" data-role="project-local-profile-panel">
      <div className="card-head">
        <h3>项目 `.buddy/profile.local.json`</h3>
        <span className="chip outline">写入项目目录</span>
        <span className="grow" />
        <span className="tiny">项目级个人覆写 · 优先于项目 profile</span>
      </div>

      <div className="tiny mono" data-role="project-local-profile-path" style={{ wordBreak: "break-all", marginBottom: 8 }}>
        {snapshot ? snapshot.path : "—"}
      </div>

      <div data-role="project-local-profile-status" style={{ marginBottom: 8 }}>
        {statusChip}
      </div>

      {loadError ? (
        <div className="notice bad" role="alert" data-role="project-local-profile-load-error" style={{ marginBottom: 10 }}>
          读取失败：{loadError}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => void load(projectId)}>
            重试
          </button>
        </div>
      ) : null}

      {corrupt ? (
        <div className="notice bad" role="alert" data-role="project-local-profile-corrupt" style={{ marginBottom: 10 }}>
          该文件已存在但无法解析为 JSON 对象，普通保存会被后端拒绝；可修正文本后保存，或点「强制覆盖保存」用当前文本覆盖。
        </div>
      ) : null}

      <label className="field">
        <textarea
          rows={10}
          spellCheck={false}
          value={text}
          disabled={loading || saving}
          onChange={(e) => {
            setText(e.target.value);
            setSaveError(null);
          }}
          style={MONO_TEXTAREA}
          aria-label="项目 profile.local.json 文本"
          placeholder='{"model":"..."}'
        />
      </label>

      {saveError ? (
        <div className="notice bad" role="alert" data-role="project-local-profile-save-error" style={{ marginTop: 8 }}>
          {saveError}（输入已保留，可修改后重试）
        </div>
      ) : null}

      <div className="plugin-foot">
        <button
          type="button"
          className="btn sm"
          data-act="project-local-profile-load"
          disabled={loading || saving}
          onClick={() => void load(projectId)}
        >
          重新读取
        </button>
        {forceAvailable ? (
          <button
            type="button"
            className="btn sm danger"
            data-write=""
            data-act="project-local-profile-force-save"
            disabled={saving || loading}
            onClick={() => void handleSave(true)}
          >
            {saving ? "强制保存中…" : "强制覆盖保存"}
          </button>
        ) : null}
        <button
          type="button"
          className="btn sm"
          data-write=""
          data-act="project-local-profile-save"
          disabled={saving || loading}
          onClick={() => void handleSave(false)}
        >
          {saving ? "保存中…" : "保存到项目目录"}
        </button>
        <span className="tiny">
          保存写入 <span className="code-inline">&lt;项目根&gt;/.buddy/profile.local.json</span>
          （项目目录内，可提交 Git）；与上方 v4-policies.json 控制面副本分离。
        </span>
      </div>
    </section>
  );
}
