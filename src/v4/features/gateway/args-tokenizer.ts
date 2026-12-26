/**
 * Observer 命令参数的纯函数分词 / 回填序列化。
 *
 * 输入优先级：
 * 1. JSON 字符串数组（如 `["--foo", "a b"]`）；
 * 2. shell-like 分词：空白为分隔符，单引号 / 双引号内保留空格，反斜杠转义。
 *
 * 空输入解析为 `[]`；未闭合引号 / 末尾悬空转义符抛错（保存路径据此提示用户）。
 * `argsToText` 保证 round-trip：`parseArgsText(argsToText(args))` 与原数组逐字相等。
 */

/** shell 安全字符：无空白、引号、反斜杠及常见 shell 元字符；可原样输出。 */
const SHELL_SAFE = /^[^\s"'\\`$;&|<>()#*?~!{}[\]=,]+$/;

/** 尝试把输入解析为 JSON 字符串数组；非数组 / 非字符串元素 / 非法 JSON 返回 `null`（降级 shell-like）。 */
function tryJsonStringArray(text: string): string[] | null {
  if (!text.startsWith("[")) return null;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (!Array.isArray(value)) return null;
  if (value.every((item) => typeof item === "string")) return value as string[];
  return null;
}

/** shell-like 分词：引号 / 反斜杠感知；未闭合或悬空转义抛 `Error`。 */
function parseShellLike(text: string): string[] {
  const args: string[] = [];
  let current = "";
  let inArg = false;
  let state: "plain" | "single" | "double" = "plain";
  let escaped = false;

  for (const ch of text) {
    if (state === "plain") {
      if (escaped) {
        current += ch;
        escaped = false;
        continue;
      }
      if (ch === "\\") {
        escaped = true;
        continue;
      }
      if (ch === "'") {
        state = "single";
        inArg = true;
        continue;
      }
      if (ch === '"') {
        state = "double";
        inArg = true;
        continue;
      }
      if (/\s/.test(ch)) {
        if (inArg) {
          args.push(current);
          current = "";
          inArg = false;
        }
        continue;
      }
      current += ch;
      inArg = true;
    } else if (state === "single") {
      if (ch === "'") {
        state = "plain";
        continue;
      }
      current += ch;
    } else {
      // 双引号内：反斜杠仅转义 `"` 与 `\`，其余原样保留（连同反斜杠）。
      if (escaped) {
        if (ch === '"' || ch === "\\") current += ch;
        else {
          current += "\\";
          current += ch;
        }
        escaped = false;
        continue;
      }
      if (ch === "\\") {
        escaped = true;
        continue;
      }
      if (ch === '"') {
        state = "plain";
        continue;
      }
      current += ch;
    }
  }

  if (state !== "plain") throw new Error("参数引号未闭合");
  if (escaped) throw new Error("参数末尾存在悬空转义符");
  if (inArg) args.push(current);
  return args;
}

/**
 * 把参数文本解析为字符串数组。
 * 空 / 纯空白输入返回 `[]`；JSON 字符串数组优先，否则按 shell-like 规则分词。
 * @throws 输入含未闭合引号或悬空反斜杠转义时抛出。
 */
export function parseArgsText(text: string): string[] {
  const trimmed = text.trim();
  if (!trimmed) return [];
  const jsonArray = tryJsonStringArray(trimmed);
  if (jsonArray) return jsonArray;
  return parseShellLike(trimmed);
}

/** 序列化单个参数：安全字符原样输出，否则双引号包裹并转义 `\` 与 `"`。 */
function serializeArg(arg: string): string {
  if (arg === "") return "''";
  if (SHELL_SAFE.test(arg)) return arg;
  const escaped = arg.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  return `"${escaped}"`;
}

/**
 * 把参数数组回填为编辑文本；含空白 / 引号 / 反斜杠 / 元字符的参数加引号或转义，
 * 保证经 `parseArgsText` 还原时与原数组逐字相等。
 */
export function argsToText(args: string[]): string {
  return args.map(serializeArg).join(" ");
}
