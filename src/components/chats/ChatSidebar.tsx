import { useTranslation } from "react-i18next";
import { Chat, useAppStore } from "../../store/appStore";
import { confirmDialog } from "../../utils/dialogs";
import { useModels } from "../../hooks/useModels";
import { Icon } from "../ui/Icon";

export function ChatSidebar() {
  const { t } = useTranslation();
  const { chats, activeChatId, activeGenerationChatId, setActiveChat, addChat, deleteChat, exportChat, settings } =
    useAppStore();
  const { models } = useModels();

  const answeredBy = (c: Chat) =>
    c.agentGroupId
      ? settings?.agentGroups.find((g) => g.id === c.agentGroupId)?.name ?? c.agentGroupId
      : models.find((m) => m.id === c.modelId)?.name ?? c.modelId;

  const download = (c: Chat) => {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([exportChat(c.id)], { type: "application/json" }));
    a.download = `${c.title.replace(/[\s\\/:*?"<>|]+/g, "_")}.json`;
    a.click();
    URL.revokeObjectURL(a.href);
  };

  return (
    <aside className="chat-sidebar">
      <div className="m3-panel-header">
        <h2>{t("nav.chats")}</h2>
        <button type="button" className="icon-btn" title={t("chat.newChat")} aria-label={t("chat.newChat")} onClick={() => addChat()}>
          <Icon name="plus" />
        </button>
      </div>
      <div className="scroll-y chat-list">
        {chats.length === 0 && (
          <div className="chat-list-empty">
            <p>{t("chat.sidebarEmpty")}</p>
            <button type="button" className="m3-tonal-btn" onClick={() => addChat()}>{t("chat.newChat")}</button>
          </div>
        )}
        {chats.map((c) => (
          <div
            key={c.id}
            className={`chat-list-item${c.id === activeChatId ? " active" : ""}${c.id === activeGenerationChatId ? " busy" : ""}`}
            onClick={() => setActiveChat(c.id)}
            onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && setActiveChat(c.id)}
            role="button"
            tabIndex={0}
          >
            <div className="title">{c.title}</div>
            <div className="chat-list-sub">
              <Icon name={c.agentGroupId ? "agents" : "models"} />
              <span>{c.id === activeGenerationChatId ? t("chat.generatingShort") : answeredBy(c)}</span>
              {c.permissions.internet && <Icon name="network" />}
            </div>
            <div className="chat-list-actions" onClick={(e) => e.stopPropagation()}>
              <button type="button" className="icon-btn" title={t("chat.export")} aria-label={t("chat.export")} onClick={() => download(c)}>
                <Icon name="download" />
              </button>
              <button type="button" className="icon-btn danger" title={t("chat.delete")} aria-label={t("chat.delete")}
                onClick={() => void confirmDialog(t("chat.deleteConfirm")).then((ok) => ok && deleteChat(c.id))}>
                <Icon name="trash" />
              </button>
            </div>
          </div>
        ))}
      </div>
    </aside>
  );
}
