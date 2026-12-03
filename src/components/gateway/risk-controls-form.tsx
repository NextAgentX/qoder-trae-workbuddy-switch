import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import type { RiskControlSettings } from "@/lib/types";

type NumericKey = Exclude<keyof RiskControlSettings, "enabled">;

const FIELDS: { key: NumericKey; label: string; description: string; min: number; max: number; unit: string }[] = [
  {
    key: "requests_per_minute",
    label: "请求速率上限",
    description: "同一平台和区域内，单个账号每分钟最多获准发起的请求数；0 不限制速率。",
    min: 0,
    max: 600,
    unit: "次/分钟",
  },
  {
    key: "max_in_flight_per_account",
    label: "单账号并发",
    description: "同一账号可同时执行的请求数上限。",
    min: 1,
    max: 256,
    unit: "个请求",
  },
  {
    key: "max_in_flight_global",
    label: "平台区域总并发",
    description: "同一平台和区域内，所有账号合计可同时执行的请求数上限。",
    min: 1,
    max: 256,
    unit: "个请求",
  },
  {
    key: "min_account_gap_ms",
    label: "账号最小请求间隔",
    description: "同一账号两次获准请求之间至少等待的时间；0 不限制间隔。",
    min: 0,
    max: 3600000,
    unit: "毫秒",
  },
  {
    key: "max_transient_attempts",
    label: "Qoder 临时故障额外重试次数",
    description: "查询模型时，连接错误或 408/425/5xx 可改试候选主机的额外次数；拒绝、限流和额度不足不会重试。",
    min: 0,
    max: 10,
    unit: "次",
  },
  {
    key: "fallback_cooldown_secs",
    label: "限流默认冷却",
    description: "上游限流但没有有效恢复时间时，对该账号采用的冷却时长；有有效恢复时间时优先使用上游值。",
    min: 1,
    max: 2592000,
    unit: "秒",
  },
];

export function RiskControlsForm({
  value,
  saving,
  onSave,
}: {
  value: RiskControlSettings;
  saving: boolean;
  onSave: (value: RiskControlSettings) => Promise<void>;
}) {
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setDraft(value), [value]);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    const invalid = FIELDS.find(({ key, min, max }) => {
      const value = draft[key];
      return !Number.isInteger(value) || value < min || value > max;
    });
    if (invalid) {
      setError(`${invalid.label}范围为 ${invalid.min}–${invalid.max} ${invalid.unit}`);
      return;
    }
    setError(null);
    await onSave(draft);
  }

  return (
    <Card className="mt-4 p-4">
      <form onSubmit={(event) => void submit(event)}>
        <div className="mb-3">
          <h3 className="text-sm font-semibold">请求风控</h3>
          <p className="mt-1 text-xs text-muted-foreground">默认关闭。开启后，统一应用于 WorkBuddy、Trae、Qoder 的所有区域；平台认证或限流结果仍按账号记录。</p>
        </div>
        <label className="mb-4 flex items-center justify-between gap-4 rounded-md border p-3">
          <span className="space-y-1">
            <span className="block text-xs font-medium">启用请求风控</span>
            <span className="block text-xs text-muted-foreground">
              关闭时不执行速率、并发和最小间隔限制；已记录的账号暂停或冷却仍会阻止该账号被选中。
            </span>
          </span>
          <Switch
            checked={draft.enabled}
            disabled={saving}
            onCheckedChange={(enabled) => setDraft((current) => ({ ...current, enabled }))}
            aria-label="启用请求风控"
          />
        </label>
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {FIELDS.map(({ key, label, description, min, max, unit }) => (
            <label key={key} className="space-y-1 text-xs">
              <span className="font-medium">{label}</span>
              <Input
                aria-label={label}
                type="number"
                min={min}
                max={max}
                step={1}
                value={draft[key]}
                disabled={!draft.enabled || saving}
                onChange={(event) => setDraft((current) => ({ ...current, [key]: Number(event.target.value) }))}
              />
              <span className="block text-muted-foreground">{description}</span>
              <span className="block text-muted-foreground">单位：{unit} · 允许范围：{min}–{max}</span>
            </label>
          ))}
        </div>
        {error && <p role="alert" className="mt-3 text-sm text-destructive">{error}</p>}
        <div className="mt-3 flex justify-end">
          <Button type="submit" size="sm" disabled={saving}>{saving ? "保存中…" : "保存风控设置"}</Button>
        </div>
      </form>
    </Card>
  );
}
