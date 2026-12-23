//! The desk: where the devices are, one effect for all of them, and saved light choices.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    Role, SharedString, Stateful, Window, div, point, prelude::*, px, relative,
};
use hub_core::{
    Desk, DeviceState, Direction, Effect, LightStatus, Lighting, Place, Profile, Snapshot,
    Supported,
};
use hub_ipc::{Request, Response};

use crate::text_field::{self, TextField};
use crate::theme::Theme;
use crate::widgets::{
    art, button, card, control, measure, notice, option, quiet_button, settings_row, switch,
};
use crate::{Agent, Main, empty, heading, muted, wording};

/// One press of an arrow key.
const STEP: i32 = 10;

struct Moving {
    id: String,
    /// From the corner of the device to the mouse, on the desk.
    grab: Point<f32>,
}

pub struct DeskEditor {
    moving: Option<Moving>,
    canvas: Rc<Cell<Bounds<Pixels>>>,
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
        let Some(Moving { id, grab }) = &self.desk.moving else { return };
        let (id, x, y) = (id.clone(), mouse.x - grab.x, mouse.y - grab.y);
        self.put(&id, x, y, cx);
    }

    pub fn drop_device(&mut self, cx: &mut Context<Self>) {
        if let Some(moving) = self.desk.moving.take() {
            self.save_place(moving.id, cx);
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
            let hint = "Devices whose lights this app can control appear here.";
            return empty("No lights to place", hint, theme);
        }
        let trouble = devices.iter().find_map(|(device, _)| {
            let lights = device.lights.as_ref()?;
            let failed = matches!(lights.status, LightStatus::InUse(_) | LightStatus::Failed(_));
            let (title, advice) = wording::lighting_advice(device, lights).filter(|_| failed)?;
            Some(
                notice(
                    "lighting.svg",
                    device.name.clone(),
                    format!("{title}. {advice}"),
                    false,
                    theme,
                )
                .child(
                    button("retry", "Try again", theme)
                        .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx))),
                ),
            )
        });
        let hint = if shared.is_some() {
            "Turn it off to give each device its own lights back."
        } else {
            "Each device shows what you chose on its page."
        };
        let first = devices.iter().find_map(|(d, _)| d.lights.as_ref()?.lighting);
        let toggle = switch("shared", "One effect for all devices", shared.is_some(), theme)
            .on_click(cx.listener(move |this, _, _, cx| {
                let own = first.filter(|l| l.effect != Effect::Battery).unwrap_or_default();
                this.set_lighting(shared.is_none().then_some(own), cx);
            }));
        div()
            .flex()
            .flex_col()
            .child(heading("Desk"))
            .child(
                muted(
                    "Place the devices as they sit on your desk. One effect can cross them in that order.",
                    theme,
                )
                .mb(px(12.)),
            )
            .children(trouble)
            .child(self.canvas(&desk, snapshot, &devices, theme, cx))
            .child(
                settings_row("One effect for all devices", Some(hint.into()), theme).child(toggle),
            )
            .children(shared.map(|l| self.shared_settings(l, &devices, theme, cx)))
            .child(self.profiles(&desk, snapshot, theme, cx))
    }

    fn canvas(
        &self,
        desk: &Desk,
        snapshot: &Snapshot,
        devices: &[(&DeviceState, Place)],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let of = |value: u16, whole: u16| relative(f32::from(value) / f32::from(whole));
        let mut moves = false;
        let drawn: Vec<_> = devices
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
                self.desk_device(device, *place, theme, cx)
                    .left(of(place.x, Desk::WIDTH))
                    .top(of(place.y, Desk::HEIGHT))
                    .w(of(width, Desk::WIDTH))
                    .h(of(height, Desk::HEIGHT))
                    .children(self.led_dots(device, lighting, path, theme))
            })
            .collect();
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
                    .children(drawn),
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
        place: Place,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, grabbed) = (device.id.clone(), device.id.clone());
        let label = format!("{}. Arrow keys move it.", device.name);
        let held = self.desk.moving.as_ref().is_some_and(|m| m.id == device.id);
        control(format!("desk-{id}"), label.into(), theme)
            .absolute()
            .bg(theme.surface)
            .rounded(px(6.))
            .border_color(if held { theme.accent } else { gpui::transparent_black() })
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
                    .text_color(theme.text_muted)
                    .child(device.name.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let mouse = this.desk.on_desk(event.position);
                    let grab = point(mouse.x - f32::from(place.x), mouse.y - f32::from(place.y));
                    this.desk.moving = Some(Moving { id: grabbed.clone(), grab });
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
        let effects = Supported::software();
        let supported = effects.iter().copied().find(|s| s.effect == lighting.effect);
        let hint = wording::shared_effect(lighting, devices.iter().map(|(device, _)| *device));
        // The battery level is something of a single device.
        let available = |effect| effect != Effect::Battery;
        div()
            .child(self.effect_card(hint, Some(lighting), available, None, theme, cx))
            .children(supported.map(|s| self.light_settings(lighting, s, theme, cx)))
            .when(lighting.effect.is_directed(), |s| {
                let hint = "Devices that run their own effects may ignore it.";
                let choices = Direction::ALL.map(|direction| {
                    option(wording::direction(direction), direction == lighting.direction, theme)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose(|l| l.direction = direction, cx);
                        }))
                });
                s.child(
                    settings_row("Direction", Some(hint.into()), theme)
                        .child(div().flex().flex_none().gap(px(4.)).children(choices)),
                )
            })
    }

    fn profiles(
        &self,
        desk: &Desk,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let new = settings_row(
            "Profiles",
            Some("Keep the lights of all devices and bring them back later.".into()),
            theme,
        );
        let new = match &self.desk.name {
            None => new.child(quiet_button("keep", "Save current lights", theme).on_click(
                cx.listener(|this, _, window, cx| {
                    this.desk.reset();
                    this.desk.name = Some(TextField::default());
                    window.focus(&this.desk.name_focus, cx);
                    cx.notify();
                }),
            )),
            Some(field) => new
                .child(self.name_field(field, theme, cx))
                .child(
                    button("save", "Save", theme)
                        .when(field.text.trim().is_empty(), |s| s.opacity(0.4))
                        .on_click(cx.listener(|this, _, _, cx| this.save_profile(cx))),
                )
                .child(
                    quiet_button("cancel", "Cancel", theme)
                        .on_click(cx.listener(|this, _, window, cx| this.stop_naming(window, cx))),
                ),
        };
        let rows: Vec<_> = desk
            .profiles
            .iter()
            .map(|p| self.profile_row(p, desk.uses(p, &snapshot.devices), theme, cx))
            .collect();
        div()
            .mt(px(12.))
            .children(
                self.desk
                    .error
                    .clone()
                    .map(|error| notice("warning.svg", "That did not work", error, true, theme)),
            )
            .child(new)
            .children(rows)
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
                muted("In use", theme).into_any_element()
            } else {
                quiet_button(format!("apply-{name}"), "Use", theme)
                    .aria_label(format!("Use {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask(Request::ApplyProfile { name: apply.clone() }, cx);
                    }))
                    .into_any_element()
            })
            .child(
                quiet_button(
                    format!("delete-{name}"),
                    if sure { "Delete for good" } else { "Delete" },
                    theme,
                )
                .aria_label(format!("Delete {name}{}", if sure { " for good" } else { "" }))
                .when(sure, |s| s.border_color(theme.warning).text_color(theme.warning))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if sure {
                        this.ask(Request::DeleteProfile { name: delete.clone() }, cx);
                    } else {
                        this.desk.deleting = Some(delete.clone());
                        cx.notify();
                    }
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
        control("name", "Name of the profile".into(), theme)
            .role(Role::TextInput)
            .aria_value(SharedString::from(field.text.clone()))
            .track_focus(&self.desk.name_focus)
            .cursor_text()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w(px(220.))
            .h(px(34.))
            .px(px(10.))
            .overflow_hidden()
            .rounded(px(5.))
            .border_color(theme.text_muted)
            .bg(theme.surface)
            .focus(|s| s.border_color(theme.accent))
            .child(text_field::receiver(self, cx))
            .child(if field.text.is_empty() {
                muted("Name", theme)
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
