// Проверка на эмуляторе: программа запускается, скачивает Starter и отвечает через вложенный llama.cpp.
import { execFileSync } from "node:child_process";
import fs from "node:fs";

const PKG = "com.silenium.mobile";
const adb = (...a) => execFileSync("adb", a, { maxBuffer: 1 << 28 });
const sh = (c) => adb("shell", c).toString().trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync("android-screens", { recursive: true });
const shot = (n) => fs.writeFileSync(`android-screens/${n}.png`, adb("exec-out", "screencap", "-p"));
const fail = (why) => {
  try { shot("failure"); } catch { /* эмулятор мог уже закрыться */ }
  const log = adb("logcat", "-d").toString().split("\n").filter((l) => /silenium|RustStdout|AndroidRuntime|DEBUG|llama|chromium/i.test(l));
  console.error(log.slice(-120).join("\n"));
  console.error("ОШИБКА:", why);
  process.exit(1);
};
process.on("unhandledRejection", (e) => fail(e?.stack ?? e));

const apk = execFileSync("find", ["src-tauri/gen/android/app/build/outputs/apk", "-name", "*debug*.apk"]).toString().split("\n")[0];
adb("install", "-r", apk);

let ws, id = 0;
const waiting = new Map();
async function connect() {
  adb("logcat", "-c");
  adb("shell", "am", "start", "-W", "-n", `${PKG}/.MainActivity`);
  for (let i = 0; i < 60; i++) {
    await sleep(1000);
    try {
      const pid = sh(`pidof ${PKG}`);
      adb("forward", "tcp:9333", `localabstract:webview_devtools_remote_${pid}`);
      const page = (await (await fetch("http://127.0.0.1:9333/json")).json()).find((p) => p.type === "page");
      if (!page) continue;
      ws = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
      ws.onmessage = (m) => { const d = JSON.parse(m.data); waiting.get(d.id)?.(d); waiting.delete(d.id); };
      return;
    } catch { /* окно ещё открывается */ }
  }
  fail("окно программы не открылось");
}
const js = async (body) => {
  const n = ++id;
  const reply = new Promise((r) => waiting.set(n, r));
  ws.send(JSON.stringify({ id: n, method: "Runtime.evaluate", params: { expression: `(async()=>{${body}})()`, awaitPromise: true, returnByValue: true } }));
  const { result } = await reply;
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? JSON.stringify(result.exceptionDetails.exception?.value));
  return result.result.value;
};
const call = (cmd, args = {}) =>
  js(`try { return { ok: await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)}) } } catch (e) { return { err: String(e) } }`)
    .then((r) => (r.err !== undefined ? Promise.reject(new Error(`${cmd}: ${r.err}`)) : r.ok));

await connect();
await sleep(4000);
shot("1-start");
console.log("система:", await call("get_system_info"));
const engine = await call("get_llama_runtime_status");
console.log("движок:", engine);
if (!engine.cliReady) fail("llama.cpp внутри APK не найден");

await js(`const w = (ms) => new Promise((r) => setTimeout(r, ms));
  const tap = (t) => [...document.querySelectorAll("button")].find((b) => b.innerText.includes(t))?.click();
  tap("Русский"); await w(800);
  for (let i = 0; i < 12 && !document.querySelector(".m3-app"); i++) { tap("Далее"); tap("Начать работу"); await w(400); }`);
if (!(await js(`return !!document.querySelector(".m3-app")`))) fail("мастер первого запуска не завершился");
shot("2-app");

console.log("загрузка:", (await call("download_starter_model")).message);
// Вопрос задаётся как пользователем: через поле ввода.
await js(`const f = document.querySelector(".composer-input");
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(f, "What is the capital of France?");
  f.dispatchEvent(new Event("input", { bubbles: true })); await new Promise((r) => setTimeout(r, 300));
  document.querySelector(".composer-send").click();`);
let answer = "";
for (let i = 0; i < 300 && !/Paris|Париж/.test(answer); i++) {
  await sleep(1000);
  answer = await js(`return [...document.querySelectorAll(".bubble-row:not(.user) .bubble-text")].at(-1)?.innerText ?? ""`);
}
console.log("ответ:", answer);
shot("3-answer");
if (!/Paris|Париж/.test(answer)) fail("модель не ответила");
const servers = sh("ps -A -o NAME,ARGS | grep libllama-server | grep -v grep || true");
if (!servers) fail("ответил не llama-server");

// После перезапуска остаются настройки, чат и модель, а сервер модели не остаётся.
adb("shell", "am", "force-stop", PKG);
await sleep(3000);
if (sh("ps -A -o ARGS | grep libllama-server | grep -v grep || true")) fail("llama-server пережил программу");
await connect();
await sleep(4000);
if (!(await js(`return document.body.innerText.includes("capital of France")`))) fail("чат не сохранился");
shot("4-restart");
console.log("Готово");
process.exit(0);
