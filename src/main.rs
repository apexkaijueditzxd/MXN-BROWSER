#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use tao::{platform::windows::IconExtWindows, window::Icon};
use wry::{
    dpi::LogicalPosition, http::Request, PageLoadEvent, Rect, WebView, WebViewBuilder,
    WebViewBuilderExtWindows,
};

const TOP: f64 = 84.0;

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

// Start page plus the links from bookmarks.html (an export from another browser).
fn start_page() -> String {
    let mut page = include_str!("start.html").to_string();
    let file = std::fs::read_to_string("bookmarks.html").unwrap_or_default();
    for part in file.split("<A ").skip(1) {
        let Some((attrs, rest)) = part.split_once('>') else { continue };
        let Some((name, _)) = rest.split_once("</A>") else { continue };
        let Some(url) = attrs.split("HREF=\"").nth(1).and_then(|u| u.split('"').next()) else { continue };
        if url.starts_with("http") && !url.contains('<') && !name.contains('<') {
            page.push_str(&format!("<p><a href=\"{url}\">{name}</a></p>"));
        }
    }
    page
}

// The home page with your saved settings. Also used by the reload button.
fn home_html(private: bool) -> String {
    let mut home = start_page();
    // Bring back the saved theme and password manager, or show the popup.
    match std::fs::read_to_string("choices") {
        Ok(v) => home.push_str(&format!("<script>load({v:?})</script>")),
        Err(_) => home.push_str("<script>if(window.d)d.showModal()</script>"),
    }
    if private {
        home.push_str("<script>document.body.className='p';pv.hidden=true</script>");
    }
    home
}

fn new_tab(window: &Window, proxy: &EventLoopProxy<Msg>, id: usize, private: bool) -> wry::Result<Tab> {
    let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
    let home = home_html(private);
    let extensions = std::env::current_dir().unwrap_or_default().join("extensions");
    let mut builder = WebViewBuilder::new()
        .with_bounds(rect(window, TOP, None))
        .with_browser_extensions_enabled(true)
        .with_incognito(private)
        .with_html(home)
        .with_ipc_handler(move |r: Request<String>| {
            // Web pages can reach this too, so it only accepts this one message.
            if let Some(data) = r.body().strip_prefix("bm:") {
                // Only MXN's own pages may replace the bookmarks, not websites.
                if !r.uri().to_string().starts_with("http") && data.len() < 1_000_000 {
                    let _ = std::fs::write("bookmarks.html", data);
                }
            } else if let Some(v) = r.body().strip_prefix("save:") {
                let allowed = ["red", "blue", "yellow", "proton", "bitwarden", "on", "off", "google", "startpage", "ddg"];
                if v.split(',').all(|x| allowed.contains(&x)) {
                    let _ = std::fs::write("choices", v);
                }
            } else if r.body() == "private" {
                let _ = p3.send_event(Msg::Ui("private".into()));
            }
        })
        .with_document_title_changed_handler(move |t| {
            let _ = p1.send_event(Msg::Title(id, t));
        })
        .with_on_page_load_handler(move |e, url| {
            if matches!(e, PageLoadEvent::Finished) {
                let _ = p2.send_event(Msg::Url(id, url));
            }
        })
        ;
    // A missing folder makes WebView2 setup fail, so only load it if it is there.
    if extensions.is_dir() {
        builder = builder.with_extensions_path(extensions);
    }
    let view = builder.build_as_child(window)?;
    Ok(Tab { id, title: if private { "🟣 Private".into() } else { "Start".into() }, url: String::new(), view })
}

fn target(engine: &str, text: &str) -> String {
    if text.starts_with("http://") || text.starts_with("https://") {
        return text.into();
    }
    if text.contains('.') && !text.contains(' ') {
        return format!("https://{text}");
    }
    let q: String = text.bytes().map(|b| {
        if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }
    }).collect();
    if engine == "s" {
        format!("https://www.startpage.com/sp/search?query={q}")
    } else {
        format!("https://www.google.com/search?q={q}")
    }
}

fn main() {
    // Look for extensions, bookmarks and settings next to MXN.exe.
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let _ = std::env::set_current_dir(dir);
    }
    if let Err(e) = run() {
        let _ = std::fs::write("error.txt", e.to_string());
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let window = WindowBuilder::new().with_title("MXN")
        .with_window_icon(Icon::from_resource(1, None).ok()).build(&event_loop)?;
    let proxy = event_loop.create_proxy();

    let ui_proxy = proxy.clone();
    let ui = WebViewBuilder::new()
        .with_bounds(rect(&window, 0.0, Some(TOP)))
        .with_browser_extensions_enabled(true)
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |r: Request<String>| {
            let _ = ui_proxy.send_event(Msg::Ui(r.into_body()));
        })
        .build_as_child(&window)?;

    let mut tabs = vec![new_tab(&window, &proxy, 0, false)?];
    let (mut active, mut next_id) = (0usize, 1usize);

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let _ = ui.set_bounds(rect(&window, 0.0, Some(TOP)));
                for t in &tabs {
                    let _ = t.view.set_bounds(rect(&window, TOP, None));
                }
                return;
            }
            Event::UserEvent(Msg::Title(id, title)) => {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                    t.title = if t.title.starts_with("🟣") { format!("🟣 {title}") } else { title };
                }
            }
            Event::UserEvent(Msg::Url(id, url)) => {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == id) { t.url = url; }
            }
            Event::UserEvent(Msg::Ui(m)) => {
                let (cmd, arg) = m.split_once(':').unwrap_or((&m, ""));
                let index = arg.parse::<usize>().ok().filter(|i| *i < tabs.len());
                match (cmd, index) {
                    ("new" | "private", _) => {
                        if let Ok(t) = new_tab(&window, &proxy, next_id, cmd == "private") {
                            tabs.push(t);
                            active = tabs.len() - 1;
                            next_id += 1;
                        }
                    }
                    ("sel", Some(i)) => active = i,
                    ("close", Some(i)) => {
                        tabs.remove(i);
                        if tabs.is_empty() {
                            *flow = ControlFlow::Exit;
                            return;
                        }
                        if i < active { active -= 1; }
                        active = active.min(tabs.len() - 1);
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
                    ("go", _) => {
                        if let Some((engine, text)) = arg.split_once(':') {
                            if !text.is_empty() {
                                let _ = tabs[active].view.load_url(&target(engine, text));
                            }
                        }
                    }
                    _ => {}
                }
                for (i, t) in tabs.iter().enumerate() {
                    let _ = t.view.set_visible(i == active);
                }
            }
            _ => return,
        }
        let titles: Vec<&str> = tabs.iter().map(|t| t.title.as_str()).collect();
        let _ = ui.evaluate_script(&format!("draw({:?},{},{:?})", titles, active, tabs[active].url));
    });
}
