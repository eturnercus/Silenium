import { useTranslation } from "react-i18next";
import { useAppStore } from "../../store/appStore";
import { useSkills } from "../../hooks/useSkills";

export function SkillPicker({ value, onChange, hint }: { value: string[]; onChange: (ids: string[]) => void; hint?: string }) {
  const { t } = useTranslation();
  const { skills } = useSkills();
  const setActiveView = useAppStore((s) => s.setActiveView);

  return (
    <div className="form-row">
      <div className="form-label">{t("skills.pick")}</div>
      <div className="chips">
        {skills.map((s) => {
          const on = value.includes(s.id);
          return (
            <button key={s.id} type="button" className={`m3-chip${on ? " active" : ""}`} title={s.description} aria-pressed={on}
              onClick={() => onChange(on ? value.filter((id) => id !== s.id) : [...value, s.id])}>
              {s.name}
            </button>
          );
        })}
        {skills.length === 0 && (
          <button type="button" className="m3-outlined-btn sm" onClick={() => setActiveView("skills")}>{t("skills.openPage")}</button>
        )}
      </div>
      <p className="field-hint">{hint ?? t("skills.pickHint")}</p>
    </div>
  );
}
