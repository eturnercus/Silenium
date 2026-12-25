import { version } from "../../package.json";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store/appStore";
import { api } from "../api/tauri";
import { Icon } from "./ui/Icon";
import { Safelight } from "./ui/Safelight";

const LANGUAGES = [["ru", "Русский"], ["en", "English"]] as const;

export function LanguagePicker() {
  const { t, i18n } = useTranslation();
  const { setPhase, settings, setSettings } = useAppStore();

  const select = async (lang: string) => {
    i18n.changeLanguage(lang);
    localStorage.setItem("silenium-lang", lang);
    const base = settings ?? (await api.getSettings());
    const updated = { ...base, language: lang };
    await api.updateSettings(updated);
    setSettings(updated);
    setPhase("onboarding");
  };

  return (
    <div className="welcome">
      <div className="welcome-box">
        <Safelight />
        <div className="lang-hero">
          <h1>{t("app.name")}</h1>
          <p>{t("app.tagline")}</p>
        </div>
        <h2>{t("language.title")}</h2>
        <div className="lang-list">
          {LANGUAGES.map(([code, name]) => (
            <button type="button" key={code} className="lang-item" onClick={() => select(code)}>
              {name}<Icon name="chevron" />
            </button>
          ))}
        </div>
        <p className="field-hint">{t("language.subtitle")}</p>
        <p className="lang-ver">Silenium {version}, eturnercus</p>
      </div>
    </div>
  );
}
