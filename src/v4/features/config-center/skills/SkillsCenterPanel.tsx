/**
 * Skills 中心 —— 移植 cc-switch `SkillsPage` / `UnifiedSkillsPanel`。
 *
 * 四个子页签：已安装（17 客户端矩阵 + 更新检查 / 更新全部 + 重新同步 + 同步方式 + 未管理导入 +
 * 缺失记录清理）/ 发现（仓库管理与发现安装 + 私有仓库访问令牌）/ skills.sh（搜索与安装）/
 * 备份与存储（卸载备份恢复与删除、本地元数据刷新、存储位置迁移）；另支持从 ZIP 安装。
 * 数据与写操作全部走 `skill_center_*` 真实命令；样式沿用本仓 v4 Rhea 体系。
 */
import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  skillCenterAddRepo,
  skillCenterBackups,
  skillCenterCheckUpdates,
  skillCenterDelete,
  skillCenterDeleteBackup,
  skillCenterDeleteRepoToken,
  skillCenterDiscover,
  skillCenterDiscoverRepo,
  skillCenterImportUnmanaged,
  skillCenterInstall,
  skillCenterInstallSh,
  skillCenterInstallZip,
  skillCenterList,
  skillCenterMigrateStorage,
  skillCenterMissing,
  skillCenterOpenDir,
  skillCenterRefreshMetadata,
  skillCenterRemoveMissing,
  skillCenterRemoveRepo,
  skillCenterRepoTokens,
  skillCenterResync,
  skillCenterRestoreBackup,
  skillCenterSearchSh,
  skillCenterSetRepoToken,
  skillCenterSetSettings,
  skillCenterToggleApp,
  skillCenterToggleRepo,
  skillCenterUpdate,
  type AgentSkill,
  type DiscoverableSkill,
  type McpAppKey,
  type McpApps,
  type MigrationResult,
  type RepoTokenList,
  type SkillBackupEntry,
  type SkillDiscoveryResult,
  type SkillRepo,
  type SkillRepoFailure,
  type SkillStorageLocation,
  type SkillSyncMethod,
  type SkillUpdateInfo,
  type SkillsShSearchResult,
  type SkillsShSkill,
  type ZipInstallResult,
} from "@/lib/api/center";
import { useAsyncData } from "../../../useAsyncData";
import { Chip, EmptyState, Icon, SectionCard, SegTabs, V4Drawer } from "../../../ui";
import { Switch } from "../shared";

const ALL_APP_KEYS: McpAppKey[] = [
  "claude",
  "codex",
  "gemini",
  "grokbuild",
  "opencode",
  "agy",
  "copilot",
  "dsh",
  "kimi",
  "codebuddy",
  "mcode",
  "hermes",
  "workbuddy",
  "pi",
  "omp",
  "zcode",
  "qoder",
];

function appsFromKeys(keys: readonly string[]): McpApps {
  const out = {} as McpApps;
  for (const key of ALL_APP_KEYS) out[key] = keys.includes(key);
  return out;
}

type SkillTab = "installed" | "discover" | "sh" | "backup";

export function SkillsCenterPanel() {
  const view = useAsyncData(skillCenterList);
  const data = view.data;
  const [tab, setTab] = useState<SkillTab>("installed");
  const [query, setQuery] = useState("");

  // 已安装页状态
  const [updates, setUpdates] = useState<SkillUpdateInfo[]>([]);
  const [updateFailures, setUpdateFailures] = useState<SkillRepoFailure[]>([]);
  const [checking, setChecking] = useState(false);
  const [updatingAll, setUpdatingAll] = useState(false);
  const [busyCell, setBusyCell] = useState<string | null>(null);
  const [resyncing, setResyncing] = useState(false);
  const [syncFailures, setSyncFailures] = useState<string[]>([]);
  const [savingMethod, setSavingMethod] = useState(false);
  const [busySkill, setBusySkill] = useState<string | null>(null);
  const [importingDir, setImportingDir] = useState<string | null>(null);

  // 发现页状态
  const [discovery, setDiscovery] = useState<SkillDiscoveryResult | null>(null);
  const [discovering, setDiscovering] = useState(false);
  const [repoInput, setRepoInput] = useState("");
  const [branchInput, setBranchInput] = useState("");
  const [repoBusy, setRepoBusy] = useState(false);
  const [installingKey, setInstallingKey] = useState<string | null>(null);
  const [discoverRepoBusy, setDiscoverRepoBusy] = useState<string | null>(null);

  // skills.sh 页状态
  const [shQuery, setShQuery] = useState("");
  const [shResult, setShResult] = useState<SkillsShSearchResult | null>(null);
  const [shLoading, setShLoading] = useState(false);
  const [shInstalling, setShInstalling] = useState<string | null>(null);

  // ZIP 安装抽屉
  const [zipOpen, setZipOpen] = useState(false);
  const [zipPath, setZipPath] = useState("");
  const [zipBusy, setZipBusy] = useState(false);
  const [zipResult, setZipResult] = useState<ZipInstallResult | null>(null);

  // 备份 / 存储 / 缺失记录 / 仓库令牌
  const [backups, setBackups] = useState<SkillBackupEntry[]>([]);
  const [backupsLoading, setBackupsLoading] = useState(false);
  const [backupBusy, setBackupBusy] = useState<string | null>(null);
  const [missingIds, setMissingIds] = useState<string[]>([]);
  const [removingMissing, setRemovingMissing] = useState(false);
  const [migrating, setMigrating] = useState(false);
  const [migrationResult, setMigrationResult] = useState<MigrationResult | null>(null);
  const [refreshingMeta, setRefreshingMeta] = useState(false);
  const [tokens, setTokens] = useState<RepoTokenList>({ hosts: [], secureStorage: false });
  const [tokenHost, setTokenHost] = useState("github.com");
  const [tokenValue, setTokenValue] = useState("");
  const [tokenBusy, setTokenBusy] = useState(false);
  // 恢复备份时选择要同时启用的目标客户端（对应 cc-switch SkillRestoreDialog）
  const [restoreTarget, setRestoreTarget] = useState<SkillBackupEntry | null>(null);
  const [restoreApp, setRestoreApp] = useState<string>("");

  const skills = data?.skills ?? [];
  const appInfos = data?.appInfos ?? [];
  const repos = data?.repos ?? [];
  const unmanaged = data?.unmanaged ?? [];
  const syncMethod: SkillSyncMethod = data?.settings.syncMethod === "symlink" ? "symlink" : "copy";
  const storageLocation: SkillStorageLocation =
    data?.settings.storageLocation === "unified" ? "unified" : "cc_switch";

  const reload = useCallback(async () => {
    await view.reload();
  }, [view]);

  useEffect(() => {
    skillCenterMissing()
      .then((ids) => setMissingIds(Array.isArray(ids) ? ids : []))
      .catch(() => undefined);
  }, [data]);

  const loadBackups = useCallback(async () => {
    setBackupsLoading(true);
    try {
      const list = await skillCenterBackups();
      setBackups(Array.isArray(list) ? list : []);
    } catch (e) {
      toast(`读取备份失败：${asError(e)}`);
    } finally {
      setBackupsLoading(false);
    }
  }, []);

  const loadTokens = useCallback(async () => {
    try {
      const list = await skillCenterRepoTokens();
      setTokens({ hosts: list.hosts ?? [], secureStorage: Boolean(list.secureStorage) });
    } catch {
      // 令牌清单读取失败不挡仓库管理
    }
  }, []);

  useEffect(() => {
    if (tab === "backup") void loadBackups();
    if (tab === "discover") void loadTokens();
  }, [tab, loadBackups, loadTokens]);

  const installedIds = useMemo(() => new Set(skills.map((skill) => skill.id)), [skills]);
  const updateById = useMemo(() => {
    const map: Record<string, SkillUpdateInfo> = {};
    for (const item of updates) map[item.id] = item;
    return map;
  }, [updates]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return skills;
    return skills.filter((skill) =>
      [skill.id, skill.name, skill.description, skill.directory, skill.repoOwner ?? "", skill.repoName ?? ""]
        .join("\n")
        .toLowerCase()
        .includes(q),
    );
  }, [skills, query]);

  function labelOf(app: string): string {
    return appInfos.find((info) => info.app === app)?.label ?? app;
  }

  // ─── 已安装页动作 ──────────────────────────────────────────────────────────

  async function handleToggle(skill: AgentSkill, app: McpAppKey, enabled: boolean) {
    const cellKey = `${skill.id}:${app}`;
    setBusyCell(cellKey);
    try {
      await skillCenterToggleApp(skill.id, app, enabled);
      await reload();
    } catch (e) {
      toast(`切换失败：${asError(e)}`);
    } finally {
      setBusyCell(null);
    }
  }

  async function handleColumnToggle(app: McpAppKey, label: string, enable: boolean) {
    const targets = skills.filter((skill) => Boolean(skill.apps[app]) !== enable);
    if (targets.length === 0) return;
    setBusyCell(`column:${app}`);
    let failedCount = 0;
    for (const skill of targets) {
      try {
        await skillCenterToggleApp(skill.id, app, enable);
      } catch {
        failedCount += 1;
      }
    }
    await reload();
    setBusyCell(null);
    if (failedCount > 0) toast(`${label}：${failedCount} 个 Skill 切换失败`);
    else toast(enable ? `已在 ${label} 启用 ${targets.length} 个 Skill` : `已在 ${label} 停用 ${targets.length} 个 Skill`);
  }

  async function handleDelete(skill: AgentSkill) {
    const labels = appInfos.filter((info) => skill.apps[info.app as McpAppKey]).map((info) => info.label);
    const note = labels.length > 0 ? `\n同时会从 ${labels.join("、")} 的 skills 目录移除该 Skill。` : "";
    if (!window.confirm(`确认删除 Skill「${skill.name}」？${note}`)) return;
    setBusySkill(skill.id);
    try {
      await skillCenterDelete(skill.id);
      toast(`已删除 Skill「${skill.name}」`);
      setUpdates((prev) => prev.filter((item) => item.id !== skill.id));
      await reload();
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    } finally {
      setBusySkill(null);
    }
  }

  async function handleCheckUpdates() {
    setChecking(true);
    try {
      const result = await skillCenterCheckUpdates();
      setUpdates(result.updates);
      setUpdateFailures(result.failures);
      const failNote = result.failures.length > 0 ? `，${result.failures.length} 个仓库检查失败` : "";
      toast(result.updates.length > 0 ? `发现 ${result.updates.length} 个可更新 Skill${failNote}` : `所有 Skill 均为最新${failNote}`);
    } catch (e) {
      toast(`检查更新失败：${asError(e)}`);
    } finally {
      setChecking(false);
    }
  }

  async function handleUpdate(skillId: string): Promise<boolean> {
    try {
      const updated = await skillCenterUpdate(skillId);
      setUpdates((prev) => prev.filter((item) => item.id !== skillId));
      toast(`已更新「${updated.name}」`);
      await reload();
      return true;
    } catch (e) {
      toast(`更新失败：${asError(e)}`);
      return false;
    }
  }

  async function handleUpdateAll() {
    if (updates.length === 0) return;
    setUpdatingAll(true);
    let ok = 0;
    let failed = 0;
    const failedIds = new Set<string>();
    for (const item of updates) {
      try {
        await skillCenterUpdate(item.id);
        ok += 1;
      } catch {
        failed += 1;
        failedIds.add(item.id);
      }
    }
    setUpdates((prev) => prev.filter((item) => failedIds.has(item.id)));
    await reload();
    setUpdatingAll(false);
    toast(failed > 0 ? `更新完成：成功 ${ok} 个，失败 ${failed} 个` : `已更新 ${ok} 个 Skill`);
  }

  async function handleResync() {
    setResyncing(true);
    try {
      const outcomes = await skillCenterResync();
      const failed = outcomes.filter((item) => !item.ok);
      setSyncFailures(failed.map((item) => `${item.label}${item.error ? `：${item.error}` : ""}`));
      await reload();
      if (failed.length > 0) toast(`重新同步：${failed.length} 个客户端失败`);
      else toast(`已重新同步到 ${outcomes.length} 个客户端`);
    } catch (e) {
      toast(`重新同步失败：${asError(e)}`);
    } finally {
      setResyncing(false);
    }
  }

  async function handleSetSyncMethod(method: SkillSyncMethod) {
    if (method === syncMethod || savingMethod) return;
    setSavingMethod(true);
    try {
      await skillCenterSetSettings(method);
      toast(method === "symlink" ? "同步方式已切换为符号链接" : "同步方式已切换为复制");
      await reload();
    } catch (e) {
      toast(`保存同步方式失败：${asError(e)}`);
    } finally {
      setSavingMethod(false);
    }
  }

  async function handleImportUnmanaged(directories: string[]) {
    if (directories.length === 0) return;
    setImportingDir(directories.length === 1 ? directories[0] : "__all__");
    try {
      const imports = directories.map((directory) => {
        const found = unmanaged.find((item) => item.directory === directory);
        return { directory, apps: appsFromKeys(found?.foundIn ?? []) };
      });
      const created = await skillCenterImportUnmanaged(imports);
      toast(`已导入 ${created.length} 个未管理 Skill`);
      await reload();
    } catch (e) {
      toast(`导入失败：${asError(e)}`);
    } finally {
      setImportingDir(null);
    }
  }

  // ─── 发现页动作 ────────────────────────────────────────────────────────────

  async function handleAddRepo() {
    const source = repoInput.trim();
    if (!source) {
      toast("请填写仓库，例如 owner/repo 或 https://gitlab.com/group/repo");
      return;
    }
    setRepoBusy(true);
    try {
      await skillCenterAddRepo(source, branchInput.trim() || undefined);
      setRepoInput("");
      setBranchInput("");
      toast("仓库已添加");
      await reload();
    } catch (e) {
      toast(`添加仓库失败：${asError(e)}`);
    } finally {
      setRepoBusy(false);
    }
  }

  async function handleRemoveRepo(repo: SkillRepo) {
    if (!window.confirm(`确认移除仓库「${repo.owner}/${repo.name}」？`)) return;
    setRepoBusy(true);
    try {
      await skillCenterRemoveRepo(repo.owner, repo.name);
      toast("仓库已移除");
      await reload();
    } catch (e) {
      toast(`移除仓库失败：${asError(e)}`);
    } finally {
      setRepoBusy(false);
    }
  }

  async function handleToggleRepo(repo: SkillRepo, enabled: boolean) {
    setRepoBusy(true);
    try {
      await skillCenterToggleRepo(repo.owner, repo.name, enabled);
      await reload();
    } catch (e) {
      toast(`切换仓库失败：${asError(e)}`);
    } finally {
      setRepoBusy(false);
    }
  }

  async function handleDiscover(force: boolean) {
    setDiscovering(true);
    try {
      const result = await skillCenterDiscover(force);
      setDiscovery(result);
      if (result.failures.length > 0) {
        toast(`发现 ${result.skills.length} 个 Skill，${result.failures.length} 个仓库失败`);
      } else {
        toast(result.skills.length > 0 ? `发现 ${result.skills.length} 个可安装 Skill` : "没有发现新的可安装 Skill");
      }
    } catch (e) {
      toast(`发现 Skill 失败：${asError(e)}`);
    } finally {
      setDiscovering(false);
    }
  }

  async function handleInstall(skill: DiscoverableSkill) {
    setInstallingKey(skill.key);
    try {
      const installed = await skillCenterInstall(skill);
      toast(`已安装「${installed.name}」，到「已安装」矩阵勾选要启用的客户端`);
      await reload();
    } catch (e) {
      toast(`安装失败：${asError(e)}`);
    } finally {
      setInstallingKey(null);
    }
  }

  // ─── skills.sh 动作 ────────────────────────────────────────────────────────

  async function handleSearchSh() {
    setShLoading(true);
    try {
      const result = await skillCenterSearchSh(shQuery.trim(), 20, 0);
      setShResult(result);
    } catch (e) {
      toast(`搜索 skills.sh 失败：${asError(e)}`);
    } finally {
      setShLoading(false);
    }
  }

  async function handleInstallSh(skill: SkillsShSkill) {
    setShInstalling(skill.key);
    try {
      const installed = await skillCenterInstallSh(skill);
      toast(`已安装「${installed.name}」，到「已安装」矩阵勾选要启用的客户端`);
      await reload();
    } catch (e) {
      toast(`安装失败：${asError(e)}`);
    } finally {
      setShInstalling(null);
    }
  }

  // ─── ZIP 安装动作 ──────────────────────────────────────────────────────────

  async function handlePickZip() {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        directory: false,
        filters: [{ name: "ZIP", extensions: ["zip"] }],
      });
      if (typeof picked === "string" && picked) setZipPath(picked);
    } catch {
      toast("当前环境不支持系统文件选择框，请直接填写 ZIP 的绝对路径");
    }
  }

  async function handleInstallZip() {
    const path = zipPath.trim();
    if (!path) {
      toast("请填写或选择 ZIP 文件");
      return;
    }
    setZipBusy(true);
    try {
      const result = await skillCenterInstallZip(path);
      setZipResult(result);
      const skippedNote = result.skipped.length > 0 ? `，跳过 ${result.skipped.length} 个同名 Skill` : "";
      toast(`已从 ZIP 安装 ${result.installed.length} 个 Skill${skippedNote}`);
      await reload();
    } catch (e) {
      toast(`ZIP 安装失败：${asError(e)}`);
    } finally {
      setZipBusy(false);
    }
  }

  function closeZip() {
    setZipOpen(false);
    setZipPath("");
    setZipResult(null);
  }

  // ─── 备份 / 存储 / 缺失记录 / 仓库令牌 动作 ──────────────────────────────────

  async function handleConfirmRestore() {
    const entry = restoreTarget;
    if (!entry) return;
    const targetApp = restoreApp.trim() || undefined;
    setBackupBusy(`restore:${entry.backupId}`);
    try {
      const restored = await skillCenterRestoreBackup(entry.backupId, targetApp);
      const appLabel = targetApp ? appInfos.find((info) => info.app === targetApp)?.label ?? targetApp : "";
      toast(
        appLabel
          ? `已恢复「${restored.name}」并对 ${appLabel} 启用`
          : `已恢复「${restored.name}」，到已安装矩阵勾选要启用的客户端`,
      );
      setRestoreTarget(null);
      setRestoreApp("");
      await reload();
    } catch (e) {
      toast(`恢复备份失败：${asError(e)}`);
    } finally {
      setBackupBusy(null);
    }
  }

  async function handleDiscoverRepo(repo: SkillRepo) {
    const key = `${repo.host ?? ""}:${repo.owner}/${repo.name}`;
    setDiscoverRepoBusy(key);
    try {
      const result = await skillCenterDiscoverRepo(repo.owner, repo.name);
      setDiscovery((prev) => {
        const merged = [...(prev?.skills ?? [])];
        for (const skill of result.skills) {
          if (!merged.some((item) => item.key === skill.key)) merged.push(skill);
        }
        return { skills: merged, failures: result.failures };
      });
      if (result.failures.length > 0) toast(`该仓库发现失败：${result.failures[0].error}`);
      else toast(`该仓库发现 ${result.skills.length} 个可安装 Skill`);
    } catch (e) {
      toast(`发现仓库失败：${asError(e)}`);
    } finally {
      setDiscoverRepoBusy(null);
    }
  }

  async function handleOpenDir(target: "store" | "skills_root" | "skill" = "store", directory?: string) {
    try {
      await skillCenterOpenDir(target, directory);
    } catch (e) {
      toast(`打开目录失败：${asError(e)}`);
    }
  }

  async function handleDeleteBackup(entry: SkillBackupEntry) {
    if (!window.confirm(`确认删除「${entry.skill.name}」的这份备份？`)) return;
    setBackupBusy(`delete:${entry.backupId}`);
    try {
      await skillCenterDeleteBackup(entry.backupId);
      toast("备份已删除");
      await loadBackups();
    } catch (e) {
      toast(`删除备份失败：${asError(e)}`);
    } finally {
      setBackupBusy(null);
    }
  }

  async function handleRemoveMissing() {
    if (missingIds.length === 0) return;
    if (!window.confirm(`确认移除 ${missingIds.length} 条主副本已缺失的 Skill 记录？客户端目录里的真实目录会保留。`)) return;
    setRemovingMissing(true);
    try {
      const removed = await skillCenterRemoveMissing(missingIds);
      toast(`已清理 ${removed.length} 条缺失记录`);
      setMissingIds([]);
      await reload();
    } catch (e) {
      toast(`清理缺失记录失败：${asError(e)}`);
    } finally {
      setRemovingMissing(false);
    }
  }

  async function handleRefreshMetadata() {
    setRefreshingMeta(true);
    try {
      const result = await skillCenterRefreshMetadata();
      toast(result.refreshed > 0 ? `已刷新 ${result.refreshed} 个本地 Skill 的元数据` : "本地 Skill 元数据均为最新");
      if (result.refreshed > 0) await reload();
    } catch (e) {
      toast(`刷新本地元数据失败：${asError(e)}`);
    } finally {
      setRefreshingMeta(false);
    }
  }

  async function handleMigrateStorage(target: SkillStorageLocation) {
    if (target === storageLocation || migrating) return;
    const label = target === "unified" ? "统一目录（~/.agents/skills）" : "应用数据目录";
    if (!window.confirm(`确认把 Skill 主副本迁移到${label}？`)) return;
    setMigrating(true);
    setMigrationResult(null);
    try {
      const result = await skillCenterMigrateStorage(target);
      setMigrationResult(result);
      if (result.errors.length > 0) {
        toast(`迁移完成：成功 ${result.migratedCount} 个，${result.errors.length} 个失败`);
      } else {
        toast(`已迁移 ${result.migratedCount} 个 Skill（跳过 ${result.skippedCount} 个）`);
      }
      await reload();
    } catch (e) {
      toast(`迁移存储位置失败：${asError(e)}`);
    } finally {
      setMigrating(false);
    }
  }

  async function handleSaveToken() {
    const host = tokenHost.trim();
    const token = tokenValue.trim();
    if (!host || !token) {
      toast("请填写仓库主机与访问令牌");
      return;
    }
    setTokenBusy(true);
    try {
      const saved = await skillCenterSetRepoToken(host, token);
      setTokenValue("");
      setTokenHost(saved.host);
      await loadTokens();
      toast(`已保存 ${saved.host} 的访问令牌`);
    } catch (e) {
      toast(`保存访问令牌失败：${asError(e)}`);
    } finally {
      setTokenBusy(false);
    }
  }

  async function handleDeleteToken(host: string) {
    if (!window.confirm(`确认删除 ${host} 的访问令牌？`)) return;
    setTokenBusy(true);
    try {
      await skillCenterDeleteRepoToken(host);
      await loadTokens();
      toast(`已删除 ${host} 的访问令牌`);
    } catch (e) {
      toast(`删除访问令牌失败：${asError(e)}`);
    } finally {
      setTokenBusy(false);
    }
  }

  const tabs = [
    { id: "installed", label: "已安装", badge: skills.length },
    {
      id: "discover",
      label: "发现",
      badge: discovery ? discovery.skills.filter((item) => !installedIds.has(item.key)).length : undefined,
    },
    { id: "sh", label: "skills.sh" },
    { id: "backup", label: "备份与存储", badge: backups.length || undefined },
  ];

  return (
    <div className="stack" data-role="skills-center-panel">
      <SectionCard
        title="Skills"
        subtitle="主副本存中心库，按客户端投影 / 链接；支持 GitHub 仓库发现、skills.sh 与 ZIP 安装"
        actions={
          <>
            <button type="button" className="btn sm" data-write="" onClick={() => setZipOpen(true)}>
              <Icon name="upload" size={13} /> 从 ZIP 安装
            </button>
            <button type="button" className="btn sm" data-write="" disabled={checking} onClick={() => void handleCheckUpdates()}>
              <Icon name="refresh" size={13} /> {checking ? "检查中…" : "检查更新"}
            </button>
            <button type="button" className="btn sm" data-write="" disabled={resyncing} onClick={() => void handleResync()}>
              <Icon name="refresh" size={13} /> {resyncing ? "同步中…" : "重新同步"}
            </button>
          </>
        }
      >
        <SegTabs
          tabs={tabs}
          active={tab}
          onSelect={(id) => setTab(id as SkillTab)}
          dataRole="skills-tabs"
          actPrefix="skills-tab"
        />

        {view.error ? (
          <div className="notice bad" data-role="skills-load-error">
            <b>读取 Skills 中心失败</b>
            <div className="tiny" style={{ marginTop: 4 }}>{view.error}</div>
            <button type="button" className="btn sm" style={{ marginTop: 8 }} onClick={() => void reload()}>重试</button>
          </div>
        ) : null}

        {tab === "installed" ? (
          <div className="stack" data-role="skills-installed-tab">
            <div className="toolbar" style={{ marginBottom: 0 }}>
              <div className="search-input" style={{ width: 260 }}>
                <Icon name="search" size={13} />
                <input
                  type="search"
                  value={query}
                  placeholder="搜索名称 / ID / 描述 / 仓库"
                  aria-label="搜索已安装 Skill"
                  onChange={(e) => setQuery(e.target.value)}
                />
              </div>
              <span className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                同步方式
                <span className="seg" role="group" aria-label="同步方式">
                  <button
                    type="button"
                    className={syncMethod === "copy" ? "on" : ""}
                    disabled={savingMethod}
                    data-write=""
                    onClick={() => void handleSetSyncMethod("copy")}
                  >
                    复制
                  </button>
                  <button
                    type="button"
                    className={syncMethod === "symlink" ? "on" : ""}
                    disabled={savingMethod}
                    data-write=""
                    onClick={() => void handleSetSyncMethod("symlink")}
                  >
                    符号链接
                  </button>
                </span>
              </span>
              <span className="grow" />
              <span
                className="tiny mono"
                title={data?.storeDir ?? ""}
                style={{ maxWidth: 360, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
              >
                存储目录：{data?.storeDir ?? "…"}
              </span>
            </div>

            {missingIds.length > 0 ? (
              <div className="notice bad" data-role="skills-missing-banner">
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <b>{missingIds.length} 条 Skill 记录的主副本已不在存储目录</b>
                  <span className="tiny mono">{missingIds.join("、")}</span>
                  <span className="grow" />
                  <button
                    type="button"
                    className="btn sm"
                    data-write=""
                    disabled={removingMissing}
                    onClick={() => void handleRemoveMissing()}
                  >
                    {removingMissing ? "清理中…" : "清理缺失记录"}
                  </button>
                </div>
              </div>
            ) : null}

            {unmanaged.length > 0 ? (
              <div className="notice warn" data-role="skills-unmanaged-banner">
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <b>发现 {unmanaged.length} 个未纳入管理的 Skill（位于各客户端 skills 目录）</b>
                  <span className="grow" />
                  <button
                    type="button"
                    className="btn sm"
                    data-write=""
                    disabled={importingDir !== null}
                    onClick={() => void handleImportUnmanaged(unmanaged.map((item) => item.directory))}
                  >
                    {importingDir === "__all__" ? "导入中…" : "全部导入"}
                  </button>
                </div>
                <div className="stack" style={{ marginTop: 6 }}>
                  {unmanaged.map((item) => (
                    <div key={`${item.path}:${item.directory}`} className="kv" style={{ padding: "6px 0" }}>
                      <span style={{ fontWeight: 600 }}>{item.name}</span>
                      <span className="mono tiny">{item.directory}</span>
                      <span style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                        {item.foundIn.map((app) => (
                          <Chip key={app} outline>{labelOf(app)}</Chip>
                        ))}
                      </span>
                      <span style={{ marginLeft: "auto" }}>
                        <button
                          type="button"
                          className="btn sm"
                          data-write=""
                          disabled={importingDir !== null}
                          onClick={() => void handleImportUnmanaged([item.directory])}
                        >
                          {importingDir === item.directory ? "导入中…" : "导入"}
                        </button>
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            ) : null}

            {updates.length > 0 ? (
              <div className="notice ok" data-role="skills-updates-banner">
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <b>有 {updates.length} 个 Skill 可更新：{updates.map((item) => item.name).join("、")}</b>
                  <span className="grow" />
                  <button type="button" className="btn sm" data-write="" disabled={updatingAll} onClick={() => void handleUpdateAll()}>
                    {updatingAll ? "更新中…" : "全部更新"}
                  </button>
                </div>
              </div>
            ) : null}

            {updateFailures.length > 0 ? (
              <div className="notice bad" data-role="skills-update-failures">
                <b>{updateFailures.length} 个仓库检查更新失败</b>
                <div className="tiny" style={{ marginTop: 4 }}>
                  {updateFailures.map((item) => `${item.owner}/${item.name}（${item.branch}）：${item.error}`).join("；")}
                </div>
              </div>
            ) : null}

            {syncFailures.length > 0 ? (
              <div className="notice bad" data-role="skills-sync-failures">
                <b>有 {syncFailures.length} 个客户端重新同步失败</b>
                <div className="tiny" style={{ marginTop: 4 }}>{syncFailures.join("；")}</div>
              </div>
            ) : null}

            {view.loading && !data ? (
              <div className="tiny" style={{ padding: "18px 4px" }}>正在读取 Skills 中心…</div>
            ) : skills.length === 0 ? (
              <EmptyState
                icon="layers"
                title="还没有安装任何 Skill"
                desc="到「发现」页从 GitHub 仓库发现并安装，或在「skills.sh」搜索，也可以从 ZIP 安装本地 Skill。"
                action={
                  <button type="button" className="btn" onClick={() => setTab("discover")}>
                    去发现页看看
                  </button>
                }
              />
            ) : filtered.length === 0 ? (
              <EmptyState icon="search" title="没有匹配的 Skill" desc={`没有名称 / ID / 描述包含「${query.trim()}」的 Skill。`} />
            ) : (
              <div className="tbl-wrap">
                <table className="tbl" data-role="skills-matrix-table">
                  <thead>
                    <tr>
                      <th style={{ minWidth: 240 }}>Skill</th>
                      {appInfos.map((info) => {
                        const app = info.app as McpAppKey;
                        const enabledCount = skills.filter((skill) => skill.apps[app]).length;
                        const allOn = skills.length > 0 && enabledCount === skills.length;
                        const columnBusy = busyCell === `column:${app}`;
                        return (
                          <th key={info.app} style={{ textAlign: "center", minWidth: 64 }} title={`${info.label}：${info.path}`}>
                            <div style={{ whiteSpace: "nowrap" }}>{info.label}</div>
                            <button
                              type="button"
                              className="tiny"
                              style={{ cursor: "pointer", color: "var(--primary)", fontWeight: 500 }}
                              disabled={columnBusy}
                              aria-label={`${allOn ? "全部停用" : "全部启用"} ${info.label}`}
                              onClick={() => void handleColumnToggle(app, info.label, !allOn)}
                            >
                              {columnBusy ? "…" : allOn ? `全部停用 (${enabledCount})` : `全部启用 (${enabledCount})`}
                            </button>
                          </th>
                        );
                      })}
                      <th style={{ textAlign: "right", minWidth: 108 }}>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filtered.map((skill) => {
                      const update = updateById[skill.id];
                      const repo = skill.repoOwner && skill.repoName ? `${skill.repoOwner}/${skill.repoName}` : "本地来源";
                      return (
                        <tr key={skill.id} data-skill-id={skill.id}>
                          <td>
                            <div className="mw-title">
                              {skill.name}
                              {update ? <Chip warn>可更新</Chip> : null}
                              {skill.remoteSha ? <Chip outline>GitHub</Chip> : <Chip outline>本地</Chip>}
                            </div>
                            <div className="mw-id">{skill.id}</div>
                            {skill.description ? <div className="mw-desc">{skill.description}</div> : null}
                            <div className="tiny mono" style={{ marginTop: 2 }}>
                              {repo}
                              {skill.repoBranch ? `@${skill.repoBranch}` : ""} · {skill.directory}
                            </div>
                          </td>
                          {appInfos.map((info) => {
                            const app = info.app as McpAppKey;
                            const cellKey = `${skill.id}:${app}`;
                            return (
                              <td key={info.app} style={{ textAlign: "center" }}>
                                <Switch
                                  on={Boolean(skill.apps[app])}
                                  label={`${skill.name} · ${info.label}`}
                                  disabled={busyCell === cellKey || busyCell === `column:${app}`}
                                  onChange={() => void handleToggle(skill, app, !skill.apps[app])}
                                />
                              </td>
                            );
                          })}
                          <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>
                            {update ? (
                              <button
                                type="button"
                                className="btn sm"
                                data-write=""
                                disabled={busySkill === skill.id || updatingAll}
                                onClick={() => void handleUpdate(skill.id)}
                              >
                                更新
                              </button>
                            ) : null}
                            <button
                              type="button"
                              className="btn sm ghost"
                              title="删除"
                              aria-label={`删除 ${skill.name}`}
                              data-write=""
                              disabled={busySkill === skill.id}
                              onClick={() => void handleDelete(skill)}
                            >
                              <Icon name="trash" size={13} />
                            </button>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        ) : null}

        {tab === "discover" ? (
          <div className="stack" data-role="skills-discover-tab">
            <div className="toolbar" style={{ marginBottom: 0 }}>
              <div className="search-input" style={{ width: 250 }}>
                <Icon name="globe" size={13} />
                <input
                  value={repoInput}
                  placeholder="owner/repo、GitHub 或 GitLab 仓库链接（可带 @branch）"
                  aria-label="仓库地址"
                  onChange={(e) => setRepoInput(e.target.value)}
                />
              </div>
              <div className="search-input" style={{ width: 140 }}>
                <input
                  value={branchInput}
                  placeholder="分支（默认 main）"
                  aria-label="仓库分支"
                  onChange={(e) => setBranchInput(e.target.value)}
                />
              </div>
              <button type="button" className="btn sm" data-write="" disabled={repoBusy} onClick={() => void handleAddRepo()}>
                <Icon name="plus" size={13} /> 添加仓库
              </button>
              <span className="grow" />
              <button type="button" className="btn sm" data-write="" disabled={discovering || repos.length === 0} onClick={() => void handleDiscover(false)}>
                <Icon name="search" size={13} /> {discovering ? "发现中…" : "发现 Skill"}
              </button>
              <button type="button" className="btn sm ghost" data-write="" disabled={discovering || repos.length === 0} onClick={() => void handleDiscover(true)}>
                强制刷新
              </button>
            </div>

            <div>
              <div className="card-sub" style={{ marginBottom: 6 }}>已配置的仓库（{repos.length}）</div>
              {repos.length === 0 ? (
                <div className="notice">尚未配置仓库。添加 `owner/repo`（如 anthropics/skills）后即可发现其中的 Skill。</div>
              ) : (
                repos.map((repo) => {
                  const repoKey = `${repo.host ?? ""}:${repo.owner}/${repo.name}`;
                  const repoLabel = `${repo.host ? `${repo.host}/` : ""}${repo.owner}/${repo.name}`;
                  return (
                    <div key={repoKey} className="kv" style={{ padding: "7px 0" }}>
                      <Switch
                        on={repo.enabled}
                        label={`启用仓库 ${repoLabel}`}
                        disabled={repoBusy}
                        onChange={() => void handleToggleRepo(repo, !repo.enabled)}
                      />
                      <span className="mono" style={{ fontWeight: 600 }}>{repoLabel}</span>
                      <Chip outline>{repo.branch}</Chip>
                      {!repo.enabled ? <Chip>已停用</Chip> : null}
                      <span style={{ marginLeft: "auto", display: "inline-flex", gap: 4 }}>
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="只发现这个仓库里的 Skill"
                          aria-label={`发现仓库 ${repoLabel}`}
                          disabled={repoBusy || !repo.enabled || discoverRepoBusy !== null}
                          onClick={() => void handleDiscoverRepo(repo)}
                        >
                          <Icon name="search" size={13} /> {discoverRepoBusy === repoKey ? "发现中…" : "发现"}
                        </button>
                        <button
                          type="button"
                          className="btn sm ghost"
                          aria-label={`移除仓库 ${repoLabel}`}
                          data-write=""
                          disabled={repoBusy}
                          onClick={() => void handleRemoveRepo(repo)}
                        >
                          <Icon name="trash" size={13} />
                        </button>
                      </span>
                    </div>
                  );
                })
              )}
            </div>

            <div data-role="skills-repo-tokens">
              <div className="card-sub" style={{ marginBottom: 6 }}>私有仓库访问令牌（按主机保存，仅本机）</div>
              <div className="toolbar" style={{ marginBottom: 0 }}>
                <div className="search-input" style={{ width: 170 }}>
                  <Icon name="globe" size={13} />
                  <input
                    value={tokenHost}
                    placeholder="主机，如 github.com 或 gitlab.com"
                    aria-label="仓库主机"
                    onChange={(e) => setTokenHost(e.target.value)}
                  />
                </div>
                <div className="search-input" style={{ width: 280 }}>
                  <input
                    type="password"
                    value={tokenValue}
                    placeholder="个人访问令牌（只读仓库权限即可）"
                    aria-label="仓库访问令牌"
                    autoComplete="off"
                    onChange={(e) => setTokenValue(e.target.value)}
                  />
                </div>
                <button type="button" className="btn sm" data-write="" disabled={tokenBusy} onClick={() => void handleSaveToken()}>
                  {tokenBusy ? "保存中…" : "保存令牌"}
                </button>
                <span className="grow" />
                {tokens.hosts.length === 0 ? (
                  <span className="tiny">尚未设置访问令牌；公开仓库无需令牌。</span>
                ) : (
                  tokens.hosts.map((host) => (
                    <span key={host} className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                      <Chip ok>{host}</Chip>
                      <button
                        type="button"
                        className="btn sm ghost"
                        data-write=""
                        disabled={tokenBusy}
                        aria-label={`删除 ${host} 的访问令牌`}
                        onClick={() => void handleDeleteToken(host)}
                      >
                        <Icon name="trash" size={13} />
                      </button>
                    </span>
                  ))
                )}
              </div>
              <div className="tiny" style={{ marginTop: 6 }} data-role="skills-repo-token-storage">
                {tokens.secureStorage
                  ? "令牌保存在系统钥匙串（Windows 凭据管理器 / macOS 钥匙串）；本机清单文件只记录主机名。"
                  : "当前系统没有可用的系统钥匙串，令牌会写在本机清单文件里（仅当前用户可读）。"}
              </div>
            </div>

            {discovery ? (
              <div data-role="skills-discovery-result">
                <div className="card-sub" style={{ marginBottom: 6 }}>
                  发现结果：{discovery.skills.length} 个 Skill（已安装 {discovery.skills.filter((item) => installedIds.has(item.key)).length} 个）
                </div>
                {discovery.failures.length > 0 ? (
                  <div className="notice bad" style={{ marginBottom: 8 }}>
                    <b>{discovery.failures.length} 个仓库拉取失败</b>
                    <div className="tiny" style={{ marginTop: 4 }}>
                      {discovery.failures.map((item) => `${item.owner}/${item.name}（${item.branch}）：${item.error}`).join("；")}
                    </div>
                  </div>
                ) : null}
                {discovery.skills.length === 0 ? (
                  <EmptyState icon="layers" title="仓库里没有发现 SKILL.md" desc="确认仓库下存在 SKILL.md 目录结构。" />
                ) : (
                  <div className="stack">
                    {discovery.skills.map((item) => {
                      const installed = installedIds.has(item.key);
                      return (
                        <div key={item.key} className="inbox-item">
                          <div className="inbox-main">
                            <div className="inbox-title">
                              {item.name}
                              <span className="mono tiny">{item.repoOwner}/{item.repoName}</span>
                              <Chip outline>{item.directory}</Chip>
                            </div>
                            {item.description ? <div className="inbox-desc">{item.description}</div> : null}
                          </div>
                          <div className="inbox-act">
                            {installed ? (
                              <Chip ok>已安装</Chip>
                            ) : (
                              <button
                                type="button"
                                className="btn sm"
                                data-write=""
                                disabled={installingKey !== null}
                                onClick={() => void handleInstall(item)}
                              >
                                {installingKey === item.key ? "安装中…" : "安装"}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            ) : (
              <div className="tiny">点击「发现 Skill」拉取所有已启用仓库的 SKILL.md 列表（结果缓存 5 分钟，「强制刷新」跳过缓存）。</div>
            )}
          </div>
        ) : null}

        {tab === "sh" ? (
          <div className="stack" data-role="skills-sh-tab">
            <div className="toolbar" style={{ marginBottom: 0 }}>
              <div className="search-input" style={{ width: 300 }}>
                <Icon name="search" size={13} />
                <input
                  value={shQuery}
                  placeholder="搜索 skills.sh，例如 react / pdf / testing"
                  aria-label="搜索 skills.sh"
                  onChange={(e) => setShQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleSearchSh();
                  }}
                />
              </div>
              <button type="button" className="btn sm" data-write="" disabled={shLoading} onClick={() => void handleSearchSh()}>
                <Icon name="search" size={13} /> {shLoading ? "搜索中…" : "搜索"}
              </button>
              {shResult ? <span className="tiny">共 {shResult.totalCount} 个结果</span> : null}
            </div>
            {!shResult ? (
              <div className="tiny">skills.sh 是公开的 Agent Skill 索引，输入关键词后回车或点「搜索」。</div>
            ) : shResult.skills.length === 0 ? (
              <EmptyState icon="search" title="skills.sh 没有匹配的 Skill" desc={`没有找到与「${shResult.query}」相关的 Skill，换个关键词试试。`} />
            ) : (
              <div className="stack">
                {shResult.skills.map((item) => (
                  <div key={item.key} className="inbox-item">
                    <div className="inbox-main">
                      <div className="inbox-title">
                        {item.name}
                        <span className="mono tiny">{item.repoOwner}/{item.repoName}</span>
                        <Chip outline>安装 {item.installs.toLocaleString()}</Chip>
                      </div>
                      <div className="inbox-desc mono">{item.directory}</div>
                    </div>
                    <div className="inbox-act">
                      {installedIds.has(item.key) ? (
                        <Chip ok>已安装</Chip>
                      ) : (
                        <button
                          type="button"
                          className="btn sm"
                          data-write=""
                          disabled={shInstalling !== null}
                          onClick={() => void handleInstallSh(item)}
                        >
                          {shInstalling === item.key ? "安装中…" : "安装"}
                        </button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : null}
      {tab === "backup" ? (
          <div className="stack" data-role="skills-backup-tab">
            <div className="card-sub" style={{ marginBottom: 0 }}>存储位置</div>
            <div className="notice" data-role="skills-storage-section">
              <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                <span>
                  当前主副本目录：<span className="mono tiny">{data?.storeDir ?? "…"}</span>
                </span>
                <Chip outline>{storageLocation === "unified" ? "统一目录 ~/.agents/skills" : "应用数据目录"}</Chip>
                <span className="grow" />
                <button
                  type="button"
                  className="btn sm ghost"
                  data-role="skills-open-dir"
                  onClick={() => void handleOpenDir("store")}
                >
                  <Icon name="external" size={13} /> 打开目录
                </button>
                <span className="seg" role="group" aria-label="Skill 存储位置">
                  <button
                    type="button"
                    className={storageLocation === "cc_switch" ? "on" : ""}
                    disabled={migrating}
                    data-write=""
                    onClick={() => void handleMigrateStorage("cc_switch")}
                  >
                    应用数据目录
                  </button>
                  <button
                    type="button"
                    className={storageLocation === "unified" ? "on" : ""}
                    disabled={migrating}
                    data-write=""
                    onClick={() => void handleMigrateStorage("unified")}
                  >
                    统一目录（~/.agents/skills）
                  </button>
                </span>
                <button
                  type="button"
                  className="btn sm"
                  data-write=""
                  disabled={refreshingMeta}
                  onClick={() => void handleRefreshMetadata()}
                >
                  <Icon name="refresh" size={13} /> {refreshingMeta ? "刷新中…" : "刷新本地元数据"}
                </button>
              </div>
              {migrating ? <div className="tiny" style={{ marginTop: 6 }}>正在迁移 Skill 主副本…</div> : null}
              {migrationResult ? (
                <div className="tiny" style={{ marginTop: 6 }} data-role="skills-migration-result">
                  迁移完成：成功 {migrationResult.migratedCount} 个，跳过 {migrationResult.skippedCount} 个
                  {migrationResult.errors.length > 0 ? `，失败 ${migrationResult.errors.length} 个：${migrationResult.errors.join("；")}` : ""}
                </div>
              ) : null}
              {storageLocation === "unified" ? (
                <div className="tiny" style={{ marginTop: 6 }}>
                  统一目录模式下主副本位于 ~/.agents/skills，可被支持该约定的 Agent 直接读取。
                </div>
              ) : null}
            </div>

            <div className="card-sub" style={{ marginBottom: 0 }}>
              卸载备份（{backups.length}）
              <span className="tiny" style={{ fontWeight: 400, marginLeft: 8 }}>
                删除 Skill 时会自动保留主副本备份，最多保留 20 份
              </span>
            </div>
            {backupsLoading && backups.length === 0 ? (
              <div className="tiny" style={{ padding: "10px 4px" }}>正在读取备份…</div>
            ) : backups.length === 0 ? (
              <EmptyState icon="layers" title="还没有卸载备份" desc="删除已安装的 Skill 时，主副本会自动备份到这里，可在误删后恢复。" />
            ) : (
              <div className="stack">
                {backups.map((entry) => (
                  <div key={entry.backupId} className="inbox-item" data-backup-id={entry.backupId}>
                    <div className="inbox-main">
                      <div className="inbox-title">
                        {entry.skill.name}
                        {entry.skill.repoOwner && entry.skill.repoName ? (
                          <Chip outline>{entry.skill.repoOwner}/{entry.skill.repoName}</Chip>
                        ) : (
                          <Chip outline>本地</Chip>
                        )}
                        <span className="tiny">
                          {new Date(entry.createdAt * 1000).toLocaleString()}
                        </span>
                      </div>
                      <div className="mw-id">{entry.skill.id} · {entry.skill.directory}</div>
                      {entry.skill.description ? <div className="inbox-desc">{entry.skill.description}</div> : null}
                    </div>
                    <div className="inbox-act" style={{ display: "flex", gap: 6 }}>
                      <button
                        type="button"
                        className="btn sm"
                        data-write=""
                        disabled={backupBusy !== null}
                        onClick={() => {
                          setRestoreTarget(entry);
                          setRestoreApp("");
                        }}
                      >
                        {backupBusy === `restore:${entry.backupId}` ? "恢复中…" : "恢复"}
                      </button>
                      <button
                        type="button"
                        className="btn sm ghost"
                        title="删除备份"
                        aria-label={`删除备份 ${entry.skill.name}`}
                        data-write=""
                        disabled={backupBusy !== null}
                        onClick={() => void handleDeleteBackup(entry)}
                      >
                        <Icon name="trash" size={13} />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : null}
      </SectionCard>

      {zipOpen ? (
        <V4Drawer
          title="从 ZIP 安装 Skill"
          onClose={closeZip}
          data-role="skill-zip-dialog"
          closeDisabled={zipBusy}
          busy={zipBusy}
          footer={
            <>
              <button type="button" className="btn" onClick={closeZip} disabled={zipBusy}>关闭</button>
              <button type="button" className="btn primary" data-write="" disabled={zipBusy} onClick={() => void handleInstallZip()}>
                <Icon name="upload" size={13} /> {zipBusy ? "安装中…" : "安装"}
              </button>
            </>
          }
        >
          <div className="stack">
            <label className="field">
              <span>ZIP 文件路径</span>
              <div style={{ display: "flex", gap: 6 }}>
                <input
                  value={zipPath}
                  placeholder="例如 D:\downloads\my-skills.zip"
                  onChange={(e) => setZipPath(e.target.value)}
                />
                <button type="button" className="btn sm" onClick={() => void handlePickZip()}>选择文件…</button>
              </div>
              <span className="hint">ZIP 可包含一个或多个 Skill 目录（每个目录里有 SKILL.md）；与已安装同名的目录会被跳过。</span>
            </label>
            {zipResult ? (
              <div className="notice ok" data-role="skill-zip-result">
                <b>已安装 {zipResult.installed.length} 个 Skill</b>
                {zipResult.installed.length > 0 ? (
                  <div className="tiny" style={{ marginTop: 4 }}>{zipResult.installed.map((item) => item.name).join("、")}</div>
                ) : null}
                {zipResult.skipped.length > 0 ? (
                  <div className="tiny" style={{ marginTop: 4 }}>
                    跳过同名：{zipResult.skipped.map((item) => `${item.directory}（已有 ${item.existingName}）`).join("、")}
                  </div>
                ) : null}
              </div>
            ) : null}
            <div className="notice">
              安装后的 Skill 会存入中心库；到「已安装」页签的矩阵里勾选要启用的客户端即可投影过去。
            </div>
          </div>
        </V4Drawer>
      ) : null}

      {restoreTarget ? (
        <V4Drawer
          title={`从备份恢复：${restoreTarget.skill.name}`}
          onClose={() => {
            if (backupBusy !== null) return;
            setRestoreTarget(null);
            setRestoreApp("");
          }}
          data-role="skill-restore-dialog"
          closeDisabled={backupBusy !== null}
          busy={backupBusy !== null}
          footer={
            <>
              <button type="button" className="btn" disabled={backupBusy !== null} onClick={() => setRestoreTarget(null)}>
                取消
              </button>
              <button
                type="button"
                className="btn primary"
                data-write=""
                disabled={backupBusy !== null}
                onClick={() => void handleConfirmRestore()}
              >
                {backupBusy?.startsWith("restore:") ? "恢复中…" : "确认恢复"}
              </button>
            </>
          }
        >
          <div className="stack">
            <div className="tiny">
              备份时间：{new Date(restoreTarget.createdAt * 1000).toLocaleString()} · 目录：
              <span className="mono">{restoreTarget.skill.directory}</span>
            </div>
            <div className="card-sub" style={{ marginBottom: 0 }}>恢复后同时启用的客户端（可选一个）</div>
            <div className="stack" role="radiogroup" aria-label="恢复后启用的客户端">
              <button
                type="button"
                role="radio"
                aria-checked={restoreApp === ""}
                className={`btn sm${restoreApp === "" ? "" : " ghost"}`}
                style={{ justifyContent: "flex-start" }}
                onClick={() => setRestoreApp("")}
              >
                不指定（只恢复到主副本，稍后在矩阵里勾选）
              </button>
              {appInfos.map((info) => (
                <button
                  key={info.app}
                  type="button"
                  role="radio"
                  aria-checked={restoreApp === info.app}
                  className={`btn sm${restoreApp === info.app ? "" : " ghost"}`}
                  style={{ justifyContent: "flex-start" }}
                  onClick={() => setRestoreApp(info.app)}
                >
                  {info.label}
                </button>
              ))}
            </div>
            <div className="tiny">
              恢复后 Skill 会重新纳入中心库；若指定了客户端，会立即投影到该客户端并对它启用。
            </div>
          </div>
        </V4Drawer>
      ) : null}
    </div>
  );
}