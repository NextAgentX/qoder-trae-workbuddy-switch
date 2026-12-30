// COMP-04 导入链接型接入状态卡片：
// 在未探测到 Added（或 Added 探测读取失败 known=false）前，UI 显示“请在目标应用确认”而非“已接入”。
// 仅调用后端只读 `fusion_nonfile_link_verify_preview`（core ImportLinkChannel::verify），绝不自动打开外部深链。

import { useCallback, useEffect, useState } from "react";

import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { fusionNonfileLinkVerifyPreview, type FusionNonfileLinkPreview } from "@/lib/api/fusion-nonfile-link";

import { computeImportLinkStatusView, PROBE_MODE_OPTIONS } from "./import-link-logic";

export function ImportLinkConfirmCard() {
  const [probeMode, setProbeMode] = useState<string>("none");
  const [gatewayBaseUrl, setGatewayBaseUrl] = useState<string>("http://127.0.0.1:57891");
  const [probeDbPath, setProbeDbPath] = useState<string>("");
  const [data, setData] = useState<FusionNonfileLinkPreview | null>(null);
  const [loading, setLoading] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);

  const runProbe = useCallback(
    async (mode: string) => {
      setLoading(true);
      setError(null);
      try {
        const res = await fusionNonfileLinkVerifyPreview({
          probeMode: mode,
          gatewayBaseUrl,
          probeDbPath: mode === "sqlite_probe" ? probeDbPath : undefined,
        });
        setData(res);
      } catch (e) {
        setData(null);
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setLoading(false);
      }
    },
    [gatewayBaseUrl, probeDbPath],
  );

  // 挂载即向后端发起一次无探测只读 verify，如实返回“请在目标应用确认”。
  useEffect(() => {
    void runProbe("none");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const view = computeImportLinkStatusView(data);

  return (
    <Card data-role="import-link-confirm-card" data-confirmed={view.canClaimAdded ? "true" : "false"}>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          导入链接型接入（非文件通道）
          <Badge variant={view.tone === "ok" ? "default" : view.tone === "warn" ? "secondary" : "outline"} data-role="added-status-badge">
            {view.label}
          </Badge>
        </CardTitle>
        <CardDescription>
          目标 App 深链导入是否完成，以目标应用 Added 探测（added, known）为准；探测未完成或读取失败时不能谎报“已接入”。
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <div className="grid gap-3 md:grid-cols-2">
          <div className="space-y-1">
            <Label htmlFor="import-link-probe-mode">Added 探测模式</Label>
            <Select
              value={probeMode}
              onValueChange={(v) => {
                setProbeMode(v);
                void runProbe(v);
              }}
            >
              <SelectTrigger id="import-link-probe-mode" className="w-full">
                <SelectValue placeholder="选择探测模式" />
              </SelectTrigger>
              <SelectContent>
                {PROBE_MODE_OPTIONS.map((opt) => (
                  <SelectItem key={opt.value} value={opt.value}>
                    {opt.label}
                  </SelectItem>
                ))}
                <SelectItem value="sqlite_probe">真实只读 SQLite 探测（下方指定 .db 路径）</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div className="space-y-1">
            <Label htmlFor="import-link-gateway-url">网关基础地址（用于生成脱敏深链预览）</Label>
            <Input
              id="import-link-gateway-url"
              value={gatewayBaseUrl}
              onChange={(e) => setGatewayBaseUrl(e.target.value)}
              placeholder="http://127.0.0.1:57891"
            />
          </div>
        </div>

        {probeMode === "sqlite_probe" ? (
          <div className="space-y-1">
            <Label htmlFor="import-link-db-path">Cindy 数据库路径（只读打开，绝不写库）</Label>
            <Input
              id="import-link-db-path"
              value={probeDbPath}
              onChange={(e) => setProbeDbPath(e.target.value)}
              placeholder="留空会返回错误；文件不存在时上游语义为确认未添加"
            />
          </div>
        ) : null}

        <div className="flex items-center gap-2">
          <Button type="button" size="sm" disabled={loading} onClick={() => void runProbe(probeMode)}>
            {loading ? "正在只读探测…" : "刷新 Added 只读状态"}
          </Button>
          <span className="text-xs text-muted-foreground">本卡片只做只读验证，不打开外部应用、不写目标库。</span>
        </div>

        {error ? (
          <Alert variant="destructive">
            <AlertDescription data-role="import-link-error">{error}</AlertDescription>
          </Alert>
        ) : null}

        <Alert>
          <AlertDescription>
            当前接入状态：<strong data-role="import-link-status-text">{view.label}</strong>
            {view.detailLines.length > 0 ? (
              <ul className="mt-2 list-disc space-y-1 pl-4 text-xs">
                {view.detailLines.map((line, idx) => (
                  <li key={idx}>{line}</li>
                ))}
              </ul>
            ) : null}
          </AlertDescription>
        </Alert>

        {data?.linkPreview ? (
          <div className="rounded-md border p-2 text-xs text-muted-foreground" data-role="import-link-preview-summary">
            深链协议 <code>{String(data.linkPreview.scheme ?? "cindy://provider/import?")}</code> · 含{" "}
            {data.linkPreview.endpointsCount ?? 0} 个接入端点（已脱敏，不回显密钥）
          </div>
        ) : null}
      </CardContent>
    </Card>
  );
}
