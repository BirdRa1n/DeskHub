//! The window. Runs only while open and holds no business logic.
//! Placeholder visuals: the design is being chosen in `docs/design/`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    App, Bounds, Context, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use hub_core::{DeviceSummary, branding::APP_NAME};
use hub_ipc::{Request, Response};

enum Content {
    Loading,
    Devices(Vec<DeviceSummary>),
    Error(SharedString),
}

struct Main {
    content: Content,
}

impl Main {
    fn new(cx: &mut Context<Self>) -> Self {
        let reply = cx.background_executor().spawn(async { hub_ipc::call(&Request::ListDevices) });
        cx.spawn(async move |this, cx| {
            let content = match reply.await {
                Ok(Response::Devices(devices)) => Content::Devices(devices),
                Ok(Response::Error(error)) => Content::Error(error.into()),
                Ok(other) => Content::Error(format!("unexpected answer: {other:?}").into()),
                Err(error) => Content::Error(format!("{error:#}").into()),
            };
            // Fails only when the window was closed meanwhile.
            let _ = this.update(cx, |this, cx| {
                this.content = content;
                cx.notify();
            });
        })
        .detach();
        Self { content: Content::Loading }
    }
}

impl Render for Main {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .id("page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p_6()
            .bg(rgb(0x14171C))
            .text_color(rgb(0xE8EBF0))
            .child(div().text_xl().child(APP_NAME));
        match &self.content {
            Content::Loading => page.child("Loading..."),
            Content::Error(error) => page.child(error.clone()),
            Content::Devices(devices) => page.children(devices.iter().map(|d| {
                let id = format!("{:04X}:{:04X}", d.vid, d.pid);
                let name = if d.name.is_empty() { "Unnamed device".into() } else { d.name.clone() };
                div()
                    .flex()
                    .flex_none()
                    .justify_between()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(0x1E232B))
                    .child(name)
                    .child(div().text_color(rgb(0x9AA4B2)).child(id))
            })),
        }
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some(APP_NAME.into()), ..Default::default() }),
            ..Default::default()
        };
        let window = cx.open_window(options, |_, cx| cx.new(Main::new));
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("cannot open the window: {error:#}");
                // Without a window nothing else would end this process.
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
