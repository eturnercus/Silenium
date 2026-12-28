import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { chatHistory, useAppStore } from "../store/appStore";
import { useModels } from "../hooks/useModels";
import { useSkills } from "../hooks/useSkills";
import { useChatScroll } from "../hooks/useChatScroll";
import { MessageBubble } from "./chat/MessageBubble";
import { ChatSettingsPanel } from "./chats/ChatSettingsPanel";
import { api } from "../api/tauri";
import { isTauri } from "../api/browserFallback";
import { readFile, TEXT_EXTENSIONS } from "../utils/files";
import { MediaCapture, MediaAttachment } from "./chat/MediaCapture";
import { EmptyState } from "./ui/EmptyState";
import { Icon } from "./ui/Icon";

export function ChatView() {
  const { t } = useTranslation();
  const {
    chats,
    activeChatId,
    addChat,
    addMessage,
    finalizeStreamMessage,
    closeOrphanStreamMessages,
    setActiveGeneration,
    activeGenerationChatId,
    settings,
  } = useAppStore();
  const { models } = useModels();
  const { refresh: refreshSkills } = useSkills();
  const [input, setInput] = useState("");
  const [notice, setNotice] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const [attachments, setAttachments] = useState<MediaAttachment[]>([]);

  const chat = chats.find((c) => c.id === activeChatId);
  // Состояние общее: после перехода на другую вкладку кнопка «Стоп» остаётся на месте.
  const loading = activeGenerationChatId !== null;
  const loadingHere = loading && activeGenerationChatId === chat?.id;
  const maxMb = (settings?.devices?.maxAttachmentMb as number) ?? 25;
  const modelName = models.find((m) => m.id === chat?.modelId)?.name ?? chat?.modelId;
  const agentGroup = settings?.agentGroups.find((g) => g.id === chat?.agentGroupId);

  useEffect(() => {
    setInput("");
    setAttachments([]);
  }, [activeChatId]);

  const { containerRef, onScroll, onFocus } = useChatScroll([
    chat?.id,
    chat?.messages.length,
    chat?.messages[chat.messages.length - 1]?.content,
    chat?.messages[chat.messages.length - 1]?.content?.length,
  ]);

  const streamOn = isTauri() && settings?.inference?.streaming !== false;

  const syncOverrides = async () => {
    if (!chat || !isTauri()) return;
    const p = chat.permissions;
    await api.syncChatOverrides(chat.id, {
      allowInternet: p.internet,
      stmEnabled: p.stm,
      ltmEnabled: p.ltm,
      screenEnabled: p.screen,
      filesEnabled: p.files,
      toolsEnabled: p.tools,
      ramLimitMb: chat.ramLimitMb,
      workspacePath: chat.workspacePath,
      memoryAccess: chat.memoryAccess,
      skills: chat.skills ?? [],
    });
  };

  // Уже написанная часть ответа приходит обычным путём, с пометкой «остановлено».
  const handleStop = () => {
    if (!activeGenerationChatId || !isTauri()) return;
    const running = chats.find((c) => c.id === activeGenerationChatId);
    const stop = running?.agentGroupId ? api.stopAgentTeam() : api.stopChat(activeGenerationChatId);
    stop.catch((e) => setNotice(String(e)));
  };

  const addFiles = async (files: File[]) => {
    setNotice("");
    for (const f of files) {
      if (f.size > maxMb * 1048576) {
        setNotice(t("chat.fileTooBig", { name: f.name, mb: maxMb }));
        continue;
      }
      try {
        const file = await readFile(f);
        setAttachments((prev) => [...prev, file]);
      } catch (e) {
        setNotice(`${f.name}: ${e}`);
      }
    }
  };

  const handleSend = async () => {
    if (loading || (!input.trim() && attachments.length === 0) || !chat) return;
    const userText = input.trim() || t("chat.mediaOnly");
    const sentAttachments = [...attachments];
    const history = chatHistory(chat);
    setNotice("");
    setInput("");
    setAttachments([]);
    setActiveGeneration(chat.id);
    addMessage(chat.id, {
      role: "user",
      content: userText,
      attachments: sentAttachments.map((a) => ({
        name: a.name,
        mimeType: a.mimeType,
        sizeBytes: a.sizeBytes,
      })),
    });
    const useAgentTeam = Boolean(chat.agentGroupId && isTauri());
    if (streamOn && !useAgentTeam) {
      closeOrphanStreamMessages(chat.id);
      addMessage(chat.id, { role: "assistant", content: "", streaming: true });
    }

    try {
      await syncOverrides();
      if (useAgentTeam) {
        const task = await api.runAgentTeam({
          groupId: chat.agentGroupId!,
          prompt: userText,
          chatId: chat.id,
          modelId: chat.modelId,
          history,
        });
        const stopped = task.status === "cancelled";
        const finalText =
          task.finalResponse.trim() || t(stopped ? "chat.stopped" : "chat.agentNoResponse");
        addMessage(chat.id, {
          role: "assistant",
          agentName: agentGroup?.name ?? t("chat.agentTeam"),
          content: finalText,
          cancelled: stopped,
          error: task.status === "failed" || stopped,
          meta: {
            team: true,
            rounds: task.rounds.length,
            status: t(`chat.taskStatus.${task.status}`),
            agents: task.rounds.reduce((n, r) => n + r.messages.length, 0),
          },
        });
      } else {
        const resp = await api.sendChat({
          chatId: chat.id,
          modelId: chat.modelId,
          message: userText,
          systemPrompt: chat.systemPrompt || undefined,
          temperature: chat.temperature,
          maxTokens: chat.maxTokens,
          attachments: sentAttachments.map((a) => ({
            name: a.name,
            mimeType: a.mimeType,
            sizeBytes: a.sizeBytes,
            dataBase64: a.dataBase64,
          })),
          history,
        });
        const patch = {
          content: resp.content,
          promptTokens: resp.promptTokens,
          completionTokens: resp.completionTokens,
          latencyMs: resp.latencyMs,
          cancelled: resp.cancelled,
          meta: {
            modelId: resp.modelId,
            maxTokensLimit: resp.maxTokensLimit,
            memoryRecalled: resp.memoryRecalled,
            injection: resp.injectionApplied ? t("chat.yes") : undefined,
            skills: resp.skillsUsed?.join(", ") || undefined,
            skillSaved: resp.skillSaved || undefined,
            webSearches: resp.webSearches || undefined,
          },
        };
        if (streamOn) finalizeStreamMessage(chat.id, patch);
        else addMessage(chat.id, { role: "assistant", ...patch });
      }
    } catch (e) {
      const error = t("chat.errorGeneric", { err: String(e) });
      if (streamOn && !useAgentTeam) finalizeStreamMessage(chat.id, { error });
      else addMessage(chat.id, { role: "assistant", content: error, error: true });
    }
    setActiveGeneration(null);
    // Модель или команда могли записать новый скил.
    refreshSkills().catch(console.error);
  };

  if (!chat) {
    return (
      <EmptyState
        icon="chats"
        title={t("chat.emptyTitle")}
        description={t("chat.emptyDesc")}
        action={
          <button type="button" className="m3-filled-btn" onClick={() => addChat()}>
            {t("chat.newChat")}
          </button>
        }
      />
    );
  }

  const skillCount = chat.skills?.length ?? 0;

  return (
    <div className="chat" onFocus={onFocus} tabIndex={-1}>
      <div className="chat-column">
        <div className="chat-toolbar">
          <div className="chat-title-wrap">
            <h2>{chat.title}</h2>
            <div className="chat-badges">
              <span><Icon name={agentGroup ? "agents" : "models"} />{agentGroup?.name ?? modelName}</span>
              <span className={chat.permissions.internet ? "on" : ""}>
                <Icon name="network" />{t(chat.permissions.internet ? "chat.internet" : "chat.offline")}
              </span>
              {skillCount > 0 && <span><Icon name="skills" />{t("skills.count", { count: skillCount })}</span>}
            </div>
          </div>
          <button
            type="button"
            className={`m3-outlined-btn nowrap${settingsOpen ? " active" : ""}`}
            onClick={() => setSettingsOpen((v) => !v)}
            aria-expanded={settingsOpen}
          >
            <Icon name="settings" />{t("chat.settingsTitle")}
          </button>
        </div>

        <div ref={containerRef} className="chat-messages" onScroll={onScroll} onClick={onFocus}>
          {chat.messages.length === 0 && (
            <div className="chat-welcome">
              <h3 className="chat-welcome-title">{t("chat.welcomeTitle")}</h3>
              <ul className="chat-welcome-steps">
                <li><Icon name="settings" />{t("chat.welcomeStep1")}</li>
                <li><Icon name="download" />{t("chat.welcomeStep2")}</li>
                <li><Icon name="chats" />{t("chat.welcomeStep3")}</li>
              </ul>
            </div>
          )}
          {chat.messages.map((m) => (
            <MessageBubble key={m.id} message={m} />
          ))}
          {loadingHere && !chat.messages.some((m) => m.streaming && m.content) && (
            <div className="bubble-row waiting" role="status">
              {t(agentGroup ? "chat.teamWorking" : "chat.generating")}
            </div>
          )}
        </div>

        <div className="chat-composer">
          <input ref={fileRef} type="file" multiple hidden onChange={(e) => {
            void addFiles(Array.from(e.target.files ?? []));
            e.target.value = "";
          }} accept={`image/*,audio/*,text/*,${TEXT_EXTENSIONS}`} />
          {notice && <p className="field-error" role="alert">{notice}</p>}
          {attachments.length > 0 && (
            <div className="chat-att">
              {attachments.map((a, i) => (
                <span key={i} className="m3-chip">
                  {a.previewUrl ? <img src={a.previewUrl} alt="" className="att-thumb" /> : null}
                  {a.name}
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label={t("chat.removeAttachment", { name: a.name })}
                    onClick={() => setAttachments((prev) => prev.filter((_, j) => j !== i))}
                  >
                    <Icon name="close" />
                  </button>
                </span>
              ))}
            </div>
          )}
          <div className="composer-box">
            <textarea
              className="composer-input"
              value={input}
              onChange={(e) => setInput(e.target.value)}
              placeholder={t("chat.placeholder")}
              aria-label={t("chat.placeholder")}
              rows={2}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); handleSend(); } }}
            />
            <div className="composer-row">
              <button type="button" className="icon-btn" onClick={() => fileRef.current?.click()} title={t("chat.attach")} aria-label={t("chat.attach")}>
                <Icon name="clip" />
              </button>
              <MediaCapture
                cameraEnabled={chat.permissions.camera}
                micEnabled={chat.permissions.microphone}
                onAttach={(a) => setAttachments((p) => [...p, a])}
              />
              {loadingHere ? (
                <button type="button" className="m3-filled-btn composer-send stop-btn" onClick={handleStop}>
                  <Icon name="stop" />{t("chat.stop")}
                </button>
              ) : (
                <button
                  type="button"
                  className="m3-filled-btn composer-send"
                  onClick={handleSend}
                  disabled={loading || (!input.trim() && attachments.length === 0)}
                >
                  <Icon name="send" />{t("chat.send")}
                </button>
              )}
            </div>
          </div>
        </div>
      </div>

      <aside className={`chat-settings-drawer${settingsOpen ? "" : " collapsed"}`}>
        <div className="chat-settings-header">
          {t("chat.settingsTitle")}
          <button type="button" className="icon-btn" aria-label={t("chat.closeSettings")} onClick={() => setSettingsOpen(false)}><Icon name="close" /></button>
        </div>
        <ChatSettingsPanel chatId={chat.id} />
      </aside>
    </div>
  );
}
