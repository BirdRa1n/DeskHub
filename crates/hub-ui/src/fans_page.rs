//! Fans and temperatures. Asks for them only while the page is open.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Bounds, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    Role, SharedString, Stateful, div, prelude::*, px, relative,
};
use hub_core::{
    CurvePoint, Fan, FanMode, FanReport, FanRule, FanState, HelperState, Sensor, percent_at,
};
use hub_ipc::{Request, Response};

use crate::curve::{self, Plot};
use crate::device_page::arrow;
use crate::theme::Theme;
use crate::widgets::{
    Slider, button, card, control, focus_ring, icon, measure, notice, option, quiet_button, slider,
};
use crate::{Drag, Main, Page, heading, muted, wording};

const EVERY: Duration = Duration::from_secs(2);
/// While another window is in front.
const SELDOM: Duration = Duration::from_secs(10);
const POINT: f32 = 16.;

struct Shown {
    helper: HelperState,
    report: FanReport,
    rules: Vec<FanRule>,
}

#[derive(Default)]
pub struct FanEditor {
    shown: Option<Shown>,
    following: bool,
    /// The fan whose choices are open.
    open: Option<String>,
    /// A choice that the agent does not have yet.
    draft: Option<(String, FanMode)>,
    saving: bool,
    /// Counts the changes, so that an older answer never replaces one.
    changes: u32,
    /// Of the curve, by number.
    selected: usize,
    moving: bool,
    plot: Rc<Cell<Bounds<Pixels>>>,
    refused: bool,
}

impl FanEditor {
    fn rule(&self, id: &str) -> FanMode {
        if let Some((_, mode)) = self.draft.as_ref().filter(|(fan, _)| fan == id) {
            return mode.clone();
        }
        let rules = self.shown.iter().flat_map(|s| &s.rules);
        rules.into_iter().find(|r| r.id == id).map(|r| r.mode.clone()).unwrap_or_default()
    }

    fn fan(&self, id: &str) -> Option<&Fan> {
        self.shown.as_ref()?.report.fans.iter().find(|f| f.id == id)
    }
}

/// A connector of the motherboard that asks for speed and sees none has nothing on it. A graphics
/// card stops its fans on purpose, at 0%.
fn is_there(fan: &Fan, chosen: bool) -> bool {
    let quiet = matches!(fan.state, FanState::Auto | FanState::ReadOnly);
    chosen || !quiet || fan.rpm != Some(0) || fan.percent == Some(0)
}

impl Main {
    /// Until another page is opened.
    pub fn follow_fans(&mut self, cx: &mut Context<Self>) {
        if self.fans.following {
            return;
        }
        self.fans.following = true;
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(changes) = this.update(cx, |this, _| this.fans.changes) else { return };
                let ask = async { hub_ipc::call(&Request::Fans) };
                let reply = cx.background_executor().spawn(ask).await;
                let wait = this.update(cx, |this, cx| {
                    if this.page != Page::Fans {
                        this.fans.following = false;
                        this.fans.shown = None;
                        return None;
                    }
                    let answer = match reply {
                        Ok(Response::Fans { helper, report, rules }) => {
                            Some(Shown { helper, report, rules })
                        }
                        // The page of the agent says it when it does not answer.
                        other => {
                            eprintln!("no fans: {other:?}");
                            None
                        }
                    };
                    if this.fans.changes == changes && answer.is_some() {
                        this.fans.shown = answer;
                        cx.notify();
                    }
                    Some(if this.active { EVERY } else { SELDOM })
                });
                let Ok(Some(wait)) = wait else { return };
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    pub fn close_fan(&mut self) {
        self.fans.open = None;
        self.fans.moving = false;
        self.fans.refused = false;
    }

    /// Changes only the window. `save_fan` sends it.
    fn change_fan(&mut self, change: impl FnOnce(&mut FanMode, u8), cx: &mut Context<Self>) {
        let Some(id) = self.fans.open.clone() else { return };
        let minimum = self.fans.fan(&id).map_or(0, |f| f.minimum);
        let mut mode = self.fans.rule(&id);
        change(&mut mode, minimum);
        self.fans.draft = Some((id, mode));
        cx.notify();
    }

    /// Sends the draft. One request at a time, so an older value never lands last.
    pub fn save_fan(&mut self, cx: &mut Context<Self>) {
        let Some((id, mode)) = self.fans.draft.clone().filter(|_| !self.fans.saving) else {
            return;
        };
        self.fans.saving = true;
        self.fans.changes += 1;
        let request = Request::SetFan { id: id.clone(), mode: mode.clone() };
        let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                let fans = &mut this.fans;
                fans.saving = false;
                fans.changes += 1;
                fans.refused = !matches!(reply, Ok(Response::Ok));
                if fans.refused {
                    eprintln!("the fan was not changed: {reply:?}");
                    fans.draft = None;
                } else {
                    if let Some(shown) = &mut fans.shown {
                        shown.rules.retain(|r| r.id != id);
                        shown.rules.push(FanRule { id: id.clone(), mode: mode.clone() });
                    }
                    if fans.draft.as_ref() == Some(&(id, mode)) {
                        fans.draft = None;
                    } else if this.dragging.is_none() && !this.fans.moving {
                        this.save_fan(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_fan(&mut self, change: impl FnOnce(&mut FanMode, u8), cx: &mut Context<Self>) {
        self.change_fan(change, cx);
        self.save_fan(cx);
    }

    /// From the slider for a fixed speed.
    pub fn slide_fan(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.change_fan(|mode, minimum| *mode = FanMode::Fixed(percent.max(minimum)), cx);
    }

    pub fn is_moving_point(&self) -> bool {
        self.fans.moving
    }

    pub fn move_curve_point(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let b = self.fans.plot.get();
        let celsius = (position.x - b.left()) / b.size.width * f32::from(FanMode::MAX_CELSIUS);
        let percent = (b.bottom() - position.y) / b.size.height * 100.;
        self.put_point(celsius, percent, cx);
    }

    pub fn drop_curve_point(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.fans.moving) {
            self.save_fan(cx);
        }
    }

    fn put_point(&mut self, celsius: f32, percent: f32, cx: &mut Context<Self>) {
        let at = self.fans.selected;
        self.change_fan(
            |mode, minimum| {
                if let FanMode::Curve { points, .. } = mode {
                    curve::move_point(points, at, celsius, percent, minimum);
                }
            },
            cx,
        );
    }

    fn nudge_point(&mut self, at: usize, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (warmer, faster) = match event.keystroke.key.as_str() {
            "left" => (-1., 0.),
            "right" => (1., 0.),
            "up" => (0., 1.),
            "down" => (0., -1.),
            _ => return,
        };
        cx.stop_propagation();
        self.fans.selected = at;
        let Some(FanMode::Curve { points, .. }) =
            self.fans.open.as_ref().map(|id| self.fans.rule(id))
        else {
            return;
        };
        let Some(point) = points.get(at) else { return };
        let (celsius, percent) = (f32::from(point.celsius), f32::from(point.percent));
        self.put_point(celsius + warmer, percent + faster, cx);
        self.save_fan(cx);
    }

    pub fn fans_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let page = div().flex().flex_col().child(heading("Fans"));
        let Some(shown) = &self.fans.shown else {
            return page.child(muted("Reading the sensors.", theme));
        };
        if let Some(notice) = self.helper_notice(&shown.helper, theme, cx) {
            let chosen = shown.rules.iter().filter(|r| r.mode != FanMode::Auto).count();
            let kept = (chosen > 0).then(|| {
                muted("Your choices are kept. Until then the computer runs all fans.", theme)
            });
            return page.child(div().h(px(12.))).child(notice).children(kept);
        }
        let report = &shown.report;
        let (there, empty): (Vec<_>, Vec<_>) =
            report.fans.iter().partition(|f| is_there(f, self.fans.rule(&f.id) != FanMode::Auto));
        let title = |text: &'static str| {
            div().mt(px(20.)).mb(px(8.)).font_weight(FontWeight::SEMIBOLD).child(text)
        };
        let hidden = match empty.len() {
            0 => None,
            1 => Some("1 connector without a fan is not shown.".into()),
            n => Some(format!("{n} connectors without a fan are not shown.")),
        };
        let mut rows = Vec::new();
        for fan in there {
            let open = self.fans.open.as_deref() == Some(&fan.id);
            rows.push(self.fan_row(fan, open, theme, cx));
            if open {
                rows.push(self.fan_editor(fan, &report.sensors, theme, cx));
            }
        }
        page.child(muted(wording::fans(report), theme))
            .when(matches!(shown.helper, HelperState::On { pawnio: false }), |s| {
                s.child(div().h(px(12.))).child(notice(
                    "fan.svg",
                    "Only the graphics card is shown",
                    "The motherboard and the processor need the PawnIO driver, from pawnio.eu.",
                    false,
                    theme,
                ))
            })
            .when(!report.sensors.is_empty(), |s| {
                let sensors = report.sensors.iter().map(|sensor| sensor_card(sensor, theme));
                s.child(title("Temperatures"))
                    .child(div().flex().flex_wrap().gap(px(8.)).children(sensors))
            })
            .child(title("Speeds"))
            .when(rows.is_empty(), |s| s.child(muted("No fans were found.", theme)))
            .child(div().flex().flex_col().gap(px(3.)).children(rows))
            .children(hidden.map(|text| muted(text, theme).mt(px(8.)).text_size(px(13.))))
    }

    /// What is missing before anything can be shown.
    fn helper_notice(
        &self,
        helper: &HelperState,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (title, advice) = wording::no_fans(helper)?;
        let advice =
            if self.settings.is_waiting() { "Waiting for Windows.".into() } else { advice };
        let label = match helper {
            HelperState::Off => Some("Turn on"),
            HelperState::Outdated | HelperState::Failed(_) => Some("Install again"),
            _ => None,
        };
        let alert = matches!(helper, HelperState::Failed(_));
        let install = label.map(|label| {
            button("fans-helper", label, theme)
                .on_click(cx.listener(|this, _, _, cx| this.change_helper(true, cx)))
        });
        Some(notice("fan.svg", title, advice, alert, theme).children(install))
    }

    fn fan_row(&self, fan: &Fan, open: bool, theme: Theme, cx: &mut Context<Self>) -> Div {
        let sensors = self.fans.shown.as_ref().map_or(&[][..], |s| &s.report.sensors);
        let (state, alert) = wording::fan(fan, &self.fans.rule(&fan.id), sensors);
        let rpm = fan.rpm.map_or("--".into(), |rpm| format!("{rpm} rpm"));
        let percent = fan.percent.map_or("--".into(), |percent| format!("{percent}%"));
        let label = format!("{}, {rpm}, {percent}, {state}", fan.name);
        let id = fan.id.clone();
        let fixed = fan.state == FanState::ReadOnly;
        let row = control(format!("fan-{id}"), label.into(), theme)
            .flex()
            .items_center()
            .gap(px(18.))
            .h(px(58.))
            .px(px(18.))
            .bg(theme.surface)
            .border_color(if open { theme.accent } else { theme.border })
            .rounded(px(6.))
            .child(icon("fan.svg", 24., theme.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().truncate().font_weight(FontWeight::SEMIBOLD).child(fan.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(if alert { theme.warning } else { theme.text_muted })
                            .child(state),
                    ),
            )
            .child(div().flex_none().text_color(theme.text_muted).child(percent))
            .child(
                div()
                    .flex_none()
                    .w(px(90.))
                    .text_right()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(rpm),
            );
        // Without a choice there is nothing to open.
        let row = if fixed {
            row.role(Role::Group).cursor_default()
        } else {
            row.aria_expanded(open).hover(|s| s.bg(theme.surface_hover)).on_click(cx.listener(
                move |this, _, _, cx| {
                    let open = this.fans.open.as_ref() == Some(&id);
                    this.close_fan();
                    this.fans.selected = 0;
                    this.fans.open = (!open).then(|| id.clone());
                    cx.notify();
                },
            ))
        };
        div().child(row)
    }

    fn fan_editor(
        &self,
        fan: &Fan,
        sensors: &[Sensor],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mode = self.fans.rule(&fan.id);
        let now = fan.percent.filter(|p| *p > 0).unwrap_or(50).max(fan.minimum);
        let guard = fan.guard.clone();
        let modes = [
            ("Automatic", matches!(mode, FanMode::Auto), FanMode::Auto),
            ("Fixed speed", matches!(mode, FanMode::Fixed(_)), FanMode::Fixed(now)),
            ("Curve", matches!(mode, FanMode::Curve { .. }), FanMode::curve(&guard)),
        ];
        let modes = modes.map(|(label, selected, start)| {
            option(label, selected, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !selected {
                    this.fans.selected = 0;
                    this.choose_fan(|mode, _| mode.clone_from(&start), cx);
                }
            }))
        });
        let body = match &mode {
            FanMode::Auto => {
                div().child(muted("The computer decides, as without this program.", theme))
            }
            FanMode::Fixed(percent) => self.fixed_speed(*percent, fan.minimum, theme, cx),
            FanMode::Curve { sensor, points } => {
                self.curve_editor(fan, sensor, points, sensors, theme, cx)
            }
        };
        let limits = (mode != FanMode::Auto).then(|| {
            muted(wording::fan_limits(fan, sensors), theme).text_size(px(13.)).line_height(px(18.))
        });
        card(theme)
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(18.))
            .child(div().flex().gap(px(2.)).children(modes))
            .child(body)
            .children(limits)
            .when(self.fans.refused, |s| {
                s.child(div().text_color(theme.warning).child("That was not saved. Try it again."))
            })
    }

    fn fixed_speed(&self, percent: u8, minimum: u8, theme: Theme, cx: &mut Context<Self>) -> Div {
        let track = Slider { label: "Speed", value: percent, min: 0, max: 100 };
        let slider = slider(track, self.sliders[Drag::Fan as usize].clone(), theme)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(Drag::Fan, event, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(event) {
                    let percent = percent.saturating_add_signed(step).clamp(minimum, 100);
                    this.choose_fan(|mode, _| *mode = FanMode::Fixed(percent), cx);
                }
            }));
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(slider)
            .child(div().w(px(44.)).text_right().child(format!("{percent}%")))
    }

    fn curve_editor(
        &self,
        fan: &Fan,
        chosen: &str,
        points: &[CurvePoint],
        sensors: &[Sensor],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices: Vec<_> = sensors
            .iter()
            .map(|sensor| {
                let id = sensor.id.clone();
                let label = SharedString::from(sensor.name.clone());
                let selected = sensor.id == chosen;
                control(format!("curve-{id}"), label.clone(), theme)
                    .aria_selected(selected)
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(5.))
                    .bg(if selected { theme.accent_subtle } else { theme.surface })
                    .border_color(gpui::transparent_black())
                    .when(selected, |s| s.font_weight(FontWeight::SEMIBOLD))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_fan(
                            |mode, _| {
                                if let FanMode::Curve { sensor, .. } = mode {
                                    sensor.clone_from(&id);
                                }
                            },
                            cx,
                        );
                    }))
            })
            .collect();
        let sensor = sensors.iter().find(|s| s.id == chosen);
        let now = sensor.and_then(|s| s.celsius);
        let plot = Plot {
            points: points.into(),
            minimum: fan.minimum,
            limit: sensor.and_then(|s| s.limit),
            now,
            theme,
        };
        let handles: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(at, point)| self.curve_point(at, *point, fan.minimum, theme, cx))
            .collect();
        let speed = |percent: u8| percent.max(fan.minimum);
        let selected = points
            .get(self.fans.selected)
            .map(|p| format!("Selected point: {}% at {} °C.", speed(p.percent), p.celsius));
        let current = now.map(|celsius| {
            format!("Now {celsius} °C, for {}%.", speed(percent_at(points, celsius.into())))
        });
        let text: Vec<_> = selected.into_iter().chain(current).collect();
        let axis = |text: String| {
            div().text_size(px(12.)).line_height(px(16.)).text_color(theme.text_muted).child(text)
        };
        let add = quiet_button("add-point", "Add point", theme).on_click(cx.listener(
            |this, _, _, cx| {
                let mut new = None;
                this.choose_fan(
                    |mode, _| {
                        if let FanMode::Curve { points, .. } = mode {
                            new = curve::add_point(points);
                        }
                    },
                    cx,
                );
                this.fans.selected = new.unwrap_or(this.fans.selected);
            },
        ));
        let remove = quiet_button("remove-point", "Remove point", theme).on_click(cx.listener(
            |this, _, _, cx| {
                let at = this.fans.selected;
                this.choose_fan(
                    |mode, _| {
                        if let FanMode::Curve { points, .. } = mode
                            && points.len() > 2
                            && at < points.len()
                        {
                            points.remove(at);
                        }
                    },
                    cx,
                );
                this.fans.selected = at.saturating_sub(1);
            },
        ));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(2.))
                    .child(muted("By the temperature of", theme).mr(px(8.)))
                    .children(choices),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .h(px(200.))
                            .my(px(-8.))
                            .children(["100%", "50%", "0%"].map(|t| axis(t.into()).text_right())),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h(px(184.))
                            .child(measure(self.fans.plot.clone()))
                            .child(div().absolute().inset_0().child(plot.element().size_full()))
                            .children(handles),
                    ),
            )
            .child(
                div().flex().justify_between().pl(px(38.)).children(
                    [0, 20, 40, 60, 80, 100].map(|celsius| axis(format!("{celsius} °C"))),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(text.join(" ")))
                    .when(points.len() < FanMode::MAX_POINTS, |s| s.child(add))
                    .when(points.len() > 2, |s| s.child(remove)),
            )
    }

    fn curve_point(
        &self,
        at: usize,
        p: CurvePoint,
        minimum: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let percent = p.percent.max(minimum);
        let label =
            format!("Point {}: {percent}% at {} °C. Arrow keys move it.", at + 1, p.celsius);
        let selected = at == self.fans.selected;
        div()
            .id(("point", at))
            .role(Role::Slider)
            .aria_label(label)
            .aria_numeric_value(percent.into())
            .focusable()
            .tab_stop(true)
            .absolute()
            .left(relative(f32::from(p.celsius) / f32::from(FanMode::MAX_CELSIUS)))
            .top(relative(1. - f32::from(percent) / 100.))
            .ml(px(-POINT / 2.))
            .mt(px(-POINT / 2.))
            .size(px(POINT))
            .rounded(px(POINT / 2.))
            .border_2()
            .border_color(theme.accent)
            .bg(if selected { theme.accent } else { theme.surface })
            .cursor_grab()
            .focus_visible(focus_ring(theme))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    this.fans.selected = at;
                    this.fans.moving = true;
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                this.nudge_point(at, event, cx);
            }))
    }
}

fn sensor_card(sensor: &Sensor, theme: Theme) -> Div {
    let celsius = sensor.celsius.map_or("--".into(), |celsius| format!("{celsius} °C"));
    let hot = sensor.celsius.zip(sensor.limit).is_some_and(|(celsius, limit)| celsius >= limit);
    card(theme)
        .min_w(px(170.))
        .px(px(18.))
        .py(px(12.))
        .child(
            div()
                .text_size(px(24.))
                .line_height(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(hot, |s| s.text_color(theme.warning))
                .child(celsius),
        )
        .child(muted(sensor.name.clone(), theme).text_size(px(13.)).line_height(px(18.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_connectors_without_a_fan() {
        let fan = |rpm, percent, state| Fan {
            id: "a".into(),
            name: "A".into(),
            rpm,
            percent,
            minimum: 30,
            guard: "cpu".into(),
            state,
        };
        assert!(!is_there(&fan(Some(0), Some(60), FanState::Auto), false));
        assert!(!is_there(&fan(Some(0), Some(60), FanState::ReadOnly), false));
        assert!(is_there(&fan(Some(0), Some(60), FanState::Auto), true), "the user chose it");
        assert!(is_there(&fan(Some(0), Some(0), FanState::Auto), false), "a resting card");
        assert!(is_there(&fan(Some(900), Some(60), FanState::Auto), false));
        assert!(is_there(&fan(None, Some(60), FanState::Auto), false), "it says no speed");
    }
}
