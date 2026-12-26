// RealConfigPage「项目配置 / 内容库 / 预设包」分区（真实模式）。
//
// 诚实边界：
// - 项目绑定与 profile / overlay 文本保存在本机 v4-policies.json 的 config 段
//   （useV4Policies 读改写），**不写入项目目录的 .buddy/profile.json**；
// - 继承链 / 生效预览由前端对已保存文本做确定性合并推导，不代表网关运行时已加载；
// - MCP 走真实 get_mcp_servers / apply_mcp_sync；技能走只读 list_skills；
//   提示词 / 预设包后端暂无命令，只做诚实空态，不造演示数据。
import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { V4ConfigPolicies } from "@/lib/api/policies";
import type { SkillEntry } from "@/lib/types";
import { Icon } from "../../ui";
import { useV4Store } from "../../store";
import { PolicyState } from "./shared";
import { useV4Policies } from "./useV4Policies";
import { PromptsPolicyPanel, PresetsPolicyPanel } from "./PromptsPresetsPanels";
import { ProjectLocalProfilePanel } from "./ProjectLocalProfilePanel";
import {
  buildSavePolicies,
  configFromPolicies,
  createProject,
  deriveInheritance,
  parseJsonObject,
  previewEffectiveJson,
  removeProject,
  setActiveProject,
  updateProject,
  validateProjectForm,
} from "./config-profile-logic";

/* ── 小组件 ─────────────────────────────────────────────────────────── */

function useAsyncData<T>(loader: () => Promise<T>) {
  const ref = useRef(loader);
  ref.current = loader;
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const next = await ref.current();
      setData(next);
      setError(null);
      return next;
    } catch (e) {
      setError(api.asError(e));
      return null;
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { data, error, loading, reload, setData };
}

function DataState({ loading, error }: { loading: boolean; error: string | null }) {
  if (loading) return <div className="notice">正在读取…</div>;
  if (error) return <div className="notice bad" role="alert">读取失败：{error}</div>;
  return null;
}

const MONO_TEXTAREA: React.CSSProperties = {
  width: "100%",
  fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
  fontSize: 12,
  lineHeight: 1.55,
};

const HONEST_BANNER = (
  <div className="notice" data-role="config-control-plane-note">
    <b>控制面持久化说明：</b>本区域的项目绑定关系与 profile / 个人覆写文本保存在本机
    <span className="code-inline"> v4-policies.json </span>
    的 <span className="code-inline">config</span> 段（应用数据目录），控制面副本本身
    <b>不会自动写入项目目录</b>；绑定项目后，可在项目配置区的「项目 .buddy/profile.local.json」区块
    经后端显式落盘到 <span className="code-inline">&lt;项目根&gt;/.buddy/profile.local.json</span>。
    全局个人覆写层在「设置 › 个人覆写层」（store_dir/profile.local.json，不进入 Git）。
    后端只归一化存储文本、不解析业务语义；继承链与生效预览是前端确定性推导，不代表网关数据面已加载，
    运行时按 cwdPrefix 解析项目 profile 需后端接入（当前未接入）。
  </div>
);

function selectConfigTab(id: "wiring" | "library") {
  const st = useV4Store.getState();
  st.set({ v4Tabs: { ...st.v4Tabs, config: `gen:${id}` } });
}

/* ── 项目配置分区 ───────────────────────────────────────────────────── */

export function ConfigProjectSection() {
  const policiesApi = useV4Policies();
  const navigate = useNavigate();

  const [showAdd, setShowAdd] = useState(false);
  const [newName, setNewName] = useState("");
  const [newPath, setNewPath] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [draftProfile, setDraftProfile] = useState("");
  const [draftOverlay, setDraftOverlay] = useState("");
  const [profileError, setProfileError] = useState<string | null>(null);
  const [overlayError, setOverlayError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const config = configFromPolicies(policiesApi.policies);
  const active = config.projects.find((p) => p.id === config.activeProject) ?? null;

  // 切换项目 / 保存回读之后，把编辑器草稿同步为已保存文本（用户正在输入时不触发）。
  useEffect(() => {
    setDraftProfile(active?.profile ?? "");
    setDraftOverlay(active?.overlay ?? "");
    setProfileError(null);
    setOverlayError(null);
  }, [active?.id, active?.profile, active?.overlay]);

  if (!policiesApi.policies) {
    return (
      <section className="card">
        <PolicyState loading={policiesApi.loading} error={policiesApi.error} onRetry={() => void policiesApi.reload()} />
      </section>
    );
  }

  /** 读最新 policies → 只改 config 段 → 整体覆盖保存，避免覆盖其它页面刚保存的段。 */
  async function persist(nextConfig: V4ConfigPolicies, okMessage: string) {
    if (!policiesApi.policies) return false;
    setBusy(true);
    try {
      const fresh = await api.getV4Policies();
      const latest = fresh.policies ?? policiesApi.policies;
      const next = buildSavePolicies(latest, nextConfig);
      return await policiesApi.save(next, okMessage);
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function submitAdd() {
    const err = validateProjectForm(newName, newPath);
    if (err) {
      setFormError(err);
      return;
    }
    const project = createProject({ name: newName, path: newPath }, config.projects);
    const next = setActiveProject(
      { ...config, projects: [...config.projects, project] },
      project.id,
    );
    const ok = await persist(next, `已新增并绑定项目「${project.name}」（v4-policies.json）`);
    if (ok) {
      setShowAdd(false);
      setNewName("");
      setNewPath("");
      setFormError(null);
    }
  }

  async function bind(id: string) {
    if (id === config.activeProject) return;
    // A2-12：切换项目前若 profile / overlay 草稿有未保存修改，先确认，避免静默丢失。
    if (active) {
      const profileDirty = draftProfile !== (active.profile ?? "");
      const overlayDirty = draftOverlay !== (active.overlay ?? "");
      if (profileDirty || overlayDirty) {
        const ok = window.confirm("当前项目的配置草稿尚未保存，切换项目将丢弃这些修改。确认切换？");
        if (!ok) return;
      }
    }
    const label = id ? config.projects.find((p) => p.id === id)?.name ?? id : "全局默认";
    await persist(setActiveProject(config, id), id ? `已切换到项目「${label}」` : "已解除项目绑定（回到全局默认）");
  }

  async function remove(id: string, name: string) {
    const ok = window.confirm(
      `确认删除项目「${name}」的控制面记录？\n\n仅删除 v4-policies.json 中的绑定与编辑文本，不会删除项目目录，也不会触碰 .buddy 文件。`,
    );
    if (!ok) return;
    await persist(removeProject(config, id), `已删除项目「${name}」的控制面记录`);
  }

  async function saveProfile() {
    if (!active) return;
    const parsed = parseJsonObject(draftProfile);
    if (!parsed.ok) {
      setProfileError(parsed.error);
      return;
    }
    setProfileError(null);
    await persist(updateProject(config, active.id, { profile: draftProfile }), "profile 文本已保存到 v4-policies.json");
  }

  async function saveOverlay() {
    if (!active) return;
    const parsed = parseJsonObject(draftOverlay);
    if (!parsed.ok) {
      setOverlayError(parsed.error);
      return;
    }
    setOverlayError(null);
    await persist(updateProject(config, active.id, { overlay: draftOverlay }), "个人覆写文本已保存到 v4-policies.json");
  }

  const addForm = showAdd ? (
    <section className="card" data-role="config-project-add-form">
      <div className="card-head">
        <h3>新增项目</h3>
        <span className="card-sub">仅记录控制面绑定与编辑文本，不写项目目录</span>
      </div>
      <div className="v4-form-grid">
        <label className="field">
          <span>项目名称</span>
          <input value={newName} placeholder="例如 workbuddy-switch" onChange={(e) => setNewName(e.target.value)} />
        </label>
        <label className="field">
          <span>项目目录路径</span>
          <input value={newPath} placeholder="D:\code\my-project（仅记录，不会被写入）" onChange={(e) => setNewPath(e.target.value)} />
        </label>
      </div>
      {formError ? (
        <div className="notice bad" role="alert">{formError}</div>
      ) : null}
      <div className="plugin-foot">
        <button type="button" className="btn primary" data-write="" disabled={busy} onClick={() => void submitAdd()}>
          <Icon name="plus" size={13} /> {busy ? "保存中…" : "新增并绑定"}
        </button>
        <button type="button" className="btn" onClick={() => { setShowAdd(false); setFormError(null); }}>取消</button>
      </div>
    </section>
  ) : null;

  /* ── 未绑定空态 ── */
  if (!active) {
    return (
      <div className="stack" data-role="config-project-unbound">
        {HONEST_BANNER}
        <section className="card">
          <div className="empty" style={{ padding: 28 }}>
            <div style={{ display: "inline-flex" }}><Icon name="file" size={22} /></div>
            <h3>未绑定项目</h3>
            <p>
              当前未绑定项目，控制面只保存全局默认配置。新增项目后可在本机
              <span className="code-inline"> v4-policies.json </span>
              中维护 profile / 个人覆写文本；这些是控制面副本，<b>不会写入项目目录的 .buddy 文件</b>。
            </p>
            {!showAdd ? (
              <button type="button" className="btn primary" data-write="" onClick={() => setShowAdd(true)}>
                <Icon name="plus" size={14} /> 新增并绑定项目
              </button>
            ) : null}
          </div>
        </section>
        {addForm}
        {config.projects.length ? (
          <section className="card">
            <div className="card-head">
              <h3>已保存的项目</h3>
              <span className="card-sub">{config.projects.length} 个 · 点击绑定切换当前项目</span>
            </div>
            {config.projects.map((p) => (
              <div className="kv" key={p.id}>
                <span className="k">
                  {p.name}
                  <div className="tiny mono" style={{ fontWeight: 400 }}>{p.path}</div>
                </span>
                <span className="v">
                  <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void bind(p.id)}>
                    绑定
                  </button>
                </span>
              </div>
            ))}
          </section>
        ) : null}
      </div>
    );
  }

  /* ── 已绑定：编辑 + 预览 + 继承链 ── */
  const inheritance = deriveInheritance(active);
  const preview = previewEffectiveJson(active);

  return (
    <div className="stack" data-role="config-project-bound">
      {HONEST_BANNER}

      <section className="card">
        <div className="card-head">
          <h3>{active.name}</h3>
          <span className="chip ok">已绑定</span>
          <span className="card-sub mono" style={{ wordBreak: "break-all" }}>{active.path}</span>
          <span className="grow" />
          <select
            aria-label="切换当前项目"
            value={config.activeProject}
            disabled={busy}
            onChange={(e) => void bind(e.target.value)}
            style={{ maxWidth: 220 }}
          >
            <option value="">未绑定（全局默认）</option>
            {config.projects.map((p) => (
              <option key={p.id} value={p.id}>{p.name}</option>
            ))}
          </select>
          <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => void bind("")}>
            解除绑定
          </button>
          <button type="button" className="btn sm danger" data-write="" disabled={busy} onClick={() => void remove(active.id, active.name)}>
            删除
          </button>
        </div>
        <div className="tiny">切换项目只改变 v4-policies.json 中的 activeProject；不会改动项目目录或 .buddy 文件。</div>
        {addForm}
        {!showAdd ? (
          <div className="plugin-foot">
            <button type="button" className="btn sm" onClick={() => setShowAdd(true)}>
              <Icon name="plus" size={12} /> 新增项目
            </button>
          </div>
        ) : null}
      </section>

      <section className="card" data-role="config-profile-editor">
        <div className="card-head">
          <h3>.buddy/profile.json · 控制面副本</h3>
          <span className="chip outline">v4-policies.json</span>
          <span className="grow" />
          <span className="tiny">保存前校验 JSON 对象，非法不落盘</span>
        </div>
        <label className="field">
          <textarea
            rows={14}
            spellCheck={false}
            value={draftProfile}
            onChange={(e) => setDraftProfile(e.target.value)}
            style={MONO_TEXTAREA}
            aria-label="profile JSON 文本"
          />
        </label>
        {profileError ? (
          <div className="notice bad" role="alert">{profileError}（本次未保存）</div>
        ) : null}
        <div className="plugin-foot">
          <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void saveProfile()}>
            <Icon name="check" size={12} /> 保存 profile
          </button>
          <span className="tiny">文本保存在本机 v4-policies.json 的 config.projects[].profile；不会写入项目目录。</span>
        </div>
      </section>

      <section className="card" data-role="config-overlay-editor">
        <div className="card-head">
          <h3>个人覆写层 · profile.local.json 控制面副本</h3>
          <span className="chip outline">v4-policies.json</span>
          <span className="grow" />
          <span className="tiny">个人层优先于项目 profile（前端合并推导）</span>
        </div>
        <label className="field">
          <textarea
            rows={12}
            spellCheck={false}
            value={draftOverlay}
            onChange={(e) => setDraftOverlay(e.target.value)}
            style={MONO_TEXTAREA}
            aria-label="profile.local.json 覆写 JSON 文本"
          />
        </label>
        {overlayError ? (
          <div className="notice bad" role="alert">{overlayError}（本次未保存）</div>
        ) : null}
        <div className="plugin-foot">
          <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void saveOverlay()}>
            <Icon name="check" size={12} /> 保存个人覆写
          </button>
          <span className="tiny">此处为 v4-policies.json 内的控制面副本；下方「项目 .buddy/profile.local.json」可经后端写入项目目录，全局个人覆写层见「设置 › 个人覆写层」（store_dir/profile.local.json，不进入 Git）。</span>
        </div>
      </section>

      <ProjectLocalProfilePanel projectId={active.id} />

      <section className="card" data-role="config-inheritance">
        <div className="card-head">
          <h3>生效配置预览与继承链</h3>
          <span className="card-sub">前端确定性推导 · 依据见下方说明</span>
        </div>
        <div className="notice">{inheritance.basis}</div>
        {preview && !preview.ok ? (
          <div className="notice bad" role="alert">无法生成生效预览：{preview.error}</div>
        ) : null}
        {preview?.ok ? (
          <pre className="pre" style={{ maxHeight: 320, overflow: "auto", whiteSpace: "pre-wrap" }} data-role="config-effective-preview">
            {preview.json}
          </pre>
        ) : null}
        <div style={{ marginTop: 12 }}>
          {inheritance.rows.map((row) => (
            <div className="inherit-row" key={row.key}>
              <div className="inherit-k">{row.label}<small>{row.key}</small></div>
              <div className="inherit-chain">
                <span className={`layer ${row.profileSummary === "未声明" || row.profileSummary === "解析失败" ? "none" : ""}`}>
                  <small>项目 profile</small>{row.profileSummary}
                </span>
                <span className="inherit-arrow">→</span>
                <span className={`layer ${row.overlaySummary === "未声明" || row.overlaySummary === "解析失败" ? "none" : ""}`}>
                  <small>个人 overlay</small>{row.overlaySummary}
                </span>
                <span className="inherit-arrow">→</span>
                <span className={`layer override ${row.state === "empty" || row.state === "error" ? "none" : ""}`}>
                  <small>合并生效（前端推导）</small>{row.effectiveSummary}
                </span>
              </div>
            </div>
          ))}
        </div>
        <div className="v4-note" style={{ padding: "8px 0 0" }}>
          继承链仅由已保存的 profile / overlay 文本合并推导（overlay 优先）；MCP 中心、客户端接入状态与技能清单在各自分区真实展示，不混入本预览。运行时解析需后端接入，当前不会被网关执行。
        </div>
      </section>

      <section className="card">
        <div className="card-head">
          <h3>快捷入口</h3>
          <span className="card-sub">项目配置只联动控制面，不改账号数据</span>
        </div>
        <div className="plugin-foot">
          <button type="button" className="btn sm" onClick={() => navigate("/v4/routing")}>去路由</button>
          <button type="button" className="btn sm" onClick={() => selectConfigTab("wiring")}>客户端接入</button>
          <button type="button" className="btn sm" onClick={() => selectConfigTab("library")}>内容库</button>
        </div>
      </section>
    </div>
  );
}

/* ── 内容库分区（MCP 真实 + 技能只读 + 提示词诚实空态） ─────────────── */

export function ConfigLibrarySection() {
  // 三.8 收尾：get_mcp_servers 已在 demo 登记只读 mock，正常走 api 消费；失败由 DataState 错误 + 重试呈现。
  const mcp = useAsyncData(() => api.getMcpServers());
  const skills = useAsyncData(() => api.listSkills());
  const [syncTarget, setSyncTarget] = useState<string | null>(null);
  const [syncBusy, setSyncBusy] = useState(false);

  async function sync(target: string, label: string) {
    // apply_mcp_sync 在 demo 下由 B4 内存 mock 承接，走同一套成功/失败与 mcp.reload() 刷新路径。
    if (!mcp.data) return;
    const ids = mcp.data.servers.filter((s) => s.enabled).map((s) => s.id);
    if (!ids.length) {
      toast("没有已启用的 MCP 服务可同步");
      return;
    }
    setSyncBusy(true);
    setSyncTarget(target);
    try {
      const res = await api.applyMcpSync(target, ids);
      await mcp.reload();
      toast(res.ok ? `已同步到 ${label}` : `同步未完成：${JSON.stringify(res).slice(0, 140)}`);
    } catch (e) {
      toast(`同步失败：${api.asError(e)}`);
    } finally {
      setSyncBusy(false);
      setSyncTarget(null);
    }
  }

  return (
    <div className="stack" data-role="config-library">
      {api.isDemoMode() ? (
        <div className="notice" data-role="config-library-demo-note">
          演示模式：MCP 服务器 / 技能清单与同步写操作均走 demo 内存 mock（不写本机客户端配置）；真实模式下写入桌面端后端。
        </div>
      ) : null}
      <section className="card">
        <div className="card-head">
          <h3>MCP 服务器</h3>
          <span className="card-sub">来自 get_mcp_servers · 真实中心数据</span>
          <span className="grow" />
          <button type="button" className="btn sm ghost" onClick={() => void mcp.reload()}>刷新</button>
        </div>
        <DataState loading={mcp.loading} error={mcp.error} />
        {mcp.data ? (
          mcp.data.servers.length ? (
            <div className="tbl-wrap">
              <table className="tbl" style={{ minWidth: 620 }}>
                <thead><tr><th>名称</th><th>传输</th><th>命令 / 地址</th><th>状态</th></tr></thead>
                <tbody>
                  {mcp.data.servers.map((s) => (
                    <tr key={s.id}>
                      <td><b>{s.name}</b><div className="tiny mono">{s.id}</div>{s.description ? <div className="tiny">{s.description}</div> : null}</td>
                      <td><span className="chip outline">{s.transport}</span></td>
                      <td className="mono tiny" style={{ wordBreak: "break-all" }}>
                        {s.transport === "stdio" ? [s.command, ...(s.args ?? [])].join(" ") : s.url || "—"}
                      </td>
                      <td><span className={`chip ${s.enabled ? "ok" : ""}`}>{s.enabled ? "已启用" : "已停用"}</span></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : <div className="empty" style={{ padding: 18 }}><p>尚未配置 MCP 服务器。</p></div>
        ) : null}
      </section>

      <section className="card">
        <div className="card-head">
          <h3>MCP 同步目标</h3>
          <span className="card-sub">真实客户端配置状态 · apply_mcp_sync</span>
        </div>
        {mcp.data ? (
          mcp.data.targets.length ? (
            <div className="tbl-wrap">
              <table className="tbl" style={{ minWidth: 660 }}>
                <thead><tr><th>目标</th><th>状态</th><th>配置文件</th><th>托管服务</th><th /></tr></thead>
                <tbody>
                  {mcp.data.targets.map((t) => (
                    <tr key={t.target}>
                      <td><b>{t.label}</b><div className="tiny mono">{t.target}</div></td>
                      <td><span className={`chip ${t.status === "wired" ? "ok" : t.status === "drifted" || t.status === "parse-failed" ? "warn" : ""}`}>{t.status}</span></td>
                      <td className="mono tiny" style={{ wordBreak: "break-all", maxWidth: 260 }}>{t.path}</td>
                      <td className="tiny">
                        {t.managedIds?.length ? t.managedIds.join("、") : "—"}
                        {t.error ? <div className="notice bad" style={{ marginTop: 4 }}>{t.error}</div> : null}
                      </td>
                      <td>
                        <button
                          type="button"
                          className="btn sm"
                          data-write=""
                          disabled={syncBusy || syncTarget === t.target}
                          onClick={() => void sync(t.target, t.label)}
                        >
                          {syncTarget === t.target ? "同步中…" : "同步已启用"}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : <div className="tiny">没有检测到 MCP 目标客户端。</div>
        ) : null}
        <div className="notice" style={{ marginTop: 10 }}>同步调用 apply_mcp_sync，只写入已启用的服务。</div>
      </section>

      <section className="card">
        <div className="card-head">
          <h3>技能 Skills</h3>
          <span className="card-sub">来自 list_skills · 本机用户级 skills 目录（只读）</span>
          <span className="grow" />
          <button type="button" className="btn sm ghost" onClick={() => void skills.reload()}>刷新</button>
        </div>
        <DataState loading={skills.loading} error={skills.error} />
        {skills.data ? (
          skills.data.skills.length ? (
            <div className="tbl-wrap">
              <table className="tbl" style={{ minWidth: 640 }}>
                <thead><tr><th>技能</th><th>目录</th><th>版本</th><th>状态</th><th>来源</th></tr></thead>
                <tbody>
                  {skills.data.skills.map((s: SkillEntry) => (
                    <tr key={s.dirName}>
                      <td><b>{s.name}</b>{s.description ? <div className="tiny">{s.description}</div> : null}</td>
                      <td className="mono tiny">{s.dirName}</td>
                      <td className="tiny">{s.version ?? "—"}</td>
                      <td>
                        <span className={`chip ${s.enabled ? "ok" : ""}`}>{s.enabled ? "已启用" : "已停用"}</span>
                        {s.inconsistent ? <span className="chip warn" style={{ marginLeft: 4 }}>状态不一致</span> : null}
                        {!s.hasFrontmatter ? <span className="chip warn" style={{ marginLeft: 4 }}>无 frontmatter</span> : null}
                      </td>
                      <td>{s.agentCreated ? <span className="chip outline">Agent 创建</span> : <span className="chip outline">用户目录</span>}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : <div className="empty" style={{ padding: 18 }}><p>用户级 skills 目录为空。</p></div>
        ) : null}
        <div className="v4-note" style={{ padding: "8px 0 0" }}>
          本分区只读展示技能清单；启停会改写 SKILL.md frontmatter（set_skill_enabled 已具备），v4 配置页不提供写开关，避免与扩展页状态漂移。
        </div>
      </section>

      <PromptsPolicyPanel />
    </div>
  );
}

/* ── 预设包分区（诚实空态） ───────────────────────────────────────── */

export function ConfigPresetsSection() {
  // A9：预设包改为读写 v4-policies.json 的 presets 段（本地 installed 标记，不做在线市场）。
  return <PresetsPolicyPanel />;
}
