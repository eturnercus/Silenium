import { create } from "zustand";
import { useEffect } from "react";
import { api, Skill } from "../api/tauri";

interface SkillsStore {
  skills: Skill[];
  loaded: boolean;
  refresh: () => Promise<void>;
}

const useSkillsStore = create<SkillsStore>((set) => ({
  skills: [],
  loaded: false,
  refresh: async () => {
    set({ loaded: true });
    set({ skills: await api.listSkills() });
  },
}));

/** Список скилов общий для всех экранов. */
export function useSkills() {
  const store = useSkillsStore();
  useEffect(() => {
    if (!useSkillsStore.getState().loaded) store.refresh().catch(console.error);
  }, []);
  return store;
}
