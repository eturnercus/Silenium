import { useEffect, useState } from "react";
import { Toggle } from "./Toggle";
import { Slider } from "./Slider";

export function SettingToggle({
  title, desc, value, onChange,
}: {
  title: string;
  desc?: string;
  value: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <div className="setting-row">
      <div className="setting-info">
        <div className="setting-title">
          {title}
        </div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      <div className="setting-control"><Toggle checked={value} onChange={onChange} /></div>
    </div>
  );
}

export function SettingNumber({
  title, desc, value, onChange, min = -Infinity, max = Infinity, step,
}: { title: string; desc?: string; value: number; onChange: (v: number) => void; min?: number; max?: number; step?: number }) {
  // Пока поле редактируют, в нём может быть пусто или промежуточное число.
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const n = Number(text);
    const next = text.trim() && Number.isFinite(n) ? Math.min(max, Math.max(min, step ? n : Math.round(n))) : value;
    setText(String(next));
    if (next !== value) onChange(next);
  };
  return (
    <div className="setting-row">
      <div className="setting-info">
        <div className="setting-title">{title}</div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      <div className="setting-control">
        <input type="number" value={text} min={min} max={max} step={step} aria-label={title}
          onChange={(e) => {
            setText(e.target.value);
            const n = Number(e.target.value);
            if (e.target.value && Number.isInteger(n) && n >= min && n <= max) onChange(n);
          }}
          onBlur={commit}
          style={{ width: 120, textAlign: "right" }} className="mono" />
      </div>
    </div>
  );
}

export function SettingSlider({
  title, desc, value, onChange, min, max, step,
}: { title: string; desc?: string; value: number; onChange: (v: number) => void; min?: number; max?: number; step?: number }) {
  return (
    <div className="setting-row">
      <div className="setting-info">
        <div className="setting-title">{title}</div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      <div className="setting-control">
        <Slider value={value} onChange={onChange} min={min} max={max} step={step} showValue />
      </div>
    </div>
  );
}

export function SettingSelect({
  title, desc, value, options, onChange,
}: { title: string; desc?: string; value: string; options: string[] | { v: string; l: string }[]; onChange: (v: string) => void }) {
  const opts = options.map((o) => (typeof o === "string" ? { v: o, l: o } : o));
  return (
    <div className="setting-row">
      <div className="setting-info">
        <div className="setting-title">{title}</div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      <div className="setting-control">
        <select aria-label={title} value={value} onChange={(e) => onChange(e.target.value)} style={{ minWidth: 160 }}>
          {opts.map((o) => <option key={o.v} value={o.v}>{o.l}</option>)}
        </select>
      </div>
    </div>
  );
}

export function SettingText({
  title, desc, value, onChange, multiline,
}: { title: string; desc?: string; value: string; onChange: (v: string) => void; multiline?: boolean }) {
  return (
    <div className="field">
      <label className="label">{title}</label>
      {desc && <div className="field-hint" style={{ marginBottom: 8 }}>{desc}</div>}
      {multiline ? (
        <textarea aria-label={title} value={value} onChange={(e) => onChange(e.target.value)} rows={3} style={{ width: "100%" }} />
      ) : (
        <input aria-label={title} type="text" value={value} onChange={(e) => onChange(e.target.value)} style={{ width: "100%" }} />
      )}
    </div>
  );
}
