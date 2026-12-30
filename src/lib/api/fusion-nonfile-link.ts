// COMP-04 导入链接通道 Added 三态只读预览 wrapper（只读预览，走 DEMO_READ_COMMANDS）。
// 真实模式：桌面 Tauri invoke `fusion_nonfile_link_verify_preview`，WebUI POST `/api/fusion-nonfile/link-verify-preview`。
import { call } from "./client";

export interface FusionNonfileLinkPreview {
  ok?: boolean;
  demo?: boolean;
  channelKind?: string;
  statusKind?: "added" | "not_added" | "unknown" | string;
  unknownReason?: "no_probe_exposed" | "probe_read_failed" | string | null;
  userFacingLabel?: string;
  isConfirmedAdded?: boolean;
  checksPassed?: string[];
  checksFailed?: string[];
  linkPreview?: {
    scheme?: string;
    maskedPayload?: Record<string, unknown>;
    endpointsCount?: number;
  };
  readOnly?: boolean;
  error?: string;
  [key: string]: unknown;
}

export interface FusionNonfileLinkPreviewArgs {
  probeMode?: "none" | "read_failed" | "not_added" | "added" | "sqlite_probe" | string;
  gatewayBaseUrl?: string;
  apiKey?: string;
  probeDbPath?: string;
}

export function fusionNonfileLinkVerifyPreview(args?: FusionNonfileLinkPreviewArgs) {
  return call<FusionNonfileLinkPreview>("fusion_nonfile_link_verify_preview", {
    probeMode: args?.probeMode,
    gatewayBaseUrl: args?.gatewayBaseUrl,
    apiKey: args?.apiKey,
    probeDbPath: args?.probeDbPath,
  });
}
