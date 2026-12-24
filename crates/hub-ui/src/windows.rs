//! The window and the tray panel. Both live in one process, which ends with the last of them.

use std::io::BufRead;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Global, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, bounds, point, prelude::*, px, size,
};
use hub_core::{
    Snapshot,
    branding::{APP_ID, APP_NAME},
};
use hub_ipc::{Request, Response, window::*};

use crate::motion;
use crate::tray_panel::{self, TrayPanel, corner, height_for, with_room};
use crate::{HIDDEN_TITLE_BAR, LIGHTS, LIGHTS_TOP, MAC, Main, Page, wording};

/// A click on the tray icon first takes the focus from an open panel, which closes it. The same
/// click must not open it again, so the process also stays this long.
const SAME_CLICK: Duration = Duration::from_millis(400);

/// Until a panel that was closed is gone. Shorter than `SAME_CLICK`, which counts from the same
/// moment.
const LEAVING: Duration = Duration::from_millis(300);

#[derive(Default)]
struct State {
    /// The panel waits for the agent before it opens.
    opening: bool,
    closed: Option<Instant>,
    /// The panel is on its way out.
    leaving: bool,
}

impl Global for State {}

pub fn start(cx: &mut App) {
    cx.set_global(State::default());
    cx.on_window_closed(|cx, _| end_when_empty(cx)).detach();
    if std::env::args().nth(1).as_deref() == Some(ARGUMENT) {
        follow_commands(cx);
    } else {
        open(None, cx);
    }
}

fn end_when_empty(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SAME_CLICK).await;
        cx.update(|cx| {
            if cx.windows().is_empty() && !cx.global::<State>().opening {
                cx.quit();
            }
        });
    })
    .detach();
}

fn follow_commands(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            let read = async {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line).map(|_| line)
            };
            let line = cx.background_executor().spawn(read).await.unwrap_or_default();
            match line.trim() {
                WINDOW => cx.update(|cx| open(None, cx)),
                PANEL => cx.update(toggle_panel),
                // The agent ended. An open window says so, and connects to the next one.
                "" => return cx.update(end_when_empty),
                other => eprintln!("unknown command: {other}"),
            }
        }
    })
    .detach();
}

/// Opens the window or brings it to the front. `None` leaves the page as it is.
pub fn open(page: Option<Page>, cx: &mut App) {
    cx.global_mut::<State>().opening = false;
    if let Some(panel) = cx.windows().iter().find_map(|w| w.downcast::<TrayPanel>()) {
        // Fails only when it is closing already.
        let _ = panel.update(cx, |_, window, cx| close_panel(window, cx));
    }
    if let Some(main) = cx.windows().iter().find_map(|w| w.downcast::<Main>()) {
        let shown = main.update(cx, |main, window, cx| {
            if let Some(page) = page.clone() {
                main.show(page, cx);
            }
            window.activate_window();
        });
        if shown.is_ok() {
            return;
        }
    }
    cx.set_reduce_motion(motion::unwanted());
    let area = Bounds::centered(None, size(px(1120.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(area)),
        window_min_size: Some(size(px(820.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            appears_transparent: HIDDEN_TITLE_BAR,
            traffic_light_position: Some(point(px(LIGHTS), px(LIGHTS_TOP[0]))),
        }),
        app_owns_titlebar_drag: MAC,
        // Linux finds the icon of the window by this name, see `assets/linux`.
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let window = cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut main = Main::new(window, cx);
            if let Some(page) = page {
                main.show(page, cx);
            }
            main
        })
    });
    cx.spawn(async move |cx| {
        if let Err(error) = window.await {
            eprintln!("cannot open the window: {error:#}");
            // Without a window nothing else would end this process.
            cx.update(end_when_empty);
        }
    })
    .detach();
    cx.activate(true);
}

fn toggle_panel(cx: &mut App) {
    if let Some(panel) = cx.windows().iter().find_map(|w| w.downcast::<TrayPanel>()) {
        let _ = panel.update(cx, |_, window, cx| close_panel(window, cx));
        return;
    }
    let state = cx.global_mut::<State>();
    if state.opening || state.closed.is_some_and(|at| at.elapsed() < SAME_CLICK) {
        return;
    }
    state.opening = true;
    // It opens with everything in place, in the right height.
    let ask = async { hub_ipc::call(&Request::Snapshot { after: None }) };
    let reply = cx.background_executor().spawn(ask);
    cx.spawn(async move |cx| {
        let reply = reply.await;
        // The second click of a double click asked for the window instead.
        if !cx.update(|cx| cx.global::<State>().opening) {
            return;
        }
        let opened = match reply {
            Ok(Response::Snapshot { revision, mut snapshot }) => {
                wording::receive(&mut snapshot);
                cx.update(|cx| open_panel(revision, snapshot, cx)).await
            }
            other => Err(anyhow::anyhow!("no answer from the agent: {other:?}")),
        };
        if let Err(error) = opened {
            eprintln!("cannot open the panel: {error:#}");
        }
        cx.update(|cx| {
            cx.global_mut::<State>().opening = false;
            end_when_empty(cx);
        });
    })
    .detach();
}

fn open_panel(
    revision: u64,
    snapshot: Box<Snapshot>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<()>> {
    let Some(display) = cx.primary_display() else {
        return gpui::Task::ready(Err(anyhow::anyhow!("there is no screen")));
    };
    let free = display.visible_bounds();
    let size = size(px(tray_panel::WIDTH), px(height_for(&snapshot, free)));
    let above = free.top() > display.bounds().top();
    cx.set_reduce_motion(motion::unwanted());
    cx.global_mut::<State>().leaving = false;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(with_room(
            bounds(corner(display.bounds(), free, size), size),
            above,
        ))),
        display_id: Some(display.id()),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let window = cx.open_window(options, move |window, cx| {
        window.activate_window();
        cx.new(|cx| TrayPanel::new(revision, snapshot, above, window, cx))
    });
    cx.activate(true);
    cx.spawn(async move |_| window.await.map(|_| ()))
}

/// For the window of the panel.
pub fn close_panel(window: &mut Window, cx: &mut App) {
    let still = cx.reduce_motion();
    let state = cx.global_mut::<State>();
    if state.leaving {
        return;
    }
    state.closed = Some(Instant::now());
    if still {
        return window.remove_window();
    }
    state.leaving = true;
    window.refresh();
    // By time, as a window that is covered may draw nothing.
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(LEAVING).await;
            let _ = cx.update(|window, cx| {
                cx.global_mut::<State>().leaving = false;
                window.remove_window();
            });
        })
        .detach();
}

/// Whether the panel is on its way out.
pub fn panel_leaves(cx: &App) -> bool {
    cx.global::<State>().leaving
}
