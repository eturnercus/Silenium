import { useTranslation } from "react-i18next";
import { MoeGuide } from "./help/MoeGuide";

const SECTIONS = ["system", "network", "memory", "injection", "agents", "skills", "devices", "models", "reset"] as const;

export function HelpView() {
  const { t } = useTranslation();

  return (
    <div className="page">
      <p className="help-intro">{t("help.intro")}</p>

      {SECTIONS.map((key) => (
        <div key={key} className="help-section">
          <h3>{t(`help.titles.${key}`)}</h3>
          <p>{t(`help.sections.${key}`)}</p>
        </div>
      ))}

      <MoeGuide />
    </div>
  );
}
