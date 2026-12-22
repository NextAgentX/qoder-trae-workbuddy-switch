/**
 * Skill 导入对话框：从本地目录或 zip 压缩包导入（同名冲突保留目标侧）。
 *
 * 对齐 cc-switch `SkillImportDialog` 的交互；本仓后端 `import_skill` 以本地路径为入参，
 * 因此这里提供路径输入 + 目录 / 压缩包选择器，不做远端市场扫描。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import { importSkill } from "@/lib/api/config-center";
import type { Region } from "@/lib/types";
import { Icon, V4Drawer } from "../../../ui";

interface SkillImportDialogProps {
  open: boolean;
  region: Region | undefined;
  onClose: () => void;
  onImported: () => void;
}

export function SkillImportDialog({ open, region, onClose, onImported }: SkillImportDialogProps) {
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setPath("");
      setBusy(false);
    }
  }, [open]);

  async function pickDirectory() {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ multiple: false, directory: true });
      if (typeof picked === "string" && picked.trim()) setPath(picked.trim());
    } catch {
      // webui / 演示站没有 plugin-dialog：保留手动粘贴路径入口。
    }
  }

  async function pickZip() {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        filters: [{ name: "ZIP 压缩包", extensions: ["zip"] }],
      });
      if (typeof picked === "string" && picked.trim()) setPath(picked.trim());
    } catch {
      // 同上：失败不阻断手动输入。
    }
  }

  async function submit() {
    const source = path.trim();
    if (!source) {
      toast("请先选择或粘贴 skill 目录 / zip 路径");
      return;
    }
    setBusy(true);
    try {
      const result = await importSkill(region, source);
      if (result.imported) {
        toast(`已导入 skill「${result.dirName}」`);
        onImported();
        onClose();
      } else if (result.conflict) {
        toast(`同名 skill 内容不同，已保留目标侧：${result.dirName}`);
      } else {
        toast(`skill 已存在且内容一致：${result.dirName}`);
      }
    } catch (e) {
      toast(`导入失败：${asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;

  return (
    <V4Drawer
      onClose={onClose}
      title="导入 Skill"
      data-role="skill-import-dialog"
      footer={
        <>
          <span className="grow" />
          <button type="button" className="btn" onClick={onClose}>取消</button>
          <button type="button" className="btn primary" data-write="" disabled={busy} onClick={() => void submit()}>
            <Icon name="check" size={13} /> {busy ? "导入中…" : "导入"}
          </button>
        </>
      }
    >
      <div className="stack" style={{ gap: 12 }}>
        <label className="field">
          <span>本地目录或 zip 压缩包路径</span>
          <input
            value={path}
            placeholder="例如 D:\skills\deep-research 或 deep-research.zip"
            onChange={(e) => setPath(e.target.value)}
          />
        </label>
        <div className="plugin-foot" style={{ gap: 6 }}>
          <button type="button" className="btn sm ghost" onClick={() => void pickDirectory()}>
            <Icon name="file" size={13} /> 选择目录
          </button>
          <button type="button" className="btn sm ghost" onClick={() => void pickZip()}>
            <Icon name="upload" size={13} /> 选择 ZIP
          </button>
        </div>
        <div className="v4-note">
          同名但内容不同时保留目标侧，不会静默覆盖；导入的 skill 落在当前版本的用户级 skills 目录。
        </div>
      </div>
    </V4Drawer>
  );
}
