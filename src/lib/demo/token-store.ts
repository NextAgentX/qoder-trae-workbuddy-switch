// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { localDate } from "./_core-time";
import { t } from "../i18n";
import type { TranslationKey } from "@/locales/zh";
import type { TokenStatistics, TokenStatsGroup, TokenStatsSource, TokenStatsTotals } from "../types";
export function demoTokenTotals(input: number, output: number, cacheRead: number, cacheWrite: number, records: number): TokenStatsTotals {
  const total = input + output + cacheWrite;
  return {
    total,
    input,
    output,
    cacheRead,
    cacheWrite,
    uncachedInput: Math.max(0, input - cacheRead),
    records,
    cacheHitRate: input > 0 ? cacheRead / input : null,
    credit: Math.round((total / 34_000) * 1000) / 1000,
  };
}

export function demoTokenGroup(key: string, input: number, output: number, cacheRead: number, cacheWrite: number, records: number): TokenStatsGroup {
  return { key, ...demoTokenTotals(input, output, cacheRead, cacheWrite, records) };
}

export function demoTokenSession(key: string, title: string, project: string, input: number, output: number, cacheRead: number, cacheWrite: number, records: number): TokenStatsGroup {
  const keyParts = key.split(" · ");
  return { ...demoTokenGroup(key, input, output, cacheRead, cacheWrite, records), title, project, sessionId: keyParts[keyParts.length - 1] };
}

/**
 * 会话在演示日轴上的活动跨度（偏移区间，闭区间；偏移 0 = 今天）。
 *
 * ⚠️ 刻意让第 4 个会话**不含今天**（只活跃在 8–13 天前）⇒ 切「今天 / 近 7 天」时
 * 它会从窗口里**整个消失**，演示能覆盖「会话集合随窗口变化」与「筛没」空态路径；
 * 其余三个跨度不同 ⇒ 「近 7 天」与「近 30 天」的集合也不同（2 vs 4）。
 */
export const SESSION_DAY_SPANS: [number, number][] = [
  [0, 13], // 全程活跃（含今天）
  [1, 8], // 从昨天开始
  [3, 9],
  [8, 13], // 只在 8–13 天前活跃：今天 / 近 7 天窗口里不出现
];

/**
 * 会话的**逐日拆分**（演示数据）—— 五个字段按同一组权重分配，**和恒等于种子总量**
 * （余数补在最近一天；有 token 的天至少 1 条记录）。
 *
 * ⚠️ 没有它，演示站的「会话」视图就退回全时口径（`sessionPoints` 对缺失 `daily` 的
 * 回落，供旧后端用）——切「今天 / 近 7 天」时统计纹丝不动，恰是用户报障的那个形态。
 */
export function demoSessionDaily(
  seedIndex: number,
  input: number,
  output: number,
  cacheRead: number,
  cacheWrite: number,
  records: number,
): TokenStatsGroup[] {
  const [start, end] = SESSION_DAY_SPANS[seedIndex % SESSION_DAY_SPANS.length];
  const offsets = Array.from({ length: end - start + 1 }, (_, index) => start + index);
  const weights = offsets.map((_, index) => offsets.length - index); // 越靠今天越重
  const weightSum = weights.reduce((sum, weight) => sum + weight, 0);
  const split = (value: number): number[] => {
    const parts = weights.map((weight) => Math.floor((value * weight) / weightSum));
    parts[0] += value - parts.reduce((sum, part) => sum + part, 0); // 余数补最近一天
    return parts;
  };
  const inputs = split(input);
  const outputs = split(output);
  const reads = split(cacheRead);
  const writes = split(cacheWrite);
  const recordParts = split(records);
  for (let index = 1; index < offsets.length; index += 1) {
    if (inputs[index] > 0 && recordParts[index] === 0) {
      recordParts[index] = 1;
      recordParts[0] = Math.max(0, recordParts[0] - 1);
    }
  }
  return offsets.map((offset, index) =>
    demoTokenGroup(
      localDate(offset),
      inputs[index],
      outputs[index],
      reads[index],
      writes[index],
      recordParts[index],
    ),
  );
}

/**
 * 演示会话标题（**存键不存文案**）。
 *
 * 结构：`[会话 key, 标题键, 项目名, 输入, 输出, 缓存读, 缓存写, 记录数]`。
 * 会话 key 与项目名保持英文 —— 它们模拟的是真实的仓库 / 会话标识。
 * 标题的 `t()` 在 `demoTokenSource` 内现取，故切语言时跟着变。
 */
export const tokenSessionSeeds: [string, TranslationKey, string, number, number, number, number, number][] = [
  ["buddy-switch-rust · token-stats-dashboard", "shared.demo.session.tokenDashboard", "buddy-switch-rust", 18_700_000, 1_050_000, 16_100_000, 160_000, 72],
  ["my-code-teams · settings-agent-acp", "shared.demo.session.agentAcp", "my-code-teams", 13_200_000, 890_000, 11_300_000, 120_000, 55],
  ["LetterTotTown · character-audio", "shared.demo.session.characterAudio", "LetterTotTown", 8_600_000, 640_000, 7_200_000, 80_000, 38],
  ["buddy-switch-rust · account-card-redesign", "shared.demo.session.accountCard", "buddy-switch-rust", 6_300_000, 410_000, 5_400_000, 50_000, 29],
];

export function demoTokenSource(source: TokenStatsSource["source"], scale: number): TokenStatsSource {
  const daily = Array.from({ length: 14 }, (_, index) => {
    const wave = [0.62, 0.86, 1.1, 0.72, 1.3, 0.94, 0.38][index % 7] * scale;
    return demoTokenGroup(localDate(13 - index), Math.round(7_600_000 * wave), Math.round(480_000 * wave), Math.round(6_650_000 * wave), Math.round(95_000 * wave), Math.round(24 * wave));
  });
  const summary = daily.reduce((sum, row) => demoTokenTotals(sum.input + row.input, sum.output + row.output, sum.cacheRead + row.cacheRead, sum.cacheWrite + row.cacheWrite, sum.records + row.records), demoTokenTotals(0, 0, 0, 0, 0));
  const hours = Array.from({ length: 7 * 24 }, (_, index) => {
    const day = Math.floor(index / 24); const hour = index % 24;
    const active = Math.max(0.02, Math.exp(-Math.pow(hour - (day >= 5 ? 22 : 15), 2) / 22));
    return demoTokenGroup(`${day}-${hour}`, Math.round(720_000 * active * scale), Math.round(41_000 * active * scale), Math.round(610_000 * active * scale), 0, Math.max(1, Math.round(6 * active * scale)));
  });
  const projects = [
    demoTokenGroup("buddy-switch-rust", 42_800_000 * scale, 2_400_000 * scale, 37_100_000 * scale, 420_000 * scale, Math.round(148 * scale)),
    demoTokenGroup("my-code-teams", 25_600_000 * scale, 1_650_000 * scale, 21_900_000 * scale, 260_000 * scale, Math.round(96 * scale)),
    demoTokenGroup("LetterTotTown", 11_900_000 * scale, 920_000 * scale, 9_700_000 * scale, 110_000 * scale, Math.round(51 * scale)),
  ];
  const models = [
    demoTokenGroup("deepseek-v4-flash", 56_400_000 * scale, 3_200_000 * scale, 49_100_000 * scale, 530_000 * scale, Math.round(210 * scale)),
    demoTokenGroup("kimi-k3-1", 17_300_000 * scale, 1_140_000 * scale, 14_200_000 * scale, 180_000 * scale, Math.round(61 * scale)),
    demoTokenGroup("glm-5.2", 6_600_000 * scale, 630_000 * scale, 5_400_000 * scale, 80_000 * scale, Math.round(24 * scale)),
  ];
  // 会话标题在**这里**取（`t(key)`），而不是写进模块级常量 —— 常量会在切语言时定格。
  const sessions = tokenSessionSeeds.map(([key, titleKey, project, input, output, cacheRead, cacheWrite, records], index) => {
    const scaled = {
      input: input * scale,
      output: output * scale,
      cacheRead: cacheRead * scale,
      cacheWrite: cacheWrite * scale,
      records: Math.round(records * scale),
    };
    return {
      ...demoTokenSession(key, t(titleKey), project, scaled.input, scaled.output, scaled.cacheRead, scaled.cacheWrite, scaled.records),
      // 逐日拆分：与 `daily` 同一演示日轴（近 14 天，偏移 0 = 今天）。
      daily: demoSessionDaily(index, scaled.input, scaled.output, scaled.cacheRead, scaled.cacheWrite, scaled.records),
    };
  });
  /**
   * 逐模型 × 逐日 —— 堆叠柱 / 模型环形 / 排行迷你趋势线的**唯一**数据源。
   *
   * ⚠️ 缺了它，原型的「每日 Token · 按模型拆分」「模型占比」「模型用量排行」
   * 在演示站会**整块消失**（`modelSlices` 只认 `dailyByModel`，按 A2 的裁定
   * **不回落** `models[].total` —— 那是全时段累计，口径不同）。
   * 比例之和 = 1 ⇒ 每个模型的逐日和与总量口径一致。
   */
  const modelShares: [string, number][] = [
    ["deepseek-v4-flash", 0.62],
    ["kimi-k3-1", 0.24],
    ["glm-5.2", 0.14],
  ];
  const dailyByModel: Record<string, TokenStatsGroup[]> = {};
  for (const [name, share] of modelShares) {
    dailyByModel[name] = daily.map((row) =>
      demoTokenGroup(
        row.key,
        Math.round(row.input * share),
        Math.round(row.output * share),
        Math.round(row.cacheRead * share),
        Math.round(row.cacheWrite * share),
        Math.max(1, Math.round(row.records * share)),
      ),
    );
  }
  const now = Date.now();
  /* 今日逐小时（`YYYY-MM-DD-HH`）：演示站「用量 → 趋势 → 今天」要有数据可看。
     后端早就按小时下发（`token_stats.rs` 的 `dailyHours`），演示缺它就会让小时视图
     在演示里整块消失。轮廓做成「上午低、午后高、傍晚回落」，让形状本身可读。 */
  const todayKey = localDate(0);
  const currentHour = new Date().getHours();
  const hourWave = [0.35, 0.62, 0.9, 1.15, 0.8, 0.45, 1.25, 1.05, 0.6, 0.4, 0.75, 1.1];
  const dailyHours = Array.from({ length: currentHour + 1 }, (_, hour) => {
    const wave = hourWave[hour % hourWave.length] * scale;
    /* 记录数按「每条日志条目 1.2–3 万 token」反推 —— 演示数字必须自洽：
       给 2M token 配 3 条记录，会让人以为统计口径坏了。 */
    const tokens = Math.round(2_100_000 * wave);
    return demoTokenGroup(
      `${todayKey}-${String(hour).padStart(2, "0")}`,
      tokens,
      Math.round(140_000 * wave),
      Math.round(1_820_000 * wave),
      Math.round(26_000 * wave),
      Math.max(1, Math.round(tokens / 22_000)),
    );
  });
  const dailyHoursByModel: Record<string, TokenStatsGroup[]> = {};
  for (const [name, share] of [["deepseek-v4-flash", 0.62], ["kimi-k3-1", 0.24], ["glm-5.2", 0.14]] as const) {
    dailyHoursByModel[name] = dailyHours.map((row) =>
      demoTokenGroup(
        row.key,
        Math.round(row.input * share),
        Math.round(row.output * share),
        Math.round(row.cacheRead * share),
        Math.round(row.cacheWrite * share),
        Math.max(0, Math.round(row.records * share)),
      ),
    );
  }
  return { source, summary, models, projects, sessions, daily, dailyByModel, hours, dailyHours, dailyHoursByModel, filesScanned: source === "workbuddy" ? 63 : source === "codebuddy-ide" ? 17 : 41, parseErrors: 0, coverageStartAt: now - 13 * 86_400_000, coverageEndAt: now };
}

export function demoTokenStatistics(days?: number): TokenStatistics {
  return { generatedAt: Date.now(), rangeDays: days ?? null, sources: [demoTokenSource("workbuddy", 1), demoTokenSource("codebuddy-cli", 0.58), demoTokenSource("codebuddy-ide", 0.36)] };
}

// ---------------------------------------------------------------------------
// API 网关（演示数据，只读）
// ---------------------------------------------------------------------------

