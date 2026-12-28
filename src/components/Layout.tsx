import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store/appStore";
import { api } from "../api/tauri";
import { ChatSidebar } from "./chats/ChatSidebar";
import { Icon, IconName } from "./ui/Icon";
import { Safelight } from "./ui/Safelight";
import i18n from "../i18n";

const NAV: IconName[] = ["chats", "agents", "skills", "models", "memory", "network", "devices", "settings", "help"];

export function Layout({ children }: { children: React.ReactNode }) {
  const { t, i18n: i18nInst } = useTranslation();
  const { activeView, setActiveView, settings, setSettings, activeChatId } = useAppStore();
  // На узком экране список чатов открывается поверх переписки.
  const [listOpen, setListOpen] = useState(false);
  useEffect(() => setListOpen(false), [activeChatId, activeView]);

  const switchLang = async (lang: "ru" | "en") => {
    i18n.changeLanguage(lang);
    localStorage.setItem("silenium-lang", lang);
    if (!settings) return;
    const updated = { ...settings, language: lang };
    await api.updateSettings(updated);
    setSettings(updated);
  };

  const showChatPanel = activeView === "chats";

  return (
    <div className="m3-app">
      <nav className="m3-rail">
        <Safelight />
        {NAV.map((key) => (
          <button
            key={key}
            type="button"
            className={`m3-rail-btn ${activeView === key ? "active" : ""}`}
            onClick={() => setActiveView(key)}
            aria-current={activeView === key ? "page" : undefined}
          >
            <Icon name={key} />
            {t(`nav.${key}`)}
          </button>
        ))}
      </nav>

      {showChatPanel && (
        <div className={`chat-list-pane${listOpen ? " open" : ""}`} onClick={(e) => e.target === e.currentTarget && setListOpen(false)}>
          <ChatSidebar />
        </div>
      )}

      <div className="m3-main">
        <header className="m3-topbar">
          {showChatPanel && (
            <button type="button" className="icon-btn chat-list-toggle" aria-label={t("chat.openList")} aria-expanded={listOpen} onClick={() => setListOpen((v) => !v)}>
              <Icon name="menu" />
            </button>
          )}
          <div className="m3-topbar-title-block">
            <h1>{t(`nav.${activeView}`)}</h1>
            <p className="m3-topbar-sub">{t(`nav.subtitle.${activeView}`)}</p>
          </div>
          <div className="lang-switch">
            <button type="button" className={i18nInst.language === "ru" ? "active" : ""} onClick={() => switchLang("ru")}>RU</button>
            <button type="button" className={i18nInst.language === "en" ? "active" : ""} onClick={() => switchLang("en")}>EN</button>
          </div>
        </header>
        <div className="m3-content">{children}</div>
      </div>
    </div>
  );
}
