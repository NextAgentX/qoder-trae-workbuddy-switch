import { Component, type ErrorInfo, type ReactNode } from "react";
import { TriangleAlert } from "lucide-react";

/**
 * A1-12：v4 区块级渲染错误边界（纯新增）。
 *
 * - 渲染期 throw 被隔离到本边界，兜底卡诚实提示「此区块渲染出错」，不拖垮整个壳层；
 * - 「重试」清空 error state，让子树重新渲染（若错误是确定性的会再次进入兜底，符合预期）；
 * - 「重新加载」为可选项：默认 `window.location.reload()`，可通过 `onReload` 覆盖，`showReload={false}` 隐藏；
 * - `resetKey` 变化（如路由 dest 切换）时自动复位，避免崩溃后切页仍停在旧兜底卡；
 * - `componentDidCatch` 仅做本地诊断记录（console.error），并允许 `onError` 接入上报/审计。
 *
 * 注意：错误边界只捕获子树**渲染期 / 生命周期**错误，不捕获事件回调、异步 Promise 与服务端错误。
 */
export interface ErrorBoundaryProps {
  children: ReactNode;
  /** 变化时自动清空错误态（建议传当前路由 dest / 子视图 id）。 */
  resetKey?: string | number;
  /** 自定义「重新加载」行为；不传且 showReload 非 false 时回退到 window.location.reload()。 */
  onReload?: () => void;
  /** 是否显示「重新加载」按钮，默认 true。 */
  showReload?: boolean;
  /** 兜底卡标题，默认「此区块渲染出错」。 */
  title?: string;
  /** 捕获错误后的额外回调（上报 / 审计）；console.error 始终执行。 */
  onError?: (error: Error, info: ErrorInfo) => void;
  /** 兜底容器 data-role，默认 error-boundary。 */
  dataRole?: string;
}

interface ErrorBoundaryState {
  error: Error | null;
}

export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    // 本地诊断：保留组件栈，便于在控制台定位；不向 UI 抛堆栈。
    console.error("[v4 ErrorBoundary] 区块渲染异常：", error, info.componentStack);
    this.props.onError?.(error, info);
  }

  componentDidUpdate(prevProps: ErrorBoundaryProps): void {
    // 路由 / 子视图切换时复位错误态，让新页面正常挂载。
    if (prevProps.resetKey !== this.props.resetKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  handleRetry = (): void => {
    this.setState({ error: null });
  };

  handleReload = (): void => {
    if (this.props.onReload) {
      this.props.onReload();
      return;
    }
    window.location.reload();
  };

  render(): ReactNode {
    const { error } = this.state;
    if (!error) return this.props.children;

    const {
      title = "此区块渲染出错",
      showReload = true,
      dataRole = "error-boundary",
    } = this.props;

    return (
      <div className="v4-empty" role="alert" data-role={dataRole} style={{ padding: "26px 18px" }}>
        <TriangleAlert size={26} style={{ color: "var(--destructive)" }} aria-hidden />
        <b>{title}</b>
        <p className="tiny" style={{ maxWidth: 460, lineHeight: 1.6 }}>
          该区块在渲染时遇到异常，已被单独隔离，不会影响其他区块。可先尝试「重试」；若反复出现，请「重新加载」页面。
        </p>
        {error.message ? (
          <pre
            className="tiny"
            data-role="error-boundary-detail"
            style={{
              maxWidth: 520,
              width: "100%",
              margin: "2px 0 0",
              padding: "8px 10px",
              borderRadius: 9,
              border: "1px solid var(--border)",
              background: "var(--muted)",
              color: "var(--destructive)",
              whiteSpace: "pre-wrap",
              wordBreak: "break-word",
              textAlign: "left",
            }}
          >
            {error.message}
          </pre>
        ) : null}
        <div style={{ display: "flex", gap: 8, marginTop: 4, flexWrap: "wrap", justifyContent: "center" }}>
          <button type="button" className="btn primary" data-act="error-boundary|retry" onClick={this.handleRetry}>
            重试
          </button>
          {showReload ? (
            <button type="button" className="btn" data-act="error-boundary|reload" onClick={this.handleReload}>
              重新加载
            </button>
          ) : null}
        </div>
      </div>
    );
  }
}

export default ErrorBoundary;
