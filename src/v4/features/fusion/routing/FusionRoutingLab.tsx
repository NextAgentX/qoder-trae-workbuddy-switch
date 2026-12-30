// W8-B7 · 融合路由实验室：选号试算 / 出站代理解析 / 路由游标回放，全部为只读预览。
// 交互流在 routing-logic.ts 中以可注入 API 实现；本组件只负责状态与 JSX 挂载。

import { useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SectionCard } from "../../../ui";
import {
  ROUTING_STRATEGIES,
  defaultRoutingApi,
  runAccessFlow,
  runNetproxyFlow,
  runReplayFlow,
  runStrategyPickFlow,
  type FlowOutcome,
  type RoutingStrategy,
} from "./routing-logic";

function ResultBlock({ testId, outcome }: { testId: string; outcome: FlowOutcome }) {
  if (outcome.error) {
    return (
      <Alert variant="destructive" data-testid={`${testId}-error`} className="mt-2">
        <AlertTitle>请求失败</AlertTitle>
        <AlertDescription>{outcome.error}</AlertDescription>
      </Alert>
    );
  }
  if (!outcome.view) {
    return (
      <p className="text-xs text-muted-foreground mt-2" data-testid={`${testId}-placeholder`}>
        点击按钮后在这里展示只读预览结果。
      </p>
    );
  }
  return (
    <pre
      data-testid={testId}
      className="mt-2 max-h-60 overflow-auto rounded-md border border-border bg-card-2 p-2 text-xs whitespace-pre-wrap break-all"
    >
      {outcome.view.text}
    </pre>
  );
}

export function FusionRoutingLab() {
  const [strategy, setStrategy] = useState<RoutingStrategy>("round_robin");
  const [countRaw, setCountRaw] = useState("5");
  const [candidatesJson, setCandidatesJson] = useState("");
  const [picking, setPicking] = useState(false);
  const [pick, setPick] = useState<FlowOutcome>({ view: null, error: null });

  const [targetUrl, setTargetUrl] = useState("https://api.openai.com/v1/models");
  const [rulesJson, setRulesJson] = useState("");
  const [proxyLoading, setProxyLoading] = useState(false);
  const [proxy, setProxy] = useState<FlowOutcome>({ view: null, error: null });

  const [afterCursor, setAfterCursor] = useState("");
  const [paramsJson, setParamsJson] = useState("");
  const [replayLoading, setReplayLoading] = useState(false);
  const [replay, setReplay] = useState<FlowOutcome>({ view: null, error: null });
  const [access, setAccess] = useState<FlowOutcome>({ view: null, error: null });

  const onPick = useCallback(async () => {
    setPicking(true);
    setPick({ view: null, error: null });
    const outcome = await runStrategyPickFlow(defaultRoutingApi, { strategy, countRaw, candidatesJson });
    setPick(outcome);
    setPicking(false);
  }, [strategy, countRaw, candidatesJson]);

  const onNetproxy = useCallback(async () => {
    setProxyLoading(true);
    setProxy({ view: null, error: null });
    const outcome = await runNetproxyFlow(defaultRoutingApi, { targetUrl, rulesJson });
    setProxy(outcome);
    setProxyLoading(false);
  }, [targetUrl, rulesJson]);

  const onReplay = useCallback(async () => {
    setReplayLoading(true);
    setReplay({ view: null, error: null });
    setAccess({ view: null, error: null });
    const replayOutcome = await runReplayFlow(defaultRoutingApi, { afterCursor });
    setReplay(replayOutcome);
    const accessOutcome = await runAccessFlow(defaultRoutingApi, { paramsJson });
    setAccess(accessOutcome);
    setReplayLoading(false);
  }, [afterCursor, paramsJson]);

  return (
    <SectionCard
      role="fusion-routing-lab"
      title="融合路由实验室（只读预览）"
      subtitle="选号试算 · 出站代理解析 · 路由游标回放；均为只读预览，不写路由账本"
      className="mt-4"
    >
      <div className="space-y-5">
        {/* 1. 多策略选号序列试算 */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">多策略选号序列试算</h3>
          <div className="flex flex-wrap items-end gap-3">
            <div className="space-y-1">
              <Label htmlFor="fusion-routing-strategy">选号策略</Label>
              <Select value={strategy} onValueChange={(v) => setStrategy(v as RoutingStrategy)}>
                <SelectTrigger id="fusion-routing-strategy" data-testid="fusion-routing-strategy-trigger" className="w-[180px]">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {ROUTING_STRATEGIES.map((item) => (
                    <SelectItem key={item} value={item}>
                      {item}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1">
              <Label htmlFor="fusion-routing-count">请求次数</Label>
              <Input
                id="fusion-routing-count"
                data-testid="fusion-routing-count"
                type="number"
                min={1}
                value={countRaw}
                onChange={(e) => setCountRaw(e.target.value)}
                className="w-28"
              />
            </div>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-routing-pick-button"
              disabled={picking}
              onClick={() => void onPick()}
            >
              {picking ? "试算中…" : "运行选号试算"}
            </Button>
          </div>
          <div className="space-y-1">
            <Label htmlFor="fusion-routing-candidates">候选列表 JSON（可选）</Label>
            <Textarea
              id="fusion-routing-candidates"
              data-testid="fusion-routing-candidates"
              rows={2}
              placeholder="[]"
              value={candidatesJson}
              onChange={(e) => setCandidatesJson(e.target.value)}
            />
          </div>
          <ResultBlock testId="fusion-routing-pick-result" outcome={pick} />
        </div>

        {/* 2. 出站代理规则决策（netproxy） */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">出站代理规则决策（netproxy）</h3>
          <div className="space-y-1">
            <Label htmlFor="fusion-routing-target-url">目标 URL</Label>
            <Input
              id="fusion-routing-target-url"
              data-testid="fusion-routing-target-url"
              value={targetUrl}
              onChange={(e) => setTargetUrl(e.target.value)}
            />
          </div>
          <div className="space-y-1">
            <Label htmlFor="fusion-routing-rules">规则配置 JSON（可选）</Label>
            <Textarea
              id="fusion-routing-rules"
              data-testid="fusion-routing-rules"
              rows={2}
              placeholder="{}"
              value={rulesJson}
              onChange={(e) => setRulesJson(e.target.value)}
            />
          </div>
          <Button
            type="button"
            size="sm"
            data-testid="fusion-routing-proxy-button"
            disabled={proxyLoading}
            onClick={() => void onNetproxy()}
          >
            {proxyLoading ? "解析中…" : "测试代理解析"}
          </Button>
          <p className="text-xs text-muted-foreground">代理凭据由后端脱敏后返回，界面不展示明文 token / 密码。</p>
          <ResultBlock testId="fusion-routing-proxy-result" outcome={proxy} />
        </div>

        {/* 3. 路由事件回放 / 访问预览 */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">路由事件回放 / 访问预览</h3>
          <div className="flex flex-wrap items-end gap-3">
            <div className="space-y-1">
              <Label htmlFor="fusion-routing-after-cursor">游标（可选）</Label>
              <Input
                id="fusion-routing-after-cursor"
                data-testid="fusion-routing-after-cursor"
                value={afterCursor}
                onChange={(e) => setAfterCursor(e.target.value)}
                className="w-48"
              />
            </div>
            <div className="space-y-1">
              <Label htmlFor="fusion-routing-params">访问参数 JSON（可选）</Label>
              <Input
                id="fusion-routing-params"
                data-testid="fusion-routing-params"
                value={paramsJson}
                onChange={(e) => setParamsJson(e.target.value)}
                className="w-56"
              />
            </div>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-routing-replay-button"
              disabled={replayLoading}
              onClick={() => void onReplay()}
            >
              {replayLoading ? "加载中…" : "加载路由活动游标回放预览"}
            </Button>
          </div>
          <ResultBlock testId="fusion-routing-replay-result" outcome={replay} />
          <ResultBlock testId="fusion-routing-access-result" outcome={access} />
        </div>
      </div>
    </SectionCard>
  );
}
