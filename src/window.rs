//! Desktop window on the daemon's UI (WebKitGTK through wry).

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

/// A new address per launch: WebKit's disk cache can never serve a page from an older build.
fn url() -> String { format!("http://{}/?v={}", crate::local_addr(), crate::now()) }

pub fn open() -> anyhow::Result<()> {
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new().with_title("Admiralty")
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 820.0)).build(&event_loop)?;
    #[cfg(target_os = "linux")]
    let builder = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or_else(|| anyhow::anyhow!("no GTK container"))?;
        WebViewBuilder::new().with_url(url()).build_gtk(vbox)
    };
    #[cfg(not(target_os = "linux"))]
    let builder = WebViewBuilder::new().with_url(url()).build(&window);
    let _webview = builder?;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event { *flow = ControlFlow::Exit; }
    });
}
