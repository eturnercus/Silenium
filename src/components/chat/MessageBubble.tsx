import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Icon } from "../ui/Icon";
import { useAppStore, type ChatMessage } from "../../store/appStore";

const META_LABELS: Record<string, string> = {
  modelId: "chat.meta.model",
  promptTokens: "chat.meta.promptTokens",
  completionTokens: "chat.meta.completionTokens",
  skills: "chat.meta.skills",
  skillSaved: "chat.meta.skillSaved",
  webSearches: "chat.meta.webSearches",
  maxTokensLimit: "chat.meta.maxTokensLimit",
  memoryRecalled: "chat.meta.memoryRecalled",
  injection: "chat.meta.injection",
  team: "chat.meta.team",
  rounds: "chat.meta.rounds",
  status: "chat.meta.status",
  agents: "chat.meta.agents",
  stopped: "chat.meta.stopped",
};

export function MessageBubble({ message }: { message: ChatMessage }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const isAssistant = message.role === "assistant";
  const isUser = message.role === "user";

  const completion =
    message.completionTokens ?? message.tokens ?? undefined;
  const prompt = message.promptTokens;
  const hasAttachments = Boolean(message.attachments?.length);

  const showTokens = useAppStore((s) => s.settings?.ui?.showTokenCounter !== false);

  const hasProps =
    (isAssistant &&
      (completion != null ||
        prompt != null ||
        message.latencyMs != null ||
        message.cancelled ||
        (message.meta && Object.keys(message.meta).length > 0))) ||
    (isUser && hasAttachments);

  const metaLabel = (key: string) => {
    const path = META_LABELS[key];
    return path ? t(path) : key;
  };

  const summary = [
    isUser && hasAttachments && `${t("chat.attachments")}: ${message.attachments!.length}`,
    message.cancelled && t("chat.stopped"),
    message.meta?.skills && `${t("chat.meta.skills")}: ${message.meta.skills}`,
    message.meta?.skillSaved && `${t("chat.meta.skillSaved")}: ${message.meta.skillSaved}`,
    isAssistant && message.latencyMs != null && t("chat.seconds", { n: (message.latencyMs / 1000).toFixed(1) }),
    isAssistant && showTokens && completion != null && `${completion} ${t("chat.tokensOut")}`,
  ].filter(Boolean).join(", ");

  // Пустой ответ в работе: вместо него видна строка ожидания.
  if (message.streaming && !message.content && !message.thinking) return null;

  return (
    <div className={`bubble-row ${message.role}`}>
      <div className={`bubble${message.error ? " bubble-error" : ""}`}>
        {message.agentName && <div className="bubble-author"><Icon name="agents" />{message.agentName}</div>}
        {message.thinking && (
          <details className="thinking-block" open={message.streaming}>
            <summary>{t("chat.thinking")}</summary>
            <pre className="thinking-text">{message.thinking}</pre>
          </details>
        )}
        <div className="bubble-text">
          {message.content || (message.cancelled ? t("chat.stopped") : "")}
          {message.streaming && <span className="stream-cursor" />}
        </div>
        {hasProps && !message.streaming && (
          <button type="button" className="bubble-meta-toggle" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
            <Icon name="chevron" />{summary || t("chat.messageProps")}
          </button>
        )}
        {open && hasProps && (
          <div className="bubble-meta-panel">
            {isUser && hasAttachments && (
              <div>
                <strong>{t("chat.attachments")}:</strong>
                <ul>
                  {message.attachments!.map((a, i) => (
                    <li key={i}>{a.name} ({a.mimeType}, {(a.sizeBytes / 1024).toFixed(1)} KB)</li>
                  ))}
                </ul>
              </div>
            )}
            {isAssistant && prompt != null && (
              <div>
                <strong>{t("chat.meta.promptTokens")}:</strong> {prompt}
              </div>
            )}
            {isAssistant && completion != null && (
              <div>
                <strong>{t("chat.meta.completionTokens")}:</strong> {completion}
              </div>
            )}
            {isAssistant && message.latencyMs != null && (
              <div>
                <strong>{t("chat.latency")}:</strong> {message.latencyMs} ms
              </div>
            )}
            {message.cancelled && (
              <div>
                <strong>{t("chat.meta.stopped")}:</strong> {t("chat.yes")}
              </div>
            )}
            {isAssistant &&
              message.meta &&
              Object.entries(message.meta).map(([k, v]) =>
                v != null && v !== "" && k !== "promptTokens" && k !== "completionTokens" ? (
                  <div key={k}>
                    <strong>{metaLabel(k)}:</strong> {String(v)}
                  </div>
                ) : null
              )}
          </div>
        )}
      </div>
    </div>
  );
}
