// 工作流 B2 · 会话阅读 Markdown 渲染（对齐 cc-switch reader/SessionMarkdown.tsx 的能力集合）。
// 无新依赖、无 dangerouslySetInnerHTML（全部 React 节点）：
// GFM 表格、删除线、任务列表、嵌套列表、引用、代码块语言标签 + 轻量语法高亮、
// Markdown 图片（http/data 直显；本地路径在有后端上下文时走 agent_sessions_image）、
// 链接仅允许 http(s)/mailto 且 target=_blank rel=noopener。

import { Fragment, memo, useMemo, useState, type ReactNode } from "react";
import { Icon } from "../../../ui";
import { SessionStructuredImage } from "./SessionStructuredImage";

export interface SessionMarkdownImageContext {
  providerId: string;
  sourcePath: string;
}

export interface SessionMarkdownProps {
  content: string;
  /** 提供后，Markdown 中的本地图片路径走结构化图片命令真实读取。 */
  providerId?: string;
  sourcePath?: string;
  /** B3：阅读器页内查找词，命中的普通文本包裹 <mark> 高亮（代码 token 不拆包）。 */
  highlight?: string;
}

/* ---------------- 模块级有界 LRU：按 markdown 文本缓存解析后的块树 ---------------- */

const MD_CACHE_LIMIT = 128;
const mdCache = new Map<string, ReactNode[]>();

export function cacheMarkdown(content: string, imageContext: SessionMarkdownImageContext | undefined, highlight: string | undefined): ReactNode[] {
  const cacheKey = `${content}\u0000${highlight ?? ""}`;
  const hit = mdCache.get(cacheKey);
  if (hit) {
    // 命中后挪到队尾，保持 LRU 顺序。
    mdCache.delete(cacheKey);
    mdCache.set(cacheKey, hit);
    return hit;
  }
  const lines = (content ?? "").replace(/\r\n/g, "\n").split("\n");
  const nodes = renderBlocks(lines, imageContext, highlight);
  if (mdCache.size >= MD_CACHE_LIMIT) {
    const oldest = mdCache.keys().next().value;
    if (oldest !== undefined) mdCache.delete(oldest);
  }
  mdCache.set(cacheKey, nodes);
  return nodes;
}

/* ---------------- 代码块复制按钮（clipboard 失败降级 execCommand） ---------------- */

function CodeCopyButton({ code }: { code: string }) {
  const [copied, setCopied] = useState(false);
  const [failed, setFailed] = useState(false);

  const handleCopy = async () => {
    let ok = false;
    try {
      await navigator.clipboard.writeText(code);
      ok = true;
    } catch {
      // 非安全上下文 / 权限被拒：用隐藏 textarea + execCommand 兜底。
      try {
        const textarea = document.createElement("textarea");
        textarea.value = code;
        textarea.style.position = "fixed";
        textarea.style.opacity = "0";
        document.body.appendChild(textarea);
        textarea.select();
        ok = document.execCommand("copy");
        document.body.removeChild(textarea);
      } catch {
        ok = false;
      }
    }
    if (ok) {
      setCopied(true);
      setFailed(false);
      window.setTimeout(() => setCopied(false), 1400);
    } else {
      setFailed(true);
      window.setTimeout(() => setFailed(false), 1800);
    }
  };

  return (
    <button
      type="button"
      className={`sm-md-code-copy${copied ? " is-copied" : ""}${failed ? " is-failed" : ""}`}
      title={copied ? "已复制" : failed ? "复制失败，请手动选择" : "复制代码"}
      aria-label="复制代码块"
      onClick={() => void handleCopy()}
    >
      <Icon name={copied ? "check" : "copy"} size={12} />
      {copied ? "已复制" : failed ? "复制失败" : "复制"}
    </button>
  );
}

/* ---------------- 查找高亮（仅普通文本段，避免拆坏 Markdown 语法节点） ---------------- */

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function renderHighlightedPlain(text: string, keyPrefix: string, highlight?: string): ReactNode[] {
  const needle = highlight?.trim();
  if (!needle) return [text];
  const re = new RegExp(`(${escapeRegExp(needle)})`, "gi");
  return text.split(re).map((part, i) =>
    part.toLowerCase() === needle.toLowerCase() ? (
      <mark key={`${keyPrefix}-h${i}`} className="sm-find-hit">{part}</mark>
    ) : (
      <Fragment key={`${keyPrefix}-p${i}`}>{part}</Fragment>
    ),
  );
}

/* ---------------- 链接 / 图片安全 ---------------- */

function safeLinkHref(href: string): string | null {
  const trimmed = href.trim();
  if (/^https?:\/\//i.test(trimmed) || /^mailto:/i.test(trimmed)) return trimmed;
  return null;
}

function isDirectImageSrc(src: string): boolean {
  return /^data:image\//i.test(src) || /^https?:\/\//i.test(src);
}

/* ---------------- 轻量代码高亮（自写 tokenizer） ---------------- */

const KEYWORDS = new Set([
  "const", "let", "var", "function", "return", "if", "else", "for", "while", "do",
  "import", "from", "export", "default", "class", "extends", "new", "try", "catch",
  "finally", "throw", "async", "await", "true", "false", "null", "undefined", "typeof",
  "switch", "case", "break", "continue", "def", "fn", "pub", "use", "match", "struct",
  "enum", "impl", "self", "Self", "int", "str", "bool", "string", "number", "boolean",
  "void", "interface", "type", "implements", "public", "private", "protected", "static",
  "this", "super", "in", "of", "yield", "delete", "instanceof", "package", "func",
]);

const HASH_COMMENT_LANGS = new Set(["python", "py", "ruby", "rb", "bash", "sh", "shell", "yaml", "yml", "toml", "makefile", "dockerfile"]);

function highlightCode(code: string, lang: string): ReactNode[] {
  const hashComment = HASH_COMMENT_LANGS.has(lang.toLowerCase());
  const commentPattern = hashComment
    ? "(\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/|#[^\\n]*)"
    : "(\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/)";
  // 正则中的反引号用 \\x60 表示，避免与外层模板字符串定界符冲突。
  const re = new RegExp(
    `${commentPattern}|("(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*'|\\x60(?:\\\\.|[^\\x60\\\\])*\\x60)|\\b\\d+(?:\\.\\d+)?\\b|[A-Za-z_$][\\w$]*`,
    "g",
  );
  const nodes: ReactNode[] = [];
  let last = 0;
  let i = 0;
  let match: RegExpExecArray | null;
  while ((match = re.exec(code)) !== null) {
    if (match.index > last) nodes.push(code.slice(last, match.index));
    const token = match[0];
    const key = `tok-${i++}`;
    if (match[1]) {
      nodes.push(<span key={key} className="sm-md-tok-c">{token}</span>);
    } else if (match[2]) {
      nodes.push(<span key={key} className="sm-md-tok-s">{token}</span>);
    } else if (/^\d/.test(token)) {
      nodes.push(<span key={key} className="sm-md-tok-n">{token}</span>);
    } else if (KEYWORDS.has(token)) {
      nodes.push(<span key={key} className="sm-md-tok-k">{token}</span>);
    } else {
      nodes.push(token);
    }
    last = match.index + token.length;
  }
  if (last < code.length) nodes.push(code.slice(last));
  return nodes;
}

/* ---------------- 行内渲染 ---------------- */

const INLINE_RE =
  /(!\[[^\]]*\]\([^)\s]+\))|(`[^`]+`)|(\*\*[^*]+\*\*)|(__[^_]+__)|(~~[^~]+~~)|(\*[^*\n]+\*)|(_[^_\n]+_)|(\[[^\]]+\]\([^)\s]+\))/g;

function MarkdownImage({
  alt,
  src,
  imageContext,
}: {
  alt: string;
  src: string;
  imageContext?: SessionMarkdownImageContext;
}) {
  if (isDirectImageSrc(src)) {
    return <img className="sm-md-img" src={src} alt={alt} loading="lazy" decoding="async" />;
  }
  if (imageContext) {
    return (
      <SessionStructuredImage
        providerId={imageContext.providerId}
        sourcePath={imageContext.sourcePath}
        image={{ source: { kind: "local_file", path: src }, mediaType: "", size: 0 }}
        alt={alt || src}
      />
    );
  }
  return (
    <span className="sm-md-img-local" title={src}>
      <span className="sm-md-img-local-icon" aria-hidden="true">🖼</span>
      {alt ? `${alt} · ${src}` : src}
    </span>
  );
}

function renderInline(
  text: string,
  keyPrefix: string,
  imageContext?: SessionMarkdownImageContext,
  highlight?: string,
): ReactNode[] {
  const nodes: ReactNode[] = [];
  let last = 0;
  let i = 0;
  let match: RegExpExecArray | null;
  INLINE_RE.lastIndex = 0;
  const pushPlain = (value: string, suffix: string) => {
    nodes.push(...renderHighlightedPlain(value, `${keyPrefix}-${suffix}`, highlight));
  };
  while ((match = INLINE_RE.exec(text)) !== null) {
    if (match.index > last) pushPlain(text.slice(last, match.index), `plain-${i}`);
    const token = match[0];
    const key = `${keyPrefix}-${i++}`;

    if (token.startsWith("![")) {
      const m = /^!\[([^\]]*)\]\(([^)\s]+)\)$/.exec(token);
      if (m) nodes.push(<MarkdownImage key={key} alt={m[1]} src={m[2]} imageContext={imageContext} />);
      else nodes.push(token);
    } else if (token.startsWith("`")) {
      nodes.push(
        <code key={key} className="sm-md-code-inline">
          {token.slice(1, -1)}
        </code>,
      );
    } else if (token.startsWith("**") || token.startsWith("__")) {
      nodes.push(<strong key={key} className="sm-md-strong">{token.slice(2, -2)}</strong>);
    } else if (token.startsWith("~~")) {
      nodes.push(<del key={key} className="sm-md-del">{token.slice(2, -2)}</del>);
    } else if (token.startsWith("*") || token.startsWith("_")) {
      nodes.push(<em key={key} className="sm-md-em">{token.slice(1, -1)}</em>);
    } else {
      const linkMatch = /^\[([^\]]+)\]\(([^)\s]+)\)$/.exec(token);
      if (linkMatch) {
        const href = safeLinkHref(linkMatch[2]);
        if (href) {
          nodes.push(
            <a key={key} href={href} target="_blank" rel="noopener noreferrer" className="sm-md-link">
              {renderHighlightedPlain(linkMatch[1], `${key}-label`, highlight)}
            </a>,
          );
        } else {
          nodes.push(<span key={key} className="sm-md-link-disabled" title="仅支持 http(s)/mailto 链接">{renderHighlightedPlain(linkMatch[1], `${key}-label`, highlight)}</span>);
        }
      } else {
        pushPlain(token, `tok-${i}`);
      }
    }
    last = match.index + token.length;
  }
  if (last < text.length) pushPlain(text.slice(last), "tail");
  return nodes;
}

/* ---------------- 列表（嵌套 + 任务列表） ---------------- */

interface ListItem {
  indent: number;
  ordered: boolean;
  checked: boolean | null;
  content: string;
  children: ListItem[];
}

const LIST_ITEM_RE = /^(\s*)([-*+]|\d+\.)\s+(.*)$/;

function parseListItems(lines: string[], start: number): { items: ListItem[]; next: number } {
  const raw: Array<{ indent: number; ordered: boolean; content: string }> = [];
  let i = start;
  while (i < lines.length) {
    const m = LIST_ITEM_RE.exec(lines[i]);
    if (!m) break;
    const indent = m[1].replace(/\t/g, "  ").length;
    raw.push({ indent, ordered: /\d+\./.test(m[2]), content: m[3] });
    i += 1;
  }
  // 用栈构建嵌套树（缩进差 >=2 视为子级）。
  const roots: ListItem[] = [];
  const stack: ListItem[] = [];
  for (const item of raw) {
    const task = /^\[([ xX])\]\s+(.*)$/.exec(item.content);
    const node: ListItem = {
      indent: item.indent,
      ordered: item.ordered,
      checked: task ? task[1].toLowerCase() === "x" : null,
      content: task ? task[2] : item.content,
      children: [],
    };
    while (stack.length > 0 && stack[stack.length - 1].indent >= item.indent) stack.pop();
    if (stack.length === 0) roots.push(node);
    else stack[stack.length - 1].children.push(node);
    stack.push(node);
  }
  return { items: roots, next: i };
}

function renderListItems(
  items: ListItem[],
  keyPrefix: string,
  imageContext?: SessionMarkdownImageContext,
  highlight?: string,
): ReactNode {
  if (items.length === 0) return null;
  const Tag = items[0].ordered ? "ol" : "ul";
  return (
    <Tag>
      {items.map((item, idx) => {
        const key = `${keyPrefix}-${idx}`;
        return (
          <li key={key} className={item.checked !== null ? "sm-md-task-item" : undefined}>
            {item.checked !== null ? (
              <input type="checkbox" className="sm-md-task" checked={item.checked} readOnly disabled aria-label="任务列表项" />
            ) : null}
            <span>{renderInline(item.content, key, imageContext, highlight)}</span>
            {item.children.length > 0 ? renderListItems(item.children, `${key}-c`, imageContext, highlight) : null}
          </li>
        );
      })}
    </Tag>
  );
}

/* ---------------- GFM 表格 ---------------- */

function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|") && !trimmed.endsWith("\\|")) trimmed = trimmed.slice(0, -1);
  return trimmed.split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, "|"));
}

function isTableSeparator(line: string): boolean {
  const cells = splitTableRow(line);
  return cells.length > 0 && cells.every((c) => /^:?-{3,}:?$/.test(c.trim()));
}

function tableAlign(sep: string): "left" | "center" | "right" {
  if (/^:.*:$/.test(sep)) return "center";
  if (/:$/.test(sep)) return "right";
  return "left";
}

function renderTable(
  header: string[],
  separator: string[],
  body: string[][],
  keyPrefix: string,
  imageContext?: SessionMarkdownImageContext,
  highlight?: string,
) {
  const aligns = separator.map(tableAlign);
  return (
    <div className="sm-md-table-wrap" key={keyPrefix}>
      <table className="sm-md-table">
        <thead>
          <tr>
            {header.map((cell, i) => (
              <th key={i} style={{ textAlign: aligns[i] ?? "left" }}>
                {renderInline(cell, `${keyPrefix}-h${i}`, imageContext, highlight)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {body.map((row, ri) => (
            <tr key={ri}>
              {header.map((_, ci) => (
                <td key={ci} style={{ textAlign: aligns[ci] ?? "left" }}>
                  {renderInline(row[ci] ?? "", `${keyPrefix}-b${ri}-${ci}`, imageContext, highlight)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/* ---------------- 块级解析 ---------------- */

function renderBlocks(
  lines: string[],
  imageContext?: SessionMarkdownImageContext,
  highlight?: string,
): ReactNode[] {
  const blocks: ReactNode[] = [];
  let i = 0;
  let key = 0;

  while (i < lines.length) {
    const line = lines[i];

    // 围栏代码块
    const fence = /^```(\w+)?\s*$/.exec(line);
    if (fence) {
      const lang = fence[1] ?? "";
      const code: string[] = [];
      i += 1;
      while (i < lines.length && !/^```\s*$/.test(lines[i])) {
        code.push(lines[i]);
        i += 1;
      }
      i += 1;
      blocks.push(
        <div key={key++} className="sm-md-code-wrap">
          <div className="sm-md-code-head">
            <span className="sm-md-code-lang">{lang || "text"}</span>
            <CodeCopyButton code={code.join("\n")} />
          </div>
          <pre className="sm-md-pre" data-lang={lang || undefined}>
            <code>{highlightCode(code.join("\n"), lang)}</code>
          </pre>
        </div>,
      );
      continue;
    }

    // 标题
    const heading = /^(#{1,6})\s+(.+?)\s*#*\s*$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      const Tag = (`h${level}` as "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
      blocks.push(
        <Tag key={key++} className={`sm-md-h sm-md-h${level}`}>
          {renderInline(heading[2], `h${key}`, imageContext, highlight)}
        </Tag>,
      );
      i += 1;
      continue;
    }

    // 分割线
    if (/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
      blocks.push(<hr key={key++} className="sm-md-hr" />);
      i += 1;
      continue;
    }

    // 引用（递归解析内部块）
    if (/^\s*>\s?/.test(line)) {
      const quote: string[] = [];
      while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
        quote.push(lines[i].replace(/^\s*>\s?/, ""));
        i += 1;
      }
      blocks.push(
        <blockquote key={key++} className="sm-md-quote">
          {renderBlocks(quote, imageContext, highlight)}
        </blockquote>,
      );
      continue;
    }

    // GFM 表格
    if (line.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const header = splitTableRow(line);
      const separator = splitTableRow(lines[i + 1]);
      i += 2;
      const body: string[][] = [];
      while (i < lines.length && lines[i].trim() !== "" && lines[i].includes("|")) {
        body.push(splitTableRow(lines[i]));
        i += 1;
      }
      blocks.push(renderTable(header, separator, body, `t${key++}`, imageContext, highlight));
      continue;
    }

    // 列表（无序 / 有序，含嵌套与任务列表）
    if (/^\s*([-*+]|\d+\.)\s+/.test(line)) {
      const { items, next } = parseListItems(lines, i);
      blocks.push(
        <div key={key++} className="sm-md-list-wrap">
          {renderListItems(items, `l${key}`, imageContext, highlight)}
        </div>,
      );
      i = next;
      continue;
    }

    // 空行
    if (line.trim() === "") {
      i += 1;
      continue;
    }

    // 普通段落（合并连续非空、非块起始行）
    const paragraph: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== "" &&
      !/^(#{1,6})\s+/.test(lines[i]) &&
      !/^```/.test(lines[i]) &&
      !/^\s*>\s?/.test(lines[i]) &&
      !/^\s*([-*+]|\d+\.)\s+/.test(lines[i]) &&
      !/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(lines[i]) &&
      !(lines[i].includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
    ) {
      paragraph.push(lines[i]);
      i += 1;
    }
    blocks.push(
      <p key={key++} className="sm-md-p">
        {paragraph.map((p, pi) => (
          <Fragment key={pi}>
            {pi > 0 ? <br /> : null}
            {renderInline(p, `p${key}-${pi}`, imageContext, highlight)}
          </Fragment>
        ))}
      </p>,
    );
  }
  return blocks;
}

export const SessionMarkdown = memo(function SessionMarkdown({ content, providerId, sourcePath, highlight }: SessionMarkdownProps) {
  // 图片上下文用 useMemo 固定引用，避免每次渲染新建对象击穿 memo。
  const imageContext = useMemo<SessionMarkdownImageContext | undefined>(
    () => (providerId && sourcePath ? { providerId, sourcePath } : undefined),
    [providerId, sourcePath],
  );
  const blocks = useMemo(() => cacheMarkdown(content, imageContext, highlight), [content, imageContext, highlight]);
  return <div className="sm-md">{blocks}</div>;
});
