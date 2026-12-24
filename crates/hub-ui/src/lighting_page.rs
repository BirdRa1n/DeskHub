//! The lights of one device, and the controls shared with the desk: preview, effect, color, brightness and speed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, BorderStyle, Bounds, BoxShadow, ContentMask, Context, Div, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Rgba, Role, SharedString, Stateful, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, quad, relative,
};
use hub_core::{
    DeviceKind, DeviceState, Effect, LightStatus, Lighting, Lights, Path, Rgb, Supported, frame,
    say,
};
use hub_ipc::{Request, Response};

use crate::device_page::{arrow, percent_text};
use crate::motion::Glow;
use crate::stage::column_row;
use crate::theme::Theme;
use crate::widgets::{
    Notice, Room, Slider, card, choices, control, drawing_of, focus_ring, group, notices, option,
    quiet_button, room, settings_row, slider, small, thumb, touch,
};
use crate::{Drag, Main, Page, assets, wording};

const PREVIEW: Duration = Duration::from_secs(6);

fn swatch_colors() -> [(u32, &'static str); 12] {
    [
        (0xFF3B30, say!("Red", "Vermelho", "Rojo", "Rot")),
        (0xFF7A1A, say!("Orange", "Laranja", "Naranja", "Orange")),
        (0xFFC400, say!("Amber", "Âmbar", "Ámbar", "Bernstein")),
        (0xB6E01F, say!("Lime", "Lima", "Lima", "Limette")),
        (0x22C55E, say!("Green", "Verde", "Verde", "Grün")),
        (0x14C8B0, say!("Teal", "Verde-azulado", "Verde azulado", "Blaugrün")),
        (0x19B5FF, say!("Cyan", "Ciano", "Cian", "Cyan")),
        (0x2F6BFF, say!("Blue", "Azul", "Azul", "Blau")),
        (0x7A4DFF, say!("Violet", "Violeta", "Violeta", "Violett")),
        (0xD43CFF, say!("Magenta", "Magenta", "Magenta", "Magenta")),
        (0xFF3D8B, say!("Pink", "Rosa", "Rosa", "Rosa")),
        (0xFFFFFF, say!("White", "Branco", "Blanco", "Weiß")),
    ]
}

#[derive(Default)]
pub struct LightEditor {
    /// A choice of a page, not confirmed by the agent yet. The inner `None` leaves the lights
    /// alone or, on the desk, gives the devices their own.
    pub draft: Option<(Page, Option<Lighting>)>,
    pub saving: bool,
    /// Digits typed so far in the color field.
    hex: Option<String>,
    preview: Option<Instant>,
    /// The last choice that there was, for parts that close when it is gone.
    pub last: Lighting,
    /// What the drawings show, by the id of the device.
    glows: RefCell<HashMap<String, Glow>>,
    /// Whether colors change at once, for less motion.
    still: Cell<bool>,
}

impl LightEditor {
    pub fn reset(&mut self) {
        self.hex = None;
        self.preview = None;
    }

    /// Whether a drawing is still on its way to its colors.
    pub fn glows(&self) -> bool {
        self.glows.borrow().values().any(Glow::moves)
    }

    /// Before the drawings of a frame: one that is not in it any more does not ask for another.
    pub fn begin_frame(&self, still: bool) {
        self.still.set(still);
        self.glows.borrow_mut().values_mut().for_each(Glow::rest);
    }

    fn glow(&self, id: &str, colors: Vec<Rgb>) -> Vec<Rgb> {
        let now = Instant::now();
        // A preview has its own motion.
        let at_once = self.still.get() || self.preview.is_some();
        let mut glows = self.glows.borrow_mut();
        let Some(glow) = glows.get_mut(id) else {
            glows.insert(id.into(), Glow::new(&colors, now));
            return colors;
        };
        glow.step(&colors, now, at_once)
    }
}

/// Among the choices of effects.
pub fn effect_index(effect: Effect) -> Option<usize> {
    Effect::ALL.iter().position(|e| *e == effect)
}

impl Main {
    /// The choice to show on this page, which may not have reached the agent yet.
    pub fn lighting(&self) -> Option<Lighting> {
        match (&self.lights.draft, &self.page) {
            (Some((page, lighting)), current) if page == current => *lighting,
            (_, Page::Desk) => self.snapshot()?.desk.shared,
            _ => self.opened()?.lights.as_ref()?.lighting,
        }
    }

    /// Changes only the window. `save_lighting` sends it.
    pub fn change_lighting(&mut self, change: impl FnOnce(&mut Lighting), cx: &mut Context<Self>) {
        let mut lighting = self.lighting().unwrap_or_default();
        change(&mut lighting);
        self.lights.draft = Some((self.page.clone(), Some(lighting)));
        self.lights.hex = None;
        cx.notify();
    }

    pub fn set_lighting(&mut self, lighting: Option<Lighting>, cx: &mut Context<Self>) {
        self.lights.reset();
        self.lights.draft = Some((self.page.clone(), lighting));
        self.save_lighting(cx);
        cx.notify();
    }

    /// Sends the draft. One request at a time, so an older value never lands last.
    pub fn save_lighting(&mut self, cx: &mut Context<Self>) {
        let Some((page, lighting)) = self.lights.draft.clone().filter(|_| !self.lights.saving)
        else {
            return;
        };
        let request = match page {
            Page::Desk => Request::SetShared { lighting },
            Page::Device(id) => Request::SetLighting { id, lighting },
            Page::Dashboard | Page::Computer | Page::Fans | Page::Settings => return,
        };
        self.lights.saving = true;
        let sent = self.lights.draft.clone();
        let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.lights.saving = false;
                match reply {
                    Ok(Response::Ok) if this.lights.draft != sent => {
                        if this.dragging.is_none() {
                            this.save_lighting(cx);
                        }
                    }
                    Ok(Response::Ok) => {} // kept until the next snapshot brings it
                    other => {
                        eprintln!("the lights were not saved: {other:?}");
                        this.lights.draft = None;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn choose(&mut self, change: impl FnOnce(&mut Lighting), cx: &mut Context<Self>) {
        self.change_lighting(change, cx);
        self.save_lighting(cx);
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.lights.preview.take().is_some() {
            return;
        }
        self.lights.preview = Some(Instant::now());
    }

    /// Whether the preview goes on. Each frame of the window shows the next moment of it.
    pub fn step_preview(&mut self) -> bool {
        self.lights.preview = self.lights.preview.filter(|started| started.elapsed() < PREVIEW);
        self.lights.preview.is_some()
    }

    pub fn stop_preview(&mut self, cx: &mut Context<Self>) {
        if self.lights.preview.take().is_some() {
            cx.notify();
        }
    }

    fn type_color(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let mut text = self.lights.hex.clone().unwrap_or_default();
        match keys.key.as_str() {
            "backspace" => {
                text.pop();
            }
            "v" if keys.modifiers.secondary(cx) => {
                let pasted = cx.read_from_clipboard().and_then(|item| item.text());
                match pasted.and_then(|text| Rgb::parse(text.trim())) {
                    Some(color) => text = color.hex(),
                    None => return,
                }
            }
            key if key.len() == 1 && !keys.modifiers.modified() => {
                if !key.as_bytes()[0].is_ascii_hexdigit() || text.len() >= 6 {
                    return;
                }
                text.push_str(&key.to_uppercase());
            }
            _ => return,
        }
        match Rgb::parse(&text) {
            Some(color) => self.choose(|l| l.color = color, cx),
            None => self.lights.hex = Some(text),
        }
        cx.notify();
    }

    pub fn lighting_page(
        &self,
        device: &DeviceState,
        lights: &Lights,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let lighting = self.lighting();
        let snapshot = self.snapshot();
        let path = snapshot.and_then(|s| s.desk.path(&device.id, &s.devices));
        let page = div()
            .flex()
            .flex_col()
            .child(
                notices("lighting-notice", Self::lighting_notice(device, lights, cx), theme)
                    .below(14.),
            )
            .child(self.preview_card(device, lighting, path, theme, cx));
        if snapshot.is_some_and(|s| s.desk.shared.is_some()) {
            return page.child(Self::follows_desk(cx).draw(theme).mt(px(14.)));
        }
        let release = lighting.map(|_| {
            quiet_button(
                "release",
                say!(
                    "Leave lights alone",
                    "Não controlar as luzes",
                    "No controlar las luces",
                    "Beleuchtung nicht steuern"
                ),
                theme,
            )
            .on_click(cx.listener(|this, _, _, cx| this.set_lighting(None, cx)))
        });
        let available = |effect| is_available(effect, device, lights);
        let hint = wording::lighting_cost(lights, lighting).into();
        let effects = self.effects(hint, lighting, available, release, theme, cx);
        let shown = self.lights.last;
        let supported = lights.supported(shown.effect);
        let some = supported.is_some_and(|s| s.color || s.brightness || s.speed);
        let rows = self.light_settings(shown, supported, theme, cx);
        // The line above the first row is under the edge of the card, whichever row that is.
        let rows =
            card(theme).child(div().overflow_hidden().child(div().mt(px(-1.)).children(rows)));
        page.child(group([effects.into_any_element()], theme).mt(px(14.)))
            .child(room("light-settings", lighting.is_some() && some, rows, theme).above(14.))
    }

    /// What keeps the lights from changing.
    pub fn lighting_notice(
        device: &DeviceState,
        lights: &Lights,
        cx: &mut Context<Self>,
    ) -> Option<Notice> {
        let (title, advice) = wording::lighting_advice(device, lights)?;
        let alert = matches!(lights.status, LightStatus::InUse(_) | LightStatus::Failed(_));
        let glyph = if alert { "warning.svg" } else { "lighting.svg" };
        let act = alert.then(|| Self::retry(cx));
        Some(Notice { glyph, title: title.into(), advice: advice.into(), alert, act })
    }

    pub fn follows_desk(cx: &mut Context<Self>) -> Notice {
        let open = cx.weak_entity();
        let act = move |_: &mut Window, cx: &mut App| {
            // Fails only when the window was closed meanwhile.
            let _ = open.update(cx, |this, cx| this.show(Page::Desk, cx));
        };
        Notice {
            glyph: "desk.svg",
            title: say!("Follows the desk", "Segue a mesa", "Sigue al escritorio", "Folgt dem Schreibtisch").into(),
            advice: say!("One effect for all devices is on. Turn it off there to choose here.", "Um efeito para todos os dispositivos está ligado. Desligue-o lá para escolher aqui.", "Hay un efecto activo para todos los dispositivos. Desactívalo allí para elegir aquí.", "Ein Effekt für alle Geräte ist aktiv. Schalten Sie ihn dort aus, um hier zu wählen.").into(),
            alert: false,
            act: Some((say!("Open the desk", "Abrir a mesa", "Abrir el escritorio", "Schreibtisch öffnen"), Rc::new(act))),
        }
    }

    /// The same as `light_settings`, for a column.
    pub fn light_column(
        &self,
        lighting: Lighting,
        supported: Option<Supported>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        const GAP: f32 = 12.;
        let has = |part: fn(Supported) -> bool| supported.is_some_and(part);
        let mut slider = |label, drag, value: u8| {
            let track = self.percent_slider(label, drag, value, theme, cx);
            column_row(label, track, percent_text(value))
        };
        let brightness = slider(
            say!("Brightness", "Brilho", "Brillo", "Helligkeit"),
            Drag::Brightness,
            lighting.brightness,
        );
        let speed =
            slider(say!("Speed", "Velocidade", "Velocidad", "Tempo"), Drag::Speed, lighting.speed);
        let color = div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(swatches(lighting.color, 26., pick_light, theme, cx).gap_0().justify_between())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.hue_bar(lighting.color, Drag::Hue, theme, cx))
                    .child(self.hex_field(lighting.color, theme, cx)),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(room("brightness", has(|s| s.brightness), brightness, theme).gap(GAP))
            .child(room("speed", has(|s| s.speed), speed, theme).gap(GAP))
            .child(room("color", has(|s| s.color), color, theme).gap(GAP))
    }

    /// Color, brightness and speed. Those that the effect does not have are closed.
    pub fn light_settings(
        &self,
        lighting: Lighting,
        supported: Option<Supported>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> [Room; 4] {
        let has = |part: fn(Supported) -> bool| supported.is_some_and(part);
        let colors = settings_row(say!("Color", "Cor", "Color", "Farbe"), None, theme)
            .child(swatches(lighting.color, 32., pick_light, theme, cx));
        let custom = settings_row(
            say!("Custom color", "Cor personalizada", "Color personalizado", "Eigene Farbe"),
            None,
            theme,
        )
        .child(self.hue_bar(lighting.color, Drag::Hue, theme, cx))
        .child(self.hex_field(lighting.color, theme, cx));
        let mut row = |label, drag, value| self.percent_row(label, drag, value, theme, cx);
        let brightness = row(
            say!("Brightness", "Brilho", "Brillo", "Helligkeit"),
            Drag::Brightness,
            lighting.brightness,
        );
        let speed =
            row(say!("Speed", "Velocidade", "Velocidad", "Tempo"), Drag::Speed, lighting.speed);
        [
            line("colors", has(|s| s.color), colors, theme),
            line("custom", has(|s| s.color), custom, theme),
            line("brightness", has(|s| s.brightness), brightness, theme),
            line("speed", has(|s| s.speed), speed, theme),
        ]
    }

    /// The lights of a device over its drawing.
    pub fn led_dots(
        &self,
        device: &DeviceState,
        lighting: Option<Lighting>,
        path: Option<Path>,
        theme: Theme,
    ) -> Vec<Div> {
        let leds = assets::leds(device.kind);
        let position = |led: &assets::Led| match path {
            Some(path) => {
                let [x, y, w, h] = led.place.map(f64::from);
                path.at(x + w / 2., y + h / 2.)
            }
            None => led.position,
        };
        let mut positions: Vec<_> = leds.iter().map(position).collect();
        if device.kind == DeviceKind::Mouse {
            let bands = (0..OUTLINE).map(|i| (i as f64 + 0.5) / OUTLINE as f64);
            positions.extend(bands.map(|y| path.map_or(y, |path| path.at(0.5, y))));
        }
        let level = device.level.map(|l| l.percent);
        let colors = match (lighting, self.lights.preview) {
            (None, _) => vec![Rgb::BLACK; positions.len()],
            (Some(l), Some(started)) => {
                frame(&l, level, &positions, started.elapsed().as_secs_f64())
            }
            // At this moment every effect is well lit.
            (Some(l), None) => frame(&Lighting { speed: 40, ..l }, level, &positions, 2.2),
        };
        let mut colors = self.lights.glow(&device.id, colors);
        let around = colors.split_off(leds.len());
        let corner = match device.kind {
            DeviceKind::Keyboard | DeviceKind::Memory | DeviceKind::Graphics => px(2.),
            DeviceKind::Lighting => px(1.5),
            _ => px(99.),
        };
        let dot = |(led, color): (assets::Led, Rgb)| {
            let color = glow(color);
            let halo = BoxShadow {
                color: color.opacity(0.45),
                offset: point(px(0.), px(0.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            };
            let [x, y, w, h] = led.place;
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w))
                .h(relative(h))
                .rounded(corner)
                .bg(theme.border)
                .when(color.a > 0., |s| s.shadow(vec![halo]))
                .child(div().size_full().rounded(corner).bg(color))
        };
        let outline = (!around.is_empty()).then(|| outline(around));
        outline.into_iter().chain(leds.into_iter().zip(colors).map(dot)).collect()
    }

    pub fn play_button(&self, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = if self.lights.preview.is_some() {
            say!("Stop preview", "Parar prévia", "Detener vista previa", "Vorschau stoppen")
        } else {
            say!("See it move", "Ver em movimento", "Ver en movimiento", "In Bewegung sehen")
        };
        quiet_button("play", label, theme).on_click(cx.listener(|this, _, _, cx| this.play(cx)))
    }

    fn preview_card(
        &self,
        device: &DeviceState,
        lighting: Option<Lighting>,
        path: Option<Path>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let dark = theme.unlit();
        let leds = self.led_dots(device, lighting, path, dark);
        card(theme)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(px(216.))
            .child(drawing_of(device.kind, 440., 184., leds, dark))
            .when(lighting.is_some_and(|l| l.effect.is_animated()), |s| {
                let button = self.play_button(theme, cx);
                s.child(div().absolute().right(px(14.)).bottom(px(14.)).child(button))
            })
    }

    pub fn effect_choices(
        &self,
        lighting: Option<Lighting>,
        available: impl Fn(Effect) -> bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> [Stateful<Div>; 8] {
        Effect::ALL.map(|effect| {
            let selected = lighting.is_some_and(|l| l.effect == effect);
            let label = wording::effect(effect);
            let choice = option(label, selected, theme).h(px(34.)).px(px(0.));
            if available(effect) {
                choice.on_click(cx.listener(move |this, _, _, cx| {
                    this.choose(|l| l.effect = effect, cx);
                }))
            } else {
                choice
                    .aria_label(say!([
                        "{label}, not available here",
                        "{label}, não disponível aqui",
                        "{label}, no disponible aquí",
                        "{label}, hier nicht verfügbar"
                    ]))
                    .tab_stop(false)
                    .cursor_default()
                    .opacity(0.4)
                    // It does not answer to the mouse.
                    .child(div().absolute().inset_0().occlude())
            }
        })
    }

    /// The choice of an effect, for a `group`.
    pub fn effects(
        &self,
        hint: SharedString,
        lighting: Option<Lighting>,
        available: impl Fn(Effect) -> bool,
        release: Option<Stateful<Div>>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let options = self.effect_choices(lighting, available, theme, cx);
        let columns = if self.page_width() > 740. { 8 } else { 4 };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(18.))
            .pt(px(12.))
            .pb(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(say!("Effect", "Efeito", "Efecto", "Effekt")),
                            )
                            .child(small(hint, theme)),
                    )
                    .children(release),
            )
            .child(choices(
                div().grid().grid_cols(columns).gap(px(7.)),
                "effects",
                lighting.and_then(|l| effect_index(l.effect)),
                options,
                9.,
                theme,
            ))
    }

    fn percent_row(
        &self,
        label: &'static str,
        drag: Drag,
        value: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        settings_row(label, None, theme)
            .child(self.percent_slider(label, drag, value, theme, cx))
            .child(percent_text(value))
    }

    fn percent_slider(
        &self,
        label: &'static str,
        drag: Drag,
        value: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let track = Slider { label, value, min: 0, max: 100 };
        slider(track, self.sliders[drag as usize].clone(), theme)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(drag, event, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let Some(step) = arrow(event) else { return };
                let next = |value: u8| value.saturating_add_signed(step).min(100);
                this.choose(
                    |l| match drag {
                        Drag::Speed => l.speed = next(l.speed),
                        _ => l.brightness = next(l.brightness),
                    },
                    cx,
                );
            }))
    }

    /// For the lights with `Drag::Hue`, for the window with `Drag::Accent`.
    pub fn hue_bar(
        &self,
        color: Rgb,
        drag: Drag,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hue = color.hue();
        let part = |i: u32| {
            let stop = |i: u32, at| linear_color_stop(solid(Rgb::from_hue(f64::from(i) / 6.)), at);
            div()
                .flex_1()
                .h_full()
                .when(i == 0, |s| s.rounded_l(px(7.)))
                .when(i == 5, |s| s.rounded_r(px(7.)))
                .bg(linear_gradient(90., stop(i, 0.), stop(i + 1, 1.)))
        };
        div()
            .id("hue")
            .role(Role::Slider)
            .aria_label(say!("Hue", "Matiz", "Tono", "Farbton"))
            .aria_numeric_value((hue * 360.).round())
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(360.)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex()
            .flex_1()
            .items_center()
            .max_w(px(330.))
            .h(thumb::SIZE)
            .rounded(px(10.))
            .bg(theme.surface)
            .focus_visible(focus_ring(theme))
            .child(crate::widgets::measure(self.sliders[drag as usize].clone()))
            .child(div().flex().w_full().h(px(14.)).children((0..6).map(part)))
            .child(
                div().absolute().top_0().left_0().right(thumb::SIZE).h_full().child(
                    div()
                        .absolute()
                        .left(relative(hue as f32))
                        .size(thumb::SIZE)
                        .rounded(px(10.))
                        .border_1()
                        .border_color(theme.text_muted)
                        .bg(gpui::white()),
                ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(drag, event, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(event) {
                    let next = Rgb::from_hue(color.hue() + f64::from(step) / 100.);
                    match drag {
                        Drag::Accent => this.pick_accent(next, cx),
                        _ => this.choose(|l| l.color = next, cx),
                    }
                }
            }))
    }

    fn hex_field(&self, color: Rgb, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match &self.lights.hex {
            Some(typed) => format!("#{typed}_"),
            None => format!("#{}", color.hex()),
        };
        control(
            "hex",
            say!(
                "Color code, six hexadecimal digits",
                "Código da cor, seis dígitos hexadecimais",
                "Código de color, seis dígitos hexadecimales",
                "Farbcode, sechs hexadezimale Ziffern"
            )
            .into(),
            theme,
        )
        .role(Role::TextInput)
        .aria_value(SharedString::from(text.clone()))
        .cursor_text()
        .flex()
        .flex_none()
        .items_center()
        .w(px(88.))
        .h(px(30.))
        .px(px(10.))
        .rounded(px(8.))
        .border_color(theme.fill)
        .bg(theme.fill)
        .font_weight(FontWeight::SEMIBOLD)
        .focus(|s| s.border_color(theme.accent))
        .child(text)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            this.type_color(event, cx);
        }))
    }
}

/// A row that comes and goes, together with the line above it.
pub fn line(id: &'static str, open: bool, row: Div, theme: Theme) -> Room {
    room(id, open, row.border_t_1().border_color(theme.border), theme)
}

type Pick = fn(&mut Main, Rgb, &mut Context<Main>);

fn pick_light(main: &mut Main, color: Rgb, cx: &mut Context<Main>) {
    main.choose(|l| l.color = color, cx);
}

pub fn swatches(current: Rgb, size: f32, pick: Pick, theme: Theme, cx: &mut Context<Main>) -> Div {
    div().flex().flex_none().gap(px(4.)).children(swatch_colors().map(|(value, name)| {
        let color = Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        let selected = color == current;
        control(name, name.into(), theme)
            .aria_selected(selected)
            .flex()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded(px(size / 2.))
            .border_2()
            .border_color(if selected { theme.accent } else { theme.surface })
            .bg(theme.surface)
            .child(touch(true, size / 2., theme))
            .child(
                div()
                    .size(px(size - 8.))
                    .rounded(px(size / 2. - 4.))
                    .border_1()
                    .border_color(theme.text_muted.opacity(0.35))
                    .bg(solid(color)),
            )
            .on_click(cx.listener(move |this, _, _, cx| pick(this, color, cx)))
    }))
}

/// The battery level is only for a device that tells it.
pub fn is_available(effect: Effect, device: &DeviceState, lights: &Lights) -> bool {
    lights.supported(effect).is_some() && (effect != Effect::Battery || device.level.is_some())
}

pub fn solid(color: Rgb) -> Hsla {
    let channel = |c: u8| f32::from(c) / 255.;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: 1. }.into()
}

/// A light over an unlit LED: a darker light is a more transparent one.
/// The colors of the light around a mouse, from its front to its back.
const OUTLINE: usize = 24;

/// A line of light along the edge of a mouse, with one color for each band from top to bottom.
fn outline(colors: Vec<Rgb>) -> Div {
    let paint = move |all: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        // In the units of the drawing, which leaves 2 of them free on each side.
        let unit = all.size.width / 70.;
        let edge = all.inset(unit * 2.);
        // On whole pixels, or two bands would both draw the one between them.
        let scale = window.scale_factor();
        let at = |i: usize| {
            let y = all.top() + all.size.height * (i as f32 / colors.len() as f32);
            px((f32::from(y) * scale).round() / scale)
        };
        for (i, color) in colors.iter().enumerate() {
            let color = glow(*color);
            if color.a == 0. {
                continue;
            }
            // Beyond the drawing at both ends, where its shine goes.
            let above = if i == 0 { unit * 6. } else { px(0.) };
            let below = if i + 1 == colors.len() { unit * 6. } else { px(0.) };
            let band = Bounds::from_corners(
                point(all.left() - unit * 6., at(i) - above),
                point(all.right() + unit * 6., at(i + 1) + below),
            );
            window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
                // The shine, and then the line itself.
                for (width, share) in [(8., 0.1), (5., 0.2), (2.2, 1.)] {
                    let ring = edge.dilate(unit * (width / 2.));
                    let line = quad(
                        ring,
                        unit * (32. + width / 2.),
                        gpui::transparent_black(),
                        unit * width,
                        color.opacity(share),
                        BorderStyle::Solid,
                    );
                    window.paint_quad(line);
                }
            });
        }
    };
    div().absolute().inset_0().child(canvas(|_, _, _| (), paint).size_full())
}

fn glow(color: Rgb) -> Hsla {
    let max = color.0.max(color.1).max(color.2);
    if max == 0 {
        return gpui::transparent_black();
    }
    let channel = |c: u8| f32::from(c) / f32::from(max);
    let alpha = f32::from(max) / 255.;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: alpha }.into()
}
