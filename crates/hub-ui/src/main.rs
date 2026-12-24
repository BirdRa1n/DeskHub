//! The window. Runs only while open, shows what the agent knows and holds no business logic.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod chart;
mod computer_page;
mod curve;
mod desk_page;
mod device_page;
mod fans_page;
mod guide;
mod lighting_page;
mod motion;
mod settings_page;
mod stage;
mod text_field;
mod theme;
mod theme_row;
mod tray_panel;
mod update_section;
mod widgets;
mod windows;
mod wording;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnimationExt, App, Bounds, BoxShadow, Context, Div, FocusHandle, FontWeight, KeyBinding,
    MouseButton, MouseDownEvent, Pixels, Role, ScrollHandle, SharedString, Size, Stateful, Window,
    WindowAppearance, WindowControlArea, actions, div, linear_color_stop, linear_gradient, point,
    prelude::*, px,
};
use hub_core::{
    AlertRule, Design, DeviceKind, DeviceState, Level, Link, Sample, Settings, Snapshot, Status,
    branding::APP_NAME, say,
};
use hub_ipc::{Request, Response};
use jiff::Zoned;

use chart::Range;
use computer_page::Computer;
use desk_page::DeskEditor;
use fans_page::FanEditor;
use guide::Guide;
use lighting_page::LightEditor;
use motion::{Arrival, Look, Motion, between, blend, spring};
use settings_page::SettingsEditor;
use theme::{Paint, Theme};
use update_section::downloading;
use widgets::{
    Spot, button, caption, card, chip, control, drawing, drawing_of, focus_ring, glide, icon, ink,
    level_bar, level_color, level_now, lifted, logo, mark, percent, small, touch,
};

actions!(hub, [FocusNext, FocusPrevious, Back]);

/// The window draws its own title bar, with the buttons of Windows.
const OWN_TITLE_BAR: bool = cfg!(windows);
/// The content fills the window, and the buttons of the system are over it.
const MAC: bool = cfg!(target_os = "macos");
/// Linux keeps the title bar of the system.
const HIDDEN_TITLE_BAR: bool = OWN_TITLE_BAR || MAC;
/// The agent has no icon beside the clock elsewhere yet.
const HAS_TRAY: bool = cfg!(windows);
const RECONNECT: Duration = Duration::from_secs(2);

const SIDEBAR: f32 = 232.;
/// Around the sidebar.
const INSET: f32 = 10.;
/// The button that hides and shows the sidebar.
const TOGGLE: f32 = 28.;
/// Of the page.
/// The widest a page gets. Longer lines and larger pictures do not help anybody.
const WIDEST_PAGE: f32 = 1320.;
const PAGE_LEFT: f32 = 24.;
/// The three buttons of macOS, from the left, and where they end.
const LIGHTS: f32 = 22.;
const LIGHTS_END: f32 = LIGHTS + 62.;
/// Of the same, from the top: level with the title in Panel and with the pages in Stage.
const LIGHTS_TOP: [f32; 2] = [27., 18.];

enum Agent {
    Connecting,
    Connected(Box<Snapshot>),
    Failed(SharedString),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    Dashboard,
    Desk,
    Computer,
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
    Accent,
}

struct Main {
    agent: Agent,
    /// Both are kept while the agent does not answer.
    paint: Paint,
    design: Design,
    page: Page,
    /// How much of the sidebar is shown, from 0 to 1.
    sidebar: Motion,
    arrival: Arrival<Page>,
    /// `None` until the agent has told the choice, so that the window does not open with a change.
    look: Option<Look>,
    /// The button went down where the title bar would be.
    grabbed: bool,
    /// Of the window, for what depends on its width.
    size: Size<Pixels>,
    appearance: WindowAppearance,
    /// The window is in front.
    active: bool,
    /// `None` until the user chooses one.
    tab: Option<Tab>,
    /// The device that was open last, which the Stage opens again.
    last: Option<String>,
    film: ScrollHandle,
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
    sliders: [Rc<Cell<Bounds<Pixels>>>; 6],

    lights: LightEditor,
    desk: DeskEditor,
    fans: FanEditor,
    computer: Computer,
    settings: SettingsEditor,
    guide: Guide,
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
        let font = system_font(cx);
        Self {
            agent: Agent::Connecting,
            paint: Paint::new(&Settings::default(), window.appearance()),
            design: Design::default(),
            page: Page::Dashboard,
            sidebar: Motion::at(1.),
            arrival: Arrival::default(),
            look: None,
            grabbed: false,
            size: window.viewport_size(),
            appearance: window.appearance(),
            active: true,
            tab: None,
            last: None,
            film: ScrollHandle::new(),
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
            computer: Computer::default(),
            settings: SettingsEditor::default(),
            guide: Guide::default(),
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
                    Ok(Response::Snapshot { revision, mut snapshot }) => {
                        after = Some(revision);
                        wording::receive(&mut snapshot);
                        Agent::Connected(snapshot)
                    }
                    Ok(Response::Error(error)) => Agent::Failed(error.into()),
                    Ok(other) => Agent::Failed(say!(["Unexpected answer: {other:?}", "Resposta inesperada: {other:?}", "Respuesta inesperada: {other:?}", "Unerwartete Antwort: {other:?}"]).into()),
                    Err(error) => {
                        eprintln!("{error:#}");
                        let hint = say!(["Start {APP_NAME} again. This window reconnects alone.", "Inicie o {APP_NAME} de novo. Esta janela se reconecta sozinha.", "Inicia {APP_NAME} de nuevo. Esta ventana se reconecta sola.", "Starten Sie {APP_NAME} erneut. Dieses Fenster verbindet sich von selbst wieder."]);
                        Agent::Failed(hint.into())
                    }
                };
                let failed = matches!(agent, Agent::Failed(_));
                let updated = this.update(cx, |this, cx| {
                    this.agent = agent;
                    this.settle();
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
        if let Page::Device(id) = &self.page {
            self.last = Some(id.clone());
        }
        if self.on_usb() {
            self.tab = None; // begins with its lights, whatever was open for another device
        }
        self.settle();
        if self.page == Page::Settings {
            self.load_startup(cx);
            // Its card has an edge and a margin.
            let width = self.page_width() - 40.;
            if let Some(palette) = self.snapshot().map(|s| s.settings.palette) {
                self.settings.themes.show(palette, width);
            }
        }
        if self.page == Page::Computer {
            self.follow_computer(cx);
        }
        self.close_fan();
        if self.page == Page::Fans {
            self.settle_fan();
            self.follow_fans(cx);
        }
        self.lights.reset();
        self.desk.reset();
        self.settings.languages = None;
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

    /// The open device is connected by USB.
    fn on_usb(&self) -> bool {
        self.opened().is_some_and(|d| d.link == Link::Usb)
    }

    fn sidebar(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let spot = Spot::default();
        let item = |id: String, label: SharedString, glyph, selected: bool| {
            let ground = if selected { theme.accent } else { theme.sidebar };
            let tint = theme.tint();
            control(id, label.clone(), theme)
                .aria_selected(selected)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(px(9.))
                .border_color(gpui::transparent_black())
                .bg(gpui::transparent_black())
                .focus_visible(move |s| focus_ring(theme)(s).bg(ground))
                .when(selected, |s| s.font_weight(FontWeight::SEMIBOLD))
                .child(touch(!selected, 8., theme))
                .when(selected, |s| s.child(mark(spot.clone())))
                .child(icon(glyph, 18., tint).with_spring(
                    "tint",
                    spring(selected),
                    move |s, share| s.text_color(blend(tint, theme.on_accent, share)),
                ))
                .child(div().flex_1().truncate().child(ink(label, theme.text, selected, theme)))
        };
        let current = self.opened().map(|d| d.id.as_str());
        let on_desk = self.page == Page::Desk;
        let on_settings = self.page == Page::Settings;
        let on_fans = self.page == Page::Fans;
        let on_computer = self.page == Page::Computer;
        let on_dashboard =
            current.is_none() && !on_computer && !on_desk && !on_fans && !on_settings;
        let dashboard = item(
            "nav".into(),
            say!("Dashboard", "Visão geral", "Resumen", "Übersicht").into(),
            "dashboard.svg",
            on_dashboard,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.show(Page::Dashboard, cx);
        }));
        let desk = item(
            "nav-desk".into(),
            say!("Desk", "Mesa", "Escritorio", "Schreibtisch").into(),
            "desk.svg",
            on_desk,
        )
        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Desk, cx)));
        let computer = item(
            "nav-computer".into(),
            say!("Computer", "Computador", "Computadora", "Computer").into(),
            "display.svg",
            on_computer,
        )
        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Computer, cx)));
        let fans = item(
            "nav-fans".into(),
            say!("Fans", "Ventoinhas", "Ventiladores", "Lüfter").into(),
            "fan.svg",
            on_fans,
        )
        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Fans, cx)));
        let settings = item(
            "nav-settings".into(),
            say!("Settings", "Configurações", "Ajustes", "Einstellungen").into(),
            "settings.svg",
            on_settings,
        )
        .when(self.has_update(), |s| {
            s.child(div().flex_none().text_size(px(13.)).child(say!(
                "Update",
                "Atualizar",
                "Actualizar",
                "Update"
            )))
        })
        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Settings, cx)));
        let mut devices = Vec::new();
        for device in self.devices() {
            let id = device.id.clone();
            let label = SharedString::from(device.name.clone());
            let selected = current == Some(device.id.as_str());
            devices.push(
                item(format!("nav-{id}"), label, assets::icon(device.kind), selected)
                    .children(level_now(device).map(|level| {
                        let usb = device.link == Link::Usb;
                        let color = level_color(device, theme.text_muted, theme);
                        div()
                            .flex_none()
                            .when(device.is_low(), |s| s.font_weight(FontWeight::BOLD))
                            .text_right()
                            .child(ink(level, color, selected, theme))
                            // Below the level, as the name needs the room beside it.
                            .when(usb, |s| {
                                let usb = div().text_size(px(10.)).line_height(px(11.)).child(ink(
                                    "USB",
                                    theme.text_muted,
                                    selected,
                                    theme,
                                ));
                                s.line_height(px(15.)).child(usb)
                            })
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show(Page::Device(id.clone()), cx);
                    })),
            );
        }
        // On macOS the buttons of the window are here.
        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TOGGLE))
            .mb(px(12.))
            .gap(px(9.))
            .pl(px(6.))
            .text_size(px(15.))
            .font_weight(FontWeight::BOLD)
            .when(OWN_TITLE_BAR, |s| s.window_control_area(WindowControlArea::Drag))
            .when(!MAC, |s| s.child(logo(24., theme)).child(APP_NAME));
        let shadow = BoxShadow {
            color: gpui::black().opacity(0.12),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        };
        // It leaves to the left as a whole, with its shadow.
        let hidden = (1. - self.sidebar.value()) * (SIDEBAR + INSET + 24.);
        div()
            .absolute()
            .top(px(INSET))
            .bottom(px(INSET))
            .left(px(INSET - hidden))
            .flex()
            .flex_col()
            .w(px(SIDEBAR))
            .p(px(10.))
            .rounded(px(16.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .shadow(vec![shadow])
            .child(glide("sidebar-chosen", format!("{:?}", self.page), spot, 9., theme.vivid()))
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
                    .child(computer)
                    .child(fans)
                    .when(!devices.is_empty(), |s| {
                        s.child(
                            div()
                                .flex_none()
                                .pt(px(16.))
                                .pb(px(6.))
                                .px(px(10.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_muted)
                                .child(say!("Devices", "Dispositivos", "Dispositivos", "Geräte")),
                        )
                    })
                    .children(devices),
            )
            .child(settings.mt(px(8.)))
    }

    /// Where the button for the sidebar is while that is hidden, from the left and from the top.
    fn toggle_alone(&self, window: &Window) -> (f32, f32) {
        match () {
            // In the row of the buttons of the window.
            () if OWN_TITLE_BAR => (INSET, 4.),
            () if MAC && !window.is_fullscreen() => (LIGHTS_END + 12., 21.),
            () => (18., 21.),
        }
    }

    /// One button for both states. It goes along with the edge of the sidebar.
    fn sidebar_button(
        &self,
        alone: (f32, f32),
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.sidebar.value();
        let label = if self.sidebar.end() == 1. {
            say!(
                "Hide sidebar",
                "Ocultar barra lateral",
                "Ocultar barra lateral",
                "Seitenleiste ausblenden"
            )
        } else {
            say!(
                "Show sidebar",
                "Mostrar barra lateral",
                "Mostrar barra lateral",
                "Seitenleiste einblenden"
            )
        };
        let ground = match open {
            1. => theme.sidebar,
            // Over the edge between both.
            _ => gpui::transparent_black(),
        };
        control("toggle-sidebar", label.into(), theme)
            .absolute()
            .left(px(between(alone.0, INSET + SIDEBAR - 11. - TOGGLE, open)))
            .top(px(between(alone.1, INSET + 11., open)))
            // Else a click could move the window.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .size(px(TOGGLE))
            .rounded(px(7.))
            .border_color(gpui::transparent_black())
            .bg(ground)
            .child(touch(true, 7., theme))
            .child(icon("sidebar.svg", 20., theme.text_muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar.go(1. - this.sidebar.end(), Instant::now());
                cx.notify();
            }))
    }

    fn has_update(&self) -> bool {
        self.snapshot().is_some_and(|s| s.update.found.is_some())
    }

    /// The width that a page has for its content.
    fn page_width(&self) -> f32 {
        let sidebar = (SIDEBAR + INSET) * self.sidebar.value();
        (f32::from(self.size.width) - sidebar - 56.).min(WIDEST_PAGE)
    }

    /// On a very wide screen a page stays together in the middle: the room on each side of it.
    fn page_margin(&self) -> f32 {
        let sidebar = (SIDEBAR + INSET) * self.sidebar.value();
        let free = f32::from(self.size.width) - sidebar - 56. - self.page_width();
        free.max(0.) / 2.
    }

    fn dashboard(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let now = Zoned::now();
        // The most urgent one gets the most room.
        let first = most_urgent(&snapshot.devices);
        let mut groups = [Vec::new(), Vec::new()];
        for device in &snapshot.devices {
            let rows = match () {
                () if first.is_some_and(|first| first.id == device.id) => continue,
                () if device.needs_attention() => &mut groups[0],
                () => &mut groups[1],
            };
            rows.push(self.device_card(device, snapshot, &now, theme, cx));
        }
        let titles = [
            say!(
                "Also needs attention",
                "Também precisam de atenção",
                "También necesitan atención",
                "Braucht ebenfalls Aufmerksamkeit"
            ),
            say!("Devices", "Dispositivos", "Dispositivos", "Geräte"),
        ];
        let columns = match self.page_width() {
            width if width > 1080. => 4,
            width if width > 740. => 3,
            _ => 2,
        };
        div()
            .flex()
            .flex_col()
            .child(match first {
                Some(device) => self.hero(device, &now, theme, cx).into_any_element(),
                None => muted(wording::overview(snapshot), theme).into_any_element(),
            })
            .child(self.overview(snapshot, theme, cx))
            .children(titles.into_iter().zip(groups).filter(|(_, rows)| !rows.is_empty()).map(
                |(title, rows)| {
                    let grid = div().grid().grid_cols(columns).gap(px(14.)).children(rows);
                    div().child(caption(title, theme)).child(grid)
                },
            ))
    }

    /// A device that needs the user.
    fn hero(
        &self,
        device: &DeviceState,
        now: &Zoned,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = wording::attention(device).unwrap_or_default();
        let summary = wording::summary(device, now);
        let id = device.id.clone();
        let art =
            Theme { device_body: theme.warning_subtle, text_muted: theme.on_warning, ..theme };
        control("hero", format!("{title}, {summary}").into(), theme)
            .flex()
            .flex_none()
            .items_center()
            .h(px(168.))
            .mt(px(16.))
            .pl(px(26.))
            .pr(px(34.))
            .rounded(px(18.))
            .border_color(theme.warning_subtle)
            .bg(linear_gradient(
                100.,
                linear_color_stop(theme.warning_subtle, 0.4),
                linear_color_stop(blend(theme.warning_subtle, theme.warning_strong, 0.3), 1.),
            ))
            .when(!theme.is_stage(), |s| s.shadow(lifted()))
            .text_color(theme.on_warning)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_col()
                    .py(px(22.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(div().truncate().child(summary))
                    .child(div().flex_1())
                    .children(device.level.filter(|_| device.is_low()).map(|level| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .child(div().w(px(240.)).child(level_bar(device, theme).h(px(10.))))
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .line_height(px(28.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(percent(level.percent)),
                            )
                    })),
            )
            .child(drawing(device, 206., 140., art))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show(Page::Device(id.clone()), cx);
            }))
    }

    /// The state of everything in a few numbers, which lead to their pages.
    fn overview(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let devices = &snapshot.devices;
        let there = devices.iter().filter(|d| d.status != Status::Disconnected).count();
        let lowest = devices.iter().filter(|d| d.has_battery() && !d.is_on_cable());
        let lowest = lowest.filter_map(|d| Some((d.level?.percent, d))).min_by_key(|(p, _)| *p);
        let mut tiles = vec![(
            "device.svg",
            say!(["{} of {}", "{} de {}", "{} de {}", "{} von {}"], there, devices.len()),
            SharedString::from(say!(
                "Devices connected",
                "Dispositivos conectados",
                "Dispositivos conectados",
                "Geräte verbunden"
            )),
            Page::Dashboard,
        )];
        tiles.extend(lowest.map(|(percent, device)| {
            let hint = say!(
                [
                    "Lowest battery: {}",
                    "Menor bateria: {}",
                    "Batería más baja: {}",
                    "Niedrigster Akku: {}"
                ],
                device.name
            );
            ("bolt.svg", format!("{percent}%"), hint.into(), Page::Device(device.id.clone()))
        }));
        tiles.extend(wording::lights_now(&snapshot.desk, devices).map(|now| {
            (
                "sun.svg",
                now,
                say!("Lights now", "Luzes agora", "Luces ahora", "Licht jetzt").into(),
                Page::Desk,
            )
        }));
        div().flex().gap(px(14.)).mt(px(16.)).children(tiles.into_iter().map(
            |(glyph, value, hint, page)| {
                let leads = page != Page::Dashboard;
                let tile = card(theme)
                    .id(glyph)
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(14.))
                    .p(px(14.))
                    .child(chip(glyph, 42., theme))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(20.))
                                    .line_height(px(26.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(value.clone()),
                            )
                            .child(small(hint.clone(), theme).truncate()),
                    );
                tile.when(leads, |s| {
                    s.role(Role::Button)
                        .aria_label(format!("{hint}, {value}"))
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .focus_visible(focus_ring(theme))
                        .child(touch(true, 15., theme))
                        .on_click(cx.listener(move |this, _, _, cx| this.show(page.clone(), cx)))
                })
            },
        ))
    }

    /// A device with its picture. One with lights shows them, as they are at the moment.
    fn device_card(
        &self,
        device: &DeviceState,
        snapshot: &Snapshot,
        now: &Zoned,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let summary = wording::summary(device, now);
        let level = wording::level(device);
        let label = match &level {
            Some(level) => format!("{}, {level}, {summary}", device.name),
            None => format!("{}, {summary}", device.name),
        };
        let id = device.id.clone();
        let alert = device.needs_attention();
        let lit = device.lights.as_ref().and_then(|lights| match snapshot.desk.shared {
            Some(shared) => Some(lights.nearest(shared)),
            None => lights.lighting,
        });
        let (ground, art, leds) = match lit {
            Some(lighting) => {
                let dark = theme.unlit();
                let path = snapshot.desk.path(&device.id, &snapshot.devices);
                (theme.map, dark, self.led_dots(device, Some(lighting), path, dark))
            }
            None => (theme.background, theme, Vec::new()),
        };
        let picture = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(118.))
            .rounded(px(11.))
            .bg(ground)
            .child(drawing_of(device.kind, 190., 88., leds, art));
        control(format!("card-{id}"), label.into(), theme)
            .flex()
            .flex_col()
            .min_w_0()
            .p(px(9.))
            .rounded(px(16.))
            .border_color(theme.border)
            .bg(theme.surface)
            .shadow(lifted())
            .child(touch(true, 16., theme))
            .child(picture)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .pt(px(11.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(device.name.clone()),
                    )
                    .children(level_now(device).map(|level| {
                        div()
                            .flex_none()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(level_color(device, theme.text, theme))
                            .child(level)
                    })),
            )
            .child(
                small(summary, theme)
                    .truncate()
                    .px(px(6.))
                    .when(alert, |s| s.text_color(theme.warning)),
            )
            .child(
                div()
                    .px(px(6.))
                    .pt(px(9.))
                    .pb(px(6.))
                    .when(device.level.is_some(), |s| s.child(level_bar(device, theme))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show(Page::Device(id.clone()), cx);
            }))
    }

    fn panel(&self, window: &Window, theme: Theme, cx: &mut Context<Self>) -> Div {
        let open = self.sidebar.value();
        let alone = self.toggle_alone(window);
        // The title makes room for the button that stands alone.
        let room = if OWN_TITLE_BAR { 0. } else { alone.0 + TOGGLE + 12. - PAGE_LEFT };
        let margin = self.page_margin();
        let title = div()
            .flex_none()
            .min_h(px(if OWN_TITLE_BAR { 36. } else { 54. }))
            .pl(px(PAGE_LEFT + (room * (1. - open)).max(margin)))
            .pr(px(32. + margin))
            .when(!OWN_TITLE_BAR, |s| s.pt(px(17.)))
            .children(self.title(theme, cx).map(|title| title.opacity(self.arrival.value())));
        div()
            .relative()
            .flex()
            .size_full()
            .when(open > 0., |s| s.child(self.sidebar(theme, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_col()
                    .ml(px((SIDEBAR + INSET) * open))
                    .child(title_bar(window, theme))
                    .child(title)
                    .child(
                        div()
                            .id("page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pl(px(PAGE_LEFT + margin))
                            .pr(px(32. + margin))
                            .pb(px(24.))
                            .child(self.arriving(self.content(theme, cx))),
                    ),
            )
            // Above the row that moves the window, which would get its clicks.
            .child(self.sidebar_button(alone, theme, cx))
    }

    /// Stays in place while the page scrolls. `None` where the page says what is wrong.
    /// What a page shows comes up a little while it appears. By page, so that nothing in it moves
    /// on from the page before.
    fn arriving(&self, content: Div) -> Stateful<Div> {
        self.entering(content).id(SharedString::from(format!("{:?}", self.page)))
    }

    /// In the Stage a device comes from its side of the film instead.
    fn entering(&self, content: Div) -> Div {
        let share = self.arrival.value();
        let (x, y, opacity) = match self.leaving() {
            Some((_, side)) => (side * self.travel() * (1. - share), 0., stage::fades(share).1),
            None => (0., 8. * (1. - share), share),
        };
        content.when(share < 1., |s| s.relative().left(px(x)).top(px(y)).opacity(opacity))
    }

    fn title(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let Agent::Connected(snapshot) = &self.agent else { return None };
        Some(match &self.page {
            Page::Settings => {
                page_title(say!("Settings", "Configurações", "Ajustes", "Einstellungen"))
            }
            Page::Computer => page_title(say!("Computer", "Computador", "Computadora", "Computer")),
            Page::Fans => page_title(say!("Fans", "Ventoinhas", "Ventiladores", "Lüfter"))
                .children(self.fans_state(theme)),
            _ if let Some(device) = self.opened() => self.device_title(device, theme, cx),
            Page::Desk => page_title(say!("Desk", "Mesa", "Escritorio", "Schreibtisch")),
            _ if snapshot.error.is_some() || snapshot.devices.is_empty() => return None,
            _ => page_title(say!("Dashboard", "Visão geral", "Resumen", "Übersicht"))
                .child(aside(self.read_all(theme, cx))),
        })
    }

    fn read_all(&self, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        control(
            "read-all",
            say!("Read all now", "Ler tudo agora", "Leer todo ahora", "Alle jetzt lesen").into(),
            theme,
        )
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(14.))
        .rounded(px(16.))
        .border_color(theme.border)
        .bg(theme.surface)
        .child(touch(true, 16., theme))
        .child(icon("bolt.svg", 16., theme.tint()))
        .child(say!("Read all now", "Ler tudo agora", "Leer todo ahora", "Alle jetzt lesen"))
        .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)))
    }

    fn content(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let snapshot = match &self.agent {
            Agent::Connecting => return div(),
            Agent::Failed(hint) => {
                return empty(
                    say!(
                        "The background agent is not answering",
                        "O agente em segundo plano não responde",
                        "El agente en segundo plano no responde",
                        "Der Hintergrunddienst antwortet nicht"
                    ),
                    hint.clone(),
                    theme,
                );
            }
            Agent::Connected(snapshot) => snapshot,
        };
        if self.page == Page::Settings {
            return self.settings_page(snapshot, theme, cx);
        }
        if self.page == Page::Computer {
            return self.computer_page(theme);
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
            button(
                "search",
                say!("Search now", "Procurar agora", "Buscar ahora", "Jetzt suchen"),
                theme,
            )
            .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)))
        };
        if let Some(error) = &snapshot.error {
            return empty(
                say!(
                    "Devices could not be listed",
                    "Não foi possível listar os dispositivos",
                    "No se pudieron listar los dispositivos",
                    "Die Geräte konnten nicht aufgelistet werden"
                ),
                error.clone(),
                theme,
            )
            .child(search());
        }
        if snapshot.devices.is_empty() {
            return empty(
                say!(
                    "No devices found",
                    "Nenhum dispositivo encontrado",
                    "No se encontraron dispositivos",
                    "Keine Geräte gefunden"
                ),
                wording::no_devices(),
                theme,
            )
            .child(search());
        }
        self.dashboard(snapshot, theme, cx)
    }
}

fn system_font(cx: &App) -> SharedString {
    let wanted = "Segoe UI Variable";
    let has_font = cx.text_system().all_font_names().iter().any(|name| name == wanted);
    if has_font { wanted } else { ".SystemUIFont" }.into()
}

impl Main {
    /// Puts the buttons of macOS in line with what is beside them.
    fn place_lights(&self, window: &Window) {
        if MAC && let Some(look) = &self.look {
            let [panel, stage] = LIGHTS_TOP;
            let top = between(panel, stage, look.stage());
            // GPUI has this only there.
            #[cfg(target_os = "macos")]
            window.set_traffic_light_position(point(px(LIGHTS), px(top)));
            #[cfg(not(target_os = "macos"))]
            let _ = (window, top);
        }
    }

    /// Behind everything along the top of the window, to move it and for a double click, as the
    /// title bar of macOS is hidden.
    fn grip(&self, cx: &mut Context<Self>) -> Div {
        let end = cx.listener(|this, _, _, _| this.grabbed = false);
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(54.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, _| {
                    this.grabbed = event.click_count == 1;
                    if event.click_count == 2 {
                        window.titlebar_double_click();
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, end)
            .on_mouse_move(cx.listener(|this, _, window, _| {
                if std::mem::take(&mut this.grabbed) {
                    window.start_window_move();
                }
            }))
    }
}

/// The device that needs the user most.
fn most_urgent(devices: &[DeviceState]) -> Option<&DeviceState> {
    devices
        .iter()
        .filter(|d| d.needs_attention())
        .min_by_key(|d| (!d.is_low(), d.level.map(|l| l.percent)))
}

fn heading(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id("heading")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(text.clone())
        .text_size(px(26.))
        .line_height(px(36.)) // truncation clips descenders below this
        .font_weight(FontWeight::BOLD)
        .child(text)
}

/// The heading of a page. What belongs to the whole page is added as a child, on the right.
/// What is beside a title. Without this, a click on it could also move the window.
fn aside(content: impl IntoElement) -> Div {
    div().flex_none().occlude().child(content)
}

fn page_title(text: impl Into<SharedString>) -> Div {
    div().flex().items_center().gap(px(16.)).child(heading(text).flex_1().min_w_0().truncate())
}

fn muted(text: impl Into<SharedString>, theme: Theme) -> Div {
    div().text_color(theme.text_muted).child(text.into())
}

/// Stands for devices where there are none.
fn faint_devices(theme: Theme) -> Div {
    let faint = Theme { device_body: theme.surface, ..theme };
    let art = [(DeviceKind::Mouse, 48.), (DeviceKind::Keyboard, 190.), (DeviceKind::Headset, 84.)];
    let art = art.map(|(kind, width)| drawing_of(kind, width, 90., Vec::new(), faint));
    div().flex().items_center().gap(px(26.)).opacity(0.75).children(art)
}

fn empty(title: &'static str, hint: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(96.))
        .child(faint_devices(theme))
        .child(heading(title).mt(px(30.)))
        .child(muted(hint, theme).max_w(px(400.)).text_center().mt(px(6.)).mb(px(22.)))
}

/// Moves the window where it has no title bar of the system.
fn drag_area() -> Div {
    div().h_full().when(OWN_TITLE_BAR, |s| s.window_control_area(WindowControlArea::Drag))
}

/// A row for the buttons of the window, where it has no title bar of the system.
fn title_bar(window: &Window, theme: Theme) -> Div {
    div().flex().flex_none().when(OWN_TITLE_BAR, |s| {
        s.h(px(36.)).child(drag_area().flex_1()).child(window_buttons(window, theme))
    })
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
            .hover(move |s| if is_close { s.bg(close) } else { s.bg(theme.fill) })
            .child(
                icon(glyph, 20., theme.text)
                    .when(is_close, |s| s.group_hover(id, |s| s.text_color(gpui::white()))),
            )
    };
    let resize = if window.is_maximized() { "window-restore.svg" } else { "window-max.svg" };
    div()
        .flex()
        .flex_none()
        .child(button("minimize", "window-min.svg", WindowControlArea::Min))
        .child(button("maximize", resize, WindowControlArea::Max))
        .child(button("close", "window-close.svg", WindowControlArea::Close))
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(settings) = self.snapshot().map(|s| s.settings) {
            self.paint = Paint::new(&settings, window.appearance());
            self.design = settings.design;
        }
        (self.size, self.appearance) = (window.viewport_size(), window.appearance());
        let (now, still) = (Instant::now(), cx.reduce_motion());
        let (paint, design) = (self.paint, self.design);
        let mut moves = self.sidebar.step(now, still);
        moves |= self.arrival.step(&self.page, now, still);
        moves |= self.step_fans(now, still);
        moves |= self.step_desk(now, still);
        moves |= self.step_preview();
        moves |= self.settings.themes.step(now, still);
        moves |= self.step_guide(now, still);
        if let Some(lighting) = self.lighting() {
            self.lights.last = lighting;
        }
        if let Some(percent) = self.snapshot().and_then(|s| downloading(&s.update)) {
            self.settings.downloaded = percent;
        }
        if self.look.is_none() && self.snapshot().is_some() {
            self.look = Some(Look::new(paint, design));
            self.place_lights(window);
        }
        if let Some(look) = &mut self.look
            && look.step(paint, design, now, still)
        {
            moves = true;
            self.place_lights(window);
        }
        if moves {
            window.request_animation_frame();
        }
        let (theme, seen) = match &self.look {
            Some(look) => (look.theme(), look.fade()),
            None => (Theme::new(paint, design), 1.),
        };
        self.lights.begin_frame(still);
        let whole = match (&self.agent, theme.design) {
            // Which design was chosen is not known yet.
            (Agent::Connecting, _) => title_bar(window, theme),
            (Agent::Connected(snapshot), _) if let Some(step) = self.guide_step() => {
                self.guide_page(step, snapshot, window, theme, cx)
            }
            (_, Design::Panel) => self.panel(window, theme, cx),
            (_, Design::Stage) => self.stage(window, theme, cx),
        };
        if !moves && self.lights.glows() {
            window.request_animation_frame();
        }
        // After the guide the window itself comes in.
        let share = if self.guide_step().is_none() { self.guide_share() } else { 1. };
        let whole = whole.when(share < 1., |s| s.opacity(share));
        let whole = whole.when(seen < 1., |s| s.opacity(seen).mt(px(10. * (1. - seen))));
        div()
            .id("window")
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                this.settings.languages = None;
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                this.settings.languages = None;
                window.focus_prev(cx);
            }))
            .on_action(cx.listener(|this, _: &Back, window, cx| {
                if this.guide_step().is_some() {
                    this.turn_guide(-1, cx);
                } else if this.desk.name.is_some() {
                    this.stop_naming(window, cx);
                } else if this.settings.languages.take().is_some() {
                    cx.notify();
                } else {
                    this.show(Page::Dashboard, cx);
                }
            }))
            .size_full()
            .bg(theme.backdrop())
            .text_color(theme.text)
            .font_family(self.font.clone())
            .text_size(px(14.))
            .line_height(px(20.))
            .when(MAC, |s| s.child(self.grip(cx)))
            .child(whole)
    }
}

fn main() {
    gpui_platform::application().with_assets(assets::Assets).run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("tab", FocusNext, None),
            KeyBinding::new("shift-tab", FocusPrevious, None),
            KeyBinding::new("escape", Back, None),
        ]);
        // Until the agent tells the choice of the user.
        wording::follow(&Settings::default());
        windows::start(cx);
    });
}
