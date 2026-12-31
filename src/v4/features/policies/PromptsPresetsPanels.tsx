// A9：提示词 / 预设包策略面板（真实持久化到 v4-policies.json 的 prompts / presets 段）。
// 数据走 useV4Policies（A2-21 串行队列 + 段级合并保存）；默认空 items，不造假种子。
// 预设的 installed 仅为本地「已导入/已安装」标记，不执行在线市场下载或插件校验（见卡片副文案）。
import { useState } from "react";
import { toast } from "sonner";

import type { V4Policies, V4PresetItem, V4PromptItem } from "@/lib/api/policies";
import { Icon } from "../../ui";
import { PolicyState } from "./shared";
import { uid, useV4Policies, type V4PoliciesApi } from "./useV4Policies";

/** 可投影的 Agent 指令文件目标（与 Rust `prompt_files::PROJECTION_TARGETS` 对齐）。 */
const PROJECTION_TARGETS: { id: string; label: string; file: string }[] = [
  { id: "claude-code", label: "Claude Code", file: "~/.claude/CLAUDE.md" },
  { id: "codex", label: "Codex", file: "~/.codex/AGENTS.md" },
  { id: "opencode", label: "opencode", file: "~/.config/opencode/AGENTS.md" },
  { id: "dsh", label: "DeepSeek Harness", file: "~/.dsh/AGENTS.md" },
  { id: "kimi", label: "Kimi Code", file: "~/.kimi-code/AGENTS.md" },
  { id: "zcode", label: "ZCode", file: "~/.zcode/AGENTS.md" },
  { id: "codebuddy", label: "CodeBuddy", file: "~/.codebuddy/CODEBUDDY.md" },
  { id: "gemini", label: "Gemini CLI", file: "~/.gemini/GEMINI.md" },
  { id: "copilot", label: "GitHub Copilot", file: "~/.copilot/copilot-instructions.md" },
  { id: "pi", label: "Pi", file: "~/.pi/agent/AGENTS.md" },
  { id: "grokbuild", label: "Grok Build", file: "~/.grok/AGENTS.md" },
  { id: "mcode", label: "MiniMax Code", file: "~/.minimax/AGENTS.md" },
  { id: "agy", label: "Antigravity", file: "~/.gemini/AGENTS.md" },
  { id: "omp", label: "Oh My Pi", file: "~/.omp/agent/AGENTS.md" },
];

function targetLabel(id: string): string {
  return PROJECTION_TARGETS.find((t) => t.id === id)?.label ?? id;
}

function useSegmentSave(api: V4PoliciesApi) {
  const [busy, setBusy] = useState(false);
  async function save(key: "prompts" | "presets", value: unknown, okMessage: string): Promise<boolean> {
    if (!api.policies) return false;
    setBusy(true);
    try {
      // 段级合并由 hook 内部重读 fresh 后完成；这里仅构造完整 next。
      const next = { ...api.policies, [key]: value } as V4Policies;
      return await api.save(next, okMessage);
    } finally {
      setBusy(false);
    }
  }
  return { busy, save };
}

/* ── 提示词 / 规则 ─────────────────────────────────────────────────── */

export function PromptsPolicyPanel() {
  const api = useV4Policies();
  const { busy, save } = useSegmentSave(api);
  const items = api.policies?.prompts.items ?? [];

  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [content, setContent] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [targets, setTargets] = useState<string[]>([]);

  function startAdd() {
    setEditingId("new");
    setName("");
    setContent("");
    setEnabled(true);
    setTargets([]);
  }
  function startEdit(p: V4PromptItem) {
    setEditingId(p.id);
    setName(p.name);
    setContent(p.content);
    setEnabled(p.enabled);
    setTargets(p.targets ?? []);
  }
  function cancel() {
    setEditingId(null);
    setName("");
    setContent("");
    setEnabled(true);
    setTargets([]);
  }
  function toggleTarget(id: string) {
    setTargets((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  }

  async function submit() {
    const trimmed = name.trim();
    if (!trimmed) {
      toast("请填写提示词名称");
      return;
    }
    const next: V4PromptItem[] = editingId === "new"
      ? [...items, { id: uid("prompt"), name: trimmed, content, enabled, targets }]
      : items.map((p) => (p.id === editingId ? { ...p, name: trimmed, content, enabled, targets } : p));
    const ok = await save("prompts", { items: next }, "提示词已保存到 v4-policies.json");
    if (ok) cancel();
  }

  async function toggle(p: V4PromptItem) {
    const next = items.map((x) => (x.id === p.id ? { ...x, enabled: !x.enabled } : x));
    await save("prompts", { items: next }, p.enabled ? `已停用提示词「${p.name}」` : `已启用提示词「${p.name}」`);
  }

  async function remove(p: V4PromptItem) {
    if (!window.confirm(`确认删除提示词「${p.name}」？此操作只改本机 v4-policies.json。`)) return;
    const next = items.filter((x) => x.id !== p.id);
    await save("prompts", { items: next }, `已删除提示词「${p.name}」`);
    if (editingId === p.id) cancel();
  }

  return (
    <section className="card" data-role="config-prompts-empty">
      <div className="card-head">
        <h3>提示词 / 规则</h3>
        <span className="chip outline">v4-policies.prompts</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={busy || !api.policies} onClick={startAdd}>
          <Icon name="plus" size={12} /> 新增提示词
        </button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      {api.policies ? (
        <>
          {items.length ? (
            <div className="stack" style={{ gap: 8 }}>
              {items.map((p) => (
                <div className="kv" key={p.id} data-prompt={p.id} style={{ alignItems: "flex-start" }}>
                  <span className="k">
                    {p.name}
                    <span className={`chip ${p.enabled ? "ok" : ""}`} style={{ marginLeft: 6 }}>{p.enabled ? "已启用" : "已停用"}</span>
                    {p.content ? <div className="tiny" style={{ fontWeight: 400, whiteSpace: "pre-wrap" }}>{p.content}</div> : null}
                    {p.targets?.length ? (
                      <div className="tiny" style={{ fontWeight: 400, marginTop: 2 }}>
                        投影到：{p.targets.map(targetLabel).join("、")}
                      </div>
                    ) : null}
                  </span>
                  <span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
                    <button type="button" className={`switch ${p.enabled ? "on" : ""}`} role="switch" aria-checked={p.enabled}
                      aria-label={`切换提示词 ${p.name}`} data-write="" disabled={busy} onClick={() => void toggle(p)} />
                    <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => startEdit(p)}>编辑</button>
                    <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => void remove(p)}>删除</button>
                  </span>
                </div>
              ))}
            </div>
          ) : (
            <div className="empty" style={{ padding: 18 }}>
              <p>尚未添加提示词 / 规则。点击「新增提示词」创建，内容保存在本机 v4-policies.json 的 prompts 段。</p>
            </div>
          )}

          {editingId ? (
            <section className="card" data-role="prompt-edit-form" style={{ marginTop: 12 }}>
              <div className="card-head"><h3>{editingId === "new" ? "新增提示词" : "编辑提示词"}</h3></div>
              <div className="v4-form-grid">
                <label className="field"><span>名称</span>
                  <input value={name} onChange={(e) => setName(e.target.value)} placeholder="例如 代码评审风格" />
                </label>
                <label className="field"><span>启用</span>
                  <button type="button" className={`switch ${enabled ? "on" : ""}`} role="switch" aria-checked={enabled}
                    aria-label="启用该提示词" onClick={() => setEnabled((v) => !v)} />
                </label>
              </div>
              <label className="field" style={{ marginTop: 8 }}><span>内容</span>
                <textarea rows={5} value={content} onChange={(e) => setContent(e.target.value)}
                  style={{ width: "100%", fontFamily: "ui-monospace, monospace", fontSize: 12 }} placeholder="提示词正文" />
              </label>
              <div className="field" style={{ marginTop: 8 }}>
                <span>投影到 Agent 指令文件（启用后保存即写入托管块，保留你原有内容，改前备份 .bak）</span>
                <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginTop: 6 }}>
                  {PROJECTION_TARGETS.map((t) => {
                    const active = targets.includes(t.id);
                    return (
                      <button key={t.id} type="button" className={`chip ${active ? "ok" : "outline"}`}
                        title={t.file} data-write="" aria-pressed={active}
                        onClick={() => toggleTarget(t.id)}>
                        {t.label}
                      </button>
                    );
                  })}
                </div>
              </div>
              <div className="plugin-foot">
                <button type="button" className="btn sm primary" data-write="" disabled={busy} onClick={() => void submit()}>
                  <Icon name="check" size={12} /> {busy ? "保存中…" : "保存"}
                </button>
                <button type="button" className="btn sm" onClick={cancel}>取消</button>
              </div>
            </section>
          ) : null}
        </>
      ) : null}
    </section>
  );
}

/* ── 预设包 ─────────────────────────────────────────────────────────── */

export function PresetsPolicyPanel() {
  const api = useV4Policies();
  const { busy, save } = useSegmentSave(api);
  const items = api.policies?.presets.items ?? [];

  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [content, setContent] = useState("");

  function startAdd() {
    setEditingId("new");
    setName("");
    setDescription("");
    setContent("");
  }
  function startEdit(p: V4PresetItem) {
    setEditingId(p.id);
    setName(p.name);
    setDescription(p.description);
    setContent(p.content);
  }
  function cancel() {
    setEditingId(null);
    setName("");
    setDescription("");
    setContent("");
  }

  async function submit() {
    const trimmed = name.trim();
    if (!trimmed) {
      toast("请填写预设名称");
      return;
    }
    const next: V4PresetItem[] = editingId === "new"
      ? [...items, { id: uid("preset"), name: trimmed, description: description.trim(), content, installed: false }]
      : items.map((p) => (p.id === editingId ? { ...p, name: trimmed, description: description.trim(), content } : p));
    const ok = await save("presets", { items: next }, "预设包已保存到 v4-policies.json");
    if (ok) cancel();
  }

  async function toggleInstalled(p: V4PresetItem) {
    const next = items.map((x) => (x.id === p.id ? { ...x, installed: !x.installed } : x));
    await save("presets", { items: next }, p.installed ? `已标记预设「${p.name}」为未安装` : `已导入 / 安装预设「${p.name}」（本地标记）`);
  }

  async function remove(p: V4PresetItem) {
    if (!window.confirm(`确认删除预设「${p.name}」？此操作只改本机 v4-policies.json。`)) return;
    const next = items.filter((x) => x.id !== p.id);
    await save("presets", { items: next }, `已删除预设「${p.name}」`);
    if (editingId === p.id) cancel();
  }

  return (
    <section className="card" data-role="config-presets-empty">
      <div className="card-head">
        <h3>预设包</h3>
        <span className="chip outline">v4-policies.presets</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={busy || !api.policies} onClick={startAdd}>
          <Icon name="plus" size={12} /> 新增预设
        </button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      {api.policies ? (
        <>
          {items.length ? (
            <div className="stack" style={{ gap: 8 }}>
              {items.map((p) => (
                <div className="kv" key={p.id} data-preset={p.id} style={{ alignItems: "flex-start" }}>
                  <span className="k">
                    {p.name}
                    <span className={`chip ${p.installed ? "ok" : ""}`} style={{ marginLeft: 6 }}>{p.installed ? "已安装" : "未安装"}</span>
                    {p.description ? <div className="tiny" style={{ fontWeight: 400 }}>{p.description}</div> : null}
                    {p.content ? <div className="tiny mono" style={{ fontWeight: 400, whiteSpace: "pre-wrap" }}>{p.content}</div> : null}
                  </span>
                  <span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
                    <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void toggleInstalled(p)}>
                      {p.installed ? "取消安装" : "导入 / 安装"}
                    </button>
                    <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => startEdit(p)}>编辑</button>
                    <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => void remove(p)}>删除</button>
                  </span>
                </div>
              ))}
            </div>
          ) : (
            <div className="empty" style={{ padding: 24 }}>
              <div style={{ display: "inline-flex" }}><Icon name="layers" size={22} /></div>
              <h3>尚未添加预设包</h3>
              <p>点击「新增预设」在本机 v4-policies.json 维护预设清单；「导入 / 安装」仅记录本地 installed 标记，不执行在线市场下载或插件校验。预设定位为可 git 分享的本地文件。</p>
            </div>
          )}

          {editingId ? (
            <section className="card" data-role="preset-edit-form" style={{ marginTop: 12 }}>
              <div className="card-head"><h3>{editingId === "new" ? "新增预设" : "编辑预设"}</h3></div>
              <div className="v4-form-grid">
                <label className="field"><span>名称</span>
                  <input value={name} onChange={(e) => setName(e.target.value)} placeholder="例如 前端团队默认" />
                </label>
                <label className="field"><span>描述</span>
                  <input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="一句话说明" />
                </label>
              </div>
              <label className="field" style={{ marginTop: 8 }}><span>内容（清单 / 配置文本）</span>
                <textarea rows={5} value={content} onChange={(e) => setContent(e.target.value)}
                  style={{ width: "100%", fontFamily: "ui-monospace, monospace", fontSize: 12 }} placeholder="预设包含的配置项 / 条目" />
              </label>
              <div className="plugin-foot">
                <button type="button" className="btn sm primary" data-write="" disabled={busy} onClick={() => void submit()}>
                  <Icon name="check" size={12} /> {busy ? "保存中…" : "保存"}
                </button>
                <button type="button" className="btn sm" onClick={cancel}>取消</button>
              </div>
            </section>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
