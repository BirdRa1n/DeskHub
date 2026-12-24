//! The window. Runs only while open, shows what the agent knows and holds no business logic.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod chart;
mod curve;
mod desk_page;
mod device_page;
mod fans_page;
mod lighting_page;
mod settings_page;
mod text_field;
mod theme;
mod update_section;
mod widgets;
mod wording;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Div, FocusHandle, FontWeight, KeyBinding, MouseButton, Pixels, Role,
    SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowControlArea,
    WindowOptions, actions, div, prelude::*, px, size,
};
use hub_core::{
    AlertRule, DeviceState, Level, Sample, Snapshot,
    branding::{APP_ID, APP_NAME},
};
use hub_ipc::{Request, Response};
use jiff::Zoned;

use chart::Range;
use desk_page::DeskEditor;
use fans_page::FanEditor;
use lighting_page::LightEditor;
use settings_page::SettingsEditor;
use theme::Theme;
use widgets::{button, control, drawing, icon, level_bar, level_color};

actions!(hub, [FocusNext, FocusPrevious, Back]);

/// macOS and Linux keep the title bar of the system.
const OWN_TITLE_BAR: bool = cfg!(windows);
const RECONNECT: Duration = Duration::from_secs(2);

enum Agent {
    Connecting,
    Connected(Box<Snapshot>),
    Failed(SharedString),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    Dashboard,
    Desk,
    Fans,
    Settings,
    /// By id. The dashboard shows while there is no such device.
    Device(String),
}

/// The page of a device that has both.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Battery,
    Lighting,
}

/// What the mouse is sliding. Indexes `Main::sliders`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Alert,
    Brightness,
    Speed,
    Hue,
    Fan,
}

struct Main {
    agent: Agent,
    page: Page,
    /// The window is in front.
    active: bool,
    tab: Tab,
    focus: FocusHandle,
    font: SharedString,

    /// History of the open device, and the device and level it was loaded for.
    history: Vec<Sample>,
    loaded: Option<(String, Option<Level>)>,
    range: Range,
    /// Position being read in the chart, from 0 to 1.
    cursor: Option<f32>,
    chart_bounds: Rc<Cell<Bounds<Pixels>>>,

    /// A rule being changed, shown until the agent confirms it.
    draft: Option<(String, AlertRule)>,
    dragging: Option<Drag>,
    saving: bool,
    sliders: [Rc<Cell<Bounds<Pixels>>>; 5],

    lights: LightEditor,
    desk: DeskEditor,
    fans: FanEditor,
    settings: SettingsEditor,
}

impl Main {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            this.active = window.is_window_active();
            if !this.active {
                this.stop_preview(cx);
            }
        })
        .detach();
        Self::follow_agent(cx);
        Self::follow_time(cx);
        let wanted = "Segoe UI Variable";
        let has_font = cx.text_system().all_font_names().iter().any(|name| name == wanted);
        let font = if has_font { wanted } else { ".SystemUIFont" }.into();
        Self {
            agent: Agent::Connecting,
            page: Page::Dashboard,
            active: true,
            tab: Tab::Battery,
            focus,
            font,
            history: Vec::new(),
            loaded: None,
            range: Range::Week,
            cursor: None,
            chart_bounds: Rc::default(),
            draft: None,
            dragging: None,
            saving: false,
            sliders: Default::default(),
            lights: LightEditor::default(),
            desk: DeskEditor::new(cx),
            fans: FanEditor::default(),
            settings: SettingsEditor::default(),
        }
    }

    /// Waits for changes inside the agent, so an idle window does nothing.
    fn follow_agent(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut after = None;
            loop {
                let request = Request::Snapshot { after };
                let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
                let agent = match reply.await {
                    Ok(Response::Snapshot { revision, .. }) if after == Some(revision) => continue,
                    Ok(Response::Snapshot { revision, snapshot }) => {
                        after = Some(revision);
                        Agent::Connected(snapshot)
                    }
                    Ok(Response::Error(error)) => Agent::Failed(error.into()),
                    Ok(other) => Agent::Failed(format!("Unexpected answer: {other:?}").into()),
                    Err(error) => {
                        eprintln!("{error:#}");
                        let hint = format!("Start {APP_NAME} again. This window reconnects alone.");
                        Agent::Failed(hint.into())
                    }
                };
                let failed = matches!(agent, Agent::Failed(_));
                let updated = this.update(cx, |this, cx| {
                    this.agent = agent;
                    if this.dragging.is_none() && !this.saving {
                        this.draft = None;
                    }
                    if this.dragging.is_none() && !this.lights.saving {
                        this.lights.draft = None;
                    }
                    this.load_history(cx);
                    cx.notify();
                });
                if updated.is_err() {
                    return; // the window was closed
                }
                if failed {
                    after = None;
                    cx.background_executor().timer(RECONNECT).await;
                }
            }
        })
        .detach();
    }

    /// The time on a charger grows without any news from the agent.
    fn follow_time(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let updated = this.update(cx, |this, cx| {
                    if this.devices().iter().any(|d| d.power.charging_since.is_some()) {
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return; // the window was closed
                }
            }
        })
        .detach();
    }

    fn refresh(cx: &mut Context<Self>) {
        cx.background_executor()
            .spawn(async {
                if let Err(error) = hub_ipc::call(&Request::Refresh) {
                    eprintln!("{error:#}");
                }
            })
            .detach();
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        if self.page == Page::Settings {
            self.load_startup(cx);
        }
        if self.page == Page::Fans {
            self.follow_fans(cx);
        }
        self.close_fan();
        self.lights.reset();
        self.desk.reset();
        self.cursor = None;
        self.load_history(cx);
        cx.notify();
    }

    fn devices(&self) -> &[DeviceState] {
        self.snapshot().map_or(&[], |s| &s.devices)
    }

    fn opened(&self) -> Option<&DeviceState> {
        let Page::Device(id) = &self.page else { return None };
        self.devices().iter().find(|d| d.id == *id)
    }

    fn sidebar(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let item = |id: String, label: SharedString, glyph, selected: bool| {
            control(id, label.clone(), theme)
                .aria_selected(selected)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .h(px(38.))
                .px(px(12.))
                .rounded(px(5.))
                .border_color(gpui::transparent_black())
                .hover(|s| s.bg(theme.surface_hover))
                .when(selected, |s| {
                    s.bg(theme.surface_hover).child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(10.))
                            .w(px(3.))
                            .h(px(16.))
                            .rounded(px(2.))
                            .bg(theme.accent),
                    )
                })
                .child(icon(glyph, 20., theme.text))
                .child(div().flex_1().truncate().child(label))
        };
        let current = self.opened().map(|d| d.id.as_str());
        let on_desk = self.page == Page::Desk;
        let on_settings = self.page == Page::Settings;
        let on_fans = self.page == Page::Fans;
        let on_dashboard = current.is_none() && !on_desk && !on_fans && !on_settings;
        let dashboard = item("nav".into(), "Dashboard".into(), "dashboard.svg", on_dashboard)
            .on_click(cx.listener(|this, _, _, cx| {
                this.show(Page::Dashboard, cx);
            }));
        let desk = item("nav-desk".into(), "Desk".into(), "desk.svg", on_desk)
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Desk, cx)));
        let fans = item("nav-fans".into(), "Fans".into(), "fan.svg", on_fans)
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Fans, cx)));
        let settings = item("nav-settings".into(), "Settings".into(), "settings.svg", on_settings)
            .when(self.snapshot().is_some_and(|s| s.update.found.is_some()), |s| {
                s.child(
                    div().flex_none().text_size(px(13.)).text_color(theme.accent).child("Update"),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Settings, cx)));
        let mut devices = Vec::new();
        for device in self.devices() {
            let id = device.id.clone();
            let label = SharedString::from(device.name.clone());
            let selected = current == Some(device.id.as_str());
            devices.push(
                item(format!("nav-{id}"), label, assets::icon(device.kind), selected)
                    .children(device.level.map(|level| {
                        div()
                            .flex_none()
                            .text_color(level_color(device, theme.text_muted, theme))
                            .when(device.is_low(), |s| s.font_weight(FontWeight::SEMIBOLD))
                            .child(format!("{}%", level.percent))
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show(Page::Device(id.clone()), cx);
                    })),
            );
        }
        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(40.))
            .px(px(12.))
            .text_size(px(13.))
            .when(OWN_TITLE_BAR, |s| s.window_control_area(WindowControlArea::Drag))
            .child(APP_NAME);
        div()
            .flex()
            .flex_none()
            .flex_col()
            .w(px(260.))
            .h_full()
            .px(px(8.))
            .pb(px(12.))
            .child(title)
            .child(
                div()
                    .id("sidebar")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .flex_col()
                    .gap(px(2.))
                    .overflow_y_scroll()
                    .child(dashboard)
                    .child(desk)
                    .child(fans)
                    .when(!devices.is_empty(), |s| {
                        s.child(
                            div()
                                .flex_none()
                                .pt(px(16.))
                                .pb(px(6.))
                                .px(px(12.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_muted)
                                .child("Devices"),
                        )
                    })
                    .children(devices),
            )
            .child(settings.mt(px(8.)))
    }

    fn dashboard(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let now = Zoned::now();
        let page = div()
            .flex()
            .flex_col()
            .child(heading("Dashboard"))
            .child(muted(wording::overview(snapshot), theme).mb(px(12.)));
        let group = |device: &DeviceState| match () {
            () if device.needs_attention() => 0,
            () if !device.has_battery() => 2,
            () => 1,
        };
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        for device in &snapshot.devices {
            groups[group(device)].push(self.device_row(device, &now, theme, cx));
        }
        let titles = ["Needs attention", "Batteries", "Plugged in"];
        page.children(titles.into_iter().zip(groups).filter(|(_, rows)| !rows.is_empty()).map(
            |(title, rows)| {
                div()
                    .mb(px(12.))
                    .child(div().mb(px(8.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().flex().flex_col().gap(px(3.)).children(rows))
            },
        ))
    }

    fn device_row(
        &self,
        device: &DeviceState,
        now: &Zoned,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let summary = wording::summary(device, now);
        let level = device.level.map(|l| format!("{}%", l.percent));
        let label = match &level {
            Some(level) => format!("{}, {level}, {summary}", device.name),
            None => format!("{}, {summary}", device.name),
        };
        let id = device.id.clone();
        let alert = device.needs_attention();
        control(format!("row-{id}"), label.into(), theme)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(18.))
            .h(px(58.))
            .px(px(18.))
            .bg(theme.surface)
            .border_color(theme.border)
            .rounded(px(6.))
            .hover(|s| s.bg(theme.surface_hover))
            .child(drawing(device, 54., 38., theme))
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
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(if alert { theme.warning } else { theme.text_muted })
                            .child(summary),
                    ),
            )
            .children(level.map(|level| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(18.))
                    .child(div().w(px(190.)).child(level_bar(device, theme)))
                    .child(
                        div()
                            .w(px(60.))
                            .text_right()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(level_color(device, theme.text, theme))
                            .child(level),
                    )
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show(Page::Device(id.clone()), cx);
            }))
    }

    fn content(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let snapshot = match &self.agent {
            Agent::Connecting => return div(),
            Agent::Failed(hint) => {
                return empty("The background agent is not answering", hint.clone(), theme);
            }
            Agent::Connected(snapshot) => snapshot,
        };
        if self.page == Page::Settings {
            return self.settings_page(snapshot, theme, cx);
        }
        if self.page == Page::Fans {
            return self.fans_page(theme, cx);
        }
        if let Some(device) = self.opened() {
            return self.device_page(device, theme, cx);
        }
        if self.page == Page::Desk {
            return self.desk_page(snapshot, theme, cx);
        }
        let search = || {
            button("search", "Search now", theme)
                .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)))
        };
        if let Some(error) = &snapshot.error {
            return empty("Devices could not be listed", error.clone(), theme).child(search());
        }
        if snapshot.devices.is_empty() {
            let hint = "Plug in the receiver, turn on Bluetooth or use the cable. The list updates by itself.";
            return empty("No devices found", hint, theme).child(search());
        }
        self.dashboard(snapshot, theme, cx)
    }
}

fn heading(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id("heading")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(text.clone())
        .truncate()
        .text_size(px(28.))
        .line_height(px(39.)) // truncation clips descenders below this
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn muted(text: impl Into<SharedString>, theme: Theme) -> Div {
    div().text_color(theme.text_muted).child(text.into())
}

fn empty(title: &'static str, hint: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(130.))
        .child(icon("device.svg", 44., theme.text_muted))
        .child(heading(title).mt(px(14.)))
        .child(muted(hint, theme).max_w(px(380.)).text_center().mb(px(20.)))
}

/// Windows moves, snaps and closes the window from these areas by itself.
fn window_buttons(window: &Window, theme: Theme) -> Div {
    let close = gpui::rgb(0xC42B1C);
    let button = |id, glyph, area| {
        let is_close = area == WindowControlArea::Close;
        div()
            .id(id)
            .group(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(46.))
            .h(px(32.))
            .window_control_area(area)
            .hover(move |s| if is_close { s.bg(close) } else { s.bg(theme.surface_hover) })
            .child(
                icon(glyph, 20., theme.text)
                    .when(is_close, |s| s.group_hover(id, |s| s.text_color(gpui::white()))),
            )
    };
    let resize = if window.is_maximized() { "window-restore.svg" } else { "window-max.svg" };
    div()
        .flex()
        .flex_none()
        .h(px(36.))
        .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
        .child(button("minimize", "window-min.svg", WindowControlArea::Min))
        .child(button("maximize", resize, WindowControlArea::Max))
        .child(button("close", "window-close.svg", WindowControlArea::Close))
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        div()
            .id("window")
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| {
                if this.desk.name.is_some() {
                    this.stop_naming(window, cx);
                } else {
                    this.show(Page::Dashboard, cx);
                }
            }))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(self.font.clone())
            .text_size(px(14.))
            .line_height(px(20.))
            .child(self.sidebar(theme, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_col()
                    .when(OWN_TITLE_BAR, |s| s.child(window_buttons(window, theme)))
                    .child(
                        div()
                            .id("page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pl(px(20.))
                            .pr(px(28.))
                            .pb(px(12.))
                            .when(!OWN_TITLE_BAR, |s| s.pt(px(12.)))
                            .child(self.content(theme, cx)),
                    ),
            )
    }
}

fn main() {
    gpui_platform::application().with_assets(assets::Assets).run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("tab", FocusNext, None),
            KeyBinding::new("shift-tab", FocusPrevious, None),
            KeyBinding::new("escape", Back, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(820.), px(480.))),
            titlebar: Some(TitlebarOptions {
                title: Some(APP_NAME.into()),
                appears_transparent: OWN_TITLE_BAR,
                ..Default::default()
            }),
            // Linux finds the icon of the window by this name, see `assets/linux`.
            app_id: Some(APP_ID.into()),
            ..Default::default()
        };
        let window = cx.open_window(options, |window, cx| cx.new(|cx| Main::new(window, cx)));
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
