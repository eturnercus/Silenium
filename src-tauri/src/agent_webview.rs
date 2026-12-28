//! Настоящее окно браузера, в котором видны страницы, открытые агентом.

use parking_lot::RwLock;
use serde::Serialize;
use tauri::AppHandle;
#[cfg(desktop)]
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(desktop)]
use url::Url;

use crate::network::FetchPolicy;
use crate::settings::AppSettings;

#[cfg(desktop)]
const LABEL: &str = "silenium-agent-browser";

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentWebViewState {
    pub live_enabled: bool,
}

#[derive(Default)]
pub struct AgentWebView {
    inner: RwLock<AgentWebViewState>,
}

/// Окно само загружает картинки и скрипты страницы, поэтому белый список,
/// прокси и Tor на них не действуют. С такими настройками окно не открывается.
pub fn live_mode_allowed(settings: &AppSettings) -> Result<(), String> {
    if cfg!(mobile) {
        return Err("На телефоне второго окна нет, страницы видны в предпросмотре".into());
    }
    if settings.network.isolation_mode != "none" {
        return Err("Живое окно загружает страницы само, в обход белого списка. \
                    Выберите в настройках сети режим «Без ограничений»."
            .into());
    }
    if FetchPolicy::from_settings(settings, true).proxy().is_some() {
        return Err("Живое окно не поддерживает прокси и Tor".into());
    }
    Ok(())
}

impl AgentWebView {
    pub fn snapshot(&self) -> AgentWebViewState {
        self.inner.read().clone()
    }

    pub fn set_live(&self, app: &AppHandle, settings: &AppSettings, on: bool) -> Result<(), String> {
        if on {
            live_mode_allowed(settings)?;
        }
        #[cfg(desktop)]
        if let Some(w) = app.get_webview_window(LABEL).filter(|_| !on) {
            let _ = w.close();
        }
        #[cfg(mobile)]
        let _ = app;
        self.inner.write().live_enabled = on;
        Ok(())
    }

    #[cfg(mobile)]
    pub fn open(&self, _app: &AppHandle, settings: &AppSettings, _url: &str) -> Result<(), String> {
        live_mode_allowed(settings)
    }

    #[cfg(mobile)]
    pub fn show(&self, _app: &AppHandle) -> Result<(), String> {
        Err("На телефоне второго окна нет".into())
    }

    /// Открывает уже проверенный адрес.
    #[cfg(desktop)]
    pub fn open(&self, app: &AppHandle, settings: &AppSettings, url: &str) -> Result<(), String> {
        live_mode_allowed(settings)?;
        let url: Url = url.parse().map_err(|e| format!("Некорректный адрес: {e}"))?;
        if let Some(w) = app.get_webview_window(LABEL) {
            w.navigate(url).map_err(|e| e.to_string())?;
            return w.show().map_err(|e| e.to_string());
        }
        let handle = app.clone();
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
            .title("Silenium — браузер агента")
            .inner_size(960.0, 720.0)
            .on_navigation(move |url| {
                let settings = handle.state::<crate::AppState>().settings.lock().clone();
                live_mode_allowed(&settings).is_ok()
                    && FetchPolicy::from_settings(&settings, true).check_url(url).is_ok()
            })
            .build()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(desktop)]
    pub fn show(&self, app: &AppHandle) -> Result<(), String> {
        let w = app
            .get_webview_window(LABEL)
            .ok_or("Окно закрыто. Откройте страницу ещё раз.")?;
        w.show().and_then(|_| w.set_focus()).map_err(|e| e.to_string())
    }
}
