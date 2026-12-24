//! All themes in one row that is pulled to the side, so that many of them take little room.

use std::time::{Duration, Instant};

use gpui::{
    ClickEvent, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Role,
    ScrollHandle, Stateful, Transformation, div, percentage, point, prelude::*, px, relative,
};
use hub_core::{Palette, Settings, say};

use crate::settings_page::sample;
use crate::theme::{Paint, Theme};
use crate::widgets::{control, focus_ring, icon, touch};
use crate::{Main, wording};

const CARD: f32 = 178.;
const GAP: f32 = 10.;
/// A hand that moves less than this chooses a theme and does not pull the row.
const SLACK: f32 = 5.;
/// The time in which the row covers 63% of its way.
const SOFT: f32 = 0.09;
/// How long the speed of the hand carries the row on.
const CARRY: f32 = 0.22;
/// A hand that rested so long before it let go does not throw the row.
const RESTED: Duration = Duration::from_millis(80);
const LONGEST: Duration = Duration::from_millis(32);

/// The hand on the row.
struct Hand {
    start: f32,
    /// Where the row was then.
    at: f32,
    last: f32,
    moved: Instant,
    /// In pixels per second.
    speed: f32,
}

/// Positions are how far the row was pulled to the left, from 0.
pub struct ThemeRow {
    scroll: ScrollHandle,
    hand: Option<Hand>,
    /// The hand pulled the row since it came down, so letting go chooses nothing.
    pulled: bool,
    /// Where the row goes by itself.
    end: Option<f32>,
    drawn: Instant,
}

impl Default for ThemeRow {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            hand: None,
            pulled: false,
            end: None,
            drawn: Instant::now(),
        }
    }
}

fn length() -> f32 {
    Palette::ALL.len() as f32 * (CARD + GAP) - GAP
}

/// The position with this theme in the middle of a row of this width.
fn middle(palette: Palette, width: f32) -> f32 {
    let i = Palette::ALL.iter().position(|p| *p == palette).unwrap_or_default();
    within(i as f32 * (CARD + GAP) - (width - CARD) / 2., width)
}

fn within(at: f32, width: f32) -> f32 {
    at.clamp(0., (length() - width).max(0.))
}

impl ThemeRow {
    fn width(&self) -> f32 {
        self.scroll.bounds().size.width.into()
    }

    fn at(&self) -> f32 {
        -f32::from(self.scroll.offset().x)
    }

    fn put(&self, at: f32) {
        self.scroll.set_offset(point(px(-at), px(0.)));
    }

    /// Before the page is drawn, for a row that will have this width.
    pub fn show(&mut self, palette: Palette, width: f32) {
        (self.hand, self.end) = (None, None);
        self.put(middle(palette, width));
    }

    fn go(&mut self, to: f32) {
        self.end = Some(within(to, self.width()));
    }

    fn take(&mut self, x: Pixels) {
        let x = x.into();
        self.hand =
            Some(Hand { start: x, at: self.at(), last: x, moved: Instant::now(), speed: 0. });
        (self.pulled, self.end) = (false, None);
    }

    pub fn is_held(&self) -> bool {
        self.hand.is_some()
    }

    /// Whether the row moved.
    pub fn pull(&mut self, x: Pixels, now: Instant) -> bool {
        let to = {
            let Some(hand) = &mut self.hand else { return false };
            let x = f32::from(x);
            if !self.pulled && (x - hand.start).abs() <= SLACK {
                return false;
            }
            let time = now.saturating_duration_since(hand.moved).as_secs_f32().max(0.001);
            hand.speed = hand.speed * 0.7 + (x - hand.last) / time * 0.3;
            (hand.last, hand.moved) = (x, now);
            hand.at - (x - hand.start)
        };
        self.pulled = true;
        self.put(within(to, self.width()));
        true
    }

    pub fn let_go(&mut self, now: Instant) {
        let Some(hand) = self.hand.take() else { return };
        if self.pulled && now.saturating_duration_since(hand.moved) < RESTED {
            self.go(self.at() - hand.speed * CARRY);
        }
    }

    /// Goes on to this moment, or to the end at once when `still`. Whether it still moves.
    pub fn step(&mut self, now: Instant, still: bool) -> bool {
        let time = now.saturating_duration_since(self.drawn).min(LONGEST).as_secs_f32();
        self.drawn = now;
        let Some(end) = self.end else { return false };
        let at = self.at() + (end - self.at()) * (1. - (-time / SOFT).exp());
        if still || (end - at).abs() < 0.5 {
            self.put(end);
            self.end = None;
        } else {
            self.put(at);
        }
        self.end.is_some()
    }
}

impl Main {
    fn choose_theme(&mut self, palette: Palette, cx: &mut Context<Self>) {
        let row = &mut self.settings.themes;
        row.go(middle(palette, row.width()));
        self.change_settings(|s| s.palette = palette, cx);
        cx.notify();
    }

    fn theme_card(
        &self,
        palette: Palette,
        current: Settings,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = palette == current.palette;
        let label = wording::palette(palette);
        let paint = Paint::new(&Settings { palette, ..current }, self.appearance);
        control(format!("theme-{palette:?}"), label.into(), theme)
            .role(Role::RadioButton)
            .aria_selected(selected)
            // The row has the focus, and the arrow keys choose in it.
            .tab_stop(false)
            .flex_none()
            .w(px(CARD))
            .p(px(6.))
            .rounded(px(13.))
            .border_2()
            .border_color(if selected { theme.accent } else { theme.border })
            .bg(theme.surface)
            .child(touch(!selected, 13., theme))
            .child(sample(Theme::new(paint, current.design)))
            .child(
                div()
                    .truncate()
                    .px(px(4.))
                    .pt(px(7.))
                    .pb(px(2.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(selected, |s| s.text_color(theme.accent))
                    .child(label),
            )
            .on_click(cx.listener(move |this, event, _, cx| {
                let by_key = matches!(event, ClickEvent::Keyboard(_));
                if by_key || !this.settings.themes.pulled {
                    this.choose_theme(palette, cx);
                }
            }))
    }

    fn theme_step(&self, by: f32, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, label, turn) = if by < 0. {
            (
                "themes-back",
                say!(
                    "Previous themes",
                    "Temas anteriores",
                    "Temas anteriores",
                    "Vorherige Designs"
                ),
                0.5,
            )
        } else {
            (
                "themes-forth",
                say!("Next themes", "Próximos temas", "Temas siguientes", "Nächste Designs"),
                0.,
            )
        };
        control(id, label.into(), theme)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(14.))
            .border_color(gpui::transparent_black())
            .bg(theme.fill)
            .child(touch(true, 14., theme))
            .child(
                icon("next.svg", 15., theme.text)
                    .with_transformation(Transformation::rotate(percentage(turn))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let row = &mut this.settings.themes;
                row.go(row.at() + by * row.width() * 0.8);
                cx.notify();
            }))
    }

    /// Every theme in small, as the window would look with it.
    pub fn palettes(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let row = &self.settings.themes;
        let cards = Palette::ALL.map(|palette| self.theme_card(palette, current, theme, cx));
        // How much of the row can be seen, and where that is.
        let share = (row.width() / length()).clamp(0., 1.);
        let from = (row.at() / length()).clamp(0., 1. - share);
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(say!("Theme", "Tema", "Tema", "Design")),
            )
            .child(self.theme_step(-1., theme, cx))
            .child(self.theme_step(1., theme, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(if theme.is_stage() { 0. } else { 18. }))
            .py(px(14.))
            .child(title)
            .child(
                div()
                    .id("themes")
                    .role(Role::RadioGroup)
                    .aria_label(say!("Theme", "Tema", "Tema", "Design"))
                    .focusable()
                    .tab_stop(true)
                    .rounded(px(13.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(focus_ring(theme))
                    .flex()
                    .gap(px(GAP))
                    .overflow_x_scroll()
                    // A wheel goes on through the page.
                    .restrict_scroll_to_axis()
                    .track_scroll(&row.scroll)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.settings.themes.take(event.position.x);
                        }),
                    )
                    .on_scroll(cx.listener(|this, _, _, _| this.settings.themes.end = None))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        let by = match event.keystroke.key.as_str() {
                            "left" => -1,
                            "right" => 1,
                            _ => return,
                        };
                        let at = Palette::ALL.iter().position(|p| *p == current.palette);
                        let next = at.and_then(|at| at.checked_add_signed(by));
                        if let Some(palette) = next.and_then(|i| Palette::ALL.get(i)) {
                            this.choose_theme(*palette, cx);
                        }
                    }))
                    .children(cards),
            )
            .child(
                div().relative().h(px(3.)).rounded(px(1.5)).bg(theme.fill).child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .left(relative(from))
                        .w(relative(share))
                        .rounded(px(1.5))
                        .bg(theme.accent),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_comes_to_the_middle_where_there_is_room() {
        assert_eq!(middle(Palette::ALL[0], 800.), 0.);
        let at = middle(Palette::ALL[10], 800.);
        assert_eq!(10. * (CARD + GAP) - at + CARD / 2., 400.);
        let last = *Palette::ALL.last().unwrap();
        assert_eq!(middle(last, 800.), length() - 800.);
        assert_eq!(middle(last, length() + 100.), 0., "all of them fit");
    }

    #[test]
    fn a_short_move_chooses_and_a_long_one_pulls() {
        let (mut row, now) = (ThemeRow::default(), Instant::now());
        row.take(px(300.));
        assert!(!row.pull(px(297.), now));
        assert!(!row.pulled);
        assert!(row.pull(px(200.), now));
        assert_eq!((row.pulled, row.at()), (true, 100.));
        row.let_go(now + RESTED * 2);
        assert_eq!((row.is_held(), row.end), (false, None), "a hand at rest does not throw it");
        row.take(px(200.));
        assert!(!row.pulled, "the next click chooses again");
    }

    #[test]
    fn the_row_glides_to_its_end_and_rests() {
        let (mut row, mut now) = (ThemeRow::default(), Instant::now());
        row.go(500.);
        let mut last = 0.;
        while row.step(now, false) {
            assert!(row.at() >= last);
            last = row.at();
            now += Duration::from_millis(16);
        }
        assert_eq!(row.at(), 500.);
        row.go(0.);
        assert!(!row.step(now, true), "at once with reduced motion");
        assert_eq!(row.at(), 0.);
    }
}
