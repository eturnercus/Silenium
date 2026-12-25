import { useTranslation } from "react-i18next";
import { useAppStore } from "../../store/appStore";

/** Знак программы. Загорается, пока модель считает, и по нажатию ведёт туда, где она занята. */
export function Safelight() {
  const { t } = useTranslation();
  const chatId = useAppStore((s) => s.activeGenerationChatId);
  const task = useAppStore((s) => s.activeAgentTask);
  const setActiveChat = useAppStore((s) => s.setActiveChat);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const lit = Boolean(chatId || task);
  const mark = <><small>14</small>Si</>;

  if (!lit) return <div className="safelight" aria-hidden>{mark}</div>;
  return (
    <button type="button" className="safelight lit" title={t("app.working")} aria-label={t("app.working")}
      onClick={() => {
        if (chatId) setActiveChat(chatId);
        setActiveView(chatId ? "chats" : "agents");
      }}>
      {mark}
    </button>
  );
}
