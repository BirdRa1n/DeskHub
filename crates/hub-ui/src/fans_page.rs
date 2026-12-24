//! Fans and temperatures. Asks for them only while the page is open.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    Role, SharedString, Stateful, div, prelude::*, px, relative,
};
use hub_core::{
    CurvePoint, Design, DeviceKind, Fan, FanMode, FanReport, FanRule, FanState, HelperState,
    Sensor, percent_at, say,
};
use hub_ipc::{Request, Response};

use crate::curve::{self, Morph, Plot};
use crate::device_page::{arrow, percent_text};
use crate::motion::Folds;
use crate::stage::{GAP, Scene, big, cell, column_row, gliding, grid, halves};
use crate::theme::Theme;
use crate::widgets::{
    Notice, Slider, Spot, button, caption, card, choices, control, drawing_of, focus_ring, fold,
    group, inked, measure, notices, option, quiet_button, room, segments, slider, small, touch,
};
use crate::{Drag, Main, Page, muted, wording};

pub const EVERY: Duration = Duration::from_secs(2);
/// While another window is in front.
pub const SELDOM: Duration = Duration::from_secs(10);
const POINT: f32 = 16.;
fn automatic() -> &'static str {
    say!(
        "The computer decides, as without this program.",
        "O computador decide, como sem este programa.",
        "El ordenador decide, como sin este programa.",
        "Der Computer entscheidet, wie ohne dieses Programm."
    )
}
fn refused() -> &'static str {
    say!(
        "That was not saved. Try it again.",
        "Isso não foi salvo. Tente de novo.",
        "No se guardó. Inténtalo de nuevo.",
        "Das wurde nicht gespeichert. Versuchen Sie es erneut."
    )
}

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
    folds: Folds,
    curve: Morph,
    /// The fan that `curve` belongs to.
    drawn: Option<String>,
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

/// Among the choices of `fan_modes`.
fn mode_index(mode: &FanMode) -> usize {
    match mode {
        FanMode::Auto => 0,
        FanMode::Fixed(_) => 1,
        FanMode::Curve { .. } => 2,
    }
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
                        Ok(Response::Fans { helper, mut report, rules }) => {
                            wording::receive_fans(&mut report);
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
                        this.settle_fan();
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

    fn is_open(&self, fan: &Fan) -> bool {
        self.fans.open.as_deref() == Some(&fan.id)
    }

    /// Brings what moves here to this moment. Whether it still moves.
    pub fn step_fans(&mut self, now: Instant, still: bool) -> bool {
        let panel = self.design == Design::Panel;
        if self.page != Page::Fans {
            (self.fans.folds, self.fans.curve) = Default::default();
            return false;
        }
        let open = self.fans.open.clone();
        let line = open.as_ref().and_then(|id| match self.fans.rule(id) {
            FanMode::Curve { points, .. } => {
                Some(curve::outline(&points, self.fans.fan(id).map_or(0, |f| f.minimum)))
            }
            _ => None,
        });
        // In the Panel every fan has a picture of its own. A dragged point is where the mouse is.
        let other = self.fans.drawn != open;
        let at_once = self.fans.moving || (panel && other);
        self.fans.drawn.clone_from(&open);
        let curve = self.fans.curve.step(line, at_once, now, still);
        let folds = self.fans.folds.step(open.as_deref().filter(|_| panel), now, still);
        curve || folds
    }

    /// Only for the fan that is open. An editor that closes can still get a key.
    fn choose_fan(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut FanMode, u8),
        cx: &mut Context<Self>,
    ) {
        if self.fans.open.as_deref() != Some(id) {
            return;
        }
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

    fn nudge_point(&mut self, id: &str, at: usize, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (warmer, faster) = match event.keystroke.key.as_str() {
            "left" => (-1., 0.),
            "right" => (1., 0.),
            "up" => (0., 1.),
            "down" => (0., -1.),
            _ => return,
        };
        cx.stop_propagation();
        if self.fans.open.as_deref() != Some(id) {
            return;
        }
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

    /// Beside the title.
    pub fn fans_state(&self, theme: Theme) -> Option<Div> {
        let shown = self.fans.shown.as_ref()?;
        let fine = wording::no_fans(&shown.helper).is_none();
        fine.then(|| muted(wording::fans(&shown.report), theme).flex_none())
    }

    pub fn fans_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let page = div().flex().flex_col();
        let Some(shown) = &self.fans.shown else {
            return page.child(muted(
                say!(
                    "Reading the sensors.",
                    "Lendo os sensores.",
                    "Leyendo los sensores.",
                    "Sensoren werden gelesen."
                ),
                theme,
            ));
        };
        if let Some(notice) = self.helper_notice(&shown.helper, theme, cx) {
            return page.child(notice.mt(px(12.)).mb(px(14.))).children(self.kept_choices(theme));
        }
        let report = &shown.report;
        let (there, empty) = self.fans_there();
        let rows: Vec<_> = there
            .into_iter()
            .map(|fan| {
                let open = self.is_open(fan);
                let folds = &self.fans.folds;
                let part = folds.height(&fan.id).zip(folds.natural(&fan.id));
                let editor = part.map(|(height, natural)| {
                    let editor = self.fan_editor(fan, &report.sensors, theme, cx);
                    let editor = div()
                        .id(SharedString::from(format!("editor-{}", fan.id)))
                        .child(editor)
                        // One that closes must not change the fan that opens.
                        .when(!open, |s| s.child(div().absolute().inset_0().occlude()));
                    fold(Some(height), natural, editor)
                });
                self.fan_row(fan, open, theme, cx).children(editor).into_any_element()
            })
            .collect();
        page.child(notices("driver", needs_driver(&shown.helper), theme).above(12.).below(14.))
            .when(!report.sensors.is_empty(), |s| {
                let sensors = report.sensors.iter().enumerate();
                let sensors = sensors.map(|(i, sensor)| {
                    temperature(sensor, theme)
                        .when(i > 0, |s| s.border_l_1().border_color(theme.border))
                });
                s.child(caption(
                    say!("Temperatures", "Temperaturas", "Temperaturas", "Temperaturen"),
                    theme,
                ))
                .child(card(theme).flex().children(sensors))
            })
            .child(caption(say!("Speeds", "Velocidades", "Velocidades", "Drehzahlen"), theme))
            .child(if rows.is_empty() {
                muted(
                    say!(
                        "No fans were found.",
                        "Nenhuma ventoinha foi encontrada.",
                        "No se encontraron ventiladores.",
                        "Es wurden keine Lüfter gefunden."
                    ),
                    theme,
                )
            } else {
                group(rows, theme)
            })
            .children(hidden(empty).map(|text| small(text, theme).mt(px(8.)).ml(px(4.))))
    }

    /// Without the helper nothing is lost.
    fn kept_choices(&self, theme: Theme) -> Option<Div> {
        let mut rules = self.fans.shown.iter().flat_map(|s| &s.rules);
        rules
            .any(|r| r.mode != FanMode::Auto)
            .then(|| muted(say!("Your choices are kept. Until then the computer runs all fans.", "Suas escolhas ficam guardadas. Até lá, o computador controla todas as ventoinhas.", "Tus elecciones se conservan. Hasta entonces, el ordenador controla todos los \
                     ventiladores.", "Ihre Einstellungen bleiben erhalten. Bis dahin steuert der Computer alle Lüfter."), theme))
    }

    /// What is missing before anything can be shown.
    fn helper_notice(
        &self,
        helper: &HelperState,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (title, advice) = wording::no_fans(helper)?;
        let advice = if self.settings.is_waiting() {
            say!(
                "Waiting for Windows.",
                "Aguardando o Windows.",
                "Esperando a Windows.",
                "Warten auf Windows."
            )
            .into()
        } else {
            advice
        };
        let label = match helper {
            HelperState::Off => Some(say!("Turn on", "Ligar", "Activar", "Einschalten")),
            HelperState::Outdated | HelperState::Failed(_) => {
                Some(say!("Install again", "Instalar de novo", "Reinstalar", "Neu installieren"))
            }
            _ => None,
        };
        let alert = matches!(helper, HelperState::Failed(_));
        let install = label.map(|label| {
            button("fans-helper", label, theme)
                .on_click(cx.listener(|this, _, _, cx| this.change_helper(true, cx)))
        });
        let (title, advice) = (title.into(), advice.into());
        let notice = Notice { glyph: "fan.svg", title, advice, alert, act: None };
        Some(notice.draw(theme).children(install))
    }

    fn fan_row(&self, fan: &Fan, open: bool, theme: Theme, cx: &mut Context<Self>) -> Div {
        let sensors = self.fans.shown.as_ref().map_or(&[][..], |s| &s.report.sensors);
        let (state, alert) = wording::fan(fan, &self.fans.rule(&fan.id), sensors);
        let rpm = fan.rpm.map_or("--".into(), |rpm| {
            say!(["{rpm} rpm", "{rpm} rpm", "{rpm} rpm", "{rpm} U/min"])
        });
        let percent = fan.percent.map_or("--".into(), |percent| format!("{percent}%"));
        let label = format!("{}, {rpm}, {percent}, {state}", fan.name);
        let id = fan.id.clone();
        let fixed = fan.state == FanState::ReadOnly;
        let row = control(format!("fan-{id}"), label.into(), theme)
            .flex()
            .items_center()
            .gap(px(16.))
            .h(px(60.))
            .px(px(18.))
            .bg(theme.surface)
            .border_color(gpui::transparent_black())
            .rounded(px(13.))
            .child(touch(!fixed, 13., theme))
            .child(drawing_of(DeviceKind::Cooler, 40., 40., Vec::new(), theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().truncate().font_weight(FontWeight::SEMIBOLD).child(fan.name.clone()),
                    )
                    .child(
                        small(state, theme).truncate().when(alert, |s| s.text_color(theme.warning)),
                    ),
            )
            .child(div().flex_none().text_color(theme.text_muted).child(percent))
            .child(
                div()
                    .flex_none()
                    .w(px(112.))
                    .text_right()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(rpm),
            );
        // Without a choice there is nothing to open.
        let row = if fixed {
            row.role(Role::Group).cursor_default()
        } else {
            row.aria_expanded(open).on_click(cx.listener(move |this, _, _, cx| {
                let open = this.fans.open.as_ref() == Some(&id);
                this.close_fan();
                this.fans.selected = 0;
                this.fans.open = (!open).then(|| id.clone());
                cx.notify();
            }))
        };
        div().child(row)
    }

    /// The Stage always has one fan open.
    pub fn settle_fan(&mut self) {
        if self.design != Design::Stage {
            return;
        }
        let open = self.fans.open.as_deref().and_then(|id| self.fans.fan(id));
        if open.is_none() {
            self.close_fan();
            self.fans.selected = 0;
            self.fans.open = self.fans_there().0.first().map(|f| f.id.clone());
        }
    }

    /// The fans, and how many connectors have none.
    fn fans_there(&self) -> (Vec<&Fan>, usize) {
        let all = self.fans.shown.as_ref().map_or(&[][..], |s| &s.report.fans);
        let (there, empty): (Vec<_>, Vec<_>) =
            all.iter().partition(|f| is_there(f, self.fans.rule(&f.id) != FanMode::Auto));
        (there, empty.len())
    }

    /// One fan in the Stage, with the others below.
    pub fn fan_scene(&self, theme: Theme, cx: &mut Context<Self>) -> Scene {
        let bare = |body| Scene {
            title: say!("Fans", "Ventoinhas", "Ventiladores", "Lüfter").into(),
            beside: None,
            body,
            film: None,
        };
        let Some(shown) = &self.fans.shown else {
            return bare(muted(
                say!(
                    "Reading the sensors.",
                    "Lendo os sensores.",
                    "Leyendo los sensores.",
                    "Sensoren werden gelesen."
                ),
                theme,
            ));
        };
        if let Some(notice) = self.helper_notice(&shown.helper, theme, cx) {
            return bare(
                div().max_w(px(640.)).child(notice.mb(px(14.))).children(self.kept_choices(theme)),
            );
        }
        let sensors = &shown.report.sensors[..];
        let open = self.fans.open.as_deref().and_then(|id| self.fans.fan(id));
        let Some(fan) = open else {
            return bare(muted(
                say!(
                    "No fans were found.",
                    "Nenhuma ventoinha foi encontrada.",
                    "No se encontraron ventiladores.",
                    "Es wurden keine Lüfter gefunden."
                ),
                theme,
            ));
        };
        let mode = self.fans.rule(&fan.id);
        let (state, alert) = wording::fan(fan, &mode, sensors);
        let rpm = fan.rpm.map_or("--".into(), |rpm| {
            say!(["{rpm} rpm", "{rpm} rpm", "{rpm} rpm", "{rpm} U/min"])
        });
        let percent = fan
            .percent
            .map(|percent| {
                say!([", at {percent}%", ", a {percent}%", ", al {percent}%", ", bei {percent}%"])
            })
            .unwrap_or_default();
        let follows = match &mode {
            FanMode::Curve { sensor, .. } => sensor,
            _ => &fan.guard,
        };
        let sensor = sensors.iter().find(|s| s.id == *follows);
        let celsius = sensor.and_then(|s| s.celsius).map(|c| big(format!("{c} °C")));
        let fixed = fan.state == FanState::ReadOnly;
        let column = div()
            .child(
                div()
                    .children(celsius)
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{rpm}{percent}")),
                    )
                    .child(small(state, theme).when(alert, |s| s.text_color(theme.warning))),
            )
            .child(notices("driver", needs_driver(&shown.helper), theme).gap(GAP))
            .when(!fixed, |s| {
                s.child(grid(
                    3,
                    "modes",
                    Some(mode_index(&mode)),
                    self.fan_modes(fan, theme, cx).map(|m| m.px_0()),
                    theme,
                ))
            });
        // Without the axis and the line below it.
        let height = self.stage_room().1 - 58.;
        let (left, column) = match &mode {
            FanMode::Curve { sensor: chosen, points } => {
                let left = self.curve_view(fan, sensor, points, height, theme, cx);
                let follow = self.sensor_choices(fan, chosen, sensors, theme, cx);
                let column = column
                    .child(
                        small(
                            say!(
                                "By the temperature of",
                                "Pela temperatura de",
                                "Según la temperatura de",
                                "Nach der Temperatur von"
                            ),
                            theme,
                        )
                        .mb(px(-8.)),
                    )
                    .child(choices(
                        div().flex().flex_wrap().gap(px(6.)),
                        "sensors",
                        sensors.iter().position(|s| s.id == *chosen),
                        follow,
                        10.,
                        theme,
                    ))
                    .child(small(self.curve_text(fan, sensor, points), theme))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .children(Self::point_buttons(fan, points, theme, cx)),
                    );
                (left, column)
            }
            _ => {
                let number = fan.rpm.map_or("--".into(), |rpm| rpm.to_string());
                let left = div()
                    .flex()
                    .items_center()
                    .gap(px(36.))
                    .h(px(height))
                    .child(drawing_of(
                        DeviceKind::Cooler,
                        height * 0.8,
                        height * 0.8,
                        Vec::new(),
                        theme,
                    ))
                    .child(div().child(big(number)).child(say!("rpm", "rpm", "rpm", "U/min")));
                let column = match mode {
                    FanMode::Fixed(percent) => column.child(column_row(
                        say!("Speed", "Velocidade", "Velocidad", "Drehzahl"),
                        self.fixed_slider(fan, percent, theme, cx),
                        percent_text(percent),
                    )),
                    _ if fixed => column,
                    _ => column.child(muted(automatic(), theme)),
                };
                (left, column)
            }
        };
        let limits =
            (mode != FanMode::Auto).then(|| small(wording::fan_limits(fan, sensors), theme));
        let refused = div().font_weight(FontWeight::BOLD).child(refused());
        let refused = room("refused", self.fans.refused, refused, theme).gap(GAP);
        let (there, empty) = self.fans_there();
        let status = [Some(wording::fans(&shown.report).to_owned()), hidden(empty)];
        let left = div().child(left).child(
            small(status.into_iter().flatten().collect::<Vec<_>>().join(" "), theme).mt(px(12.)),
        );
        let mut cells = Vec::new();
        let spot = Spot::default();
        for other in there {
            let selected = other.id == fan.id;
            let rpm = other.rpm.map_or("--".into(), |rpm| {
                say!(["{rpm} rpm", "{rpm} rpm", "{rpm} rpm", "{rpm} U/min"])
            });
            let label = format!("{}, {rpm}", other.name);
            let (id, name) = (other.id.clone(), other.name.clone());
            let cell = cell(format!("fan-{id}"), label, selected, theme);
            cells.push(
                gliding(cell, selected, &spot, theme)
                    .child(inked(selected, theme, move |s, _, _| {
                        s.flex()
                            .flex_col()
                            .items_center()
                            .gap(px(1.))
                            .w_full()
                            .child(drawing_of(DeviceKind::Cooler, 40., 40., Vec::new(), theme))
                            .child(div().max_w_full().truncate().child(name))
                            .child(rpm)
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_fan();
                        this.fans.selected = 0;
                        this.fans.open = Some(id.clone());
                        cx.notify();
                    })),
            );
        }
        let gauges = div().flex().justify_end().gap(px(24.)).children(sensors.iter().map(gauge));
        Scene {
            title: fan.name.clone().into(),
            beside: Some((sensors.len() as f32 * 110., gauges.into_any_element())),
            body: halves(left, 0., column.children(limits).child(refused)),
            film: Some(self.film(cells, Some((fan.id.clone(), spot)), None, theme)),
        }
    }

    fn fan_modes(&self, fan: &Fan, theme: Theme, cx: &mut Context<Self>) -> [Stateful<Div>; 3] {
        let mode = self.fans.rule(&fan.id);
        let now = fan.percent.filter(|p| *p > 0).unwrap_or(50).max(fan.minimum);
        let guard = fan.guard.clone();
        let id = fan.id.clone();
        let modes = [
            (
                say!("Automatic", "Automático", "Automático", "Automatisch"),
                matches!(mode, FanMode::Auto),
                FanMode::Auto,
            ),
            (
                say!("Fixed speed", "Velocidade fixa", "Velocidad fija", "Feste Drehzahl"),
                matches!(mode, FanMode::Fixed(_)),
                FanMode::Fixed(now),
            ),
            (
                say!("Curve", "Curva", "Curva", "Kurve"),
                matches!(mode, FanMode::Curve { .. }),
                FanMode::curve(&guard),
            ),
        ];
        modes.map(|(label, selected, start)| {
            let id = id.clone();
            option(label, selected, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !selected {
                    this.fans.selected = 0;
                    this.choose_fan(&id, |mode, _| mode.clone_from(&start), cx);
                }
            }))
        })
    }

    fn fan_editor(
        &self,
        fan: &Fan,
        sensors: &[Sensor],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mode = self.fans.rule(&fan.id);
        let modes = self.fan_modes(fan, theme, cx);
        let refused = div().text_color(theme.warning).child(refused());
        let body = match &mode {
            FanMode::Auto => div().child(muted(automatic(), theme)),
            FanMode::Fixed(percent) => self.fixed_speed(fan, *percent, theme, cx),
            FanMode::Curve { sensor, points } => {
                self.curve_editor(fan, sensor, points, sensors, theme, cx)
            }
        };
        let limits =
            (mode != FanMode::Auto).then(|| small(wording::fan_limits(fan, sensors), theme));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(18.))
            .pt(px(2.))
            .pb(px(16.))
            .child(div().flex().child(segments("modes", Some(mode_index(&mode)), modes, theme)))
            .child(body)
            .children(limits)
            .child(room("refused", self.fans.refused, refused, theme).gap(12.))
    }

    fn fixed_speed(&self, fan: &Fan, percent: u8, theme: Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(self.fixed_slider(fan, percent, theme, cx))
            .child(percent_text(percent))
    }

    fn fixed_slider(
        &self,
        fan: &Fan,
        percent: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, minimum) = (fan.id.clone(), fan.minimum);
        // The mouse is only for the editor that is open.
        let area = if self.is_open(fan) {
            self.sliders[Drag::Fan as usize].clone()
        } else {
            Rc::default()
        };
        let track = Slider {
            label: say!("Speed", "Velocidade", "Velocidad", "Drehzahl"),
            value: percent,
            min: 0,
            max: 100,
        };
        slider(track, area, theme)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(Drag::Fan, event, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(event) {
                    let percent = percent.saturating_add_signed(step).clamp(minimum, 100);
                    this.choose_fan(&id, |mode, _| *mode = FanMode::Fixed(percent), cx);
                }
            }))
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
        let sensor = sensors.iter().find(|s| s.id == chosen);
        let choices = self.sensor_choices(fan, chosen, sensors, theme, cx);
        let at = sensors.iter().position(|s| s.id == chosen);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(small(
                        say!(
                            "By the temperature of",
                            "Pela temperatura de",
                            "Según la temperatura de",
                            "Nach der Temperatur von"
                        ),
                        theme,
                    ))
                    .child(segments("sensors", at, choices, theme)),
            )
            .child(self.curve_view(fan, sensor, points, 184., theme, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(self.curve_text(fan, sensor, points)))
                    .children(Self::point_buttons(fan, points, theme, cx)),
            )
    }

    /// Which temperature a curve follows.
    fn sensor_choices(
        &self,
        fan: &Fan,
        chosen: &str,
        sensors: &[Sensor],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let choice = |sensor: &Sensor| {
            let (fan, id) = (fan.id.clone(), sensor.id.clone());
            let selected = sensor.id == chosen;
            option(sensor.name.clone(), selected, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.choose_fan(
                        &fan,
                        |mode, _| {
                            if let FanMode::Curve { sensor, .. } = mode {
                                sensor.clone_from(&id);
                            }
                        },
                        cx,
                    );
                },
            ))
        };
        sensors.iter().map(choice).collect()
    }

    /// The selected point, and what the curve asks for now.
    fn curve_text(&self, fan: &Fan, sensor: Option<&Sensor>, points: &[CurvePoint]) -> String {
        let speed = |percent: u8| percent.max(fan.minimum);
        let selected = points.get(self.fans.selected).map(|p| {
            say!(
                [
                    "Selected point: {}% at {} °C.",
                    "Ponto selecionado: {}% a {} °C.",
                    "Punto seleccionado: {}% a {} °C.",
                    "Ausgewählter Punkt: {}% bei {} °C."
                ],
                speed(p.percent),
                p.celsius
            )
        });
        let current = sensor.and_then(|s| s.celsius).map(|celsius| {
            say!(
                [
                    "Now {celsius} °C, for {}%.",
                    "Agora {celsius} °C, para {}%.",
                    "Ahora {celsius} °C, para {}%.",
                    "Jetzt {celsius} °C, dafür {}%."
                ],
                speed(percent_at(points, celsius.into()))
            )
        });
        selected.into_iter().chain(current).collect::<Vec<_>>().join(" ")
    }

    /// As far as the number of points allows them.
    fn point_buttons(
        fan: &Fan,
        points: &[CurvePoint],
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let id = fan.id.clone();
        let add = quiet_button(
            "add-point",
            say!("Add point", "Adicionar ponto", "Añadir punto", "Punkt hinzufügen"),
            theme,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let mut new = None;
            this.choose_fan(
                &id,
                |mode, _| {
                    if let FanMode::Curve { points, .. } = mode {
                        new = curve::add_point(points);
                    }
                },
                cx,
            );
            this.fans.selected = new.unwrap_or(this.fans.selected);
        }));
        let id = fan.id.clone();
        let remove = quiet_button(
            "remove-point",
            say!("Remove point", "Remover ponto", "Quitar punto", "Punkt entfernen"),
            theme,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let at = this.fans.selected;
            this.choose_fan(
                &id,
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
        }));
        let add = (points.len() < FanMode::MAX_POINTS).then_some(add);
        let remove = (points.len() > 2).then_some(remove);
        add.into_iter().chain(remove).collect()
    }

    /// The curve with its points and both axes.
    fn curve_view(
        &self,
        fan: &Fan,
        sensor: Option<&Sensor>,
        points: &[CurvePoint],
        height: f32,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.is_open(fan);
        let line =
            if open { self.fans.curve.outline() } else { curve::outline(points, fan.minimum) };
        let speeds: Vec<_> =
            points.iter().map(|p| curve::speed_at(&line, p.celsius.into())).collect();
        let plot = Plot {
            line,
            minimum: fan.minimum,
            limit: sensor.and_then(|s| s.limit),
            now: sensor.and_then(|s| s.celsius),
            theme,
        };
        let handles: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(at, point)| self.curve_point(fan, at, *point, speeds[at], theme, cx))
            .collect();
        let axis = |text: String| {
            div().text_size(px(12.)).line_height(px(16.)).text_color(theme.text_muted).child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .h(px(height + 16.))
                            .my(px(-8.))
                            .children(["100%", "50%", "0%"].map(|t| axis(t.into()).text_right())),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h(px(height))
                            .when(open, |s| s.child(measure(self.fans.plot.clone())))
                            .child(div().absolute().inset_0().child(plot.element().size_full()))
                            .children(handles),
                    ),
            )
            .child(
                div().flex().justify_between().pl(px(38.)).children(
                    [0, 20, 40, 60, 80, 100].map(|celsius| axis(format!("{celsius} °C"))),
                ),
            )
    }

    fn curve_point(
        &self,
        fan: &Fan,
        at: usize,
        p: CurvePoint,
        // Where the line is now, on its way to the speed of the point.
        drawn: f32,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, percent) = (fan.id.clone(), p.percent.max(fan.minimum));
        let label = say!(
            [
                "Point {}: {percent}% at {} °C. Arrow keys move it.",
                "Ponto {}: {percent}% a {} °C. As setas o movem.",
                "Punto {}: {percent}% a {} °C. Las flechas lo mueven.",
                "Punkt {}: {percent}% bei {} °C. Die Pfeiltasten verschieben ihn."
            ],
            at + 1,
            p.celsius
        );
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
            .top(relative(1. - drawn / 100.))
            .ml(px(-POINT / 2.))
            .mt(px(-POINT / 2.))
            .size(px(POINT))
            .rounded(px(POINT / 2.))
            .border_2()
            .border_color(if selected { theme.accent } else { theme.quiet_accent })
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
                this.nudge_point(&id, at, event, cx);
            }))
    }
}

fn needs_driver(helper: &HelperState) -> Option<Notice> {
    matches!(helper, HelperState::On { pawnio: false }).then(|| Notice {
        glyph: "fan.svg",
        title: say!(
            "Only the graphics card is shown",
            "Só a placa de vídeo é mostrada",
            "Solo se muestra la tarjeta gráfica",
            "Nur die Grafikkarte wird angezeigt"
        )
        .into(),
        advice: say!(
            "The motherboard and the processor need the PawnIO driver, from pawnio.eu.",
            "A placa-mãe e o processador precisam do driver PawnIO, de pawnio.eu.",
            "La placa base y el procesador necesitan el controlador PawnIO, de pawnio.eu.",
            "Mainboard und Prozessor benötigen den PawnIO-Treiber von pawnio.eu."
        )
        .into(),
        alert: false,
        act: None,
    })
}

/// Says that connectors were left out.
fn hidden(connectors: usize) -> Option<String> {
    match connectors {
        0 => None,
        1 => Some(
            say!(
                "1 connector without a fan is not shown.",
                "1 conector sem ventoinha não é mostrado.",
                "No se muestra 1 conector sin ventilador.",
                "1 Anschluss ohne Lüfter wird nicht angezeigt."
            )
            .into(),
        ),
        n => Some(say!([
            "{n} connectors without a fan are not shown.",
            "{n} conectores sem ventoinha não são mostrados.",
            "No se muestran {n} conectores sin ventilador.",
            "{n} Anschlüsse ohne Lüfter werden nicht angezeigt."
        ])),
    }
}

/// A temperature beside the title of the Stage.
fn gauge(sensor: &Sensor) -> Div {
    div().min_w_0().text_size(px(13.)).child(div().truncate().child(sensor.name.clone())).child(
        div()
            .text_size(px(20.))
            .line_height(px(26.))
            .font_weight(FontWeight::BOLD)
            .child(sensor.celsius.map_or("--".into(), |c| format!("{c} °C"))),
    )
}

fn temperature(sensor: &Sensor, theme: Theme) -> Div {
    let celsius = sensor.celsius.map_or("--".into(), |celsius| format!("{celsius} °C"));
    let hot = sensor.celsius.zip(sensor.limit).is_some_and(|(celsius, limit)| celsius >= limit);
    let limit = sensor.limit.map_or(
        say!("No limit set", "Sem limite definido", "Sin límite definido", "Kein Limit festgelegt")
            .into(),
        |l| {
            say!([
                "Full speed from {l} °C",
                "Velocidade máxima a partir de {l} °C",
                "Velocidad máxima desde {l} °C",
                "Volle Drehzahl ab {l} °C"
            ])
        },
    );
    div()
        .flex_1()
        .min_w_0()
        .px(px(18.))
        .py(px(11.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sensor.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(FontWeight::BOLD)
                        .when(hot, |s| s.text_color(theme.warning))
                        .child(celsius),
                ),
        )
        .child(small(limit, theme).truncate())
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
