/** Все настройки программы. Название и пояснение берутся из settings.fields.<раздел>.<ключ>. */
import type { IconName } from "../ui/Icon";
export type Section =
  | "system" | "inference" | "globalMessageInjection" | "innovation" | "skills" | "memory"
  | "network" | "security" | "devices" | "ui" | "advanced";

export type Field = { s: Section; k: string } & (
  | { type: "toggle" }
  | { type: "number"; min: number; max: number; step?: number }
  | { type: "slider"; min: number; max: number; step: number }
  | { type: "select"; options: readonly string[] }
  | { type: "text"; multiline?: boolean }
  | { type: "lines" }
);

const toggle = (s: Section, ...keys: string[]): Field[] => keys.map((k) => ({ s, k, type: "toggle" }));

export const SETTINGS: Record<string, { icon: IconName; fields: Field[] }> = {
  system: {
    icon: "chip",
    fields: [
      { s: "system", k: "ramLimitMb", type: "slider", min: 2048, max: 131072, step: 1024 },
      { s: "system", k: "threadCount", type: "number", min: 1, max: 256 },
      { s: "system", k: "batchSize", type: "number", min: 32, max: 4096 },
      { s: "system", k: "computeDevice", type: "select", options: ["auto", "cpu", "gpu"] },
      { s: "system", k: "gpuLayers", type: "number", min: 0, max: 999 },
      { s: "system", k: "gpuMemoryMb", type: "slider", min: 0, max: 49152, step: 512 },
      { s: "system", k: "vramReserveMb", type: "number", min: 0, max: 16384 },
      ...toggle("system", "kvOffload", "mmapEnabled", "mlockEnabled"),
    ],
  },
  inference: {
    icon: "models",
    fields: [
      { s: "inference", k: "contextLength", type: "slider", min: 2048, max: 131072, step: 1024 },
      { s: "inference", k: "temperature", type: "slider", min: 0, max: 2, step: 0.05 },
      { s: "inference", k: "topP", type: "slider", min: 0.05, max: 1, step: 0.05 },
      { s: "inference", k: "topK", type: "number", min: 0, max: 1000 },
      { s: "inference", k: "repeatPenalty", type: "slider", min: 1, max: 2, step: 0.05 },
      { s: "inference", k: "seed", type: "number", min: -1, max: 4294967295 },
      ...toggle("inference", "streaming"),
    ],
  },
  injection: {
    icon: "text",
    fields: [
      ...toggle("globalMessageInjection", "enabled"),
      { s: "globalMessageInjection", k: "systemPrefix", type: "text", multiline: true },
      { s: "globalMessageInjection", k: "hiddenContext", type: "text", multiline: true },
      { s: "globalMessageInjection", k: "userSuffix", type: "text", multiline: true },
      ...toggle("globalMessageInjection", "injectTimestamp", "injectLocale"),
      ...toggle("skills", "autoUse", "modelAuthoring"),
      ...toggle("innovation", "echoChamberBreaker", "emotionMirror", "metaCognitionLoop"),
      { s: "innovation", k: "metaCognitionInterval", type: "number", min: 1, max: 100 },
      ...toggle("innovation", "neuralWhisperMode"),
      { s: "innovation", k: "whisperTokenBudget", type: "number", min: 16, max: 1024 },
    ],
  },
  memory: {
    icon: "memory",
    fields: [
      ...toggle("memory", "stmEnabled"),
      { s: "memory", k: "stmMaxTokens", type: "slider", min: 512, max: 32768, step: 512 },
      { s: "memory", k: "stmMaxMessages", type: "slider", min: 4, max: 200, step: 1 },
      { s: "memory", k: "stmTtlMinutes", type: "number", min: 0, max: 100000 },
      ...toggle("memory", "ltmEnabled"),
      { s: "memory", k: "ltmMaxEntries", type: "number", min: 10, max: 100000 },
      { s: "memory", k: "recallTopK", type: "number", min: 1, max: 50 },
      { s: "memory", k: "decayRate", type: "slider", min: 0, max: 0.1, step: 0.005 },
      ...toggle("memory", "autoConsolidate"),
      { s: "memory", k: "consolidateThreshold", type: "number", min: 12, max: 500 },
      ...toggle("memory", "crossChatTransfer", "crossModelTransfer"),
    ],
  },
  network: {
    icon: "network",
    fields: [
      ...toggle("network", "allowInternet"),
      { s: "network", k: "isolationMode", type: "select", options: ["full", "api_only", "none"] },
      { s: "network", k: "apiOnlyEndpoints", type: "lines" },
      ...toggle("network", "blockPrivateIps"),
      { s: "network", k: "proxyUrl", type: "text" },
      ...toggle("network", "torEnabled"),
      { s: "network", k: "requestTimeoutSec", type: "number", min: 1, max: 600 },
      { s: "network", k: "rateLimitRpm", type: "number", min: 0, max: 10000 },
      { s: "network", k: "userAgent", type: "text" },
      { s: "network", k: "huggingfaceMirror", type: "text" },
    ],
  },
  permissions: {
    icon: "lock",
    fields: [
      ...toggle("security", "encryptSettings", "encryptMemoryAtRest", "promptInjectionShield",
        "dataExfiltrationGuard", "modelIntegrityVerify", "auditLogEnabled"),
      { s: "security", k: "auditLogRetentionDays", type: "number", min: 0, max: 3650 },
      ...toggle("devices", "cameraEnabled", "microphoneEnabled", "screenCaptureEnabled", "ocrOnImages",
        "transcribeAudio"),
      { s: "devices", k: "maxAttachmentMb", type: "number", min: 1, max: 200 },
      ...toggle("devices", "browserAutomationEnabled", "desktopControlEnabled"),
    ],
  },
  appearance: {
    icon: "palette",
    fields: [
      { s: "ui", k: "theme", type: "select", options: ["dark", "light", "oled", "midnight", "aurora"] },
      { s: "ui", k: "fontSize", type: "slider", min: 12, max: 24, step: 1 },
      ...toggle("ui", "compactMode", "showTokenCounter", "animationsEnabled"),
      { s: "advanced", k: "logLevel", type: "select", options: ["error", "warn", "info", "debug", "trace"] },
    ],
  },
};
