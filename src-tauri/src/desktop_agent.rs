//! Браузер агента: безопасный просмотр страниц без скриптов.

use parking_lot::RwLock;
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use tauri::{AppHandle, Emitter};
use url::Url;

use crate::agent_webview::{AgentWebView, AgentWebViewState};
use crate::network::{decode_entities, html_to_text, FetchPolicy, NetworkManager};
use crate::settings::AppSettings;

pub const DESKTOP_AGENT_EVENT: &str = "desktop-agent";
const MAX_LINKS: usize = 200;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualMouseState {
    pub x: f32,
    pub y: f32,
    pub visible: bool,
    pub clicking: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLink {
    pub index: usize,
    pub text: String,
    pub href: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentBrowserState {
    pub url: String,
    pub title: String,
    pub html_srcdoc: String,
    pub status: String,
    pub message: String,
    pub links: Vec<BrowserLink>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopAgentSnapshot {
    pub virtual_mouse: VirtualMouseState,
    pub browser: AgentBrowserState,
    pub webview: AgentWebViewState,
}

/// Кто открывает страницу: попадает в журнал сети.
#[derive(Clone, Default)]
pub struct Caller {
    pub chat_id: Option<String>,
    pub agent_id: Option<String>,
}

pub enum BrowserAction {
    Open(String),
    Search(String),
    /// Номер ссылки на открытой странице.
    Click(usize),
}

#[derive(Default)]
pub struct DesktopAgent {
    state: RwLock<DesktopAgentSnapshot>,
}

impl DesktopAgent {
    pub fn snapshot(&self, webview: &AgentWebView) -> DesktopAgentSnapshot {
        DesktopAgentSnapshot {
            webview: webview.snapshot(),
            ..self.state.read().clone()
        }
    }

    /// Выполняет действие и возвращает текст открывшейся страницы.
    pub async fn act(
        &self,
        app: &AppHandle,
        network: &NetworkManager,
        settings: &AppSettings,
        webview: &AgentWebView,
        action: BrowserAction,
        caller: Caller,
    ) -> Result<String, String> {
        ensure_enabled(settings)?;
        let url = match action {
            BrowserAction::Open(url) => normalize_url(&url),
            BrowserAction::Search(q) => format!(
                "https://html.duckduckgo.com/html/?q={}",
                urlencoding::encode(q.trim())
            ),
            BrowserAction::Click(index) => self.point_at(app, webview, index)?,
        };
        self.update(app, webview, |s| {
            s.browser.status = "loading".into();
            s.browser.message = url.clone();
        });
        let result = self.load(app, network, settings, webview, &url, caller).await;
        self.update(app, webview, |s| {
            s.virtual_mouse.clicking = false;
            if let Err(e) = &result {
                s.browser.status = "error".into();
                s.browser.message = e.clone();
            }
        });
        result
    }

    async fn load(
        &self,
        app: &AppHandle,
        network: &NetworkManager,
        settings: &AppSettings,
        webview: &AgentWebView,
        url: &str,
        caller: Caller,
    ) -> Result<String, String> {
        let allow = crate::settings_engine::internet_allowed(settings, caller.chat_id.as_deref());
        let policy = FetchPolicy::from_settings(settings, allow);
        let (page, _) = network
            .get(url, &policy, caller.chat_id, caller.agent_id)
            .await?;
        if page.status >= 400 {
            return Err(format!("Сайт ответил ошибкой {}", page.status));
        }
        let view = render_page(&page.body, &page.url);
        let text = page_for_model(&view, &page.body);
        self.update(app, webview, |s| {
            s.browser = view;
            s.virtual_mouse.visible = false;
        });
        if webview.snapshot().live_enabled {
            if let Err(e) = webview.open(app, settings, &page.url) {
                self.update(app, webview, |s| s.browser.message = e);
            }
        }
        Ok(text)
    }

    fn point_at(&self, app: &AppHandle, webview: &AgentWebView, index: usize) -> Result<String, String> {
        let (link, total) = {
            let s = self.state.read();
            let links = &s.browser.links;
            let link = links.iter().find(|l| l.index == index).cloned();
            (link, links.len())
        };
        let link = link.ok_or_else(|| {
            if total == 0 {
                "Сначала откройте страницу".to_string()
            } else {
                format!("Ссылки №{index} нет, на странице они с 0 по {}", total - 1)
            }
        })?;
        self.update(app, webview, |s| {
            s.virtual_mouse = VirtualMouseState {
                x: 0.5,
                y: ((index as f32 + 0.5) / total as f32).clamp(0.05, 0.95),
                visible: true,
                clicking: true,
                label: link.text.clone(),
            };
        });
        Ok(link.href)
    }

    fn update(&self, app: &AppHandle, webview: &AgentWebView, f: impl FnOnce(&mut DesktopAgentSnapshot)) {
        f(&mut self.state.write());
        let _ = app.emit(DESKTOP_AGENT_EVENT, self.snapshot(webview));
    }
}

pub fn ensure_enabled(settings: &AppSettings) -> Result<(), String> {
    if settings.devices.browser_automation_enabled && settings.devices.desktop_control_enabled {
        Ok(())
    } else {
        Err("Браузер агента выключен: Настройки → Права".into())
    }
}

fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") {
        u.to_string()
    } else {
        format!("https://{u}")
    }
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("регулярное выражение")
}

fn render_page(html: &str, url: &str) -> AgentBrowserState {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<title[^>]*>(.*?)</title"));
    let title = TITLE
        .captures(html)
        .map(|c| decode_entities(c[1].trim()).chars().take(120).collect())
        .filter(|t: &String| !t.is_empty())
        .unwrap_or_else(|| url.to_string());
    let links = extract_links(html, url);
    AgentBrowserState {
        url: url.to_string(),
        title,
        html_srcdoc: prepare_srcdoc(html, url),
        status: "ready".into(),
        message: String::new(),
        links,
    }
}

fn page_for_model(view: &AgentBrowserState, html: &str) -> String {
    let text: String = html_to_text(html).chars().take(5000).collect();
    let links = view
        .links
        .iter()
        .take(25)
        .map(|l| format!("{}: {} — {}", l.index, l.text, l.href.chars().take(120).collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n{}\n\n{text}\n\nСсылки:\n{links}", view.title, view.url)
}

fn extract_links(html: &str, base_url: &str) -> Vec<BrowserLink> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<a\s([^>]*)>(.*?)</a\s*>"));
    static HREF: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?is)(?:^|\s)href\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#));
    let Ok(base) = Url::parse(base_url) else {
        return Vec::new();
    };
    let mut links: Vec<BrowserLink> = Vec::new();
    for c in LINK.captures_iter(html) {
        let Some(h) = HREF.captures(&c[1]) else { continue };
        let raw = h.iter().skip(1).flatten().next().map_or("", |m| m.as_str());
        let raw = decode_entities(raw.trim());
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        let Ok(mut url) = base.join(&raw) else { continue };
        // Поиск DuckDuckGo оборачивает адрес результата в свой переход.
        if url.path() == "/l/" && url.host_str().is_some_and(|h| h.ends_with("duckduckgo.com")) {
            let target = url.query_pairs().find(|(k, _)| k == "uddg").map(|(_, v)| v.into_owned());
            if let Some(t) = target.and_then(|t| Url::parse(&t).ok()) {
                url = t;
            }
        }
        if !matches!(url.scheme(), "http" | "https") || url.path() == "/y.js" {
            continue;
        }
        let href = url.to_string();
        let text = html_to_text(&c[2]).split_whitespace().collect::<Vec<_>>().join(" ");
        if links.iter().any(|l| l.href == href) {
            continue;
        }
        links.push(BrowserLink {
            index: links.len(),
            text: if text.is_empty() { href.clone() } else { text }.chars().take(80).collect(),
            href,
        });
        if links.len() == MAX_LINKS {
            break;
        }
    }
    links
}

/// Страница для просмотра в окне программы: без скриптов, форм и внешних загрузок.
fn prepare_srcdoc(html: &str, base_url: &str) -> String {
    let base = base_url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><base href="{base}"><style>
body{{font-family:system-ui,sans-serif;background:#211e25;color:#eeeaf0;padding:12px;line-height:1.45;font-size:14px}}
a{{color:#e3b7cd}}img{{max-width:100%}}table{{border-collapse:collapse;width:100%}}
</style></head><body>{}</body></html>"#,
        sanitize_html(html)
    )
}

fn sanitize_html(html: &str) -> String {
    // Блоки, которые убираются вместе с содержимым.
    static BLOCKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        ["script", "style", "iframe", "object", "svg", "math", "template", "noscript", "head", "title"]
            .iter()
            .map(|t| re(&format!(r"(?is)<{t}(?:\s[^>]*)?>.*?</{t}\s*>")))
            .collect()
    });
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<!--.*?-->|<!\[CDATA\[.*?\]\]>|<[!?][^>]*>"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?s)<(/?)([a-zA-Z][a-zA-Z0-9]*)((?:[^"'>]|"[^"]*"|'[^']*')*)>"#)
    });
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?is)(?:^|\s)(href|src|alt|title|colspan|rowspan)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#)
    });
    const ALLOWED: &str = " a abbr article aside b blockquote br caption code dd del details div dl dt \
        em figcaption figure footer h1 h2 h3 h4 h5 h6 header hr i img ins kbd li main mark nav ol p pre q \
        s section small span strong sub summary sup table tbody td tfoot th thead time tr u ul ";

    let mut text = html.to_string();
    for r in BLOCKS.iter() {
        text = r.replace_all(&text, " ").into_owned();
    }
    let text = COMMENT.replace_all(&text, "");

    // Разрешённые теги собираются заново, всё остальное становится обычным текстом.
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for c in TAG.captures_iter(&text) {
        let whole = c.get(0).unwrap();
        out.push_str(&text[last..whole.start()].replace('<', "&lt;"));
        last = whole.end();
        let name = c[2].to_ascii_lowercase();
        if !ALLOWED.contains(&format!(" {name} ")) {
            continue;
        }
        out.push('<');
        out.push_str(&c[1]);
        out.push_str(&name);
        if c[1].is_empty() {
            for a in ATTR.captures_iter(&c[3]) {
                let key = a[1].to_ascii_lowercase();
                let value = a.iter().skip(2).flatten().next().map_or("", |m| m.as_str());
                let scheme = decode_entities(value).trim().to_ascii_lowercase();
                let unsafe_link = matches!(key.as_str(), "href" | "src")
                    && scheme.split(['/', '?', '#']).next().is_some_and(|s| {
                        s.contains(':') && s != "http:" && s != "https:"
                    });
                if !unsafe_link {
                    let value = value.replace('"', "&quot;").replace('<', "&lt;");
                    out.push_str(&format!(" {key}=\"{value}\""));
                }
            }
        }
        out.push('>');
    }
    out.push_str(&text[last..].replace('<', "&lt;"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_absolute_and_unwrapped() {
        let html = r##"<a class=x href='/docs?a=1&amp;b=2'>Док <b>1</b></a><a href="#top">вверх</a>
<a href="javascript:alert(1)">js</a><A HREF=//b.io/>B</A>
<a href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F">Rust</a>"##;
        let l = extract_links(html, "https://a.io/x/y");
        let hrefs: Vec<_> = l.iter().map(|l| l.href.as_str()).collect();
        assert_eq!(hrefs, ["https://a.io/docs?a=1&b=2", "https://b.io/", "https://rust-lang.org/"]);
        assert_eq!((l[0].text.as_str(), l[2].index), ("Док 1", 2));
    }

    #[test]
    fn page_loses_active_content() {
        let out = sanitize_html(
            r#"<body onload="x()"><script>bad()</script><p onclick='y()' style="z">Текст</p>
<img src=a.png onerror=z()><a href="java&#115;cript:q()">l</a><a href="/ok?x=a:b">k</a>
<iframe src="//evil"></iframe><meta http-equiv="refresh" content="0;url=//evil"><form action="//evil"><input></form>"#,
        );
        for bad in ["bad()", "onclick", "onerror", "onload", "style", "script", "iframe", "meta", "evil", "form"] {
            assert!(!out.contains(bad), "{bad}: {out}");
        }
        assert!(out.contains("<p>Текст</p>") && out.contains(r#"<img src="a.png">"#));
        assert!(out.contains(r#"href="/ok?x=a:b""#));
    }

    #[test]
    fn broken_and_unusual_html_does_not_panic() {
        // У «İ» строчная форма длиннее: прежний поиск по смещениям здесь падал.
        for html in ["İİİ<title>Я</title><a href='x'>İ</a>", "<a href=", "<script", "<", "", "<a href=\"é>"] {
            render_page(html, "https://a.io/");
        }
        assert_eq!(render_page("İ<title>Имя &amp; Ко</title>", "https://a.io/").title, "Имя & Ко");
    }

    #[test]
    fn browser_is_off_by_default() {
        assert!(ensure_enabled(&AppSettings::default()).is_err());
    }

    #[test]
    fn live_window_needs_unrestricted_network() {
        let mut s = AppSettings::default();
        assert!(crate::agent_webview::live_mode_allowed(&s).is_err());
        s.network.isolation_mode = "none".into();
        assert!(crate::agent_webview::live_mode_allowed(&s).is_ok());
        s.network.tor_enabled = true;
        assert!(crate::agent_webview::live_mode_allowed(&s).is_err());
    }
}
