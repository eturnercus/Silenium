# AGENTS.md

## Silenium

Cross-platform desktop app (Tauri 2 + React + Rust) for local AI inference.

## Cursor Cloud specific instructions

### Services

| Service | Required | Command |
|---------|----------|---------|
| Vite dev server | Dev only | Started automatically by `npm run tauri:dev` on port 1420 |
| Tauri app | Manual test | `npm run tauri:dev` or run built binary |

### System dependencies (Linux)

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf libssl-dev pkg-config
```

Rust **1.85+** required (use `rustup update stable`).

### Commands

```bash
npm install
npm run lint             # type check
npm test                 # ru/en texts
npm run build
(cd src-tauri && cargo test --lib)   # needs dist/; on Windows use scripts/test-windows.ps1
npm run tauri:build    # production binary + installer
npm run tauri:dev      # development with hot reload
```

Built artifacts: `src-tauri/target/release/bundle/`

### Notes

- GUI testing requires a display (`DISPLAY=:1` in Cloud VMs).
- First launch: language picker → 8-step onboarding → main app.
- Data lives in `~/.local/share/silenium` (Linux) or `%APPDATA%\silenium` (Windows); override with `SILENIUM_DATA_DIR`.
- The release binary embeds `dist/` at compile time, so UI changes need `npm run tauri:build`.
- Live tests (network, downloads, screen) are `#[ignore]`: `cargo test --lib -- --ignored --nocapture live_`.

### Where things are

- `settings.rs` — all settings; `src/components/settings/settingsSchema.ts` — what Settings shows. A setting must change behavior: add it to both, plus texts `settings.fields.<section>.<key>` in `ru.json` and `en.json`.
- `gguf_runner.rs` — the llama.cpp process path (default: `llama_server.rs` keeps the model loaded, `llama_cli.rs` is the one-shot fallback and is wrong for hybrid models such as Granite H) and the embedded engine (feature `embedded-llama`, slower: built without AVX); `llama_runtime.rs` — finds or installs llama.cpp. Installers carry it from `src-tauri/bin/llama`, filled by `scripts/download-llama-*`.
- `inference.rs` — single-model chat; `agents.rs` — orchestration; `agent_tools.rs` — tool calls; `agent_workspace.rs` — file sandbox.
- Android: `src-tauri/gen` is not in git; `scripts/prepare-android.sh` patches it after `tauri android init` (llama.cpp as `lib*.so` in jniLibs, `MainActivity` insets). Paths: `app_paths.rs::android_native_dir`. Phone layout: `@media (max-width: 760px)` in `material.css`. The APK gets a throwaway debug key.
- Search: `NetworkManager::search` tries DuckDuckGo, then Wikipedia. An empty result is an error, so the model does not make up an answer.
- `skills.rs` — skills: folders with `SKILL.md` in `<data dir>/skills`. They only add prompt text. `skills::pick` attaches the obvious one, the model opens others with `skill_use` and writes with `skill_save` (settings `skills.autoUse`, `skills.modelAuthoring`; its own files carry `author: silenium-model`, others it cannot change); attached ids live in `ChatOverride.skills` and `AgentMember.skills`.
- Look: colors and radii only from `src/styles/tokens.css` (five themes), icons from `src/components/ui/Icon.tsx`, no emoji. `--live` (amber) marks only what is running now.
- `network.rs` — every outgoing request passes its policy (mode, allowlist, private addresses, rate limit).
- `desktop_agent.rs` / `agent_webview.rs` — agent browser: preview and separate window.
- Events: `chat-stream`, `agent-stream`, `agent-orchestration`, `model-download`. They are subscribed once in `App.tsx`.
- Capture on Linux: `scrot`, `grim`, `gnome-screenshot`, `import` or `ffmpeg`. OCR needs `tesseract` (+ `tesseract-ocr-rus`), speech needs `whisper` or `whisper-cli`.
