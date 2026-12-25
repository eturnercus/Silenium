import { useTranslation } from "react-i18next";
import { useAppStore } from "../store/appStore";
import { api } from "../api/tauri";
import { Icon, IconName } from "./ui/Icon";
import { Safelight } from "./ui/Safelight";

const STEPS: { key: string; icon: IconName; features: number }[] = [
  { key: "welcome", icon: "chats", features: 3 },
  { key: "local", icon: "models", features: 3 },
  { key: "isolation", icon: "shield", features: 3 },
  { key: "memory", icon: "memory", features: 3 },
  { key: "injection", icon: "text", features: 3 },
  { key: "agents", icon: "agents", features: 3 },
  { key: "permissions", icon: "lock", features: 3 },
  { key: "ready", icon: "flag", features: 2 },
];

export function Onboarding() {
  const { t } = useTranslation();
  const { onboardingStep, setOnboardingStep, setPhase, settings, setSettings } = useAppStore();
  const step = STEPS[onboardingStep] ?? STEPS[0];
  const last = onboardingStep >= STEPS.length - 1;

  const finish = async () => {
    if (settings) {
      const updated = { ...settings, firstRunCompleted: true, onboardingStep: STEPS.length };
      await api.updateSettings(updated);
      setSettings(updated);
    }
    setPhase("app");
  };

  return (
    <div className="welcome">
      <div className="welcome-box">
        <header className="onb-head">
          <div className="welcome-mark"><Safelight />{t("app.name")}</div>
          <button type="button" className="btn btn-ghost" onClick={finish}>{t("onboarding.skip")}</button>
        </header>
        <div className="onb-steps">
          {STEPS.map((s, i) => (
            <button key={s.key} type="button" className={i <= onboardingStep ? "done" : ""}
              aria-label={t("onboarding.stepOf", { current: i + 1, total: STEPS.length })}
              aria-current={i === onboardingStep ? "step" : undefined}
              onClick={() => setOnboardingStep(i)} />
          ))}
        </div>
        <div className="onb-content">
          <Icon name={step.icon} />
          <div>
            <h1>{t(`onboarding.${step.key}.title`)}</h1>
            <p className="onb-desc">{t(`onboarding.${step.key}.desc`)}</p>
            <ul className="onb-features">
              {Array.from({ length: step.features }, (_, i) => (
                <li key={i}><Icon name="check" />{t(`onboarding.${step.key}.feat${i + 1}`)}</li>
              ))}
            </ul>
          </div>
        </div>
        <footer className="onb-footer">
          <span>{t("onboarding.stepOf", { current: onboardingStep + 1, total: STEPS.length })}</span>
          <div className="row">
            {onboardingStep > 0 && (
              <button type="button" className="btn btn-secondary btn-lg" onClick={() => setOnboardingStep(onboardingStep - 1)}>{t("onboarding.back")}</button>
            )}
            <button type="button" className="btn btn-primary btn-lg" onClick={() => (last ? finish() : setOnboardingStep(onboardingStep + 1))}>
              {t(last ? "onboarding.finish" : "onboarding.next")}
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}
