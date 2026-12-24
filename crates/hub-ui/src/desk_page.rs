//! The desk: where the devices are, one effect for all of them, and saved light choices.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, BoxShadow, Context, Div, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, Role, SharedString, Stateful, Window, div, point,
    prelude::*, px, relative,
};
use hub_core::{
    Desk, DeviceState, Direction, Effect, LightStatus, Lighting, Place, Profile, Snapshot,
    Supported, say,
};
use hub_ipc::{Request, Response};

use crate::lighting_page::{effect_index, line, solid};
use crate::motion::Seat;
use crate::stage::{EDGE, GAP, Scene, cell, grid, halves};
use crate::text_field::{self, TextField};
use crate::theme::Theme;
use crate::widgets::{
    Notice, art, button, card, control, group, icon, measure, notices, option, quiet_button, room,
    segments, settings_row, small, switch, touch,
};
use crate::{Agent, Main, Page, empty, muted, wording};

fn how_to_place() -> &'static str {
    say!(
        "Place the devices as they sit on your desk. One effect can cross them in that order.",
        "Posicione os dispositivos como estão na sua mesa. Um efeito pode \
                     atravessá-los nessa ordem.",
        "Coloca los dispositivos como están en tu escritorio. Un efecto puede \
                     recorrerlos en ese orden.",
        "Ordnen Sie die Geräte wie auf Ihrem Schreibtisch an. Ein Effekt kann sie in \
                     dieser Reihenfolge durchlaufen."
    )
}
/// One press of an arrow key.
const STEP: i32 = 10;
/// How far a device can be pulled over the edge of the desk, in the units of the desk.
const GIVE: f32 = 40.;
/// How much larger a device is while it is held.
const GROWS: f32 = 0.06;

struct Moving {
    id: String,
    /// From the corner of the device to the mouse, on the desk.
    grab: Point<f32>,
    /// Where it is drawn. Its place in the snapshot is always on the desk.
    at: (f32, f32),
}

/// The edge of the desk holds back what is pulled over it.
fn pulled(wanted: f32, last: f32) -> f32 {
    let on_desk = wanted.clamp(0., last);
    let over = wanted - on_desk;
    on_desk + GIVE * over / (GIVE + over.abs())
}

pub struct DeskEditor {
    moving: Option<Moving>,
    canvas: Rc<Cell<Bounds<Pixels>>>,
    seats: HashMap<String, Seat>,
    placing: bool,
    /// Moved again while its place was being saved.
    place_again: Option<String>,
    /// The name of a new profile.
    pub name: Option<TextField>,
    pub name_focus: FocusHandle,
    /// A profile whose deletion still has to be confirmed.
    deleting: Option<String>,
    error: Option<SharedString>,
}

impl DeskEditor {
    pub fn new(cx: &mut Context<Main>) -> Self {
        Self {
            moving: None,
            canvas: Rc::default(),
            seats: HashMap::new(),
            placing: false,
            place_again: None,
            name: None,
            name_focus: cx.focus_handle(),
            deleting: None,
            error: None,
        }
    }

    pub fn reset(&mut self) {
        self.moving = None;
        self.name = None;
        self.deleting = None;
        self.error = None;
    }

    /// A mouse position in the units of the desk.
    fn on_desk(&self, position: Point<Pixels>) -> Point<f32> {
        let canvas = self.canvas.get();
        point(
            (position.x - canvas.left()) / canvas.size.width * f32::from(Desk::WIDTH),
            (position.y - canvas.top()) / canvas.size.height * f32::from(Desk::HEIGHT),
        )
    }
}

impl Main {
    pub fn snapshot(&self) -> Option<&Snapshot> {
        match &self.agent {
            Agent::Connected(snapshot) => Some(snapshot),
            _ => None,
        }
    }

    fn place(&self, id: &str) -> Option<(&DeviceState, Place)> {
        let snapshot = self.snapshot()?;
        snapshot.desk.arrange(&snapshot.devices).into_iter().find(|(d, _)| d.id == id)
    }

    /// Changes only the window. `save_place` sends it.
    fn put(&mut self, id: &str, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some((device, _)) = self.place(id) else { return };
        let at = |value: f32| value.round().max(0.) as u16;
        let place = Desk::fit(Place { x: at(x), y: at(y) }, device.kind);
        if let Agent::Connected(snapshot) = &mut self.agent {
            snapshot.desk.places.insert(id.into(), place);
        }
        cx.notify();
    }

    /// One request at a time, so an older place never lands last.
    fn save_place(&mut self, id: String, cx: &mut Context<Self>) {
        if self.desk.placing {
            self.desk.place_again = Some(id);
            return;
        }
        let Some((_, place)) = self.place(&id) else { return };
        self.desk.placing = true;
        let request = Request::SetPlace { id, place };
        let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.desk.placing = false;
                if !matches!(reply, Ok(Response::Ok)) {
                    eprintln!("the place was not saved: {reply:?}");
                }
                if let Some(id) = this.desk.place_again.take() {
                    this.save_place(id, cx);
                }
            });
        })
        .detach();
    }

    pub fn move_device(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let mouse = self.desk.on_desk(position);
        let Some(Moving { id, grab, .. }) = &self.desk.moving else { return };
        let (id, x, y) = (id.clone(), mouse.x - grab.x, mouse.y - grab.y);
        let Some((device, _)) = self.place(&id) else { return };
        let (width, height) = Desk::size(device.kind);
        let last = |whole: u16, part: u16| f32::from(whole - part);
        let at = (pulled(x, last(Desk::WIDTH, width)), pulled(y, last(Desk::HEIGHT, height)));
        if let Some(moving) = &mut self.desk.moving {
            moving.at = at;
        }
        self.put(&id, x, y, cx);
    }

    /// Whether a device still settles.
    pub fn step_desk(&mut self, now: Instant, still: bool) -> bool {
        if self.page != Page::Desk {
            self.desk.seats.clear();
            return false;
        }
        let Some(snapshot) = self.snapshot() else { return false };
        let devices = snapshot.desk.arrange(&snapshot.devices);
        let places: Vec<_> = devices.into_iter().map(|(d, place)| (d.id.clone(), place)).collect();
        let mut before = std::mem::take(&mut self.desk.seats);
        let mut moves = false;
        for (id, place) in places {
            let held = self.desk.moving.as_ref().filter(|moving| moving.id == id);
            let at = held.map_or((place.x.into(), place.y.into()), |moving| moving.at);
            let mut seat = before.remove(&id).unwrap_or_else(|| Seat::new(at.0, at.1));
            moves |= seat.step(at, held.is_some(), now, still);
            self.desk.seats.insert(id, seat);
        }
        moves
    }

    pub fn drop_device(&mut self, cx: &mut Context<Self>) {
        if let Some(moving) = self.desk.moving.take() {
            self.save_place(moving.id, cx);
            cx.notify();
        }
    }

    pub fn is_moving_device(&self) -> bool {
        self.desk.moving.is_some()
    }

    fn nudge(&mut self, id: &str, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (x, y) = match event.keystroke.key.as_str() {
            "left" => (-STEP, 0),
            "right" => (STEP, 0),
            "up" => (0, -STEP),
            "down" => (0, STEP),
            _ => return,
        };
        cx.stop_propagation();
        let Some((_, place)) = self.place(id) else { return };
        self.put(id, (i32::from(place.x) + x) as f32, (i32::from(place.y) + y) as f32, cx);
        self.save_place(id.into(), cx);
    }

    /// Sends a change of the profiles and shows why it failed.
    fn ask(&mut self, request: Request, cx: &mut Context<Self>) {
        self.desk.reset();
        cx.notify();
        let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
        cx.spawn(async move |this, cx| {
            let error = match reply.await {
                Ok(Response::Error(error)) => error,
                Err(error) => format!("{error:#}"),
                Ok(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                this.desk.error = Some(error.into());
                cx.notify();
            });
        })
        .detach();
    }

    fn save_profile(&mut self, cx: &mut Context<Self>) {
        let name = self.desk.name.as_ref().map(|n| n.text.trim().to_owned());
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            self.ask(Request::SaveProfile { name }, cx);
        }
    }

    pub fn desk_page(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let shared = self.lighting();
        // With the choice that may not have reached the agent yet.
        let desk = Desk { shared, ..snapshot.desk.clone() };
        let devices = desk.arrange(&snapshot.devices);
        if devices.is_empty() {
            let hint = say!(
                "Devices whose lights this app can control appear here.",
                "Os dispositivos com luzes que este app controla aparecem aqui.",
                "Aquí aparecen los dispositivos cuyas luces puede controlar esta aplicación.",
                "Hier erscheinen Geräte, deren Beleuchtung diese App steuern kann."
            );
            return empty(
                say!(
                    "No lights to place",
                    "Nenhuma luz para posicionar",
                    "No hay luces que colocar",
                    "Keine Beleuchtung zum Anordnen"
                ),
                hint,
                theme,
            );
        }
        let trouble = Self::desk_trouble(&devices, cx);
        let toggle = self.shared_row(&devices, theme, cx).into_any_element();
        let choices = self.shared_settings(self.lights.last, &devices, theme, cx);
        div()
            .flex()
            .flex_col()
            .child(muted(how_to_place(), theme).mb(px(12.)))
            .child(notices("trouble", trouble, theme).below(14.))
            .child(self.canvas(&desk, snapshot, &devices, theme.unlit(), cx))
            .child(card(theme).mt(px(12.)).child(toggle).child(room(
                "shared-settings",
                shared.is_some(),
                choices,
                theme,
            )))
            .child(notices("error", self.desk_error(), theme).above(12.))
            .child(group(self.profiles(&desk, snapshot, theme, cx), theme).mt(px(12.)))
    }

    fn desk_error(&self) -> Option<Notice> {
        let advice = self.desk.error.clone()?;
        let title = say!(
            "That did not work",
            "Isso não funcionou",
            "No funcionó",
            "Das hat nicht funktioniert"
        )
        .into();
        Some(Notice { glyph: "warning.svg", title, advice, alert: true, act: None })
    }

    /// The first device whose lights cannot be used, and what to do.
    fn desk_trouble(devices: &[(&DeviceState, Place)], cx: &mut Context<Self>) -> Option<Notice> {
        devices.iter().find_map(|(device, _)| {
            let lights = device.lights.as_ref()?;
            let failed = matches!(lights.status, LightStatus::InUse(_) | LightStatus::Failed(_));
            let (title, advice) = wording::lighting_advice(device, lights).filter(|_| failed)?;
            Some(Notice {
                glyph: "warning.svg",
                title: device.name.clone().into(),
                advice: format!("{title}. {advice}").into(),
                alert: true,
                act: Some(Self::retry(cx)),
            })
        })
    }

    fn shared_row(
        &self,
        devices: &[(&DeviceState, Place)],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let shared = self.lighting();
        let hint = if shared.is_some() {
            say!(
                "Turn it off to give each device its own lights back.",
                "Desligue para devolver a cada dispositivo as próprias luzes.",
                "Desactívalo para devolver a cada dispositivo sus propias luces.",
                "Schalten Sie dies aus, damit jedes Gerät seine eigene Beleuchtung zurückerhält."
            )
        } else {
            say!(
                "Each device shows what you chose on its page.",
                "Cada dispositivo mostra o que você escolheu na página dele.",
                "Cada dispositivo muestra lo que elegiste en su página.",
                "Jedes Gerät zeigt, was Sie auf seiner Seite gewählt haben."
            )
        };
        let first = devices.iter().find_map(|(d, _)| d.lights.as_ref()?.lighting);
        let toggle = switch(
            "shared",
            say!(
                "One effect for all devices",
                "Um efeito para todos os dispositivos",
                "Un efecto para todos los dispositivos",
                "Ein Effekt für alle Geräte"
            ),
            shared.is_some(),
            theme,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let own = first.filter(|l| l.effect != Effect::Battery).unwrap_or_default();
            this.set_lighting(shared.is_none().then_some(own), cx);
        }));
        settings_row(
            say!(
                "One effect for all devices",
                "Um efeito para todos os dispositivos",
                "Un efecto para todos los dispositivos",
                "Ein Effekt für alle Geräte"
            ),
            Some(hint.into()),
            theme,
        )
        .child(toggle)
    }

    /// The desk in the Stage, or `None` when there is nothing to place.
    pub fn desk_scene(
        &self,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Scene> {
        let desk = Desk { shared: self.lighting(), ..snapshot.desk.clone() };
        let devices = desk.arrange(&snapshot.devices);
        if devices.is_empty() {
            return None;
        }
        let lighting = self.lights.last;
        let supported = Supported::software().iter().copied().find(|s| s.effect == lighting.effect);
        let hint = wording::shared_effect(lighting, devices.iter().map(|(device, _)| *device));
        let available = |effect| effect != Effect::Battery;
        let effects = self.effect_choices(Some(lighting), available, theme, cx);
        let at = Direction::ALL.iter().position(|d| *d == lighting.direction);
        let directions = self.directions(lighting, theme, cx).map(|d| d.px_0());
        let directions = grid(4, "direction", at, directions, theme);
        let settings = div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(grid(3, "effects", effect_index(lighting.effect), effects, theme))
            .child(small(hint, theme))
            .child(self.light_column(lighting, supported, theme, cx))
            .child(room("directions", lighting.effect.is_directed(), directions, theme).gap(GAP));
        let column = div()
            .child(notices("trouble", Self::desk_trouble(&devices, cx), theme).gap(GAP))
            .child(notices("error", self.desk_error(), theme).gap(GAP))
            .child(self.shared_row(&devices, theme, cx).min_h_0().py(px(0.)))
            .child(room("shared-settings", desk.shared.is_some(), settings, theme).gap(GAP));
        let left = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.canvas(&desk, snapshot, &devices, theme.unlit(), cx))
            .child(small(how_to_place(), theme));
        Some(Scene {
            title: say!("Desk", "Mesa", "Escritorio", "Schreibtisch").into(),
            beside: None,
            body: halves(left, 480., column),
            film: Some(self.profile_film(&desk, snapshot, theme, cx)),
        })
    }

    fn profile_film(
        &self,
        desk: &Desk,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(field) = &self.desk.name {
            return div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .h(px(114.))
                .px(px(EDGE))
                .children(self.naming(field, theme, cx));
        }
        let mut cells = Vec::new();
        for profile in &desk.profiles {
            let used = desk.uses(profile, &snapshot.devices);
            let name = profile.name.clone();
            let label = say!(
                ["Use {name}. {}", "Usar {name}. {}", "Usar {name}. {}", "{name} verwenden. {}"],
                wording::profile(profile)
            );
            let ink = if used { theme.on_accent } else { theme.text };
            let first = profile.shared.or_else(|| profile.own.values().next().copied());
            let color = first.map_or(theme.fill, |l| solid(l.color));
            // Beside each other and not one in the other, for screen readers.
            let delete = self.delete_button(&name, theme, cx);
            // The question about deleting needs the room of the color.
            let asked = self.desk.deleting.as_deref() == Some(name.as_str());
            let dot = div().size(px(24.)).rounded(px(12.)).border_2().border_color(ink).bg(color);
            let choose = cell(format!("apply-{name}"), label, used, theme)
                .gap(px(4.))
                .child(dot.when(asked, |s| s.invisible()))
                .child(div().max_w_full().truncate().child(name.clone()))
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .child(wording::profile(profile)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !used {
                        this.ask(Request::ApplyProfile { name: name.clone() }, cx);
                    }
                }));
            let both = div()
                .relative()
                .flex()
                .flex_1()
                .min_w(px(136.))
                .max_w(px(210.))
                .child(choose)
                .child(div().absolute().top(px(6.)).right(px(6.)).occlude().child(delete));
            cells.push(both.into_any_element());
        }
        let keep = cell(
            "keep".into(),
            say!(
                "Save current lights",
                "Salvar luzes atuais",
                "Guardar luces actuales",
                "Beleuchtung speichern"
            )
            .into(),
            false,
            theme,
        )
        .child(icon("plus.svg", 24., theme.text))
        .child(say!(
            "Save current lights",
            "Salvar luzes atuais",
            "Guardar luces actuales",
            "Beleuchtung speichern"
        ))
        .on_click(cx.listener(|this, _, window, cx| this.start_naming(window, cx)));
        cells.push(keep.into_any_element());
        self.film(cells, None, None, theme)
    }

    /// Asks once more before it deletes.
    fn delete_button(&self, name: &str, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let sure = self.desk.deleting.as_deref() == Some(name);
        let label = say!(
            ["Delete {name}{}", "Excluir {name}{}", "Eliminar {name}{}", "{name}{} löschen"],
            if sure { say!(" for good", " de vez", " para siempre", " endgültig") } else { "" }
        );
        let name = name.to_owned();
        control(format!("delete-{name}"), label.into(), theme)
            .flex()
            .items_center()
            .h(px(24.))
            .px(px(if sure { 8. } else { 3. }))
            .rounded(px(12.))
            .border_color(gpui::transparent_black())
            .bg(theme.fill)
            .text_color(theme.text)
            .text_size(px(12.))
            .child(touch(true, 12., theme))
            .child(if sure {
                say!(
                    "Delete for good",
                    "Excluir de vez",
                    "Eliminar para siempre",
                    "Endgültig löschen"
                )
                .into_any_element()
            } else {
                icon("window-close.svg", 16., theme.text).into_any_element()
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.delete_profile(&name, sure, cx);
            }))
    }

    fn delete_profile(&mut self, name: &str, sure: bool, cx: &mut Context<Self>) {
        if sure {
            self.ask(Request::DeleteProfile { name: name.into() }, cx);
        } else {
            self.desk.deleting = Some(name.into());
            cx.notify();
        }
    }

    fn canvas(
        &self,
        desk: &Desk,
        snapshot: &Snapshot,
        devices: &[(&DeviceState, Place)],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let of = |value: f32, whole: u16| relative(value / f32::from(whole));
        let mut moves = false;
        let mut drawn: Vec<_> = devices
            .iter()
            .map(|(device, place)| {
                let lights = device.lights.as_ref();
                let lighting = match desk.shared {
                    Some(shared) => lights.map(|l| l.nearest(shared)),
                    None => lights.and_then(|l| l.lighting),
                };
                moves |= lighting.is_some_and(|l| l.effect.is_animated());
                let path = desk.path(&device.id, &snapshot.devices);
                let (width, height) = Desk::size(device.kind);
                let (width, height) = (f32::from(width), f32::from(height));
                let seat = self.desk.seats.get(&device.id);
                let (x, y) = seat.map_or((place.x.into(), place.y.into()), Seat::at);
                let lift = seat.map_or(0., Seat::lift);
                let grows = GROWS * lift;
                let drawn = self
                    .desk_device(device, (x, y), lift, theme, cx)
                    .left(of(x - width * grows / 2., Desk::WIDTH))
                    .top(of(y - height * grows / 2., Desk::HEIGHT))
                    .w(of(width * (1. + grows), Desk::WIDTH))
                    .h(of(height * (1. + grows), Desk::HEIGHT))
                    .children(self.led_dots(device, lighting, path, theme));
                (lift > 0., drawn)
            })
            .collect();
        // What is in the hand is above the others.
        drawn.sort_by_key(|(lifted, _)| *lifted);
        card(theme)
            .relative()
            .flex_none()
            .p(px(10.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .aspect_ratio(f32::from(Desk::WIDTH) / f32::from(Desk::HEIGHT))
                    .child(measure(self.desk.canvas.clone()))
                    .children(drawn.into_iter().map(|(_, device)| device)),
            )
            .when(moves, |s| {
                s.child(
                    div().absolute().right(px(14.)).top(px(14.)).child(self.play_button(theme, cx)),
                )
            })
    }

    fn desk_device(
        &self,
        device: &DeviceState,
        at: (f32, f32),
        lift: f32,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, grabbed) = (device.id.clone(), device.id.clone());
        let label = say!(
            [
                "{}. Arrow keys move it.",
                "{}. As setas o movem.",
                "{}. Las flechas lo mueven.",
                "{}. Die Pfeiltasten verschieben es."
            ],
            device.name
        );
        let shadow = BoxShadow {
            color: gpui::black().opacity(0.5 * lift),
            offset: point(px(0.), px(8. * lift)),
            blur_radius: px(20. * lift),
            spread_radius: px(0.),
            inset: false,
        };
        control(format!("desk-{id}"), label.into(), theme)
            .absolute()
            .bg(theme.surface)
            .rounded(px(8.))
            .border_color(theme.accent.opacity(lift))
            .when(lift > 0., |s| s.shadow(vec![shadow]))
            .cursor_grab()
            .children(art(device.kind, theme))
            .child(
                div()
                    .absolute()
                    .top(relative(1.))
                    .left(px(-60.))
                    .right(px(-60.))
                    .pt(px(2.))
                    .text_center()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(device.name.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let mouse = this.desk.on_desk(event.position);
                    let grab = point(mouse.x - at.0, mouse.y - at.1);
                    this.desk.moving = Some(Moving { id: grabbed.clone(), grab, at });
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                this.nudge(&id, event, cx);
            }))
    }

    fn shared_settings(
        &self,
        lighting: Lighting,
        devices: &[(&DeviceState, Place)],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let supported = Supported::software().iter().copied().find(|s| s.effect == lighting.effect);
        let hint = wording::shared_effect(lighting, devices.iter().map(|(device, _)| *device));
        // The battery level is something of a single device.
        let available = |effect| effect != Effect::Battery;
        let effects = self.effects(hint, Some(lighting), available, None, theme, cx);
        let hint = say!(
            "Devices that run their own effects may ignore it.",
            "Dispositivos que executam os próprios efeitos podem ignorá-la.",
            "Los dispositivos que ejecutan sus propios efectos pueden ignorarla.",
            "Geräte mit eigenen Effekten ignorieren sie möglicherweise."
        );
        let choices = self.directions(lighting, theme, cx);
        let at = Direction::ALL.iter().position(|d| *d == lighting.direction);
        let direction = settings_row(
            say!("Direction", "Direção", "Dirección", "Richtung"),
            Some(hint.into()),
            theme,
        )
        .child(segments("direction", at, choices, theme));
        div()
            .child(effects.border_t_1().border_color(theme.border))
            .children(self.light_settings(lighting, supported, theme, cx))
            .child(line("directions", lighting.effect.is_directed(), direction, theme))
    }

    fn directions(
        &self,
        lighting: Lighting,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> [Stateful<Div>; 4] {
        Direction::ALL.map(|direction| {
            option(wording::direction(direction), direction == lighting.direction, theme).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.choose(|l| l.direction = direction, cx);
                }),
            )
        })
    }

    fn profiles(
        &self,
        desk: &Desk,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let new = settings_row(
            say!("Profiles", "Perfis", "Perfiles", "Profile"),
            Some(say!("Keep the lights of all devices and bring them back later.", "Guarde as luzes de todos os dispositivos e recupere-as depois.", "Guarda las luces de todos los dispositivos y recupéralas después.", "Speichern Sie die Beleuchtung aller Geräte und stellen Sie sie später wieder her.").into()),
            theme,
        );
        let new = match &self.desk.name {
            None => new.child(
                quiet_button(
                    "keep",
                    say!(
                        "Save current lights",
                        "Salvar luzes atuais",
                        "Guardar luces actuales",
                        "Beleuchtung speichern"
                    ),
                    theme,
                )
                .on_click(cx.listener(|this, _, window, cx| this.start_naming(window, cx))),
            ),
            Some(field) => new.children(self.naming(field, theme, cx)),
        };
        let rows = desk
            .profiles
            .iter()
            .map(|p| self.profile_row(p, desk.uses(p, &snapshot.devices), theme, cx));
        std::iter::once(new).chain(rows).map(IntoElement::into_any_element).collect()
    }

    fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.reset();
        self.desk.name = Some(TextField::default());
        window.focus(&self.desk.name_focus, cx);
        cx.notify();
    }

    /// The name of a new profile, and what to do with it.
    fn naming(&self, field: &TextField, theme: Theme, cx: &mut Context<Self>) -> [AnyElement; 3] {
        [
            self.name_field(field, theme, cx).into_any_element(),
            button("save", say!("Save", "Salvar", "Guardar", "Speichern"), theme)
                .when(field.text.trim().is_empty(), |s| s.opacity(0.4))
                .on_click(cx.listener(|this, _, _, cx| this.save_profile(cx)))
                .into_any_element(),
            quiet_button("cancel", say!("Cancel", "Cancelar", "Cancelar", "Abbrechen"), theme)
                .on_click(cx.listener(|this, _, window, cx| this.stop_naming(window, cx)))
                .into_any_element(),
        ]
    }

    fn profile_row(
        &self,
        profile: &Profile,
        used: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = profile.name.clone();
        let sure = self.desk.deleting.as_ref() == Some(&name);
        let (apply, delete) = (name.clone(), name.clone());
        settings_row(name.clone(), Some(wording::profile(profile).into()), theme)
            .child(if used {
                muted(say!("In use", "Em uso", "En uso", "In Gebrauch"), theme).into_any_element()
            } else {
                quiet_button(
                    format!("apply-{name}"),
                    say!("Use", "Usar", "Usar", "Verwenden"),
                    theme,
                )
                .aria_label(say!(["Use {name}", "Usar {name}", "Usar {name}", "{name} verwenden"]))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask(Request::ApplyProfile { name: apply.clone() }, cx);
                }))
                .into_any_element()
            })
            .child(
                quiet_button(
                    format!("delete-{name}"),
                    if sure {
                        say!(
                            "Delete for good",
                            "Excluir de vez",
                            "Eliminar para siempre",
                            "Endgültig löschen"
                        )
                    } else {
                        say!("Delete", "Excluir", "Eliminar", "Löschen")
                    },
                    theme,
                )
                .aria_label(say!(
                    [
                        "Delete {name}{}",
                        "Excluir {name}{}",
                        "Eliminar {name}{}",
                        "{name}{} löschen"
                    ],
                    if sure {
                        say!(" for good", " de vez", " para siempre", " endgültig")
                    } else {
                        ""
                    }
                ))
                .when(sure, |s| s.text_color(theme.warning))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.delete_profile(&delete, sure, cx);
                })),
            )
    }

    pub fn stop_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.name = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn name_field(
        &self,
        field: &TextField,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        control(
            "name",
            say!("Name of the profile", "Nome do perfil", "Nombre del perfil", "Name des Profils")
                .into(),
            theme,
        )
        .role(Role::TextInput)
        .aria_value(SharedString::from(field.text.clone()))
        .track_focus(&self.desk.name_focus)
        .cursor_text()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .w(px(220.))
        .h(px(30.))
        .px(px(10.))
        .overflow_hidden()
        .rounded(px(8.))
        .border_color(theme.text_muted)
        .bg(theme.surface)
        .focus(|s| s.border_color(theme.accent))
        .child(text_field::receiver(self, cx))
        .child(if field.text.is_empty() {
            muted(say!("Name", "Nome", "Nombre", "Name"), theme)
        } else {
            // A long name shows its end, where the caret is.
            div()
                .flex()
                .w_full()
                .when(field.text.chars().count() > 24, |s| s.justify_end())
                .child(div().flex_none().child(format!("{}_", field.text)))
        })
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            match event.keystroke.key.as_str() {
                "enter" => this.save_profile(cx),
                "backspace" => {
                    if let Some(field) = &mut this.desk.name {
                        field.erase();
                    }
                    cx.notify();
                }
                "v" if event.keystroke.modifiers.secondary(cx) => {
                    let pasted = cx.read_from_clipboard().and_then(|item| item.text());
                    if let (Some(field), Some(text)) = (&mut this.desk.name, pasted) {
                        field.insert(None, &text, false);
                    }
                    cx.notify();
                }
                _ => {}
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_of_the_desk_holds_a_device_back() {
        assert_eq!(pulled(300., 800.), 300.);
        let over = [pulled(810., 800.), pulled(900., 800.), pulled(9000., 800.)];
        assert!(over[0] > 805. && over[0] < 810. && over[0] < over[1] && over[1] < over[2]);
        assert!(over[2] < 800. + GIVE);
        assert_eq!(pulled(-10., 800.), 800. - over[0]);
    }
}
