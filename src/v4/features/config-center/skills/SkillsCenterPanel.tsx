/**
 * Skill 管理中心：列表 / 启停 / 导入 / 删除卸载 / 跨版本同步 / 存储目录。
 *
 * 数据与写操作走后端真实命令；跨版本同步（copy_skills_cross）是本仓现有的「多 Agent
 * 同步目标」形态；远端 git 仓库托管在后端尚未实现，存储分区只暴露用户级目录与打开入口。
 */
import { useCallback, useMemo, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  copySkillsCross,
  deleteSkill,
  listSkills,
  openSkillsDir,
  setSkillEnabled,
} from "@/lib/api/config-center";
import type { Region, SkillEntry } from "@/lib/types";
import { useAsyncData } from "../../../useAsyncData";
import { Icon, SectionCard } from "../../../ui";
import { Switch } from "../shared";
import { SkillImportDialog } from "./SkillImportDialog";

const REGION_LABEL: Record<Region, string> = {
  cn: "豆包国内版",
  global: "豆包国际版",
};

export function SkillsCenterPanel() {
  const [region, setRegion] = useState<Region>("cn");
  const skills = useAsyncData(() => listSkills(region));
  const [importOpen, setImportOpen] = useState(false);
  const [busyDir, setBusyDir] = useState<string | null>(null);
  const [copyBusy, setCopyBusy] = useState(false);

  const reload = useCallback(() => {
    void skills.reload();
  }, [skills]);

  async function toggleSkill(entry: SkillEntry, next: boolean) {
    setBusyDir(entry.dirName);
    try {
      await setSkillEnabled(region, entry.dirName, next);
      await skills.reload();
      toast(next ? `已启用「${entry.name}」` : `已停用「${entry.name}」`);
    } catch (e) {
      toast(`操作失败：${asError(e)}`);
    } finally {
      setBusyDir(null);
    }
  }

  async function handleDelete(entry: SkillEntry) {
    const ok = window.confirm(
      `确认删除 skill「${entry.name}」（目录 ${entry.dirName}）？\n删除前会把整目录快照到备份区。`,
    );
    if (!ok) return;
    setBusyDir(entry.dirName);
    try {
      await deleteSkill(region, entry.dirName);
      await skills.reload();
      toast("skill 已删除");
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    } finally {
      setBusyDir(null);
    }
  }

  async function handleCopyCross() {
    const target: Region = region === "cn" ? "global" : "cn";
    setCopyBusy(true);
    try {
      const report = await copySkillsCross(region, target);
      await skills.reload();
      const parts = [
        report.copied.length ? `补齐 ${report.copied.length} 个` : "",
        report.skippedConflict.length ? `冲突保留 ${report.skippedConflict.length} 个` : "",
        report.skippedIdentical.length ? `已存在 ${report.skippedIdentical.length} 个` : "",
      ].filter(Boolean).join("，");
      toast(`已同步到${REGION_LABEL[target]}：${parts || "无变更"}`);
    } catch (e) {
      toast(`跨版本同步失败：${asError(e)}`);
    } finally {
      setCopyBusy(false);
    }
  }

  async function handleOpenDir(which: Region) {
    try {
      await openSkillsDir(which);
    } catch (e) {
      toast(`打开目录失败：${asError(e)}`);
    }
  }

  const list = useMemo(() => skills.data?.skills ?? [], [skills.data]);
  const target: Region = region === "cn" ? "global" : "cn";

  return (
    <div className="stack" data-role="config-skills-center">
      <SectionCard
        title="技能 Skills"
        subtitle={`来自 list_skills · ${REGION_LABEL[region]} · 共 ${list.length} 个`}
        actions={
          <>
            <div className="plugin-foot" style={{ gap: 6 }}>
              {(Object.keys(REGION_LABEL) as Region[]).map((which) => (
                <button
                  key={which}
                  type="button"
                  role="tab"
                  aria-selected={region === which}
                  className={`chip ${region === which ? "info" : "outline"}`}
                  style={{ cursor: "pointer" }}
                  onClick={() => setRegion(which)}
                >
                  {REGION_LABEL[which]}
                </button>
              ))}
            </div>
            <button type="button" className="btn sm ghost" onClick={reload}>
              <Icon name="refresh" size={13} /> 刷新
            </button>
            <button
              type="button"
              className="btn sm"
              data-write=""
              disabled={copyBusy}
              onClick={() => void handleCopyCross()}
            >
              <Icon name="arrowRight" size={13} /> 同步到{REGION_LABEL[target]}
            </button>
            <button type="button" className="btn sm primary" data-write="" onClick={() => setImportOpen(true)}>
              <Icon name="upload" size={13} /> 导入 Skill
            </button>
          </>
        }
      >
        {skills.loading ? <div className="notice">正在读取…</div> : null}
        {skills.error ? <div className="notice bad" role="alert">读取失败：{skills.error}</div> : null}
        {skills.data && list.length === 0 ? (
          <div className="empty" style={{ padding: 18 }}>
            <p>当前版本下还没有 skill，点「导入 Skill」从本地目录或 zip 接入。</p>
          </div>
        ) : null}
        {list.length > 0 ? (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr><th>名称</th><th>目录 / 版本</th><th>来源</th><th>状态</th><th>启用</th><th>操作</th></tr>
              </thead>
              <tbody>
                {list.map((entry) => (
                  <tr key={entry.dirName}>
                    <td>
                      <b>{entry.name}</b>
                      {entry.description ? <div className="tiny" style={{ maxWidth: 260 }}>{entry.description}</div> : null}
                    </td>
                    <td>
                      <span className="mono tiny">{entry.dirName}</span>
                      {entry.version ? <div className="tiny">v{entry.version}</div> : null}
                    </td>
                    <td>
                      <span className={`chip ${entry.agentCreated ? "outline" : "neutral"}`}>
                        {entry.agentCreated ? "自建" : "内置 / 随包"}
                      </span>
                    </td>
                    <td>
                      {entry.inconsistent ? <span className="chip warn">状态不一致</span> : null}
                      {!entry.hasFrontmatter ? <span className="chip bad">无 frontmatter</span> : null}
                      {!entry.inconsistent && entry.hasFrontmatter ? <span className="chip ok">正常</span> : null}
                    </td>
                    <td>
                      <Switch
                        on={entry.enabled}
                        label={`启用 ${entry.name}`}
                        disabled={busyDir === entry.dirName || !entry.hasFrontmatter}
                        onChange={() => void toggleSkill(entry, !entry.enabled)}
                      />
                    </td>
                    <td className="nowrap">
                      <button type="button" className="btn sm danger" data-write="" disabled={busyDir === entry.dirName} onClick={() => void handleDelete(entry)}>
                        <Icon name="trash" size={12} /> 删除
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : null}
      </SectionCard>

      <SectionCard title="存储目录" subtitle="用户级 skills 目录；内置 skill 随程序包管理，不在此删除">
        <div className="plugin-foot" style={{ gap: 10, flexWrap: "wrap" }}>
          {(Object.keys(REGION_LABEL) as Region[]).map((which) => (
            <button
              key={which}
              type="button"
              className="btn sm ghost"
              onClick={() => void handleOpenDir(which)}
            >
              <Icon name="file" size={13} /> 打开{REGION_LABEL[which]}目录
            </button>
          ))}
        </div>
        <div className="v4-note" style={{ padding: "8px 0 0" }}>
          从 git 仓库拉取 skill 的「仓库管理」后端尚未接入；当前以本地目录 / zip 导入为准，导入后的文件都落在上述用户级目录。
        </div>
      </SectionCard>

      <SkillImportDialog
        open={importOpen}
        region={region}
        onClose={() => setImportOpen(false)}
        onImported={reload}
      />
    </div>
  );
}
