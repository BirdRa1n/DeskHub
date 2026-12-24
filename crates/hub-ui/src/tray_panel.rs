//! The small panel beside the clock. Shows the batteries and leads to the pages of the window.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Div, FocusHandle, FontWeight, Pixels, Point, SharedString,
    Size, Stateful, Window, div, point, prelude::*, px, size,
};
use hub_core::{Design, DeviceState, HelperState, Snapshot, branding::APP_NAME, say};
use hub_ipc::{Request, Response};
use jiff::Zoned;

use crate::motion::Motion;
use crate::theme::Theme;
use crate::widgets::{control, drawing, icon, level_color, percent, touch};
use crate::{Back, FocusNext, FocusPrevious, Page, system_font, windows, wording};

pub const WIDTH: f32 = 324.;
const ROW: f32 = 62.;
/// With more devices than this the list scrolls, and half a row shows that.
const MOST: usize = 6;
const HEAD: f32 = 48.;
const TILES: f32 = 90.;
const FOOT: f32 = 47.;
/// To the edges of the screen.
const GAP: f32 = 12.;
/// Between two looks at the temperatures.
const EVERY: Duration = Duration::from_secs(2);

/// In the corner where the system has its clock, which is at the end of the taskbar. `free` is
/// the screen without that bar.
pub fn corner(screen: Bounds<Pixels>, free: Bounds<Pixels>, size: Size<Pixels>) -> Point<Pixels> {
    let gap = px(GAP);
    let on_left = free.left() > screen.left();
    let on_top = free.top() > screen.top();
    point(
        if on_left { free.left() + gap } else { free.right() - size.width - gap },
        if on_top { free.top() + gap } else { free.bottom() - size.height - gap },
    )
}

/// The window reaches as far as the taskbar, so that the panel can come from there. `above` is
/// for a bar at the top.
pub fn with_room(panel: Bounds<Pixels>, above: bool) -> Bounds<Pixels> {
    let room = px(GAP);
    let top = if above { panel.top() - room } else { panel.top() };
    Bounds::new(point(panel.left(), top), size(panel.size.width, panel.size.height + room))
}

/// Of the panel when it opens. `room` is the most that fits.
fn height(devices: usize, tiles: bool, room: f32) -> f32 {
    let rows = if devices > MOST { MOST as f32 + 0.5 } else { devices.max(1) as f32 };
    let tiles = if tiles { TILES } else { 0. };
    (HEAD + rows * ROW + tiles + FOOT + 2.).min(room)
}

/// The height for this snapshot on a screen with so much room.
pub fn height_for(snapshot: &Snapshot, free: Bounds<Pixels>) -> f32 {
    let tiles = has_fans(snapshot) || lights(snapshot).is_some();
    height(batteries(snapshot).len(), tiles, f32::from(free.size.height) - 2. * GAP)
}

/// What needs the user comes first.
fn batteries(snapshot: &Snapshot) -> Vec<&DeviceState> {
    let mut devices: Vec<_> = snapshot.devices.iter().filter(|d| d.has_battery()).collect();
    devices.sort_by_key(|d| !d.needs_attention());
    devices
}

fn lights(snapshot: &Snapshot) -> Option<String> {
    wording::lights_now(&snapshot.desk, &snapshot.devices)
}

fn has_fans(snapshot: &Snapshot) -> bool {
    matches!(snapshot.helper, HelperState::On { .. })
}

pub struct TrayPanel {
    snapshot: Box<Snapshot>,
    fans: Option<String>,
    /// It was in front, so that leaving it closes it.
    active: bool,
    /// From the taskbar at 0 to its place at 1.
    shown: Motion,
    above: bool,
    focus: FocusHandle,
    font: SharedString,
}

impl TrayPanel {
    pub fn new(
        revision: u64,
        snapshot: Box<Snapshot>,
        above: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.active = true;
            } else if this.active {
                windows::close_panel(window, cx);
            }
        })
        .detach();
        Self::follow_agent(revision, window, cx);
        if has_fans(&snapshot) {
            Self::follow_fans(cx);
        }
        let font = system_font(cx);
        Self {
            snapshot,
            fans: None,
            active: window.is_window_active(),
            shown: Motion::at(0.),
            above,
            focus,
            font,
        }
    }

    /// Waits for changes inside the agent.
    fn follow_agent(mut revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let request = Request::Snapshot { after: Some(revision) };
                let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
                let snapshot = match reply.await {
                    Ok(Response::Snapshot { revision: same, .. }) if same == revision => continue,
                    Ok(Response::Snapshot { revision: new, mut snapshot }) => {
                        revision = new;
                        wording::receive(&mut snapshot);
                        snapshot
                    }
                    other => {
                        eprintln!("the panel closes without the agent: {other:?}");
                        // Fails only when it was closed meanwhile.
                        let _ = cx.update(windows::close_panel);
                        return;
                    }
                };
                let updated = this.update(cx, |this, cx| {
                    this.snapshot = snapshot;
                    cx.notify();
                });
                if updated.is_err() {
                    return; // the panel was closed
                }
            }
        })
        .detach();
    }

    fn follow_fans(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let ask = async { hub_ipc::call(&Request::Fans) };
                let reply = cx.background_executor().spawn(ask).await;
                let updated = this.update(cx, |this, cx| {
                    this.fans = match reply {
                        Ok(Response::Fans { report, rules, .. }) => {
                            Some(wording::fans_now(&report, &rules))
                        }
                        other => {
                            eprintln!("no fans: {other:?}");
                            None
                        }
                    };
                    cx.notify();
                });
                if updated.is_err() {
                    return; // the panel was closed
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    fn row(&self, device: &DeviceState, now: &Zoned, theme: Theme) -> Stateful<Div> {
        let state = wording::brief(device, now);
        let level = device.level.map(|l| format!("{}%", l.percent));
        let label = match &level {
            Some(level) => format!("{}, {level}, {state}", device.name),
            None => format!("{}, {state}", device.name),
        };
        let page = Page::Device(device.id.clone());
        let color = if device.needs_attention() { theme.warning } else { theme.text_muted };
        plain(format!("row-{}", device.id), label, theme)
            .gap(px(12.))
            .h(px(ROW))
            .pl(px(12.))
            .pr(px(18.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(px(58.))
                    .child(drawing(device, 56., 42., theme)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(device.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .line_height(px(17.))
                            .text_color(color)
                            .child(state),
                    ),
            )
            .children(device.level.map(|level| {
                div()
                    .flex_none()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(level_color(device, theme.text, theme))
                    .child(percent(level.percent))
            }))
            .on_click(move |_, window, cx| lead_to(Some(page.clone()), window, cx))
    }
}

/// Closes the panel and opens the window. `None` leaves the page as it is.
fn lead_to(page: Option<Page>, window: &mut Window, cx: &mut App) {
    if windows::panel_leaves(cx) {
        // Hardly visible any more, so this click was meant for what is behind it.
        return;
    }
    windows::close_panel(window, cx);
    cx.defer(move |cx| windows::open(page, cx));
}

/// A part that can be clicked, on the ground of the panel.
fn plain(id: impl Into<SharedString>, label: String, theme: Theme) -> Stateful<Div> {
    control(id, label.into(), theme)
        .flex()
        .flex_none()
        .items_center()
        .border_color(gpui::transparent_black())
        .bg(theme.surface)
        .child(touch(true, 0., theme))
}

/// `on` has the color of the palette.
fn tile(
    name: &'static str,
    glyph: &'static str,
    state: String,
    on: bool,
    page: Page,
    theme: Theme,
) -> Stateful<Div> {
    let (ground, text) =
        if on { (theme.accent, theme.on_accent) } else { (theme.fill, theme.text) };
    control(name, format!("{name}, {state}").into(), theme)
        .flex()
        .flex_1()
        .min_w_0()
        .flex_col()
        .justify_between()
        .h(px(64.))
        .px(px(11.))
        .py(px(8.))
        .rounded(px(12.))
        .border_color(gpui::transparent_black())
        .bg(ground)
        .text_color(text)
        .text_size(px(13.))
        .line_height(px(18.))
        .child(touch(true, 12., theme))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(glyph, 17., text))
                .child(name),
        )
        .child(div().truncate().child(state))
        .on_click(move |_, window, cx| lead_to(Some(page.clone()), window, cx))
}

impl Render for TrayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        self.shown.go(if windows::panel_leaves(cx) { 0. } else { 1. }, now);
        if self.shown.step(now, cx.reduce_motion()) {
            window.request_animation_frame();
        }
        let share = self.shown.value();
        let top = GAP * if self.above { share } else { 1. - share };
        // The same in both designs of the window.
        let palette = self.snapshot.settings.palette;
        let theme = Theme::new(palette, Design::Panel, window.appearance());
        let now = Zoned::now();
        let mut rows: Vec<AnyElement> = batteries(&self.snapshot)
            .into_iter()
            .map(|device| self.row(device, &now, theme).into_any_element())
            .collect();
        if rows.is_empty() {
            let none = div().px(px(18.)).text_color(theme.text_muted).child(say!(
                "No batteries found",
                "Nenhuma bateria encontrada",
                "No se encontraron baterías",
                "Keine Akkus gefunden"
            ));
            rows.push(none.into_any_element());
        }
        let lights = lights(&self.snapshot).map(|state| {
            tile(
                say!("Lights", "Luzes", "Luces", "Beleuchtung"),
                "sun.svg",
                state,
                true,
                Page::Desk,
                theme,
            )
        });
        let fans = has_fans(&self.snapshot).then(|| {
            let state = self
                .fans
                .clone()
                .unwrap_or_else(|| say!("Reading", "Lendo", "Leyendo", "Wird gelesen").into());
            tile(
                say!("Fans", "Ventoinhas", "Ventiladores", "Lüfter"),
                "fan.svg",
                state,
                false,
                Page::Fans,
                theme,
            )
        });
        let tiles: Vec<_> = lights.into_iter().chain(fans).collect();
        let open = plain(
            "open",
            say!([
                "Open {APP_NAME}",
                "Abrir o {APP_NAME}",
                "Abrir {APP_NAME}",
                "{APP_NAME} öffnen"
            ]),
            theme,
        )
        .flex_1()
        .h_full()
        .px(px(17.))
        .text_color(theme.quiet_accent)
        .font_weight(FontWeight::SEMIBOLD)
        .child(say!([
            "Open {APP_NAME}",
            "Abrir o {APP_NAME}",
            "Abrir {APP_NAME}",
            "{APP_NAME} öffnen"
        ]))
        .on_click(|_, window, cx| lead_to(None, window, cx));
        let settings = plain(
            "settings",
            say!("Settings", "Configurações", "Ajustes", "Einstellungen").into(),
            theme,
        )
        .h_full()
        .px(px(17.))
        .child(icon("settings.svg", 19., theme.text_muted))
        .on_click(|_, window, cx| lead_to(Some(Page::Settings), window, cx));
        div()
            .id("tray-panel")
            .track_focus(&self.focus)
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_action(|_: &Back, window, cx| windows::close_panel(window, cx))
            .flex()
            .flex_col()
            .absolute()
            .top(px(top))
            .w_full()
            .h(window.viewport_size().height - px(GAP))
            .opacity(share)
            .rounded(px(12.))
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_color(theme.text)
            .font_family(self.font.clone())
            .text_size(px(14.))
            .line_height(px(20.))
            .child(
                div()
                    .flex_none()
                    .h(px(HEAD))
                    .pt(px(16.))
                    .px(px(18.))
                    .truncate()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::BOLD)
                    .child(wording::headline(&self.snapshot)),
            )
            .child(
                div()
                    .id("devices")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .when(!tiles.is_empty(), |s| {
                s.child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(10.))
                        .h(px(TILES))
                        .pt(px(12.))
                        .px(px(14.))
                        .children(tiles),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(FOOT))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(open)
                    .child(settings),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{bounds, size};

    use super::*;

    #[test]
    fn the_panel_sits_in_the_corner_of_the_clock() {
        let area = |x: f32, y: f32, w: f32, h: f32| -> Bounds<Pixels> {
            bounds(point(px(x), px(y)), size(px(w), px(h)))
        };
        let screen = area(0., 0., 1920., 1080.);
        let at = |free| corner(screen, free, size(px(320.), px(400.)));
        let below = point(px(1588.), px(620.));
        assert_eq!(at(area(0., 0., 1920., 1032.)), below, "taskbar at the bottom");
        assert_eq!(at(area(0., 48., 1920., 1032.)), point(px(1588.), px(60.)), "at the top");
        assert_eq!(at(area(62., 0., 1858., 1080.)), point(px(74.), px(668.)), "on the left");
        assert_eq!(at(area(0., 0., 1858., 1080.)), point(px(1526.), px(668.)), "on the right");
        assert_eq!(at(screen), point(px(1588.), px(668.)), "a hidden one");
    }

    #[test]
    fn the_window_has_room_for_the_panel_to_arrive() {
        let panel = bounds(point(px(1588.), px(620.)), size(px(320.), px(400.)));
        let below = with_room(panel, false);
        assert_eq!((below.top(), below.bottom()), (px(620.), px(1032.)), "from the taskbar");
        let above = with_room(panel, true);
        assert_eq!((above.top(), above.bottom()), (px(608.), px(1020.)), "when that is on top");
        assert_eq!((above.left(), above.right()), (panel.left(), panel.right()));
    }

    #[test]
    fn the_panel_grows_with_its_devices_up_to_a_limit() {
        let height = |devices, tiles| height(devices, tiles, 1000.);
        assert_eq!(height(2, false) - height(1, false), ROW);
        assert!(height(1, true) > height(1, false));
        assert_eq!(height(0, false), height(1, false), "room to say that there is none");
        let more = height(40, true) - height(MOST, true);
        assert_eq!(more, ROW / 2., "half a row shows that there are more");
        assert_eq!(super::height(MOST, true, 300.), 300., "never higher than the screen");
    }
}
