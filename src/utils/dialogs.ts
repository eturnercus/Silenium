import { ask, message } from "@tauri-apps/plugin-dialog";
import { isTauri } from "../api/browserFallback";

export const confirmDialog = (text: string): Promise<boolean> =>
  isTauri() ? ask(text, { kind: "warning" }) : Promise.resolve(window.confirm(text));

export const errorDialog = async (text: string): Promise<void> => {
  if (isTauri()) await message(text, { kind: "error" });
  else window.alert(text);
};
