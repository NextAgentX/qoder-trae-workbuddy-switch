// 本项目入口：把 AgentSessionMeta + 本项目消息接口 转成 cc-switch 阅读器的输入，
// 并以 cc-switch 同款主题作用域（.cc-reader-root）渲染 <SessionReader/>。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import { getAgentSessionMessages } from "@/lib/api/agent-sessions";
import { normalizeMessages, type NormalizedMessage } from "../blocks";
import { toSessionMessages, toSessionMeta } from "./adapter";
import { SessionReader } from "./SessionReader";
import type { SessionTranscriptResult } from "./shims/sessions-query";

export interface ReaderInitialFind {
  query: string;
  messageIndex?: number | null;
}

export interface CcSessionReaderProps {
  session: AgentSessionMeta;
  initialFind?: ReaderInitialFind | null;
  hasPrev: boolean;
  hasNext: boolean;
  launchTerminal: string | null;
  onBack: () => void;
  onPrev: () => void;
  onNext: () => void;
  onDelete: () => void;
  onLaunch: () => void;
  onCopyText: (text: string, okMessage: string) => void;
  onOpenTerminalSettings: () => void;
}

const APP_NAMES: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  opencode: "OpenCode",
  pi: "Pi",
  workbuddy: "WorkBuddy",
  codebuddy: "CodeBuddy",
};

function useTranscript(session: AgentSessionMeta) {
  const providerId = session.providerId;
  const sourcePath = session.sourcePath ?? "";
  const sessionId = session.sessionId;
  const [messages, setMessages] = useState<NormalizedMessage[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const [reloadNonce, setReloadNonce] = useState(0);
  const seqRef = useRef(0);

  const load = useCallback(async () => {
    if (!providerId || !sourcePath) {
      setMessages([]);
      setIsLoading(false);
      setError(new Error("会话缺少源文件路径，无法读取"));
      return;
    }
    const seq = ++seqRef.current;
    setIsLoading(true);
    setError(null);
    try {
      const result = await getAgentSessionMessages(providerId, sourcePath, {
        sessionId,
      });
      if (seq !== seqRef.current) return;
      setMessages(normalizeMessages(result.messages ?? []));
      setIsLoading(false);
    } catch (err) {
      if (seq !== seqRef.current) return;
      setError(err);
      setIsLoading(false);
    }
  }, [providerId, sourcePath, sessionId]);

  useEffect(() => {
    void load();
    return () => {
      seqRef.current += 1;
    };
  }, [load, reloadNonce]);

  const refetch = useCallback(async () => {
    setReloadNonce((n) => n + 1);
  }, []);

  const refetchNow = useCallback(async () => {
    await load();
  }, [load]);

  return { messages, isLoading, error, refetch, refetchNow };
}

export function CcSessionReader({
  session,
  initialFind,
  hasPrev,
  hasNext,
  launchTerminal,
  onBack,
  onPrev,
  onNext,
  onDelete,
  onLaunch,
  onCopyText,
  onOpenTerminalSettings,
}: CcSessionReaderProps) {
  const { messages, isLoading, error, refetch, refetchNow } = useTranscript(session);

  const ccSession = useMemo(() => toSessionMeta(session), [session]);
  const ccMessages = useMemo(
    () => toSessionMessages(messages, session.providerId),
    [messages, session.providerId],
  );

  const transcript: SessionTranscriptResult = useMemo(
    () => ({
      header: null,
      messages: ccMessages,
      isStreaming: false,
      progress: { loaded: messages.length, total: messages.length },
      isLoading,
      isError: Boolean(error),
      error,
      refetch,
    }),
    [ccMessages, messages.length, isLoading, error, refetch],
  );

  const handleCopy = useCallback(
    (text: string, message: string) => {
      onCopyText(text, message || "已复制");
    },
    [onCopyText],
  );

  const appName = APP_NAMES[session.providerId] ?? session.providerId;

  return (
    <div className="cc-reader-root flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
      <SessionReader
        session={ccSession}
        appName={appName}
        transcript={transcript}
        listQuery=""
        initialFind={
          initialFind?.query
            ? {
                query: initialFind.query,
                messageIndex:
                  initialFind.messageIndex == null ? undefined : initialFind.messageIndex,
              }
            : undefined
        }
        launchTerminal={launchTerminal}
        hasPrev={hasPrev}
        hasNext={hasNext}
        onPrev={onPrev}
        onNext={onNext}
        onBack={onBack}
        onLaunch={onLaunch}
        onCopy={handleCopy}
        onOpenTerminalSettings={onOpenTerminalSettings}
        onReload={() => {
          void refetchNow();
        }}
        onDelete={onDelete}
      />
    </div>
  );
}