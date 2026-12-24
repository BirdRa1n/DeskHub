//! The page of one device: level, history and alert settings.

use gpui::{
    Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Role,
    SharedString, Window, div, prelude::*, px,
};
use hub_core::{AlertRule, DeviceState, Level, Rgb, Status};
use hub_ipc::{Request, Response};
use jiff::Zoned;

use crate::chart::{self, Chart, Range};
use crate::theme::Theme;
use crate::widgets::{
    Slider, button, card, drawing, focus_ring, level_color, notice, option, settings_row, slider,
    switch, tab, thumb,
};
use crate::{Drag, Main, Tab, assets, heading, muted, wording};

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
    fn rule(&self, device: &DeviceState) -> AlertRule {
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
        match self.dragging.take() {
            Some(Drag::Alert) => self.save_rule(cx),
            Some(Drag::Fan) => self.save_fan(cx),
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
            // The end of the bar is red again, which would throw the thumb back to the start.
            Drag::Hue => {
                let hue = f64::from(fraction.min(0.995));
                self.change_lighting(|l| l.color = Rgb::from_hue(hue), cx);
            }
        }
    }

    pub fn device_page(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let borrowed = device.borrowed.as_ref();
        self.device_pages(device, theme, cx)
            .children(borrowed.map(|b| self.borrowed_row(b, theme, cx).mt(px(20.))))
    }

    fn device_pages(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let origin = format!("{}, {}", wording::kind(device.kind), wording::link(device.link));
        let page = div()
            .flex()
            .flex_col()
            .child(heading(device.name.clone()))
            .child(muted(origin, theme).mb(px(16.)));
        let Some(lights) = &device.lights else {
            return page.child(self.battery_page(device, theme, cx));
        };
        if !device.has_battery() {
            return page.child(self.lighting_page(device, lights, theme, cx));
        }
        let choice = |id, label, target: Tab, cx: &mut Context<Self>| {
            tab(id, label, self.tab == target, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = target;
                    this.stop_preview(cx);
                    cx.notify();
                },
            ))
        };
        page.child(
            div()
                .flex()
                .gap(px(22.))
                .mt(px(-8.))
                .mb(px(16.))
                .border_b_1()
                .border_color(theme.border)
                .child(choice("tab-battery", "Battery", Tab::Battery, cx))
                .child(choice("tab-lighting", "Lighting", Tab::Lighting, cx)),
        )
        .child(match self.tab {
            Tab::Battery => self.battery_page(device, theme, cx),
            Tab::Lighting => self.lighting_page(device, lights, theme, cx),
        })
    }

    fn battery_page(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let now = Zoned::now();
        let alert = device.needs_attention();
        let title = wording::title(device);
        let retry = matches!(device.status, Status::NoReading | Status::InUseElsewhere);
        let page = div().flex().flex_col().children(wording::advice(device).map(|advice| {
            let glyph = match device.status {
                Status::Asleep => "moon.svg",
                _ if alert => "warning.svg",
                _ => assets::icon(device.kind),
            };
            notice(glyph, title, advice, alert, theme).when(retry, |s| {
                s.child(
                    button("retry", "Try again", theme)
                        .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx))),
                )
            })
        }));
        match device.level {
            Some(level) => page
                .child(
                    div()
                        .flex()
                        .gap(px(3.))
                        .child(self.level_card(device, level, &now, theme))
                        .child(self.history_card(device, level, &now, theme, cx)),
                )
                .child(life_row(device, theme))
                .children(wording::charge(device, &now).map(|(label, value, hint)| {
                    settings_row(label, Some(hint.into()), theme)
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
                }))
                .child(div().mt(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Alerts"))
                .children(self.alert_rows(device, theme, cx)),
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
                                _ if device.has_battery() => Some("No level read yet"),
                                _ => None, // the notice above says it all
                            }),
                    ),
            ),
        }
    }

    fn level_card(&self, device: &DeviceState, level: Level, now: &Zoned, theme: Theme) -> Div {
        let seen = wording::seen(device, now).unwrap_or_default();
        let current = device.status == Status::Active;
        card(theme)
            .flex()
            .flex_none()
            .flex_col()
            .w(px(200.))
            .p(px(20.))
            .child(
                div()
                    .text_size(px(52.))
                    .line_height(px(56.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(level_color(device, theme.text, theme))
                    .child(format!("{}%", level.percent)),
            )
            .child(div().mt(px(8.)).font_weight(FontWeight::SEMIBOLD).child(wording::title(device)))
            .child(muted(format!("{} {seen}", if current { "Read" } else { "Last read" }), theme))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .pt(px(12.))
                    .child(drawing(device, 150., 90., theme)),
            )
    }

    fn history_card(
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
            None => "Battery history. Use the arrow keys to read values.".into(),
        };
        let chart = Chart {
            samples,
            range: self.range,
            now: now.timestamp().as_second().max(0) as u64,
            alert: self.rule(device).percent,
            cursor: self.cursor,
            theme,
        };
        let bounds = self.chart_bounds.clone();
        let ranges = Range::ALL.map(|range| {
            option(range.label(), range == self.range, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.range = range;
                    this.cursor = None;
                    cx.notify();
                },
            ))
        });
        card(theme)
            .flex_1()
            .min_w_0()
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(16.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("History"))
                    .child(div().flex().gap(px(2.)).children(ranges)),
            )
            .child(
                div()
                    .id("chart")
                    .role(Role::Image)
                    .aria_label(label)
                    .focusable()
                    .tab_stop(true)
                    .relative()
                    .h(px(150.))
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
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .child(chart.element(self.chart_bounds.clone()).size_full()),
                    )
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
                    .children(self.range.axis(now)),
            )
    }

    fn alert_rows(&self, device: &DeviceState, theme: Theme, cx: &mut Context<Self>) -> [Div; 3] {
        let rule = self.rule(device);
        let once_hint = format!("Otherwise, again at every {}% lost", AlertRule::REPEAT_STEP);
        let limit_hint = if device.coarse {
            "The dashed line in the chart. This device reports its level in steps of 10%."
        } else {
            "The dashed line in the chart"
        };
        let track = Slider {
            label: "Alert when it reaches",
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
        let value = div().w(px(40.)).text_right().child(format!("{}%", rule.percent));
        let notify = switch("notify", "Show a notification", rule.notify, theme).on_click(
            cx.listener(|this, _, _, cx| {
                this.change_rule(|r| r.notify = !r.notify, cx);
                this.save_rule(cx);
            }),
        );
        let once = switch("once", "Alert once per discharge", rule.once, theme).on_click(
            cx.listener(|this, _, _, cx| {
                this.change_rule(|r| r.once = !r.once, cx);
                this.save_rule(cx);
            }),
        );
        [
            settings_row("Alert when it reaches", Some(limit_hint.into()), theme)
                .child(level)
                .child(value),
            settings_row("Show a notification", None, theme).child(notify),
            settings_row("Alert once per discharge", Some(once_hint.into()), theme).child(once),
        ]
    }
}

fn life_row(device: &DeviceState, theme: Theme) -> Div {
    let (label, value, hint) = wording::battery_life(device);
    settings_row(label, Some(hint.into()), theme)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
}

/// -1 or 1 for the arrow keys.
pub fn arrow(event: &KeyDownEvent) -> Option<i8> {
    match event.keystroke.key.as_str() {
        "left" | "down" => Some(-1),
        "right" | "up" => Some(1),
        _ => None,
    }
}
