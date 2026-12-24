//! The page of one device: level, history and alert settings.

use gpui::{
    AnimationExt, AnyElement, App, Context, Div, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Role, SharedString, Stateful, Window, div, prelude::*, px,
};
use hub_core::{AlertRule, Design, DeviceState, Level, Rgb, Status, say};
use hub_ipc::{Request, Response};
use jiff::Zoned;

use std::rc::Rc;
use std::time::Instant;

use crate::chart::{self, Chart, Range};
use crate::motion::{spring, toward};
use crate::theme::Theme;
use crate::widgets::{
    Act, Notice, Slider, caption, card, drawing, focus_ring, group, level_color, level_now,
    notices, option, segments, settings_row, slider, small, switch, thumb,
};
use crate::{Drag, Main, Tab, aside, assets, muted, page_title, wording};

impl Main {
    /// Loads the history of the open device, again whenever its level changed.
    pub fn load_history(&mut self, cx: &mut Context<Self>) {
        let wanted = self.opened().map(|d| (d.id.clone(), d.level));
        if wanted == self.loaded {
            return;
        }
        if wanted.as_ref().map(|w| &w.0) != self.loaded.as_ref().map(|l| &l.0) {
            self.history.clear();
        }
        self.loaded = wanted.clone();
        let Some((id, _)) = wanted.clone().filter(|(_, level)| level.is_some()) else { return };
        let reply =
            cx.background_executor().spawn(async move { hub_ipc::call(&Request::History { id }) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            // Fails only when the window was closed meanwhile.
            let _ = this.update(cx, |this, cx| match reply {
                _ if this.loaded != wanted => {} // another device or level by now
                Ok(Response::History(samples)) => {
                    this.history = samples;
                    cx.notify();
                }
                other => {
                    eprintln!("no history: {other:?}");
                    this.loaded = None;
                }
            });
        })
        .detach();
    }

    /// The rule to show, which may not have reached the agent yet.
    pub fn rule(&self, device: &DeviceState) -> AlertRule {
        match &self.draft {
            Some((id, rule)) if *id == device.id => *rule,
            _ => device.alert,
        }
    }

    fn change_rule(&mut self, change: impl FnOnce(&mut AlertRule), cx: &mut Context<Self>) {
        let Some(device) = self.opened() else { return };
        let mut rule = self.rule(device);
        change(&mut rule);
        rule.percent = rule.percent.clamp(AlertRule::MIN, AlertRule::MAX);
        self.draft = Some((device.id.clone(), rule));
        cx.notify();
    }

    /// Sends the draft. One request at a time, so an older value never lands last.
    fn save_rule(&mut self, cx: &mut Context<Self>) {
        let Some((id, rule)) = self.draft.clone().filter(|_| !self.saving) else { return };
        self.saving = true;
        let sent = self.draft.clone();
        let reply = cx
            .background_executor()
            .spawn(async move { hub_ipc::call(&Request::SetAlert { id, rule }) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match reply {
                    Ok(Response::Ok) if this.draft != sent => {
                        if this.dragging.is_none() {
                            this.save_rule(cx);
                        }
                    }
                    Ok(Response::Ok) => {} // kept until the next snapshot brings it
                    other => {
                        eprintln!("the rule was not saved: {other:?}");
                        this.draft = None;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn start_drag(&mut self, drag: Drag, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.dragging = Some(drag);
        self.slide_to(drag, event.position.x, cx);
    }

    pub fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.settings.themes.is_held() {
            if !event.dragging() {
                self.end_drag(cx); // released outside the window
            } else if self.settings.themes.pull(event.position.x, Instant::now()) {
                cx.notify();
            }
            return;
        }
        if self.dragging.is_none() && !self.is_moving_device() && !self.is_moving_point() {
            return;
        }
        if !event.dragging() {
            self.end_drag(cx); // released outside the window
        } else if let Some(drag) = self.dragging {
            self.slide_to(drag, event.position.x, cx);
        } else if self.is_moving_point() {
            self.move_curve_point(event.position, cx);
        } else {
            self.move_device(event.position, cx);
        }
    }

    pub fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.drop_device(cx);
        self.drop_curve_point(cx);
        if self.settings.themes.is_held() {
            self.settings.themes.let_go(Instant::now());
            cx.notify();
        }
        match self.dragging.take() {
            Some(Drag::Alert) => self.save_rule(cx),
            Some(Drag::Fan) => self.save_fan(cx),
            Some(Drag::Accent) => self.change_settings(|_| {}, cx),
            Some(_) => self.save_lighting(cx),
            None => {}
        }
    }

    fn slide_to(&mut self, drag: Drag, x: gpui::Pixels, cx: &mut Context<Self>) {
        let bounds = self.sliders[drag as usize].get();
        let half = thumb::SIZE / 2.;
        let fraction = ((x - bounds.left() - half) / (bounds.size.width - half * 2.)).clamp(0., 1.);
        let percent = (fraction * 100.).round() as u8;
        match drag {
            Drag::Alert => {
                let span = f32::from(AlertRule::MAX - AlertRule::MIN);
                let percent = AlertRule::MIN + (fraction * span).round() as u8;
                self.change_rule(|rule| rule.percent = percent, cx);
            }
            Drag::Brightness => self.change_lighting(|l| l.brightness = percent, cx),
            Drag::Fan => self.slide_fan(percent, cx),
            Drag::Speed => self.change_lighting(|l| l.speed = percent, cx),
            Drag::Accent => self.show_accent(Rgb::from_hue(fraction.min(0.995).into()), cx),
            // The end of the bar is red again, which would throw the thumb back to the start.
            Drag::Hue => {
                let hue = f64::from(fraction.min(0.995));
                self.change_lighting(|l| l.color = Rgb::from_hue(hue), cx);
            }
        }
    }

    pub fn device_page(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let borrowed = device.borrowed.as_ref().map(|b| self.borrowed_row(b, theme, cx));
        self.device_pages(device, theme, cx)
            .children(borrowed.map(|row| group([row.into_any_element()], theme).mt(px(20.))))
    }

    pub fn device_title(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let title = page_title(device.name.clone());
        match (&device.lights, device.has_battery()) {
            (None, _) => title,
            (Some(_), false) => {
                let link = wording::link(device.link);
                let origin = format!("{}, {link}", wording::kind(device.kind));
                title.child(muted(origin, theme).flex_none())
            }
            (Some(_), true) => title.child(aside(self.tabs(theme, cx))),
        }
    }

    fn device_pages(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().pt(px(16.)).child(match &device.lights {
            Some(lights) if !device.has_battery() || self.tab() == Tab::Lighting => {
                self.lighting_page(device, lights, theme, cx)
            }
            _ => self.battery_page(device, theme, cx),
        })
    }

    /// The Stage begins with the lights, as it shows the level beside them. On USB the battery
    /// matters less, and some devices do not even tell it.
    pub fn tab(&self) -> Tab {
        let lights = self.design == Design::Stage || self.on_usb();
        let first = if lights { Tab::Lighting } else { Tab::Battery };
        self.tab.unwrap_or(first)
    }

    pub fn tabs(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let tabs = [
            (say!("Battery", "Bateria", "Batería", "Akku"), Tab::Battery),
            (say!("Lighting", "Iluminação", "Iluminación", "Beleuchtung"), Tab::Lighting),
        ]
        .map(|(label, target)| {
            option(label, self.tab() == target, theme).role(Role::Tab).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = Some(target);
                    this.stop_preview(cx);
                    cx.notify();
                },
            ))
        });
        segments("tabs", Some(self.tab() as usize), tabs, theme)
    }

    /// What the state of the battery means, and what to do.
    /// A button that reads the devices again.
    pub fn retry(cx: &mut Context<Self>) -> (&'static str, Act) {
        let main = cx.weak_entity();
        let act = move |_: &mut Window, cx: &mut App| {
            // Fails only when the window was closed meanwhile.
            let _ = main.update(cx, |_, cx| Self::refresh(cx));
        };
        (say!("Try again", "Tentar de novo", "Reintentar", "Erneut versuchen"), Rc::new(act))
    }

    pub fn battery_notice(device: &DeviceState, cx: &mut Context<Self>) -> Option<Notice> {
        let alert = device.needs_attention();
        let retry = matches!(device.status, Status::NoReading | Status::InUseElsewhere);
        let glyph = match device.status {
            Status::Asleep => "moon.svg",
            _ if alert => "warning.svg",
            _ => assets::icon(device.kind),
        };
        let (title, advice) = (wording::title(device).into(), wording::advice(device)?.into());
        Some(Notice { glyph, title, advice, alert, act: retry.then(|| Self::retry(cx)) })
    }

    fn battery_page(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let now = Zoned::now();
        let title = wording::title(device);
        let page = div()
            .flex()
            .flex_col()
            .child(notices("battery-notice", Self::battery_notice(device, cx), theme).below(14.));
        match device.level {
            Some(level) => page
                .child(
                    div().flex().gap(px(12.)).child(self.level_card(device, &now, theme)).child(
                        card(theme)
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .px(px(20.))
                            .py(px(16.))
                            .child(self.history(device, level, &now, theme, cx)),
                    ),
                )
                .child(group(life_rows(device, &now, theme), theme).mt(px(14.)))
                .child(caption(say!("Alerts", "Avisos", "Avisos", "Warnungen"), theme))
                .child(group(self.alert_rows(device, theme, cx), theme)),
            None => page.child(
                card(theme)
                    .flex()
                    .items_center()
                    .gap(px(28.))
                    .p(px(28.))
                    .child(drawing(device, 180., 130., theme))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(18.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .children(match device.status {
                                Status::PluggedIn | Status::Checking => Some(title),
                                _ if device.has_battery() => Some(say!(
                                    "No level read yet",
                                    "Nenhum nível lido ainda",
                                    "Aún no se ha leído el nivel",
                                    "Noch kein Stand gelesen"
                                )),
                                _ => None, // the notice above says it all
                            }),
                    ),
            ),
        }
    }

    fn level_card(&self, device: &DeviceState, now: &Zoned, theme: Theme) -> Div {
        let seen = wording::seen(device, now).unwrap_or_default();
        let current = device.status == Status::Active;
        let read = if current {
            say!("Read", "Lido", "Leído", "Gelesen")
        } else {
            say!("Last read", "Última leitura", "Última lectura", "Zuletzt gelesen")
        };
        card(theme)
            .flex()
            .flex_none()
            .flex_col()
            .w(px(216.))
            .min_h(px(236.))
            .px(px(20.))
            .py(px(18.))
            .child(
                div()
                    .text_size(px(52.))
                    .line_height(px(56.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(level_color(device, theme.text, theme))
                    .children(level_now(device)),
            )
            .child(div().mt(px(4.)).font_weight(FontWeight::SEMIBOLD).child(wording::title(device)))
            .child(small(format!("{read} {seen}, {}", wording::link(device.link)), theme))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .pt(px(12.))
                    .child(drawing(device, 160., 92., theme)),
            )
    }

    /// The chart of the levels, with its range and its axis.
    pub fn history(
        &self,
        device: &DeviceState,
        level: Level,
        now: &Zoned,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        // The newest level may be too recent to have its own sample.
        let mut samples = self.history.clone();
        if samples.last().is_some_and(|last| last.at < level.read_at) {
            samples.push(hub_core::Sample {
                at: level.read_at,
                percent: level.percent,
                charging: device.is_charging(),
            });
        }
        let tip = self.cursor.map(|at| (at, chart::describe(&samples, self.range, at, now)));
        let label: SharedString = match &tip {
            Some((_, text)) => text.clone().into(),
            None => say!(
                "Battery history. Use the arrow keys to read values.",
                "Histórico da bateria. Use as setas para ler os valores.",
                "Historial de la batería. Usa las flechas para leer los valores.",
                "Akkuverlauf. Lesen Sie die Werte mit den Pfeiltasten."
            )
            .into(),
        };
        let low = device.is_low();
        let end = now.timestamp().as_second().max(0) as u64;
        let (alert, cursor) = (self.rule(device).percent, self.cursor);
        // Another range stretches the time. Its logarithm, so that this looks even.
        let span = toward((self.range.seconds() as f32).ln(), 0.0005);
        let chart = move |span: f32| Chart {
            line: if low { theme.warning_strong } else { theme.quiet_accent },
            samples,
            span: f64::from(span).exp(),
            now: end,
            alert,
            cursor,
            theme,
        };
        let (bounds, area) = (self.chart_bounds.clone(), self.chart_bounds.clone());
        let at = Range::ALL.iter().position(|r| *r == self.range);
        let ranges = Range::ALL.map(|range| {
            option(range.label(), range == self.range, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.range = range;
                    this.cursor = None;
                    cx.notify();
                },
            ))
        });
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(14.))
                    .child(div().font_weight(FontWeight::BOLD).child(say!(
                        "History",
                        "Histórico",
                        "Historial",
                        "Verlauf"
                    )))
                    .child(segments("ranges", at, ranges, theme)),
            )
            .child(
                div()
                    .id("chart")
                    .role(Role::Image)
                    .aria_label(label)
                    .focusable()
                    .tab_stop(true)
                    .relative()
                    .flex_1()
                    .min_h(px(134.))
                    .bg(theme.surface)
                    .focus_visible(focus_ring(theme))
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        let b = bounds.get();
                        let at = (event.position.x - b.left()) / b.size.width;
                        this.cursor = Some(at.clamp(0., 1.));
                        cx.notify();
                    }))
                    .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                        if !inside {
                            this.cursor = None;
                            cx.notify();
                        }
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if let Some(step) = arrow(event) {
                            let at = this.cursor.unwrap_or(1.) + f32::from(step) / 50.;
                            this.cursor = Some(at.clamp(0., 1.));
                            cx.notify();
                        }
                    }))
                    .child(div().absolute().inset_0().overflow_hidden().child(
                        div().size_full().with_spring("span", span, move |s, span| {
                            s.child(chart(span).element(area).size_full())
                        }),
                    ))
                    .children(tip.map(|(at, text)| {
                        let tip = div()
                            .absolute()
                            .top(px(-8.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .bg(theme.text)
                            .text_color(theme.background)
                            .text_size(px(12.))
                            .whitespace_nowrap()
                            .child(text);
                        // Stays inside the chart on both ends.
                        if at < 0.5 {
                            tip.left(gpui::relative(at)).ml(px(6.))
                        } else {
                            tip.right(gpui::relative(1. - at)).mr(px(6.))
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .mt(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(theme.text_muted)
                    .children(self.range.axis(now))
                    .with_spring(self.range.label(), spring(true).from(0.), |s, share| {
                        s.opacity(share)
                    }),
            )
    }

    /// The level, a notification and only one of them.
    pub fn alert_controls(
        &self,
        device: &DeviceState,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> [Stateful<Div>; 3] {
        let rule = self.rule(device);
        let track = Slider {
            label: say!(
                "Alert when it reaches",
                "Avisar ao chegar em",
                "Avisar al llegar a",
                "Warnen bei Erreichen von"
            ),
            value: rule.percent,
            min: AlertRule::MIN,
            max: AlertRule::MAX,
        };
        let level = slider(track, self.sliders[Drag::Alert as usize].clone(), theme)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.start_drag(Drag::Alert, event, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(event) {
                    this.change_rule(|r| r.percent = r.percent.saturating_add_signed(step), cx);
                    this.save_rule(cx);
                }
            }));
        let notify = switch(
            "notify",
            say!(
                "Show a notification",
                "Mostrar uma notificação",
                "Mostrar una notificación",
                "Benachrichtigung anzeigen"
            ),
            rule.notify,
            theme,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.change_rule(|r| r.notify = !r.notify, cx);
            this.save_rule(cx);
        }));
        let once = switch(
            "once",
            say!(
                "Alert once per discharge",
                "Avisar uma vez por descarga",
                "Avisar una vez por descarga",
                "Einmal pro Entladung warnen"
            ),
            rule.once,
            theme,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.change_rule(|r| r.once = !r.once, cx);
            this.save_rule(cx);
        }));
        [level, notify, once]
    }

    fn alert_rows(
        &self,
        device: &DeviceState,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let [level, notify, once] = self.alert_controls(device, theme, cx);
        let value = percent_text(self.rule(device).percent);
        let once_hint = say!(
            [
                "Otherwise, again at every {}% lost",
                "Senão, de novo a cada {}% perdidos",
                "Si no, de nuevo cada {}% perdido",
                "Sonst erneut nach je {}% Verlust"
            ],
            AlertRule::REPEAT_STEP
        );
        let limit_hint = if device.coarse {
            say!(
                "The dashed line in the chart. This device reports its level in steps of 10%.",
                "A linha tracejada no gráfico. Este dispositivo informa o nível em passos de 10%.",
                "La línea discontinua del gráfico. Este dispositivo informa de su nivel en \
                     pasos del 10%.",
                "Die gestrichelte Linie im Diagramm. Dieses Gerät meldet seinen Stand in \
                     Schritten von 10%."
            )
        } else {
            say!(
                "The dashed line in the chart",
                "A linha tracejada no gráfico",
                "La línea discontinua del gráfico",
                "Die gestrichelte Linie im Diagramm"
            )
        };
        let rows = [
            settings_row(
                say!(
                    "Alert when it reaches",
                    "Avisar ao chegar em",
                    "Avisar al llegar a",
                    "Warnen bei Erreichen von"
                ),
                Some(limit_hint.into()),
                theme,
            )
            .child(level)
            .child(value),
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
                Some(once_hint.into()),
                theme,
            )
            .child(once),
        ];
        rows.map(IntoElement::into_any_element).into()
    }
}

/// How long the battery lasts, and its last charge.
pub fn life_rows(device: &DeviceState, now: &Zoned, theme: Theme) -> Vec<AnyElement> {
    let facts = [Some(wording::battery_life(device)), wording::charge(device, now)];
    let row = |(label, value, hint): (_, String, String)| {
        settings_row(label, Some(hint.into()), theme)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
            .into_any_element()
    };
    facts.into_iter().flatten().map(row).collect()
}

/// Beside a slider.
pub fn percent_text(percent: u8) -> Div {
    div()
        .flex_none()
        .w(px(40.))
        .text_right()
        .font_weight(FontWeight::SEMIBOLD)
        .child(format!("{percent}%"))
}

/// -1 or 1 for the arrow keys.
pub fn arrow(event: &KeyDownEvent) -> Option<i8> {
    match event.keystroke.key.as_str() {
        "left" | "down" => Some(-1),
        "right" | "up" => Some(1),
        _ => None,
    }
}
