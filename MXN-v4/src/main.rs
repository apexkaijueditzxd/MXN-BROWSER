#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use tao::{platform::windows::IconExtWindows, window::{Fullscreen, Icon}};
use wry::{
    dpi::LogicalPosition, http::Request, PageLoadEvent, Rect, WebView, WebViewBuilder,
    WebViewBuilderExtWindows,
    MemoryUsageLevel, WebContext, WebViewExtWindows,
};

const TOP: f64 = 112.0;

enum Msg {
    Ui(String),
    Title(usize, String),
    Url(usize, String),
}

struct Tab {
    id: usize,
    title: String,
    url: String,
    view: WebView,
}

fn rect(window: &Window, top: f64, height: Option<f64>) -> Rect {
    let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
    Rect {
        position: LogicalPosition::new(0.0, top).into(),
        size: wry::dpi::LogicalSize::new(size.width, height.unwrap_or((size.height - top).max(0.0))).into(),
    }
}

const KEYS: &str = "addEventListener('keydown',e=>{const k=e.key.toLowerCase();if(!e.ctrlKey||e.altKey||k.length!==1||!'twlr'.includes(k))return;e.preventDefault();window.ipc.postMessage('key:'+(e.shiftKey&&k==='t'?'T':k))},true);document.addEventListener('fullscreenchange',()=>window.ipc.postMessage('fs:'+(document.fullscreenElement?1:0)))";

fn read(name: &str) -> String {
    std::fs::read_to_string(name).unwrap_or_default()
}

// The bookmarks as a script for the bar at the top.
fn marks() -> String {
    let file = read("bookmarks.html");
    let mut list = Vec::new();
    for part in file.split("<A ").skip(1) {
        let Some((attrs, rest)) = part.split_once('>') else { continue };
        let Some((name, _)) = rest.split_once("</A>") else { continue };
        let Some(url) = attrs.split("HREF=\"").nth(1).and_then(|u| u.split('"').next()) else { continue };
        if url.starts_with("http") {
            list.push((url, name));
        }
    }
    format!("marks({})", serde_json::json!(list))
}

fn settings() -> serde_json::Value {
    serde_json::from_str(&read("settings.json")).unwrap_or_else(|_| serde_json::json!({}))
}

fn home_html(private: bool) -> String {
    let version = wry::webview_version().unwrap_or_default();
    let page = include_str!("start.html")
        .replace("/*CFG*/{}", &settings().to_string())
        .replace("/*VER*/''", &format!("{version:?}"))
        .replace("/*PRIV*/false", if private { "true" } else { "false" });
    page
}

// Copies bookmarks and settings to Downloads\MXN-backup.
fn export() {
    let dir = std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Downloads").join("MXN-backup");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("bookmarks.html"), format!("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n{}\n</DL><p>\n", read("bookmarks.html")));
    let _ = std::fs::write(dir.join("settings.json"), settings().to_string());
}

// Keeps your data in AppData\Local\MXN, away from the program files.
fn data_folder() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let app = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let data = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("MXN");
    let _ = std::fs::create_dir_all(&data);
    let _ = std::env::set_current_dir(&data);
    // Bring over data saved by older versions.
    if !data.join("bookmarks.html").exists() {
        let _ = std::fs::copy(app.join("bookmarks.html"), data.join("bookmarks.html"));
    }
    if !data.join("profile").exists() {
        let _ = std::fs::rename(app.join("MXN.exe.WebView2"), data.join("profile"));
    }
    if !data.join("settings.json").exists() {
        let old = std::fs::read_to_string(app.join("choices")).unwrap_or_default();
        if !old.is_empty() {
            let keys = ["theme", "passwords", "links", "engine", "clock", "glow"];
            let map: serde_json::Map<String, serde_json::Value> = keys.iter().zip(old.split(',')).map(|(k, v)| (k.to_string(), v.into())).collect();
            let _ = std::fs::write("settings.json", serde_json::Value::Object(map).to_string());
        }
    }
    app
}

// Full screen hides the toolbar and lets the page fill the whole monitor.
fn layout(window: &Window, ui: &WebView, tabs: &[Tab], full: bool) {
    window.set_fullscreen(full.then(|| Fullscreen::Borderless(None)));
    let _ = ui.set_visible(!full);
    let _ = ui.set_bounds(rect(window, 0.0, Some(TOP)));
    for t in tabs {
        let _ = t.view.set_bounds(rect(window, if full { 0.0 } else { TOP }, None));
    }
}

fn new_tab(window: &Window, proxy: &EventLoopProxy<Msg>, context: &mut WebContext, app: &std::path::Path, id: usize, private: bool) -> wry::Result<Tab> {
    let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
    let extensions = app.join("extensions");
    let mut builder = WebViewBuilder::new_with_web_context(context)
        .with_bounds(rect(window, TOP, None))
        .with_browser_extensions_enabled(true)
        .with_incognito(private)
        .with_html(home_html(private))
        .with_initialization_script(KEYS)
        .with_ipc_handler(move |r: Request<String>| {
            let own_page = !r.uri().to_string().starts_with("http");
            let body = r.body().as_str();
            if body.starts_with("key:") || body.starts_with("fs:") || body == "private" {
                let _ = p3.send_event(Msg::Ui(body.into()));
            } else if own_page && body == "export" {
                export();
            } else if let Some(data) = body.strip_prefix("bm:") {
                if own_page && data.len() < 1_000_000 {
                    let _ = std::fs::write("bookmarks.html", data);
                    let _ = p3.send_event(Msg::Ui("marks".into()));
                }
            } else if let Some(v) = body.strip_prefix("save:") {
                let ok = serde_json::from_str::<serde_json::Value>(v).is_ok_and(|v| v.is_object());
                if own_page && ok && v.len() < 2000 && !v.contains('<') {
                    let _ = std::fs::write("settings.json", v);
                    let _ = p3.send_event(Msg::Ui("sync".into()));
                }
            }
        })
        .with_document_title_changed_handler(move |t| {
            let _ = p1.send_event(Msg::Title(id, t));
        })
        .with_on_page_load_handler(move |e, url| {
            if matches!(e, PageLoadEvent::Finished) {
                let _ = p2.send_event(Msg::Url(id, url));
            }
        });
    if extensions.is_dir() {
        builder = builder.with_extensions_path(extensions);
    }
    let view = builder.build_as_child(window)?;
    Ok(Tab { id, title: if private { "🟣 Private".into() } else { "Start".into() }, url: String::new(), view })
}

fn add_bookmark(url: &str, title: &str) {
    let url = url.replace('"', "%22").replace('<', "%3C").replace('>', "%3E");
    let name = title.replace(['<', '>'], "").replace('&', "&amp;");
    let mut file = std::fs::read_to_string("bookmarks.html").unwrap_or_default();
    if !file.contains(&format!("HREF=\"{url}\"")) {
        file.push_str(&format!("\n<A HREF=\"{url}\">{name}</A>"));
        let _ = std::fs::write("bookmarks.html", file);
    }
}

fn target(text: &str) -> String {
    let text = text.trim();
    let lower = text.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return text.into();
    }
    if lower.starts_with("localhost") {
        return format!("http://{text}");
    }
    if text.contains('.') && !text.contains(' ') {
        return format!("https://{text}");
    }
    let q: String = text.bytes().map(|b| {
        if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }
    }).collect();
    match settings()["engine"].as_str() {
        Some("startpage") => format!("https://www.startpage.com/sp/search?query={q}"),
        Some("ddg") => format!("https://duckduckgo.com/?q={q}"),
        _ => format!("https://www.google.com/search?q={q}"),
    }
}

fn main() {
    if let Err(e) = run() {
        let _ = std::fs::write("error.txt", e.to_string());
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let app = data_folder();
    let mut context = WebContext::new(std::env::current_dir().ok().map(|d| d.join("profile")));
    let mut closed: Vec<String> = Vec::new();
    let mut full = false;
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let window = WindowBuilder::new().with_title("MXN")
        .with_window_icon(Icon::from_resource(1, None).ok()).build(&event_loop)?;
    let proxy = event_loop.create_proxy();

    let ui_proxy = proxy.clone();
    let ui = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(rect(&window, 0.0, Some(TOP)))
        .with_browser_extensions_enabled(true)
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |r: Request<String>| {
            let _ = ui_proxy.send_event(Msg::Ui(r.into_body()));
        })
        .build_as_child(&window)?;

    let mut tabs = vec![new_tab(&window, &proxy, &mut context, &app, 0, false)?];
    let (mut active, mut next_id) = (0usize, 1usize);

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let _ = ui.set_bounds(rect(&window, 0.0, Some(TOP)));
                for t in &tabs {
                    let _ = t.view.set_bounds(rect(&window, if full { 0.0 } else { TOP }, None));
                }
                return;
            }
            Event::UserEvent(Msg::Title(id, title)) => {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                    t.title = if t.title.starts_with("🟣") { format!("🟣 {title}") } else { title };
                }
            }
            Event::UserEvent(Msg::Url(id, url)) => {
                if full && tabs[active].id == id {
                    full = false;
                    layout(&window, &ui, &tabs, full);
                }
                if let Some(t) = tabs.iter_mut().find(|t| t.id == id) { t.url = url; }
            }
            Event::UserEvent(Msg::Ui(m)) => {
                if let Some(state) = m.strip_prefix("fs:") {
                    full = state == "1";
                    layout(&window, &ui, &tabs, full);
                    return;
                }
                // Any tab command leaves full screen first.
                if full && !["sync", "marks", "ready"].contains(&m.as_str()) {
                    full = false;
                    layout(&window, &ui, &tabs, full);
                }
                let m = match m.as_str() {
                    "key:t" => "new".to_string(),
                    "key:w" => format!("close:{active}"),
                    "key:r" => "reload".to_string(),
                    "key:T" => "reopen".to_string(),
                    "key:l" => {
                        let _ = ui.focus();
                        let _ = ui.evaluate_script("a.focus()");
                        return;
                    }
                    _ => m,
                };
                let (cmd, arg) = m.split_once(':').unwrap_or((&m, ""));
                let index = arg.parse::<usize>().ok().filter(|i| *i < tabs.len());
                match (cmd, index) {
                    ("new" | "private", _) => {
                        if let Ok(t) = new_tab(&window, &proxy, &mut context, &app, next_id, cmd == "private") {
                            tabs.push(t);
                            active = tabs.len() - 1;
                            next_id += 1;
                        }
                    }
                    ("sel", Some(i)) => active = i,
                    ("close", Some(i)) => {
                        let old = tabs.remove(i);
                        // Private pages are never remembered.
                        if old.url.starts_with("http") && !old.title.starts_with("🟣") {
                            closed.push(old.url.clone());
                        }
                        if tabs.is_empty() {
                            *flow = ControlFlow::Exit;
                            return;
                        }
                        if i < active { active -= 1; }
                        active = active.min(tabs.len() - 1);
                    }
                    ("reopen", _) => {
                        if let Some(url) = closed.pop() {
                            if let Ok(t) = new_tab(&window, &proxy, &mut context, &app, next_id, false) {
                                let _ = t.view.load_url(&url);
                                tabs.push(t);
                                active = tabs.len() - 1;
                                next_id += 1;
                            }
                        }
                    }
                    ("sync", _) => {
                        let script = format!("window.sync&&sync({})", settings());
                        for t in tabs.iter().filter(|t| !t.url.starts_with("http")) {
                            let _ = t.view.evaluate_script(&script);
                        }
                        return;
                    }
                    ("back", _) => { let _ = tabs[active].view.evaluate_script("history.back()"); }
                    ("fwd", _) => { let _ = tabs[active].view.evaluate_script("history.forward()"); }
                    ("reload", _) => {
                        // Reloading the built-in page leaves it blank, so load it again instead.
                        let t = &tabs[active];
                        if t.url.starts_with("http") {
                            let _ = t.view.evaluate_script("location.reload()");
                        } else {
                            let _ = t.view.load_html(&home_html(t.title.starts_with("🟣")));
                        }
                    }
                    ("star", _) => {
                        let t = &tabs[active];
                        if t.url.starts_with("http") {
                            add_bookmark(&t.url, t.title.trim_start_matches("🟣 "));
                            let _ = ui.evaluate_script("starred()");
                            let _ = ui.evaluate_script(&marks());
                        }
                    }
                    ("ready" | "marks", _) => { let _ = ui.evaluate_script(&marks()); }
                    ("open", _) => {
                        if arg.starts_with("http") {
                            let _ = tabs[active].view.load_url(arg);
                        }
                    }
                    ("go", _) => {
                        if !arg.is_empty() {
                            let _ = tabs[active].view.load_url(&target(arg));
                        }
                    }
                    _ => {}
                }
                for (i, t) in tabs.iter().enumerate() {
                    let _ = t.view.set_visible(i == active);
                    // Ask hidden tabs to use less memory.
                    let _ = t.view.set_memory_usage_level(if i == active { MemoryUsageLevel::Normal } else { MemoryUsageLevel::Low });
                }
            }
            _ => return,
        }
        let titles: Vec<&str> = tabs.iter().map(|t| t.title.as_str()).collect();
        let _ = ui.evaluate_script(&format!("draw({:?},{},{:?})", titles, active, tabs[active].url));
    });
}
