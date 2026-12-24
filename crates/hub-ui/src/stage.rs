//! The Stage design: one device, or one fan, at a time, filling the window.

use gpui::{
    AnyElement, Context, Div, FontWeight, SharedString, Stateful, TextRun, Transformation, Window,
    div, percentage, prelude::*, px,
};
use hub_core::{Design, DeviceState, Lighting, Lights, Snapshot, branding::APP_NAME, say};
use jiff::Zoned;

use crate::device_page::{life_rows, percent_text};
use crate::lighting_page::{effect_index, is_available};
use crate::theme::Theme;
use crate::widgets::{
    Spot, button, choices, control, drawing_of, focus_ring, glide, group, icon, ink, inked,
    level_color, level_now, mark, notices, option, room, settings_row, small, touch,
};
use crate::{
    Agent, Main, Page, Tab, assets, drag_area, heading, most_urgent, muted, window_buttons, wording,
};

/// The width of what is on the right: numbers and choices.
const COLUMN: f32 = 320.;
/// Between the content and the edges of the window, and between its two parts.
pub const EDGE: f32 = 44.;
/// Between the parts on the right.
pub const GAP: f32 = 11.;
/// The width of the three buttons of the window.
const WINDOW_BUTTONS: f32 = 138.;
/// On a very wide screen everything stays together in the middle.
const WIDEST: f32 = 1440.;
const SMALLEST_TITLE: f32 = 36.;

/// One screen of the design.
pub struct Scene {
    pub title: SharedString,
    /// On the right of the title, with its width.
    pub beside: Option<(f32, AnyElement)>,
    pub body: Div,
    /// What else there is to look at, along the bottom.
    pub film: Option<Div>,
}

/// The device to open: the last one while it is there, else the one that needs the user most.
fn pick<'a>(devices: &'a [DeviceState], last: Option<&str>) -> Option<&'a DeviceState> {
    let last = devices.iter().find(|d| Some(d.id.as_str()) == last);
    last.or_else(|| most_urgent(devices)).or(devices.first())
}

/// The device so many steps further, in a circle.
fn beside<'a>(devices: &'a [DeviceState], from: &str, by: isize) -> Option<&'a DeviceState> {
    let at = devices.iter().position(|d| d.id == from)?;
    devices.get((at as isize + by).rem_euclid(devices.len() as isize) as usize)
}

/// The size at which a title fills its room. `width` is the one it has at size 1.
fn fit(width: f32, room: f32, largest: f32) -> f32 {
    (room / width).clamp(SMALLEST_TITLE, largest)
}

/// A slider in a column.
pub fn column_row(label: &'static str, slider: Stateful<Div>, value: Div) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().flex_none().w(px(74.)).font_weight(FontWeight::SEMIBOLD).child(label))
        .child(slider.w_auto().flex_1().min_w_0())
        .child(value)
}

/// The number of a scene.
pub fn big(text: impl IntoElement) -> Div {
    div().text_size(px(72.)).line_height(px(76.)).font_weight(FontWeight::BOLD).child(text)
}

/// The level of a device and what it means.
fn headline(device: &DeviceState, now: &Zoned, theme: Theme) -> Div {
    let summary = if device.has_battery() {
        wording::summary(device, now)
    } else {
        format!("{}, {}", wording::kind(device.kind), wording::link(device.link))
    };
    div()
        .children(
            level_now(device)
                .map(|level| big(level).text_color(level_color(device, theme.quiet_accent, theme))),
        )
        .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(summary))
}

/// Below the title. It scrolls where the window is too low.
fn scene_body(id: SharedString, side: f32, content: impl IntoElement) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(side))
        .pt(px(8.))
        .pb(px(16.))
        .child(content)
}

/// How visible the device before and the new one are. Two names on top of each other cannot be
/// read, so the first one is almost gone when the second one appears.
pub fn fades(share: f32) -> (f32, f32) {
    ((1. - share / 0.45).max(0.), ((share - 0.3) / 0.7).max(0.))
}

/// Whether a device comes from the right, 1, or from the left, -1. After the last one of the film
/// the first one is next.
fn side(ids: &[&str], from: &str, to: &str) -> Option<f32> {
    let at = |id| ids.iter().position(|i| *i == id);
    let (from, to, last) = (at(from)?, at(to)?, ids.len() - 1);
    let around = last > 1 && from.abs_diff(to) == last;
    Some(if (to > from) != around { 1. } else { -1. })
}

/// What a scene is about on the left, its numbers and choices on the right, or below where the
/// left part would get narrower than `least`.
pub fn halves(left: impl IntoElement, least: f32, column: Div) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(EDGE))
        .child(div().flex_1().min_w(px(least)).child(left))
        .child(column.flex().flex_none().flex_col().gap(px(GAP)).w(px(COLUMN)))
}

/// For a picture of the film that is on the ground which `film` draws.
pub fn gliding(cell: Stateful<Div>, selected: bool, spot: &Spot, theme: Theme) -> Stateful<Div> {
    let ground = if selected { theme.accent } else { theme.background };
    cell.bg(gpui::transparent_black())
        .focus_visible(move |s| focus_ring(theme)(s).bg(ground))
        .when(selected, |s| s.child(mark(spot.clone())))
}

/// One picture of the film.
pub fn cell(id: String, label: String, selected: bool, theme: Theme) -> Stateful<Div> {
    let (ground, ink) =
        if selected { (theme.accent, theme.on_accent) } else { (theme.background, theme.text) };
    control(id, label.into(), theme)
        .aria_selected(selected)
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .min_w(px(136.))
        .max_w(px(210.))
        .h(px(92.))
        .px(px(10.))
        .rounded(px(14.))
        .border_color(gpui::transparent_black())
        .bg(ground)
        .text_color(ink)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(touch(!selected, 14., theme))
}

impl Main {
    /// Opens a device where the design has no list of them.
    pub fn settle(&mut self) {
        let Some(snapshot) = self.snapshot() else { return };
        let wanted = match &self.page {
            Page::Device(id) => Some(id.as_str()),
            Page::Dashboard => self.last.as_deref(),
            _ => return,
        };
        if snapshot.settings.design != hub_core::Design::Stage {
            return;
        }
        let Some(device) = pick(&snapshot.devices, wanted) else { return };
        let id = device.id.clone();
        if let Some(at) = snapshot.devices.iter().position(|d| d.id == id) {
            self.film.scroll_to_item(at);
        }
        self.last = Some(id.clone());
        self.page = Page::Device(id);
    }

    /// Room for what is on the left of a scene.
    pub fn stage_room(&self) -> (f32, f32) {
        let (width, height) = (self.stage_width(), f32::from(self.size.height));
        (width - COLUMN - EDGE * 3., (height - 316.).clamp(200., 640.))
    }

    fn stage_width(&self) -> f32 {
        f32::from(self.size.width).min(WIDEST)
    }

    /// Between the content and the edge of the window.
    fn side(&self) -> f32 {
        (f32::from(self.size.width) - self.stage_width()) / 2. + EDGE
    }

    pub fn stage(&self, window: &Window, theme: Theme, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top_bar(window, theme, cx))
            .child(self.stage_page(window, theme, cx).flex_1().min_h_0())
    }

    fn top_bar(&self, window: &Window, theme: Theme, cx: &mut Context<Self>) -> Div {
        let on_devices = matches!(self.page, Page::Dashboard | Page::Device(_));
        let settings = if self.has_update() {
            say!(
                "Settings, update",
                "Configurações, atualização",
                "Ajustes, actualización",
                "Einstellungen, Update"
            )
        } else {
            say!("Settings", "Configurações", "Ajustes", "Einstellungen")
        };
        let pages = [
            (
                say!("Devices", "Dispositivos", "Dispositivos", "Geräte"),
                Page::Dashboard,
                on_devices,
            ),
            (
                say!("Desk", "Mesa", "Escritorio", "Schreibtisch"),
                Page::Desk,
                self.page == Page::Desk,
            ),
            (
                say!("Computer", "Computador", "Computadora", "Computer"),
                Page::Computer,
                self.page == Page::Computer,
            ),
            (
                say!("Fans", "Ventoinhas", "Ventiladores", "Lüfter"),
                Page::Fans,
                self.page == Page::Fans,
            ),
            (settings, Page::Settings, self.page == Page::Settings),
        ];
        let spot = Spot::default();
        let chosen = pages.iter().position(|(_, _, selected)| *selected).unwrap_or_default();
        let pages = pages.map(|(label, page, selected)| {
            let ground = if selected { theme.accent } else { theme.background };
            control(label, label.into(), theme)
                .aria_selected(selected)
                .flex()
                .flex_none()
                .items_center()
                .h(px(32.))
                .px(px(14.))
                .rounded(px(16.))
                .border_color(gpui::transparent_black())
                .font_weight(FontWeight::SEMIBOLD)
                .bg(gpui::transparent_black())
                .focus_visible(move |s| focus_ring(theme)(s).bg(ground))
                .when(selected, |s| s.child(mark(spot.clone())))
                .child(touch(!selected, 16., theme))
                .child(ink(label, theme.text, selected, theme))
                .on_click(cx.listener(move |this, _, _, cx| this.show(page.clone(), cx)))
        });
        let name = drag_area().flex().flex_1().items_center().font_weight(FontWeight::SEMIBOLD);
        // On macOS the buttons of the window are here.
        let name = name.when(!crate::MAC, |s| s.child(APP_NAME));
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(52.))
            .pl(px(self.side()))
            .when(!crate::OWN_TITLE_BAR, |s| s.pr(px(self.side())))
            .child(name)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(4.))
                    .occlude()
                    .child(glide("top-chosen", chosen.to_string(), spot, 16., theme.vivid()))
                    .children(pages),
            )
            .when(crate::OWN_TITLE_BAR, |s| {
                // The buttons touch the top edge, as in every other window. In a wide one the pages
                // end where the content ends.
                let gap = (self.side() - WINDOW_BUTTONS).max(16.);
                s.child(window_buttons(window, theme).h_full().items_start().ml(px(gap)))
            })
    }

    fn stage_page(&self, window: &Window, theme: Theme, cx: &mut Context<Self>) -> Div {
        let snapshot = match &self.agent {
            Agent::Connecting => return div(),
            Agent::Failed(hint) => {
                return statement(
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
        match &self.page {
            Page::Settings => {
                let body = self.settings_page(snapshot, theme, cx);
                let title = say!("Settings", "Configurações", "Ajustes", "Einstellungen").into();
                return self.scene(Scene { title, beside: None, body, film: None }, window, theme);
            }
            Page::Computer => return self.scene(self.computer_scene(theme), window, theme),
            Page::Fans => return self.scene(self.fan_scene(theme, cx), window, theme),
            Page::Desk => {
                return match self.desk_scene(snapshot, theme, cx) {
                    Some(scene) => self.scene(scene, window, theme),
                    None => {
                        let hint = say!(
                            "Devices whose lights this app can control appear here.",
                            "Os dispositivos com luzes que este app controla aparecem aqui.",
                            "Aquí aparecen los dispositivos cuyas luces puede controlar esta aplicación.",
                            "Hier erscheinen Geräte, deren Beleuchtung diese App steuern kann."
                        );
                        statement(
                            say!(
                                "No lights to place",
                                "Nenhuma luz para posicionar",
                                "No hay luces que colocar",
                                "Keine Beleuchtung zum Anordnen"
                            ),
                            hint,
                            theme,
                        )
                    }
                };
            }
            Page::Dashboard | Page::Device(_) => {}
        }
        if let Some(device) = self.opened() {
            return self.scene(self.device_scene(device, snapshot, theme, cx), window, theme);
        }
        let search = button(
            "search",
            say!("Search now", "Procurar agora", "Buscar ahora", "Jetzt suchen"),
            theme,
        )
        .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)));
        match &snapshot.error {
            Some(error) => statement(
                say!(
                    "Devices could not be listed",
                    "Não foi possível listar os dispositivos",
                    "No se pudieron listar los dispositivos",
                    "Die Geräte konnten nicht aufgelistet werden"
                ),
                error.clone(),
                theme,
            ),
            None => statement(
                say!(
                    "No devices found",
                    "Nenhum dispositivo encontrado",
                    "No se encontraron dispositivos",
                    "Keine Geräte gefunden"
                ),
                wording::no_devices(),
                theme,
            ),
        }
        .child(div().flex().mt(px(20.)).child(search))
    }

    fn scene(&self, scene: Scene, window: &Window, theme: Theme) -> Div {
        let Scene { title, beside, body, film } = scene;
        let taken = beside.as_ref().map_or(0., |(width, _)| width + EDGE);
        let heading =
            self.big_title(title.clone(), taken, window, theme)
                .children(beside.map(|(width, e)| {
                    div().flex().flex_none().justify_end().w(px(width)).child(e)
                }));
        // By title, so that another device begins at its top.
        let body = scene_body(title, self.side(), self.arriving(body));
        let main = div().flex().flex_col().size_full().child(self.entering(heading)).child(body);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(self.left_device(window, theme))
                    .child(main)
                    // A click on a control that still moves could send another effect to a device.
                    .when(self.leaving().is_some() && self.arrival.value() < 0.95, |s| {
                        s.child(div().absolute().inset_0().occlude())
                    }),
            )
            .children(film)
    }

    fn big_title(&self, title: SharedString, taken: f32, window: &Window, theme: Theme) -> Div {
        let room = self.stage_width() - EDGE * 2. - taken;
        let run = TextRun {
            len: title.len(),
            font: gpui::font(self.font.clone()).bold(),
            color: theme.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(title.clone(), px(100.), &[run], None);
        let largest = (f32::from(self.size.height) * 0.13).clamp(56., 96.);
        // A little less, as the drawn text is rounded to whole pixels.
        let size = fit(f32::from(line.width) / 100., room - 4., largest);
        div().flex().flex_none().items_center().gap(px(EDGE)).px(px(self.side())).child(
            heading(title)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(size))
                .line_height(px(size * 1.25)),
        )
    }

    /// While another device comes in: the one before, and from which side the new one comes.
    pub fn leaving(&self) -> Option<(&DeviceState, f32)> {
        let (Page::Device(from), Page::Device(to)) = (self.arrival.before()?, &self.page) else {
            return None;
        };
        let devices = &self.snapshot().filter(|_| self.design == Design::Stage)?.devices;
        let ids: Vec<_> = devices.iter().map(|d| d.id.as_str()).collect();
        let side = side(&ids, from, to)?;
        Some((devices.iter().find(|d| d.id == *from)?, side))
    }

    /// How far a device goes while it comes or leaves.
    pub fn travel(&self) -> f32 {
        self.stage_width() * 0.25
    }

    /// The device before goes to the other side. Only its name, its picture and its level, as
    /// nothing in it can be used any more.
    fn left_device(&self, window: &Window, theme: Theme) -> Option<Div> {
        let (device, side) = self.leaving()?;
        let share = self.arrival.value();
        let title = SharedString::from(device.name.clone());
        let taken = if device.lights.is_some() && device.has_battery() { 178. + EDGE } else { 0. };
        let (lit, chart) = self.shows(device);
        let left = if chart {
            div()
        } else {
            let lighting = lit.and_then(|lights| lights.lighting);
            self.lit_picture(device, lit.is_some(), lighting, theme)
        };
        let body = halves(left, 0., div().child(headline(device, &Zoned::now(), theme)));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .left(px(-side * self.travel() * share))
                .right(px(side * self.travel() * share))
                .opacity(fades(share).0)
                .child(self.big_title(title, taken, window, theme))
                .child(scene_body("leaving".into(), self.side(), body)),
        )
    }

    /// The lights that a device shows on this tab, and whether its history is there instead.
    fn shows<'a>(&self, device: &'a DeviceState) -> (Option<&'a Lights>, bool) {
        let both = device.lights.is_some() && device.has_battery();
        let lit = device.lights.as_ref().filter(|_| !both || self.tab() == Tab::Lighting);
        (lit, lit.is_none() && device.level.is_some())
    }

    fn lit_picture(
        &self,
        device: &DeviceState,
        lit: bool,
        lighting: Option<Lighting>,
        theme: Theme,
    ) -> Div {
        let (width, height) = self.stage_room();
        if !lit {
            return spotlight(theme).child(picture(device, width, height, Vec::new(), theme));
        }
        let path = self.snapshot().and_then(|s| s.desk.path(&device.id, &s.devices));
        // An LED without light is dark, whatever the ground is.
        let art = Theme { border: theme.map, ..theme };
        let leds = self.led_dots(device, lighting, path, art);
        // The play button goes below the light, where there is one.
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.))
            .child(spotlight(theme).w_full().child(picture(device, width, height - 44., leds, art)))
    }

    /// A row along the bottom. With `steps` it has a button at each end. `chosen` is for cells
    /// made with `gliding`: which one, and where it is.
    pub fn film(
        &self,
        cells: Vec<impl IntoElement>,
        chosen: Option<(String, Spot)>,
        steps: Option<[Stateful<Div>; 2]>,
        theme: Theme,
    ) -> Div {
        let (back, forth) = steps.map(|[back, forth]| (back, forth)).unzip();
        let edge = if back.is_some() { 16. } else { EDGE };
        // Few pictures stay in the middle.
        let widest = cells.len() as f32 * 216.;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(edge))
            .pt(px(6.))
            .pb(px(16.))
            .children(back)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(widest))
                    .mx_auto()
                    .overflow_hidden()
                    .children(
                        chosen
                            .map(|(key, spot)| glide("film-chosen", key, spot, 14., theme.vivid())),
                    )
                    .child(
                        div()
                            .id("film")
                            .flex()
                            .gap(px(6.))
                            .overflow_x_scroll()
                            .track_scroll(&self.film)
                            .children(cells),
                    ),
            )
            .children(forth)
    }

    fn device_film(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let current = self.opened().map_or("", |d| d.id.as_str());
        let mut cells = Vec::new();
        let spot = Spot::default();
        for device in &snapshot.devices {
            let selected = device.id == current;
            let chosen = Theme { device_body: theme.accent, text_muted: theme.on_accent, ..theme };
            let level = wording::level(device);
            let (id, alert) = (device.id.clone(), device.needs_attention());
            let label = match &level {
                Some(level) => format!("{}, {level}", device.name),
                None => device.name.clone(),
            };
            let (kind, name) = (device.kind, device.name.clone());
            let cell = cell(format!("film-{id}"), label, selected, theme);
            cells.push(
                gliding(cell, selected, &spot, theme)
                    .child(inked(selected, theme, move |s, ink, share| {
                        let art = theme.mix(chosen, share);
                        s.flex()
                            .flex_col()
                            .items_center()
                            .gap(px(1.))
                            .w_full()
                            .child(drawing_of(kind, 80., 38., Vec::new(), art).mb(px(5.)))
                            .child(div().max_w_full().truncate().child(name))
                            .children(level.map(|level| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .when(alert, |s| s.child(icon("warning.svg", 15., ink)))
                                    .child(level)
                            }))
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show(Page::Device(id.clone()), cx);
                    })),
            );
        }
        let step = |id: &'static str, label: &'static str, by: isize| {
            let turn = if by < 0 { 0.5 } else { 0. };
            let to = beside(&snapshot.devices, current, by).map(|d| d.id.clone());
            control(id, label.into(), theme)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(36.))
                .rounded(px(18.))
                .border_color(gpui::transparent_black())
                .bg(theme.fill)
                .child(touch(true, 18., theme))
                .child(
                    icon("next.svg", 18., theme.text)
                        .with_transformation(Transformation::rotate(percentage(turn))),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(id) = to.clone() {
                        this.show(Page::Device(id), cx);
                    }
                }))
        };
        let steps = (cells.len() > 1).then(|| {
            [
                step(
                    "back",
                    say!(
                        "Previous device",
                        "Dispositivo anterior",
                        "Dispositivo anterior",
                        "Vorheriges Gerät"
                    ),
                    -1,
                ),
                step(
                    "forth",
                    say!(
                        "Next device",
                        "Próximo dispositivo",
                        "Dispositivo siguiente",
                        "Nächstes Gerät"
                    ),
                    1,
                ),
            ]
        });
        self.film(cells, Some((current.to_owned(), spot)), steps, theme)
    }

    fn device_scene(
        &self,
        device: &DeviceState,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Scene {
        let now = Zoned::now();
        let both = device.lights.is_some() && device.has_battery();
        let (lit, _) = self.shows(device);
        let notice = Self::battery_notice(device, cx);
        let notice = notice.filter(|_| device.has_battery() || lit.is_none());
        let column = div()
            .child(headline(device, &now, theme))
            .child(notices("battery-notice", notice, theme).gap(GAP));
        let height = self.stage_room().1;
        let (left, column) = match (lit, device.level) {
            (Some(lights), _) => {
                let lighting = self.lighting();
                let moves = lighting.is_some_and(|l| l.effect.is_animated());
                let left = self
                    .lit_picture(device, true, lighting, theme)
                    .when(moves, |s| s.child(self.play_button(theme, cx)));
                let notice = Self::lighting_notice(device, lights, cx);
                let column = column.child(notices("lighting-notice", notice, theme).gap(GAP));
                let column = if snapshot.desk.shared.is_some() {
                    column.child(Self::follows_desk(cx).draw(theme))
                } else {
                    let available = |effect| is_available(effect, device, lights);
                    let alone = option(
                        say!("Leave alone", "Não controlar", "No controlar", "Nicht steuern"),
                        lighting.is_none(),
                        theme,
                    )
                    .px(px(0.))
                    .on_click(cx.listener(|this, _, _, cx| this.set_lighting(None, cx)));
                    let effects = self.effect_choices(lighting, available, theme, cx);
                    // The last one leaves the lights alone.
                    let at = lighting.map_or(Some(effects.len()), |l| effect_index(l.effect));
                    let shown = self.lights.last;
                    let settings =
                        self.light_column(shown, lights.supported(shown.effect), theme, cx);
                    column
                        .child(grid(3, "effects", at, effects.into_iter().chain([alone]), theme))
                        .child(small(wording::lighting_cost(lights, lighting), theme))
                        .child(room("light-settings", lighting.is_some(), settings, theme).gap(GAP))
                };
                (left, column)
            }
            (None, Some(level)) => {
                let chart = self.history(device, level, &now, theme, cx);
                let [slider, notify, once] = self.alert_controls(device, theme, cx);
                let value = percent_text(self.rule(device).percent);
                let alerts = [
                    div().py(px(14.)).child(column_row(
                        say!("Alert at", "Avisar em", "Avisar al", "Warnung"),
                        slider,
                        value,
                    )),
                    settings_row(
                        say!(
                            "Show a notification",
                            "Mostrar uma notificação",
                            "Mostrar una notificación",
                            "Benachrichtigung anzeigen"
                        ),
                        None,
                        theme,
                    )
                    .child(notify),
                    settings_row(
                        say!(
                            "Alert once per discharge",
                            "Avisar uma vez por descarga",
                            "Avisar una vez por descarga",
                            "Einmal pro Entladung warnen"
                        ),
                        None,
                        theme,
                    )
                    .child(once),
                ];
                let alerts = alerts.into_iter().map(IntoElement::into_any_element);
                let rows = life_rows(device, &now, theme).into_iter().chain(alerts);
                let column = column.child(group(rows, theme));
                (div().flex().h(px(height)).child(chart), column)
            }
            (None, None) => (self.lit_picture(device, false, None, theme), column),
        };
        let borrowed = device.borrowed.as_ref().map(|b| self.borrowed_row(b, theme, cx));
        Scene {
            title: device.name.clone().into(),
            beside: both.then(|| (178., self.tabs(theme, cx).into_any_element())),
            body: halves(left, 0., column.children(borrowed)),
            film: Some(self.device_film(snapshot, theme, cx)),
        }
    }
}

/// Choices of the same width, in rows.
pub fn grid(
    columns: u16,
    id: &'static str,
    chosen: Option<usize>,
    options: impl IntoIterator<Item = Stateful<Div>>,
    theme: Theme,
) -> Div {
    choices(div().grid().grid_cols(columns).gap(px(6.)), id, chosen, options, 10., theme)
}

/// The ground of a picture.
fn spotlight(theme: Theme) -> Div {
    div().rounded(px(22.)).bg(theme.spotlight())
}

/// A device as large as its room allows.
fn picture(device: &DeviceState, width: f32, height: f32, leds: Vec<Div>, theme: Theme) -> Div {
    let frame = div().flex().items_center().justify_center().w(px(width)).h(px(height));
    if assets::drawing(device.kind).is_some() {
        return frame.child(drawing_of(device.kind, width * 0.9, height * 0.86, leds, theme));
    }
    frame.child(icon(assets::icon(device.kind), height * 0.6, theme.text))
}

/// When there is nothing to show: what is wrong in large letters, and what to do.
fn statement(title: &'static str, hint: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(EDGE))
        .pt(px(24.))
        .child(heading(title).max_w(px(960.)).text_size(px(72.)).line_height(px(80.)))
        .child(
            muted(hint, theme).max_w(px(560.)).text_size(px(18.)).line_height(px(26.)).mt(px(20.)),
        )
}

#[cfg(test)]
mod tests {
    use hub_core::{DeviceKind, DeviceState, Level, Link, Status};

    use super::*;

    fn device(id: &str, percent: u8) -> DeviceState {
        DeviceState {
            id: id.into(),
            name: id.into(),
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            status: Status::Active,
            level: Some(Level { percent, charging: Some(false), read_at: 0 }),
            coarse: false,
            alert: Default::default(),
            lights: None,
            borrowed: None,
            power: Default::default(),
        }
    }

    #[test]
    fn opens_the_last_device_then_the_one_that_needs_the_user() {
        let devices = [device("a", 90), device("b", 12), device("c", 80), device("d", 5)];
        let id = |devices: &[DeviceState], last| pick(devices, last).map(|d| d.id.clone());
        assert_eq!(id(&devices, Some("c")).as_deref(), Some("c"));
        assert_eq!(id(&devices, Some("gone")).as_deref(), Some("d"));
        assert_eq!(id(&devices, None).as_deref(), Some("d"));
        assert_eq!(id(&devices[..1], None).as_deref(), Some("a"), "nothing needs the user");
        assert_eq!(id(&[], Some("a")), None);
    }

    #[test]
    fn two_devices_are_never_readable_at_once() {
        assert_eq!(fades(0.), (1., 0.));
        assert_eq!(fades(1.), (0., 1.));
        for step in 0..=100 {
            let (old, new) = fades(step as f32 / 100.);
            assert!(old.min(new) < 0.2, "{old} and {new} at {step}");
            assert!(old.max(new) > 0.1, "nothing to see at {step}");
        }
    }

    #[test]
    fn a_device_comes_from_its_side_of_the_film() {
        let ids = ["a", "b", "c", "d"];
        assert_eq!(side(&ids, "a", "b"), Some(1.));
        assert_eq!(side(&ids, "a", "c"), Some(1.));
        assert_eq!(side(&ids, "c", "b"), Some(-1.));
        assert_eq!(side(&ids, "d", "a"), Some(1.), "the next one after the last");
        assert_eq!(side(&ids, "a", "d"), Some(-1.));
        assert_eq!(side(&ids[..2], "b", "a"), Some(-1.));
        assert_eq!(side(&ids, "gone", "a"), None);
    }

    #[test]
    fn steps_through_the_devices_in_a_circle() {
        let devices = [device("a", 90), device("b", 12), device("c", 80)];
        let next = |from, by| beside(&devices, from, by).map(|d| d.id.as_str());
        assert_eq!(next("a", 1), Some("b"));
        assert_eq!(next("c", 1), Some("a"));
        assert_eq!(next("a", -1), Some("c"));
        assert_eq!(next("gone", 1), None);
    }

    #[test]
    fn a_title_fills_its_room_and_stays_readable() {
        assert_eq!(fit(6., 480., 96.), 80.);
        assert_eq!(fit(2., 480., 96.), 96., "a short name is not larger than the window allows");
        assert_eq!(fit(40., 480., 96.), 36., "a very long one is cut instead");
        assert_eq!(fit(0., 480., 96.), 96.);
    }
}
