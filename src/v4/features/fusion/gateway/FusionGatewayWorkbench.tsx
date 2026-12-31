import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Switch } from "@/components/ui/switch";

import { fusionDeltaPlanUpgrade, fusionDeltaVerifyPatch } from "@/lib/api/fusion-wave4";
import {
  fusionAggregateCatalogPreview,
  fusionOutboundCompressionPreview,
  fusionWireDecodePreview,
} from "@/lib/api/fusion-wave56";
import {
  SAMPLE_BASE, SAMPLE_PATCH, SAMPLE_PLAN,
  selfCheckSummary, summarizeCompression, summarizeDeltaPlan, summarizePatchVerify,
  summarizeWireDecode, utf8ToBase64,
} from "./gateway-logic";

const DEFAULT_MEMBERS = '[{"id":"a","models":[{"model":"m1"}]}]';
const SAMPLE_REQUEST = {
  url: "https://chatgpt.com/backend-api/codex/responses", method: "POST",
  bodyLen: 131072, hasContentEncoding: false, sessionClientProvided: true,
};

export function FusionGatewayWorkbench() {
  const [url, setUrl] = useState(SAMPLE_REQUEST.url);
  const [method, setMethod] = useState(SAMPLE_REQUEST.method);
  const [bodyLen, setBodyLen] = useState(String(SAMPLE_REQUEST.bodyLen));
  const [encoded, setEncoded] = useState(false);
  const [body, setBody] = useState('{"prompt":"hello","stream":true}');
  const [manifest, setManifest] = useState(SAMPLE_PLAN.manifestJson);
  const [baseHex, setBaseHex] = useState(SAMPLE_BASE);
  const [patchHex, setPatchHex] = useState(SAMPLE_PATCH);
  const [membersJson, setMembersJson] = useState(DEFAULT_MEMBERS);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);

  const reset = () => { setNotice(null); setResult(null); };
  const run = async (action: () => Promise<string>) => {
    reset();
    setBusy(true);
    try {
      setResult(await action());
    } catch (err) {
      setNotice((err instanceof Error ? err.message : String(err)) || "诊断失败");
    } finally {
      setBusy(false);
    }
  };

  const compress = async () => {
    if (!/^\d+$/.test(bodyLen) || !Number.isSafeInteger(Number(bodyLen))) throw new Error("请输入非负整数字节数");
    let parsed: URL;
    try { parsed = new URL(url); } catch { throw new Error("请输入完整 HTTP(S) 地址"); }
    if (!/^https?:$/.test(parsed.protocol) || parsed.username || parsed.password) throw new Error("请使用不含凭据的 HTTP(S) 地址");
    return summarizeCompression(await fusionOutboundCompressionPreview({
      ...SAMPLE_REQUEST, url, method, bodyLen: Number(bodyLen), hasContentEncoding: encoded,
    }));
  };
  const decode = async () => summarizeWireDecode(await fusionWireDecodePreview({ bodyB64: utf8ToBase64(body) }));
  const plan = async () => summarizeDeltaPlan(await fusionDeltaPlanUpgrade({ ...SAMPLE_PLAN, manifestJson: manifest }));
  const trial = async () => {
    if (![baseHex, patchHex].every((s) => s.length <= 4194304 && s.length % 2 === 0 && /^[0-9a-f]+$/i.test(s))) {
      throw new Error("请填写完整的十六进制字节对，每项最多 2 MiB");
    }
    return summarizePatchVerify(await fusionDeltaVerifyPatch({ baseHex, patchHex }));
  };
  const check = async () => {
    const [compression, catalog] = await Promise.all([
      fusionOutboundCompressionPreview(SAMPLE_REQUEST), fusionAggregateCatalogPreview({ membersJson }),
    ]);
    return selfCheckSummary(compression, catalog);
  };

  return (
    <Card data-testid="fusion-gateway-workbench" className="mt-3">
      <CardHeader>
        <CardTitle>融合网关 · 压缩 / 差分 / 能力自检</CardTitle>
        <CardDescription>只读预览，不请求目标地址。请使用样本，勿输入凭据或真实请求正文。</CardDescription>
      </CardHeader>
      <CardContent>
        <fieldset disabled={busy} className="min-w-0" onChange={reset} aria-busy={busy}>
          <Tabs defaultValue="compress" onValueChange={reset}>
            <TabsList className="h-auto flex-wrap">
              <TabsTrigger value="compress">压缩与解码</TabsTrigger>
              <TabsTrigger value="delta">差分升级与试解码</TabsTrigger>
              <TabsTrigger value="selfcheck">能力自检</TabsTrigger>
            </TabsList>
            <TabsContent value="compress" className="grid gap-3">
              <Label htmlFor="gw-url">目标 URL</Label>
              <Input id="gw-url" data-testid="fusion-gateway-url-input" value={url} onChange={(e) => setUrl(e.target.value)} />
              <Label htmlFor="gw-size">模拟请求体字节数（非负整数，低于 65536 B 不压缩）</Label>
              <Input id="gw-size" inputMode="numeric" data-testid="fusion-gateway-bodylen-input" value={bodyLen} onChange={(e) => setBodyLen(e.target.value)} />
              <div className="flex flex-wrap items-center gap-2">
                {["GET", "POST", "PUT"].map((m) => (
                  <Button key={m} type="button" variant={method === m ? "default" : "outline"} aria-pressed={method === m}
                    data-testid="fusion-gateway-method-btn" data-value={m} onClick={() => { reset(); setMethod(m); }}>{m}</Button>
                ))}
                <Switch id="gw-encoded" checked={encoded} onCheckedChange={(v) => { reset(); setEncoded(v); }} />
                <Label htmlFor="gw-encoded">已有 Content-Encoding</Label>
              </div>
              <Button type="button" data-testid="fusion-gateway-compress-btn" onClick={() => void run(compress)}>出站压缩预览</Button>
              <Label htmlFor="gw-body">独立解码样本（UTF-8 明文，不带压缩编码）</Label>
              <Textarea id="gw-body" data-testid="fusion-gateway-body-input" value={body} onChange={(e) => setBody(e.target.value)} />
              <Button type="button" variant="outline" data-testid="fusion-gateway-wire-decode-btn" onClick={() => void run(decode)}>Wire 解码预览</Button>
            </TabsContent>
            <TabsContent value="delta" className="grid gap-3">
              <Label htmlFor="gw-manifest">升级清单 JSON（sample.txt · hello → world · 1.1.0）</Label>
              <Textarea id="gw-manifest" rows={4} value={manifest} onChange={(e) => setManifest(e.target.value)} />
              <Button type="button" data-testid="fusion-gateway-delta-plan-btn" onClick={() => void run(plan)}>差分升级计划</Button>
              <Label htmlFor="gw-base">独立试解码：基线字节（hex）</Label>
              <Input id="gw-base" data-testid="fusion-gateway-base-hex-input" value={baseHex} onChange={(e) => setBaseHex(e.target.value)} />
              <Label htmlFor="gw-patch">zstd 补丁字节（hex，非哈希；例如 00 缺少有效帧头）</Label>
              <Input id="gw-patch" data-testid="fusion-gateway-patch-hex-input" value={patchHex} onChange={(e) => setPatchHex(e.target.value)} />
              <Button type="button" variant="outline" data-testid="fusion-gateway-patch-verify-btn" onClick={() => void run(trial)}>试解码补丁（不验证发布者）</Button>
            </TabsContent>
            <TabsContent value="selfcheck" className="grid gap-3">
              <Label htmlFor="gw-members">模型成员 JSON</Label>
              <Textarea id="gw-members" data-testid="fusion-gateway-members-input" value={membersJson} onChange={(e) => setMembersJson(e.target.value)} />
              <Button type="button" data-testid="fusion-gateway-selfcheck-btn" onClick={() => void run(check)}>目录自检与压缩预览（128 KiB POST 样本）</Button>
            </TabsContent>
          </Tabs>
        </fieldset>
        <div role="status" className="mt-3 break-all text-sm">{busy ? "正在预览…" : result}</div>
        {notice && <Alert variant="destructive" role="alert" className="mt-3 break-all"><AlertDescription>{notice}</AlertDescription></Alert>}
      </CardContent>
    </Card>
  );
}
