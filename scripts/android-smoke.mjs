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
// Зависший рабочий стол эмулятора не должен закрывать снимки, а клавиатура нужна экранная.
sh("settings put global hide_error_dialogs 1; settings put secure show_ime_with_hard_keyboard 1");
sh("pm disable-user --user 0 com.google.android.apps.nexuslauncher || true");
// Сразу после загрузки система меняет оформление и пересоздаёт окна: ждём, пока она успокоится.
await sleep(45000);
// Окно «не отвечает» перехватывает касания. Чужое закрываем, а зависание самой программы — ошибка.
async function closeSystemDialogs() {
  for (let i = 0; i < 10; i++) {
    const stuck = adb("shell", "dumpsys", "window", "windows").toString().match(/Application Not Responding: ([\w.]+)/)?.[1];
    if (!stuck) return;
    if (stuck === PKG) fail("программа не отвечает");
    console.log("завис эмулятор:", stuck);
    sh(`am force-stop ${stuck}`);
    await sleep(2000);
  }
  fail("окно зависшего приложения не закрылось");
}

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
  const late = sleep(600000).then(() => { throw new Error("страница не ответила за 10 минут"); });
  const { result } = await Promise.race([reply, late]);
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

for (let i = 0; i < 40; i++) {
  const done = await js(`if (document.querySelector(".m3-app")) return true;
    [...document.querySelectorAll("button")].find((b) => /Русский|Далее|Начать работу/.test(b.innerText))?.click(); return false`);
  if (done) break;
  await sleep(700);
}
if (!(await js(`return !!document.querySelector(".m3-app")`))) fail("мастер первого запуска не завершился");
await closeSystemDialogs();
shot("2-app");

// Клавиатура должна сжимать страницу, а не закрывать поле ввода.
const full = await js("return innerHeight");
const [w, h] = sh("wm size").match(/(\d+)x(\d+)/).slice(1).map(Number);
const free = h / (await js("return devicePixelRatio")) - full;
console.log("отступы под системные полосы:", Math.round(free));
if (free < 30) fail("страница заходит под системные полосы");
const y = await js(`const r = document.querySelector(".composer-input").getBoundingClientRect(); return (r.top + r.height / 2) * devicePixelRatio`);
const top = Number(adb("shell", "dumpsys", "window").toString().match(/statusBars frame=\[0,0\]\[\d+,(\d+)\]/)?.[1] ?? 128);
await closeSystemDialogs();
adb("shell", "input", "tap", String(w / 2), String(Math.round(top + y)));
let small = full;
for (let i = 0; i < 20 && small > full - 100; i++) { await sleep(1000); small = await js("return innerHeight"); }
shot("3-keyboard");
console.log("высота страницы без клавиатуры и с ней:", full, small);
if (small > full - 100) fail("клавиатура не сжала страницу");
if (await js(`return document.querySelector(".composer-send").getBoundingClientRect().bottom > innerHeight`)) fail("клавиатура закрыла поле ввода");
adb("shell", "input", "keyevent", "111");
await sleep(1000);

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
shot("4-answer");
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
shot("5-restart");

// Тот самый APK для телефонов: эмулятор исполняет ARM через перевод команд, поэтому проверяется только запуск.
const release = fs.readdirSync(".").find((f) => /^Silenium_.*arm64.*\.apk$/.test(f));
if (!release) fail("нет APK для телефонов");
adb("uninstall", PKG);
adb("install", release);
adb("shell", "am", "start", "-W", "-n", `${PKG}/.MainActivity`);
await sleep(25000);
await closeSystemDialogs();
shot("6-phone-apk");
if (!sh(`pidof ${PKG} || true`)) fail("APK для телефонов закрылся после запуска");
console.log("Готово");
process.exit(0);
