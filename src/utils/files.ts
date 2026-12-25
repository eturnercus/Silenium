import type { MediaAttachment } from "../components/chat/MediaCapture";

/** Текстовые файлы, у которых система часто не знает тип. */
export const TEXT_EXTENSIONS =
  ".txt,.md,.csv,.tsv,.log,.json,.yaml,.yml,.toml,.ini,.xml,.html,.css,.js,.jsx,.ts,.tsx,.py,.rs,.go,.java,.kt,.c,.h,.cpp,.hpp,.cs,.rb,.php,.sh,.ps1,.bat,.sql";

export function readDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

export async function readFile(file: File): Promise<MediaAttachment> {
  const url = await readDataUrl(file);
  return {
    name: file.name,
    mimeType: file.type || "application/octet-stream",
    sizeBytes: file.size,
    dataBase64: url.split(",")[1] ?? "",
    previewUrl: file.type.startsWith("image/") ? url : undefined,
  };
}
