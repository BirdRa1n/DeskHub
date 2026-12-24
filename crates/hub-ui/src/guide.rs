//! The guide of the first start: what was found, and the choices worth making at once. Each one is
//! saved when it is made, so the guide can be left at any moment.

use std::time::Instant;

use gpui::{
    AnimationExt, Context, Div, FontWeight, Role, SharedString, Window, div, prelude::*, px,
};
use hub_core::{DeviceState, Snapshot, UpdateStep, say};

use crate::motion::{Arrival, between, spring};
use crate::theme::Theme;
use crate::widgets::{
    button, caption, card, drawing, group, level_color, level_now, quiet_button, small,
};
use crate::{MAC, Main, Page, faint_devices, heading, muted, title_bar, wording};

/// How far a step comes from its side.
const TRAVEL: f32 = 48.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Devices,
    Look,
    Everyday,
}

impl Step {
    const ALL: [Self; 3] = [Self::Devices, Self::Look, Self::Everyday];

    /// The step `by` further on, if there is one.
    fn beside(self, by: isize) -> Option<Self> {
        Self::ALL.get((self as usize).checked_add_signed(by)?).copied()
    }
}

#[derive(Default)]
pub struct Guide {
    step: Step,
    /// `None` is the window after the guide.
    arrival: Arrival<Option<Step>>,
}

/// From which side a step comes: 1 is the right, 0 for what only appears.
fn side(from: Option<Step>, to: Step) -> f32 {
    from.map_or(0., |from| (to as i8 - from as i8).signum().into())
}

impl Main {
    /// The step to show, while the user is new.
    pub fn guide_step(&self) -> Option<Step> {
        self.snapshot().filter(|s| !s.settings.welcomed).map(|_| self.guide.step)
    }

    /// Whether a step, or the window after the last one, still comes in.
    pub fn step_guide(&mut self, now: Instant, still: bool) -> bool {
        // Nobody knows before the agent answers.
        if self.snapshot().is_none() {
            return false;
        }
        let step = self.guide_step();
        self.guide.arrival.step(&step, now, still)
    }

    /// How much of it is there, from 0 to 1.
    pub fn guide_share(&self) -> f32 {
        self.guide.arrival.value()
    }

    /// To the next step, or back.
    pub fn turn_guide(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(step) = self.guide.step.beside(by) else { return };
        self.guide.step = step;
        if step == Step::Everyday {
            self.load_startup(cx);
        }
        cx.notify();
    }

    fn end_guide(&mut self, cx: &mut Context<Self>) {
        self.change_settings(|s| s.welcomed = true, cx);
        self.show(Page::Dashboard, cx);
    }

    pub fn guide_page(
        &self,
        step: Step,
        snapshot: &Snapshot,
        window: &Window,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (title, text) = wording::guide(step);
        let content = match step {
            Step::Devices => found(snapshot, theme),
            Step::Look => group(
                [
                    self.language_row(snapshot.settings.language, theme, cx),
                    self.designs(snapshot.settings, theme, cx),
                    self.palettes(snapshot.settings, theme, cx),
                    self.mode_row(snapshot.settings, theme, cx),
                ]
                .map(IntoElement::into_any_element),
                theme,
            ),
            Step::Everyday => self.everyday(snapshot, theme, cx),
        };
        let share = self.guide_share();
        let side = side(self.guide.arrival.before().copied().flatten(), step);
        let column = || div().w_full().max_w(px(824.)).mx_auto().px(px(32.));
        let page = column()
            .pt(px(if MAC { 12. } else { 28. }))
            .pb(px(24.))
            .child(heading(title).text_size(px(32.)).line_height(px(42.)))
            .child(muted(text, theme).text_size(px(16.)).line_height(px(24.)).max_w(px(560.)))
            .child(div().pt(px(24.)).child(content))
            .when(share < 1., |s| {
                s.relative().left(px(side * TRAVEL * (1. - share))).opacity(share)
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(title_bar(window, theme))
            // The buttons of the window are here, so nothing may scroll below them.
            .when(MAC, |s| s.child(div().flex_none().h(px(52.))))
            .child(
                div()
                    // By step, so that each begins at its top and nothing moves on from another.
                    .id(SharedString::from(format!("{step:?}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_x_hidden()
                    .overflow_y_scroll()
                    .child(page),
            )
            .child(
                column()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .py(px(18.))
                    .child(dots(step, theme))
                    .child(div().flex_1())
                    .child(self.guide_buttons(step, theme, cx)),
            )
    }

    fn guide_buttons(&self, step: Step, theme: Theme, cx: &mut Context<Self>) -> Div {
        let last = step.beside(1).is_none();
        let next = button(
            "guide-next",
            if last {
                say!("Done", "Concluir", "Listo", "Fertig")
            } else {
                say!("Next", "Avançar", "Siguiente", "Weiter")
            },
            theme,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if last { this.end_guide(cx) } else { this.turn_guide(1, cx) }
        }));
        div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .when(!last, |s| {
                s.child(
                    quiet_button(
                        "guide-skip",
                        say!("Skip", "Pular", "Omitir", "Überspringen"),
                        theme,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.end_guide(cx))),
                )
            })
            .when(step.beside(-1).is_some(), |s| {
                s.child(
                    quiet_button("guide-back", say!("Back", "Voltar", "Atrás", "Zurück"), theme)
                        .on_click(cx.listener(|this, _, _, cx| this.turn_guide(-1, cx))),
                )
            })
            .child(next)
    }

    fn everyday(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let settings = snapshot.settings;
        let updates = snapshot.update.step != UpdateStep::Unavailable;
        let rows = [
            self.startup_row(theme, cx),
            self.tray_row(settings, theme, cx),
            Some(self.notify_row(settings, theme, cx)),
            updates.then(|| self.search_row(settings, theme, cx)),
        ];
        let rows = rows.into_iter().flatten().map(IntoElement::into_any_element);
        div().child(group(rows, theme)).children(self.helper_row(snapshot, theme, cx).map(|row| {
            div()
                .child(caption(
                    say!(
                        "Inside the computer",
                        "Dentro do computador",
                        "Dentro del ordenador",
                        "Im Computer"
                    ),
                    theme,
                ))
                .child(group([row.into_any_element()], theme))
        }))
    }
}

/// The devices as they are found, or what to do when there is none.
fn found(snapshot: &Snapshot, theme: Theme) -> Div {
    let devices = &snapshot.devices;
    let (title, hint) = wording::found(devices.len(), snapshot.scanning);
    let inside = card(theme).px(px(12.)).py(px(20.));
    let inside = if devices.is_empty() {
        inside.flex().justify_center().child(faint_devices(theme))
    } else {
        inside
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_y(px(20.))
            .children(devices.iter().map(|device| tile(device, theme)))
    };
    div()
        .child(inside)
        .child(div().mt(px(14.)).ml(px(4.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(small(hint, theme).ml(px(4.)))
}

fn tile(device: &DeviceState, theme: Theme) -> impl IntoElement {
    div()
        // The number needs an id of its own to count.
        .id(SharedString::from(device.id.clone()))
        .flex()
        .flex_none()
        .flex_col()
        .items_center()
        .w(px(176.))
        .px(px(8.))
        .child(drawing(device, 120., 72., theme))
        .child(
            div()
                .max_w_full()
                .mt(px(10.))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(device.name.clone()),
        )
        .child(match level_now(device) {
            Some(level) => div()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(level_color(device, theme.text_muted, theme))
                .child(level),
            None => small(wording::kind(device.kind), theme),
        })
}

/// Which step this is. The mark of the current one is longer.
fn dots(step: Step, theme: Theme) -> impl IntoElement {
    let label = say!(
        ["Step {} of {}", "Passo {} de {}", "Paso {} de {}", "Schritt {} von {}"],
        step as usize + 1,
        Step::ALL.len()
    );
    let dots = Step::ALL.map(|dot| {
        let done = dot as usize <= step as usize;
        div()
            .h(px(8.))
            .rounded(px(4.))
            .bg(if done { theme.accent } else { theme.text_muted.opacity(0.4) })
            .with_spring(("dot", dot as usize), spring(dot == step), |s, share| {
                s.w(px(between(8., 24., share)))
            })
    });
    div()
        .id("guide-steps")
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .flex_none()
        .gap(px(6.))
        .children(dots)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_have_an_end_on_both_sides() {
        assert_eq!(Step::default().beside(-1), None);
        assert_eq!(Step::Devices.beside(1), Some(Step::Look));
        assert_eq!(Step::Everyday.beside(-1), Some(Step::Look));
        assert_eq!(Step::Everyday.beside(1), None);
    }

    #[test]
    fn a_step_comes_from_the_side_that_the_user_goes_to() {
        assert_eq!(side(Some(Step::Devices), Step::Look), 1.);
        assert_eq!(side(Some(Step::Everyday), Step::Look), -1.);
        assert_eq!(side(None, Step::Devices), 0.);
    }
}
