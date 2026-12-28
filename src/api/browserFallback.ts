import type { AppSettings, ChatResponse, ModelInfo } from "./tauri";

const SETTINGS_KEY = "silenium-browser-settings";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function baseSettings(): AppSettings {
  return {
    language: "",
    firstRunCompleted: false,
    onboardingStep: 0,
    system: { ramLimitMb: 8192 },
    network: {},
    memory: {},
    inference: {},
    devices: {},
    ui: {},
    advanced: {},
    globalMessageInjection: {},
    innovation: {},
    skills: { autoUse: true, modelAuthoring: true },
    security: {},
    agentGroups: [],
  };
}

export function browserGetSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (raw) return { ...baseSettings(), ...JSON.parse(raw) };
  } catch { /* ignore */ }
  return baseSettings();
}

export function browserUpdateSettings(s: AppSettings): void {
  localStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
}

export function browserListModels(): ModelInfo[] {
  return [{
    id: "default",
    name: "Default (browser preview)",
    format: "gguf",
    source: "builtin",
    loaded: true,
    verified: true,
  }];
}

export function browserSendChat(message: string): ChatResponse {
  return {
    content: `Превью без Tauri: для реального ответа модели запустите собранное приложение. Вы написали: «${message.slice(0, 200)}»`,
    promptTokens: 0,
    completionTokens: 0,
    latencyMs: 0,
    memoryRecalled: 0,
    injectionApplied: false,
    modelId: "default",
    maxTokensLimit: 0,
    cancelled: false,
  };
}
