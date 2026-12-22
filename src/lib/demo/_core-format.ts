// 二.7 物理下沉（任务二.7）：纯格式化 / 克隆叶子工具。
// 从 src/lib/demo/shared.ts 抽出，仅依赖 JS 内置 JSON / Number / Date，无跨域 demo 符号。
// shared.ts 经 import + re-export 保持全部导出名不变。

export function demoClone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function demoString(value: unknown): string {
  return typeof value === "string" ? value : "";
}

export function demoNumber(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

export function demoCost(value: number): string {
  return value.toFixed(6);
}

export function demoRate(numerator: number, denominator: number): number {
  return denominator > 0 ? Number((numerator / denominator).toFixed(4)) : 0;
}

export function demoDateOf(ts: number): string {
  const date = new Date(ts);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}
