import { create } from "zustand";
import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, ModelInfo } from "../api/tauri";
import { isTauri } from "../api/browserFallback";

interface ModelsStore {
  models: ModelInfo[];
  modelsDir: string;
  loading: boolean;
  loaded: boolean;
  /** Ход загрузки по репозиториям, от 0 до 1. */
  progress: Record<string, number>;
  refresh: () => Promise<void>;
}

/** Список общий для всех экранов: скачанная модель видна везде сразу. */
const useModelsStore = create<ModelsStore>((set) => ({
  models: [],
  modelsDir: "",
  loading: false,
  loaded: false,
  progress: {},
  refresh: async () => {
    set({ loading: true, loaded: true });
    try {
      const [models, modelsDir] = await Promise.all([api.listModels(), api.getModelsDirectory()]);
      set({ models, modelsDir });
    } finally {
      set({ loading: false });
    }
  },
}));

export const STARTER_ID = "silenium-starter";
export const STARTER_REPO = "bartowski/SmolLM2-360M-Instruct-GGUF";

export function useModels() {
  const store = useModelsStore();
  useEffect(() => {
    if (!useModelsStore.getState().loaded) store.refresh().catch(console.error);
  }, []);
  return store;
}

export function useDownloadProgress() {
  useEffect(() => {
    if (!isTauri()) return;
    const unlisten = listen<{ repo: string; received: number; total: number }>(
      "model-download",
      ({ payload: p }) =>
        useModelsStore.setState((s) => ({
          progress: { ...s.progress, [p.repo]: p.total ? p.received / p.total : 0 },
        }))
    );
    return () => {
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, []);
}
