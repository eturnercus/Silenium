import { useTranslation } from "react-i18next";
import { useModels } from "../../hooks/useModels";
import { Icon } from "../ui/Icon";
import { Tooltip } from "../ui/Tooltip";

export function ModelSelect({
  value,
  onChange,
  label,
}: {
  value: string;
  onChange: (id: string) => void;
  label?: string;
}) {
  const { t } = useTranslation();
  const { models, loading } = useModels();

  return (
    <div className="form-row">
      <Tooltip text={t("models.selectTip")}>
        <label className="form-label">{label ?? t("models.select")}<Icon name="info" /></label>
      </Tooltip>
      <select
        className="m3-input"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        disabled={loading}
      >
        <option value="default">{t("models.default")}</option>
        {models.filter((m) => m.id !== "default").map((m) => {
          const isMmproj = m.name.toLowerCase().includes("mmproj") || (m.path ?? "").toLowerCase().includes("mmproj");
          return (
            <option key={m.id} value={m.id} disabled={isMmproj}>
              {m.name}{isMmproj ? ` (${t("models.mmprojWarn")})` : ""} ({m.source}{m.sizeBytes ? `; ${(m.sizeBytes / 1048576).toFixed(0)}MB` : ""})
            </option>
          );
        })}
        {!models.some((m) => m.id === value) && value !== "default" && <option value={value}>{t("models.missing", { id: value })}</option>}
      </select>
    </div>
  );
}
