// §C 供应商 tab 卡片：单个供应商卡（启停 / 测试 / 拉取模型 / 编辑 / 删除）与平台账号池只读卡。
// 纯展示 + 回调 props；状态与编排见 useProvidersTab.ts。JSX 自 ProvidersTab.tsx 原样搬移。
import { Chip, Icon, Toggle } from "../../ui";
import { useT } from "@/lib/i18n";
import { isReservedGatewayNamespace } from "@/lib/scope";
import type {
  DedicatedPortStatus,
  GatewayProvider,
  ProviderTestResult,
  ReachabilityResult,
  SpeedtestResult,
  StreamProbeResult,
} from "@/lib/api/providers";
import {
  formatLatency,
  formatProviderTestedAt,
  providerAuthState,
  providerProtocolLabel,
  type ProviderExtendedRecord,
  type ProviderPlatformProjection,
} from "./providers-logic";
import { ProviderLogo } from "./providers-logos";
import { describeReachability, describeStreamProbe, summarizeSpeedtest } from "./providers-probe";

interface ProviderCardProps {
  provider: GatewayProvider;
  testResult?: ProviderTestResult;
  isToggling: boolean;
  isTesting: boolean;
  isFetchingModels: boolean;
  /** A2：桌面状态投影；缺省时回退 provider.dedicatedStatus（webui 列表投影）。 */
  dedicatedStatus?: DedicatedPortStatus | null;
  isRestartingPort?: boolean;
  restartSupported?: boolean;
  /** O1/O2：桌面端才展示测速 / 探活按钮（webui 无 server 路由，wrapper 内早退降级）。 */
  probeSupported?: boolean;
  isSpeedtesting?: boolean;
  isStreamChecking?: boolean;
  speedtestResult?: SpeedtestResult | null;
  reachabilityResult?: ReachabilityResult | null;
  /** D4 真实 SSE 流检查（双宿主全链路；server handler 已建，路由由 Organizer 接线）。 */
  isStreamProbing?: boolean;
  streamProbeResult?: StreamProbeResult | null;
  onToggle: (provider: GatewayProvider, next: boolean) => void;
  onTest: (provider: GatewayProvider) => void;
  onFetchModels: (provider: GatewayProvider) => void;
  onEdit: (provider: GatewayProvider) => void;
  onDelete: (provider: GatewayProvider) => void;
  onRestartPort?: (provider: GatewayProvider) => void;
  onSpeedtest?: (provider: GatewayProvider) => void;
  onStreamCheck?: (provider: GatewayProvider) => void;
  onStreamProbe?: (provider: GatewayProvider) => void;
}

export function ProviderCard({
  provider,
  testResult,
  isToggling,
  isTesting,
  isFetchingModels,
  dedicatedStatus,
  isRestartingPort = false,
  restartSupported = false,
  probeSupported = false,
  isSpeedtesting = false,
  isStreamChecking = false,
  speedtestResult = null,
  reachabilityResult = null,
  isStreamProbing = false,
  streamProbeResult = null,
  onToggle,
  onTest,
  onFetchModels,
  onEdit,
  onDelete,
  onRestartPort,
  onSpeedtest,
  onStreamCheck,
  onStreamProbe,
}: ProviderCardProps) {
  const t = useT();
  const extended = provider as ProviderExtendedRecord;
  const dedicatedPort = extended.dedicatedPort;
  // A2：桌面投影优先，其次列表自带 dedicatedStatus。
  const effectiveDedicatedStatus = dedicatedStatus ?? provider.dedicatedStatus ?? null;
  const authState = providerAuthState(extended);
  const visibleModels = provider.models.slice(0, 3);
  // P4：与内置保留命名空间冲突（后端 conflict 字段优先；缺省本地按保留字复核）。
  const conflict = provider.conflict === true || isReservedGatewayNamespace(provider.id);
  return (
    <article
      key={provider.id}
      data-role="provider-row"
      data-provider-id={provider.id}
      className={`pv-card${provider.enabled ? "" : " is-off"}`}
    >
      <div className="pv-head">
        <ProviderLogo
          presetId={provider.presetId}
          name={provider.name}
          baseUrl={provider.baseUrl}
          logoDataUrl={provider.logoDataUrl ?? null}
        />
        <div className="pv-title-wrap">
          <div className="pv-name">{provider.name}</div>
          <div className="pv-sub mono" title={provider.baseUrl}>
            {provider.id}
            {dedicatedPort ? ` · 独立端口 :${dedicatedPort}` : ""}
          </div>
        </div>
        <Chip tone={provider.enabled ? "ok" : "warn"} outline={!provider.enabled}>
          {provider.enabled ? "已启用" : "已停用"}
        </Chip>
        <Toggle
          checked={provider.enabled}
          onChange={(next) => onToggle(provider, next)}
          disabled={isToggling}
          label={`启用 ${provider.name}`}
        />
      </div>

      <div className="pv-badges">
        <Chip outline>可编辑</Chip>
        <Chip outline>{providerProtocolLabel(provider)}</Chip>
        <span className="chip outline mono" title="命名空间即模型 id 前缀">
          {provider.id}/
        </span>
        {conflict ? (
          <Chip tone="warn" data-role="pv-conflict">{t("unifiedGateway.provider.conflictWarn")}</Chip>
        ) : null}
        {dedicatedPort ? (
          effectiveDedicatedStatus?.running ? (
            <Chip tone="ok">运行中 :{dedicatedPort}</Chip>
          ) : effectiveDedicatedStatus?.error ? (
            <Chip tone="warn">端口异常：{effectiveDedicatedStatus.error}</Chip>
          ) : (
            <Chip tone="info">独立端口 :{dedicatedPort}</Chip>
          )
        ) : null}
        {authState.kind === "oauth" ? (
          <Chip tone="info">OAuth</Chip>
        ) : authState.kind === "key" ? (
          <Chip outline>API Key</Chip>
        ) : authState.kind === "local" ? (
          <Chip outline>本机免鉴权</Chip>
        ) : null}
        {provider.proxyUrl ? (
          <Chip tone="info" outline>代理</Chip>
        ) : null}
        {provider.slots && Object.keys(provider.slots).length > 0 ? (
          <Chip outline>
            协议槽位 ×{Object.keys(provider.slots).length}
          </Chip>
        ) : null}
        {provider.modelFilters &&
        ((provider.modelFilters.include?.length ?? 0) +
          (provider.modelFilters.exclude?.length ?? 0) +
          Object.keys(provider.modelFilters.mappings ?? {}).length >
          0) ? (
          <Chip outline>模型过滤</Chip>
        ) : null}
      </div>

      <div className="pv-kv">
        <span>命名空间</span>
        <b className="mono" title={provider.id}>{t("unifiedGateway.provider.namespaceHint", { id: provider.id })}</b>
      </div>
      <div className="pv-kv">
        <span>Base URL</span>
        <b className="mono" title={provider.baseUrl}>{provider.baseUrl}</b>
      </div>
      <div className="pv-kv">
        <span>鉴权</span>
        <b>
          {authState.kind === "missing" ? (
            <Chip tone="warn">未配置 Key</Chip>
          ) : authState.kind === "oauth" ? (
            <>
              <Chip tone="info">OAuth</Chip>
              <span className="tiny" style={{ marginLeft: 6 }}>{authState.detail}</span>
            </>
          ) : (
            authState.label
          )}
        </b>
      </div>
      <div className="pv-kv">
        <span>模型</span>
        <div className="pv-models">
          {provider.models.length > 0 ? (
            <>
              {visibleModels.map((model) => (
                <Chip key={model} outline>{model}</Chip>
              ))}
              {provider.models.length > 3 ? (
                <Chip outline>+{provider.models.length - 3}</Chip>
              ) : null}
            </>
          ) : (
            <Chip tone="warn">未拉取到模型</Chip>
          )}
        </div>
      </div>
      <div className="pv-kv">
        <span>连接测试</span>
        <div className="pv-test-col">
          {testResult ? (
            <span className={testResult.ok ? "pv-test ok" : "pv-test bad"}>
              <Icon name={testResult.ok ? "checkCircle" : "xCircle"} size={12} />
              {testResult.ok ? `可用 · ${formatLatency(testResult.latencyMs)}` : `失败 · ${formatLatency(testResult.latencyMs)}`}
              {testResult.message ? <span className="tiny"> · {testResult.message}</span> : null}
            </span>
          ) : null}
          <span className="tiny" data-role="pv-last-tested">
            上次测试：{formatProviderTestedAt(provider.lastTestedAt)}
          </span>
        </div>
      </div>
      {speedtestResult || reachabilityResult || streamProbeResult ? (
        <div className="pv-kv" data-role="pv-probe-result">
          <span>网络探测</span>
          <div className="pv-test-col">
            {streamProbeResult ? (
              (() => {
                const display = describeStreamProbe(streamProbeResult);
                return (
                  <span
                    className={`pv-test ${display.tone === "bad" ? "bad" : display.tone === "ok" ? "ok" : ""}`}
                    style={display.tone === "warn" ? { color: "var(--warning, #b7791f)" } : undefined}
                    data-role="pv-stream-probe-result"
                  >
                    <Icon
                      name={display.tone === "bad" ? "xCircle" : "checkCircle"}
                      size={12}
                    />
                    {display.text}
                  </span>
                );
              })()
            ) : null}
            {speedtestResult ? (
              <span
                className={speedtestResult.ok ? "pv-test ok" : "pv-test bad"}
                data-role="pv-speedtest-result"
              >
                <Icon name={speedtestResult.ok ? "checkCircle" : "xCircle"} size={12} />
                {speedtestResult.unsupported
                  ? speedtestResult.message
                  : summarizeSpeedtest(speedtestResult.results).text}
              </span>
            ) : null}
            {reachabilityResult ? (
              (() => {
                const display = describeReachability(reachabilityResult);
                return (
                  <span
                    className={`pv-test ${display.tone === "bad" ? "bad" : display.tone === "ok" ? "ok" : ""}`}
                    style={display.tone === "warn" ? { color: "var(--warning, #b7791f)" } : undefined}
                    data-role="pv-streamcheck-result"
                  >
                    <Icon
                      name={display.tone === "bad" ? "xCircle" : "checkCircle"}
                      size={12}
                    />
                    {display.text}
                  </span>
                );
              })()
            ) : null}
          </div>
        </div>
      ) : null}
      {provider.notes ? (
        <div className="pv-kv">
          <span>备注</span>
          <b>{provider.notes}</b>
        </div>
      ) : null}

      <div className="pv-foot">
        <button
          type="button"
          className={`btn sm${isTesting ? " is-busy" : ""}`}
          disabled={isTesting}
          aria-busy={isTesting || undefined}
          onClick={() => onTest(provider)}
          title="探测 GET {baseUrl}/v1/models"
        >
          <Icon name="zap" size={13} />
          {isTesting ? "测试中…" : "测试连接"}
        </button>
        <button
          type="button"
          className={`btn sm ghost${isFetchingModels ? " is-busy" : ""}`}
          disabled={isFetchingModels}
          aria-busy={isFetchingModels || undefined}
          onClick={() => onFetchModels(provider)}
          title="抓取上游模型列表并回填保存"
        >
          <Icon name="layers" size={13} />
          {isFetchingModels ? "拉取中…" : "拉取模型"}
        </button>
        <button
          type="button"
          className={`btn sm ghost${isStreamProbing ? " is-busy" : ""}`}
          data-act="stream-probe"
          disabled={isStreamProbing}
          aria-busy={isStreamProbing || undefined}
          onClick={() => onStreamProbe?.(provider)}
          title="真实 SSE 流检查：发最小流式请求并读取首个 data: 事件，验证鉴权 / 模型名 / SSE 通路"
        >
          <Icon name="activity" size={13} />
          {isStreamProbing ? "流检查中…" : "SSE 流检查"}
        </button>
        {probeSupported ? (
          <>
            <button
              type="button"
              className={`btn sm ghost${isSpeedtesting ? " is-busy" : ""}`}
              data-act="speedtest"
              disabled={isSpeedtesting}
              aria-busy={isSpeedtesting || undefined}
              onClick={() => onSpeedtest?.(provider)}
              title="并发测速：请求 Base URL 测延迟与 HTTP 状态（桌面端）"
            >
              <Icon name="gauge" size={13} />
              {isSpeedtesting ? "测速中…" : "测速"}
            </button>
            <button
              type="button"
              className={`btn sm ghost${isStreamChecking ? " is-busy" : ""}`}
              data-act="stream-check"
              disabled={isStreamChecking}
              aria-busy={isStreamChecking || undefined}
              onClick={() => onStreamCheck?.(provider)}
              title="纯可达性探活：任意 HTTP 状态即可达，不发模型请求、不带鉴权（桌面端）"
            >
              <Icon name="activity" size={13} />
              {isStreamChecking ? "探活中…" : "连通探活"}
            </button>
          </>
        ) : null}
        {dedicatedPort && restartSupported ? (
          <button
            type="button"
            className={`btn sm ghost${isRestartingPort ? " is-busy" : ""}`}
            data-act="restart-dedicated-port"
            disabled={isRestartingPort}
            aria-busy={isRestartingPort || undefined}
            onClick={() => onRestartPort?.(provider)}
            title="重启该供应商的独立端口监听"
          >
            <Icon name="refresh" size={13} />
            {isRestartingPort ? "重启中…" : "重启端口"}
          </button>
        ) : null}
        <span className="grow" />
        <button type="button" className="btn sm ghost" onClick={() => onEdit(provider)}>
          <Icon name="settings" size={13} />
          编辑
        </button>
        <button
          type="button"
          className="btn sm danger"
          onClick={() => onDelete(provider)}
        >
          <Icon name="trash" size={13} />
          删除
        </button>
      </div>
    </article>
  );
}

interface PlatformProviderCardProps {
  platform: ProviderPlatformProjection;
  onNavigateAgentBinding: () => void;
  onNavigateAccounts: () => void;
}

export function PlatformProviderCard({
  platform,
  onNavigateAgentBinding,
  onNavigateAccounts,
}: PlatformProviderCardProps) {
  return (
    <article
      key={platform.id}
      className="pv-card"
      data-role="pv-platform-card"
      data-platform-id={platform.id}
      data-platform-source={platform.source ?? "provider-payload"}
    >
      <div className="pv-head">
        <ProviderLogo name={platform.name} baseUrl={platform.baseUrl} />
        <div className="pv-title-wrap">
          <div className="pv-name">{platform.name}</div>
          <div className="pv-sub mono">{platform.id}/ · Agent 账号池</div>
        </div>
        <Chip tone="info" outline>只读</Chip>
      </div>
      <div className="pv-badges">
        {platform.enabled === true ? (
          <Chip tone="ok">命名空间已启用</Chip>
        ) : platform.enabled === false ? (
          <Chip outline>命名空间已停用 · 绑定时自动启用</Chip>
        ) : (
          <Chip outline>命名空间状态未返回</Chip>
        )}
        {platform.accountCount !== undefined ? (
          <Chip outline>
            账号 {platform.accountCount} 个 · 可用 {platform.usableAccountCount ?? platform.accountCount}
          </Chip>
        ) : null}
        {platform.accountCount !== undefined && (platform.usableAccountCount ?? platform.accountCount) === 0 ? (
          <Chip tone="warn">暂无可用账号</Chip>
        ) : null}
        {platform.cooling !== undefined && platform.cooling > 0 ? (
          <Chip tone="warn">冷却中 {platform.cooling}</Chip>
        ) : null}
        {platform.disabled !== undefined && platform.disabled > 0 ? (
          <Chip tone="warn">停用账号 {platform.disabled}</Chip>
        ) : null}
        {platform.needsRelogin !== undefined && platform.needsRelogin > 0 ? (
          <Chip tone="warn">待重新登录 {platform.needsRelogin}</Chip>
        ) : null}
        {platform.source === "unified-pool-overview" ? (
          <Chip tone="info">账号池总览</Chip>
        ) : null}
      </div>
      {/* O4 只读账号绑定摘要：仅在匹配到池账号时渲染；matched=false / 无池数据不渲染（不造 0）。
          无任何写字段，账号维护仍在「账号」页；冷却/停用/待重登计数已在上方 badges 展示，此处不重复。 */}
      {platform.authBinding?.matched ? (
        <div
          className="pv-kv"
          data-role="pv-auth-binding"
          data-matched="true"
          data-logged-in={
            platform.authBinding.loggedIn === null
              ? "unknown"
              : String(platform.authBinding.loggedIn)
          }
        >
          <span>账号登录</span>
          <div className="pv-test-col">
            {platform.authBinding.loggedIn === true ? (
              <Chip tone="ok">已登录 · 可用 {platform.authBinding.availableCount ?? 0}</Chip>
            ) : platform.authBinding.loggedIn === false ? (
              <Chip tone="warn">登录态：无可用账号</Chip>
            ) : (
              <Chip outline>登录状态未知</Chip>
            )}
            {platform.authBinding.excluded !== null && platform.authBinding.excluded > 0 ? (
              <Chip tone="warn">已排除 {platform.authBinding.excluded}</Chip>
            ) : null}
            {platform.authBinding.accounts.slice(0, 3).map((account) => (
              <Chip key={account.uid || account.name} outline>
                {account.name || account.uid}
              </Chip>
            ))}
            {platform.authBinding.accounts.length > 3 ? (
              <Chip outline>+{platform.authBinding.accounts.length - 3}</Chip>
            ) : null}
          </div>
        </div>
      ) : null}
      <div className="pv-kv">
        <span>模型</span>
        <div className="pv-models">
          {platform.models && platform.models.length > 0 ? (
            <>
              {platform.models.slice(0, 3).map((model) => (
                <Chip key={model} outline>{model}</Chip>
              ))}
              {platform.models.length > 3 ? <Chip outline>+{platform.models.length - 3}</Chip> : null}
            </>
          ) : (
            <span className="tiny">暂无已导入模型</span>
          )}
        </div>
      </div>
      <div className="pv-kv">
        <span>说明</span>
        <b className="tiny">
          由 Agent 插件与账号池派生，不在这里添加 / 编辑 / 删除；账号、额度在「账号」页维护。
        </b>
      </div>
      <div className="pv-foot">
        <button
          type="button"
          className="btn sm ghost"
          onClick={onNavigateAgentBinding}
        >
          去 Agent 绑定 →
        </button>
        <span className="grow" />
        <button
          type="button"
          className="btn sm ghost"
          onClick={onNavigateAccounts}
        >
          管理账号
        </button>
      </div>
    </article>
  );
}
