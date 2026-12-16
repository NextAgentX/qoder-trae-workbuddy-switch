/**
 * A4 · 客户端版本兼容性判定（与后端 `platform_manifest.rs::compat_status` 同口径）。
 *
 * 区间数据来自 `platforms/<id>/manifest.json` 的 `compat.versions`：下界含、上界含，
 * 按数值分段比较（`1.10` > `1.9`，不是字典序）。
 *
 * 三态口径（保守，不猜越界）：
 * - `verified`：版本可解析且落在区间内；
 * - `outOfRange`：版本明确越出区间；
 * - `unknown`：探测不到版本或版本号不可解析 —— 不判越界，等待观测证据。
 */

import type { Product } from "./registry";

import workbuddyManifest from "../../../platforms/workbuddy/manifest.json";
import traeManifest from "../../../platforms/trae/manifest.json";
import qoderManifest from "../../../platforms/qoder/manifest.json";
import doubaoManifest from "../../../platforms/doubao/manifest.json";
import loomyManifest from "../../../platforms/loomy/manifest.json";
import raccoonManifest from "../../../platforms/raccoon/manifest.json";

/** 已验证版本区间（与后端 `CompatVersions` 对齐）。 */
export interface CompatVersions {
  /** 下界（含）；`null` = 不设下界。 */
  min: string | null;
  /** 上界（含）；`null` = 不设上界。 */
  max: string | null;
}

type CompatibilityManifest = { compat: { versions: CompatVersions } };

const MANIFESTS: Record<Product, CompatibilityManifest> = {
  workbuddy: workbuddyManifest as CompatibilityManifest,
  trae: traeManifest as CompatibilityManifest,
  qoder: qoderManifest as CompatibilityManifest,
  doubao: doubaoManifest as CompatibilityManifest,
  loomy: loomyManifest as CompatibilityManifest,
  raccoon: raccoonManifest as CompatibilityManifest,
};

/** A4 兼容性等级（与后端 `CompatibilityStatus` 同枚举）。 */
export type CompatibilityStatus = "verified" | "outOfRange" | "unknown";

/** 版本号拆成数值段；任一段不可解析返回 `null`。 */
function versionTuple(version: string): number[] | null {
  const parts = version.trim().split(".");
  if (parts.length === 0 || parts.length > 4) return null;
  const nums = parts.map((part) => (/^\d{1,6}$/.test(part) ? Number(part) : null));
  return nums.every((n): n is number => n !== null) ? nums : null;
}

/** 数值分段比较：`a < b` 为负、相等为 0、`a > b` 为正；不可解析返回 `null`。 */
function compareVersions(a: string, b: string): number | null {
  const ta = versionTuple(a);
  const tb = versionTuple(b);
  if (ta === null || tb === null) return null;
  const len = Math.max(ta.length, tb.length);
  for (let i = 0; i < len; i += 1) {
    const av = ta[i] ?? 0;
    const bv = tb[i] ?? 0;
    if (av !== bv) return av - bv;
  }
  return 0;
}

/** 给定版本号是否落在已验证区间内（下界含、上界含）。 */
export function compatContains(versions: CompatVersions, version: string): boolean {
  const belowMin =
    versions.min !== null &&
    compareVersions(versions.min, version) !== null &&
    compareVersions(versions.min, version)! > 0;
  const aboveMax =
    versions.max !== null &&
    compareVersions(version, versions.max) !== null &&
    compareVersions(version, versions.max)! > 0;
  return !belowMin && !aboveMax;
}

/** 按 manifest 的 compat 段评估客户端版本兼容性（A4 数据侧）。 */
export function compatStatus(
  product: Product,
  clientVersion: string | null | undefined,
): CompatibilityStatus {
  const version = (clientVersion ?? "").trim();
  if (version === "") return "unknown";
  if (versionTuple(version) === null) return "unknown";
  return compatContains(MANIFESTS[product].compat.versions, version)
    ? "verified"
    : "outOfRange";
}

/** 平台的已验证版本区间文案（设置 / 更新说明标注用）；双侧开放时返回开放界说明。 */
export function verifiedRangeLabel(product: Product): string {
  const { min, max } = MANIFESTS[product].compat.versions;
  if (min === null && max === null) return "未设界（待版本探测样本收紧）";
  if (max === null) return `≥ ${min}`;
  if (min === null) return `≤ ${max}`;
  return `${min} – ${max}`;
}
