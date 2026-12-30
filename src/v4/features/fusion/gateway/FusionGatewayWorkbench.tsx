// B8 · 网关页融合面板：出站压缩 / wire 解码预览、差分升级计划与补丁验签、能力自检。
// 全部为只读预览 wrapper；不产生写盘动作，无需二次确认弹窗。

import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";

import { fusionDeltaPlanUpgrade, fusionDeltaVerifyPatch } from "@/lib/api/fusion-wave4";
import {
  fusionAggregateCatalogPreview,
  fusionOutboundCompressionPreview,
  fusionWireDecodePreview,
} from "@/lib/api/fusion-wave56";

import {
  selfCheckSummary,
  summarizeCompression,
  summarizeDeltaPlan,
  summarizePatchVerify,
  summarizeWireDecode,
  utf8ToBase64,
} from "./gateway-logic";

const DEFAULT_BODY = '{"prompt":"hello","stream":true}';
const DEFAULT_MEMBERS = '[{"id":"codex","appType":"codex"},{"id":"qoder","appType":"qoder"}]';

function resultText(value: unknown): string {
  if (value === null || value === undefined) return "（暂无结果）";
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function FusionGatewayWorkbench() {
  // 压缩 / 解码
  const [url, setUrl] = useState("https://chatgpt.com/backend-api/codex/responses");
  const [method, setMethod] = useState("POST");
  const [bodyLen, setBodyLen] = useState("128");
  const [body, setBody] = useState(DEFAULT_BODY);
  const [compressionResult, setCompressionResult] = useState<unknown>(null);
  const [wireResult, setWireResult] = useState<unknown>(null);
  // 差分 / 验签
  const [currentVersion, setCurrentVersion] = useState("1.0.0");
  const [targetVersion, setTargetVersion] = useState("1.1.0");
  const [baseHex, setBaseHex] = useState("9f2c74dd1d36e39b5384b5a9f2b3c4d5e6f70819");
  const [patchHex, setPatchHex] = useState("0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d");
  const [deltaResult, setDeltaResult] = useState<unknown>(null);
  const [patchResult, setPatchResult] = useState<unknown>(null);
  // 自检
  const [membersJson, setMembersJson] = useState(DEFAULT_MEMBERS);
  const [selfCheckResult, setSelfCheckResult] = useState<unknown>(null);

  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  const runGuarded = async (action: () => Promise<void>) => {
    setBusy(true);
    setNotice(null);
    try {
      await action();
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCompress = () => {
    void runGuarded(async () => {
      const bodyLenNum = Number(bodyLen);
      const res = await fusionOutboundCompressionPreview({
        url,
        method,
        bodyLen: Number.isFinite(bodyLenNum) ? bodyLenNum : body.length,
        hasContentEncoding: true,
      });
      setCompressionResult(summarizeCompression(res));
    });
  };

  const handleWireDecode = () => {
    void runGuarded(async () => {
      const res = await fusionWireDecodePreview({
        contentEncoding: "gzip",
        bodyB64: utf8ToBase64(body),
      });
      setWireResult(summarizeWireDecode(res));
    });
  };

  const handleDeltaPlan = () => {
    void runGuarded(async () => {
      const res = await fusionDeltaPlanUpgrade({
        manifestJson: JSON.stringify({ from: currentVersion, to: targetVersion }),
        asset: "demo-bundle",
        currentSha256: "demo-sha256",
        manifestVersion: targetVersion,
      });
      setDeltaResult(summarizeDeltaPlan(res));
    });
  };

  const handlePatchVerify = () => {
    void runGuarded(async () => {
      const res = await fusionDeltaVerifyPatch({ baseHex, patchHex });
      setPatchResult(summarizePatchVerify(res));
    });
  };

  const handleSelfCheck = () => {
    void runGuarded(async () => {
      const [compression, catalog] = await Promise.all([
        fusionOutboundCompressionPreview({ url, method, bodyLen: body.length, hasContentEncoding: true }),
        fusionAggregateCatalogPreview({ membersJson, optsJson: "{}" }),
      ]);
      setSelfCheckResult(selfCheckSummary(compression, catalog));
    });
  };

  const methods = ["GET", "POST", "PUT"];

  return (
    <Card data-testid="fusion-gateway-workbench" className="mt-6">
      <CardHeader>
        <CardTitle>融合网关 · 压缩 / 差分 / 能力自检</CardTitle>
        <CardDescription>出站压缩协商、wire 解析、差分升级计划与补丁验签的只读预览。</CardDescription>
      </CardHeader>
      <CardContent>
        <Tabs defaultValue="compress">
          <TabsList>
            <TabsTrigger value="compress">压缩与解码</TabsTrigger>
            <TabsTrigger value="delta">差分升级与验签</TabsTrigger>
            <TabsTrigger value="selfcheck">能力自检</TabsTrigger>
          </TabsList>

          <TabsContent value="compress">
            <div className="grid gap-4">
              <div className="grid gap-2 md:grid-cols-2">
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-url-input">目标 URL</Label>
                  <Input
                    id="fusion-gateway-url-input"
                    data-testid="fusion-gateway-url-input"
                    value={url}
                    onChange={(e) => setUrl(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-bodylen-input">请求体字节数</Label>
                  <Input
                    id="fusion-gateway-bodylen-input"
                    data-testid="fusion-gateway-bodylen-input"
                    value={bodyLen}
                    onChange={(e) => setBodyLen(e.target.value)}
                  />
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Label>HTTP 方法</Label>
                {methods.map((m) => (
                  <Button
                    key={m}
                    type="button"
                    variant={method === m ? "default" : "outline"}
                    data-testid="fusion-gateway-method-btn"
                    data-value={m}
                    onClick={() => setMethod(m)}
                  >
                    {m}
                  </Button>
                ))}
              </div>
              <div className="grid gap-1">
                <Label htmlFor="fusion-gateway-body-input">请求体内容</Label>
                <Textarea
                  id="fusion-gateway-body-input"
                  data-testid="fusion-gateway-body-input"
                  rows={4}
                  value={body}
                  onChange={(e) => setBody(e.target.value)}
                />
              </div>
              <div className="flex flex-wrap gap-2">
                <Button type="button" data-testid="fusion-gateway-compress-btn" onClick={handleCompress} disabled={busy}>
                  出站压缩预览
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-gateway-wire-decode-btn"
                  onClick={handleWireDecode}
                  disabled={busy}
                >
                  Wire 解码预览
                </Button>
              </div>
              <div className="grid gap-2 md:grid-cols-2">
                <pre
                  data-testid="fusion-gateway-compress-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(compressionResult)}
                </pre>
                <pre
                  data-testid="fusion-gateway-wire-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(wireResult)}
                </pre>
              </div>
            </div>
          </TabsContent>

          <TabsContent value="delta">
            <div className="grid gap-4">
              <div className="grid gap-2 md:grid-cols-2">
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-current-version-input">当前版本</Label>
                  <Input
                    id="fusion-gateway-current-version-input"
                    data-testid="fusion-gateway-current-version-input"
                    value={currentVersion}
                    onChange={(e) => setCurrentVersion(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-target-version-input">目标版本</Label>
                  <Input
                    id="fusion-gateway-target-version-input"
                    data-testid="fusion-gateway-target-version-input"
                    value={targetVersion}
                    onChange={(e) => setTargetVersion(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-base-hex-input">基准哈希（hex，示例参数）</Label>
                  <Input
                    id="fusion-gateway-base-hex-input"
                    data-testid="fusion-gateway-base-hex-input"
                    value={baseHex}
                    onChange={(e) => setBaseHex(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-gateway-patch-hex-input">补丁哈希（hex，示例参数）</Label>
                  <Input
                    id="fusion-gateway-patch-hex-input"
                    data-testid="fusion-gateway-patch-hex-input"
                    value={patchHex}
                    onChange={(e) => setPatchHex(e.target.value)}
                  />
                </div>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  data-testid="fusion-gateway-delta-plan-btn"
                  onClick={handleDeltaPlan}
                  disabled={busy}
                >
                  差分升级计划
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-gateway-patch-verify-btn"
                  onClick={handlePatchVerify}
                  disabled={busy}
                >
                  补丁安全验签
                </Button>
              </div>
              <div className="grid gap-2 md:grid-cols-2">
                <pre
                  data-testid="fusion-gateway-delta-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(deltaResult)}
                </pre>
                <pre
                  data-testid="fusion-gateway-patch-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(patchResult)}
                </pre>
              </div>
            </div>
          </TabsContent>

          <TabsContent value="selfcheck">
            <div className="grid gap-4">
              <div className="grid gap-1">
                <Label htmlFor="fusion-gateway-members-input">模型成员 JSON</Label>
                <Textarea
                  id="fusion-gateway-members-input"
                  data-testid="fusion-gateway-members-input"
                  rows={4}
                  value={membersJson}
                  onChange={(e) => setMembersJson(e.target.value)}
                />
              </div>
              <Button
                type="button"
                data-testid="fusion-gateway-selfcheck-btn"
                onClick={handleSelfCheck}
                disabled={busy}
              >
                一键自检：路由与压缩能力
              </Button>
              <pre
                data-testid="fusion-gateway-selfcheck-result"
                className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
              >
                {resultText(selfCheckResult)}
              </pre>
            </div>
          </TabsContent>
        </Tabs>
        {notice ? (
          <Alert variant="destructive" className="mt-4">
            <AlertDescription>{notice}</AlertDescription>
          </Alert>
        ) : null}
      </CardContent>
    </Card>
  );
}
