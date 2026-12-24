//! The lights of one device, and the controls shared with the desk: preview, effect, color, brightness and speed.

use std::time::{Duration, Instant};

use gpui::{
    Context, Div, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, Rgba, Role,
    SharedString, Stateful, div, linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use hub_core::{DeviceState, Effect, LightStatus, Lighting, Lights, Path, Rgb, Supported, frame};
use hub_ipc::{Request, Response};

use crate::device_page::arrow;
use crate::theme::Theme;
use crate::widgets::{
    Slider, button, card, control, drawing_with, focus_ring, notice, option, quiet_button,
    settings_row, slider, thumb,
};
use crate::{Drag, Main, Page, assets, wording};

const PREVIEW: Duration = Duration::from_secs(6);
const PREVIEW_FRAME: Duration = Duration::from_millis(50);

const SWATCHES: [(u32, &str); 12] = [
    (0xFF3B30, "Red"),
    (0xFF7A1A, "Orange"),
    (0xFFC400, "Amber"),
    (0xB6E01F, "Lime"),
    (0x22C55E, "Green"),
    (0x14C8B0, "Teal"),
    (0x19B5FF, "Cyan"),
    (0x2F6BFF, "Blue"),
    (0x7A4DFF, "Violet"),
    (0xD43CFF, "Magenta"),
    (0xFF3D8B, "Pink"),
    (0xFFFFFF, "White"),
];

#[derive(Default)]
pub struct LightEditor {
    /// A choice of a page, not confirmed by the agent yet. The inner `None` leaves the lights
    /// alone or, on the desk, gives the devices their own.
    pub draft: Option<(Page, Option<Lighting>)>,
    pub saving: bool,
    /// Digits typed so far in the color field.
    hex: Option<String>,
    preview: Option<Instant>,
}

impl LightEditor {
    pub fn reset(&mut self) {
        self.hex = None;
        self.preview = None;
    }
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
            Page::Dashboard | Page::Fans | Page::Settings => return,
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
        let started = Instant::now();
        self.lights.preview = Some(started);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PREVIEW_FRAME).await;
                let playing = this.update(cx, |this, cx| {
                    if this.lights.preview != Some(started) {
                        return false;
                    }
                    if started.elapsed() >= PREVIEW {
                        this.lights.preview = None;
                    }
                    cx.notify();
                    this.lights.preview.is_some()
                });
                if !playing.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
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
            .children(wording::lighting_advice(device, lights).map(|(title, advice)| {
                let failed =
                    matches!(lights.status, LightStatus::InUse(_) | LightStatus::Failed(_));
                notice("lighting.svg", title, advice, false, theme).when(failed, |s| {
                    s.child(
                        button("retry", "Try again", theme)
                            .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx))),
                    )
                })
            }))
            .child(self.preview_card(device, lighting, path, theme, cx));
        if snapshot.is_some_and(|s| s.desk.shared.is_some()) {
            let advice = "One effect for all devices is on. Turn it off there to choose here.";
            return page.child(
                notice("desk.svg", "Follows the desk", advice, false, theme).mt(px(3.)).child(
                    quiet_button("desk", "Open the desk", theme)
                        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Desk, cx))),
                ),
            );
        }
        let release = lighting.map(|_| {
            quiet_button("release", "Leave lights alone", theme)
                .on_click(cx.listener(|this, _, _, cx| this.set_lighting(None, cx)))
        });
        let available = |effect| {
            lights.supported(effect).is_some()
                && (effect != Effect::Battery || device.level.is_some())
        };
        let hint = wording::lighting_cost(lights, lighting).into();
        let supported = lighting.and_then(|l| lights.supported(l.effect));
        page.child(self.effect_card(hint, lighting, available, release, theme, cx))
            .children(lighting.zip(supported).map(|(l, s)| self.light_settings(l, s, theme, cx)))
    }

    /// Color, brightness and speed, as far as the effect has them.
    pub fn light_settings(
        &self,
        lighting: Lighting,
        supported: Supported,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .when(supported.color, |s| {
                s.child(settings_row("Color", None, theme).child(swatches(
                    lighting.color,
                    theme,
                    cx,
                )))
                .child(
                    settings_row("Custom color", None, theme)
                        .child(self.hue_bar(lighting.color, theme, cx))
                        .child(self.hex_field(lighting.color, theme, cx)),
                )
            })
            .when(supported.brightness, |s| {
                s.child(self.percent_row(
                    "Brightness",
                    Drag::Brightness,
                    lighting.brightness,
                    theme,
                    cx,
                ))
            })
            .when(supported.speed, |s| {
                s.child(self.percent_row("Speed", Drag::Speed, lighting.speed, theme, cx))
            })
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
        let positions: Vec<_> = leds.iter().map(position).collect();
        let level = device.level.map(|l| l.percent);
        let colors = match (lighting, self.lights.preview) {
            (None, _) => vec![Rgb::BLACK; leds.len()],
            (Some(l), Some(started)) => {
                frame(&l, level, &positions, started.elapsed().as_secs_f64())
            }
            // At this moment every effect is well lit.
            (Some(l), None) => frame(&Lighting { speed: 40, ..l }, level, &positions, 2.2),
        };
        let dot = |(led, color): (assets::Led, Rgb)| {
            let [x, y, w, h] = led.place;
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w))
                .h(relative(h))
                .rounded(px(1.5))
                .bg(theme.border)
                .child(div().size_full().rounded(px(1.5)).bg(glow(color)))
        };
        leds.into_iter().zip(colors).map(dot).collect()
    }

    pub fn play_button(&self, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = if self.lights.preview.is_some() { "Stop preview" } else { "See it move" };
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
        let leds = self.led_dots(device, lighting, path, theme);
        card(theme)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(px(150.))
            .child(drawing_with(device, 430., 122., leds, theme))
            .when(lighting.is_some_and(|l| l.effect.is_animated()), |s| {
                let button = self.play_button(theme, cx);
                s.child(div().absolute().right(px(14.)).bottom(px(14.)).child(button))
            })
    }

    pub fn effect_card(
        &self,
        hint: SharedString,
        lighting: Option<Lighting>,
        available: impl Fn(Effect) -> bool,
        release: Option<Stateful<Div>>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices = Effect::ALL.map(|effect| {
            let selected = lighting.is_some_and(|l| l.effect == effect);
            let label = wording::effect(effect);
            let choice = option(label, selected, theme)
                .justify_center()
                .h(px(38.))
                .border_color(if selected { theme.accent } else { theme.border });
            div().flex_1().min_w(px(110.)).child(if available(effect) {
                choice.on_click(cx.listener(move |this, _, _, cx| {
                    this.choose(|l| l.effect = effect, cx);
                }))
            } else {
                choice
                    .aria_label(format!("{label}, not available here"))
                    .tab_stop(false)
                    .cursor_default()
                    .opacity(0.4)
            })
        });
        let [a, b, c, d, e, f, g, h] = choices;
        let row = |choices: [Div; 4]| div().flex().gap(px(6.)).children(choices);
        card(theme)
            .mt(px(3.))
            .px(px(20.))
            .pt(px(12.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(44.))
                    .mb(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Effect"))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(theme.text_muted)
                                    .child(hint),
                            ),
                    )
                    .children(release),
            )
            .child(row([a, b, c, d]))
            .child(row([e, f, g, h]))
    }

    fn percent_row(
        &self,
        label: &'static str,
        drag: Drag,
        value: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let track = Slider { label, value, min: 0, max: 100 };
        settings_row(label, None, theme)
            .child(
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
                    })),
            )
            .child(div().w(px(44.)).text_right().child(format!("{value}%")))
    }

    fn hue_bar(&self, color: Rgb, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let hue = color.hue();
        let part = |i: u32| {
            let stop = |i: u32, at| linear_color_stop(solid(Rgb::from_hue(f64::from(i) / 6.)), at);
            div()
                .flex_1()
                .h_full()
                .when(i == 0, |s| s.rounded_l(px(6.)))
                .when(i == 5, |s| s.rounded_r(px(6.)))
                .bg(linear_gradient(90., stop(i, 0.), stop(i + 1, 1.)))
        };
        div()
            .id("hue")
            .role(Role::Slider)
            .aria_label("Hue")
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
            .max_w(px(260.))
            .h(thumb::SIZE)
            .rounded(px(10.))
            .bg(theme.surface)
            .focus_visible(focus_ring(theme))
            .child(crate::widgets::measure(self.sliders[Drag::Hue as usize].clone()))
            .child(div().flex().w_full().h(px(12.)).children((0..6).map(part)))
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
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(Drag::Hue, event, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(event) {
                    let turn = f64::from(step) / 100.;
                    this.choose(|l| l.color = Rgb::from_hue(l.color.hue() + turn), cx);
                }
            }))
    }

    fn hex_field(&self, color: Rgb, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match &self.lights.hex {
            Some(typed) => format!("#{typed}_"),
            None => format!("#{}", color.hex()),
        };
        control("hex", "Color code, six hexadecimal digits".into(), theme)
            .role(Role::TextInput)
            .aria_value(SharedString::from(text.clone()))
            .cursor_text()
            .flex()
            .flex_none()
            .items_center()
            .w(px(88.))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(5.))
            .border_color(theme.text_muted)
            .bg(theme.surface)
            .focus(|s| s.border_color(theme.accent))
            .child(text)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.type_color(event, cx);
            }))
    }
}

fn swatches(current: Rgb, theme: Theme, cx: &mut Context<Main>) -> Div {
    div().flex().flex_none().gap(px(6.)).children(SWATCHES.map(|(value, name)| {
        let color = Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        let selected = color == current;
        control(name, name.into(), theme)
            .aria_selected(selected)
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(5.))
            .border_color(if selected { theme.text } else { theme.border })
            .bg(solid(color))
            .when(selected, |s| s.child(div().size(px(8.)).rounded(px(4.)).bg(gpui::black())))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(|l| l.color = color, cx)))
    }))
}

fn solid(color: Rgb) -> Hsla {
    let channel = |c: u8| f32::from(c) / 255.;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: 1. }.into()
}

/// A light over an unlit LED: a darker light is a more transparent one.
fn glow(color: Rgb) -> Hsla {
    let max = color.0.max(color.1).max(color.2);
    if max == 0 {
        return gpui::transparent_black();
    }
    let channel = |c: u8| f32::from(c) / f32::from(max);
    let alpha = f32::from(max) / 255.;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: alpha }.into()
}
