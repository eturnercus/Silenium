import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "../api/browserFallback";
import { useAppStore } from "../store/appStore";

/** Подключается один раз в App: ответ не теряется при переходе на другую вкладку. */
export function useChatStream() {
  const appendStreamDelta = useAppStore((s) => s.appendStreamDelta);

  useEffect(() => {
    if (!isTauri()) return;
    const unlisten = listen<{ chatId: string; delta: string }>("chat-stream", (event) =>
      appendStreamDelta(event.payload.chatId, event.payload.delta)
    );
    return () => {
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, [appendStreamDelta]);
}
