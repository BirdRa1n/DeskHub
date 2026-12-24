//! What moves after a choice of the user. Everything comes to rest, so an idle window draws
//! nothing.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Hsla, Pixels, Rgba, SharedString, SpringAnimation, SpringConfig, SpringState, bounds,
    point, px, size,
};
use hub_core::{Design, Rgb};

use crate::theme::{Paint, Theme};

/// Damped just enough to not swing, like the panels of macOS. It covers 95% of its way in 0.24 s.
const SPRING: SpringConfig = SpringConfig::new(400., 40., 1.);
/// For the colors of the whole window, slow enough to be seen: 95% in 0.6 s.
const SLOW: SpringConfig = SpringConfig::new(64., 16., 1.);
/// The time in which a light covers 63% of the way to its new color.
const LIGHT: f32 = 0.18;
/// So close to its end, a motion is over.
const REST: f32 = 0.001;
/// The same for a length in pixels.
const REST_LENGTH: f32 = 0.1;
/// A frame that takes longer slows the motion down instead of skipping a part of it.
const LONGEST: Duration = Duration::from_millis(32);

/// Whether the user asked the system for less motion.
#[cfg(target_os = "macos")]
pub fn unwanted() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(windows)]
pub fn unwanted() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animated = 1i32;
    // SAFETY: for this question the system writes one BOOL, which `animated` is.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animated).cast(), 0);
    }
    animated == 0
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn unwanted() -> bool {
    false
}

/// A number on its way to another one. A new end takes over at the speed that it has.
pub struct Motion {
    state: SpringState,
    end: f32,
    at: Instant,
    rest: f32,
    spring: SpringConfig,
}

impl Motion {
    pub fn at(value: f32) -> Self {
        let state = SpringState { position: value, velocity: 0. };
        Self { state, end: value, at: Instant::now(), rest: REST, spring: SPRING }
    }

    pub fn slow(value: f32) -> Self {
        Self { spring: SLOW, ..Self::at(value) }
    }

    /// In pixels.
    pub fn length(value: f32) -> Self {
        Self { rest: REST_LENGTH, ..Self::at(value) }
    }

    pub fn go(&mut self, end: f32, now: Instant) {
        if !self.moves() {
            self.at = now;
        }
        self.end = end;
    }

    /// Goes on to this moment, or to the end at once when `still`. Whether it still moves.
    pub fn step(&mut self, now: Instant, still: bool) -> bool {
        if !self.moves() {
            return false;
        }
        let time = now.saturating_duration_since(self.at).min(LONGEST);
        self.at = now;
        self.state = self.spring.step(self.state, self.end, time.as_secs_f32());
        if still || self.spring.is_settled(self.state, self.end, self.rest) {
            self.state = SpringState { position: self.end, velocity: 0. };
        }
        self.moves()
    }

    pub fn value(&self) -> f32 {
        self.state.position
    }

    pub fn end(&self) -> f32 {
        self.end
    }

    fn moves(&self) -> bool {
        self.state.position != self.end || self.state.velocity != 0.
    }
}

pub fn between(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// The lights of one drawing, which go to new colors instead of jumping there. Without a start and
/// an end, so that they also follow a color that is still being dragged.
pub struct Glow {
    shown: Vec<[f32; 3]>,
    at: Instant,
    moves: bool,
}

impl Glow {
    pub fn new(colors: &[Rgb], now: Instant) -> Self {
        Self { shown: colors.iter().map(|c| channels(*c)).collect(), at: now, moves: false }
    }

    /// Goes on to this moment, or to `colors` at once.
    pub fn step(&mut self, colors: &[Rgb], now: Instant, at_once: bool) -> Vec<Rgb> {
        if at_once || self.shown.len() != colors.len() {
            *self = Self::new(colors, now);
            return colors.to_vec();
        }
        let time = now.saturating_duration_since(self.at).min(LONGEST).as_secs_f32();
        let share = 1. - (-time / LIGHT).exp();
        self.at = now;
        self.moves = false;
        for (shown, color) in self.shown.iter_mut().zip(colors) {
            let end = channels(*color);
            if (0..3).all(|i| (shown[i] - end[i]).abs() < 1.) {
                *shown = end;
                continue;
            }
            self.moves = true;
            *shown = [0, 1, 2].map(|i| between(shown[i], end[i], share));
        }
        self.shown
            .iter()
            .map(|c| c.map(|c| c.round() as u8))
            .map(|[r, g, b]| Rgb(r, g, b))
            .collect()
    }

    pub fn moves(&self) -> bool {
        self.moves
    }

    pub fn rest(&mut self) {
        self.moves = false;
    }
}

fn channels(color: Rgb) -> [f32; 3] {
    [color.0, color.1, color.2].map(f32::from)
}

/// The way from one color to another one.
pub fn blend(from: Hsla, to: Hsla, share: f32) -> Hsla {
    let (a, b) = (Rgba::from(from), Rgba::from(to));
    match share {
        // Exact at both ends.
        0. => from,
        1. => to,
        _ => Hsla::from(Rgba {
            r: between(a.r, b.r, share),
            g: between(a.g, b.g, share),
            b: between(a.b, b.b, share),
            a: between(a.a, b.a, share),
        }),
    }
}

/// For a single element that is on or off. It starts where it belongs.
pub fn spring(on: bool) -> SpringAnimation<f32> {
    toward(if on { 1. } else { 0. }, REST)
}

/// The same for a number that changes. So close to `end` as `rest`, it is over.
pub fn toward(end: f32, rest: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SPRING).to(end).with_epsilon(rest)
}

/// How far a page has come in since it was chosen.
pub struct Arrival<T> {
    shown: Option<T>,
    before: Option<T>,
    motion: Motion,
}

impl<T> Default for Arrival<T> {
    fn default() -> Self {
        Self { shown: None, before: None, motion: Motion::at(1.) }
    }
}

impl<T: Clone + PartialEq> Arrival<T> {
    /// Whether it still moves.
    pub fn step(&mut self, page: &T, now: Instant, still: bool) -> bool {
        if self.shown.as_ref() != Some(page) {
            self.before = self.shown.replace(page.clone());
            if self.before.is_some() {
                self.motion = Motion::at(0.);
            }
            self.motion.go(1., now);
        }
        let moves = self.motion.step(now, still);
        if !moves {
            self.before = None;
        }
        moves
    }

    /// What was there, until this page has come in.
    pub fn before(&self) -> Option<&T> {
        self.before.as_ref()
    }

    /// From 0 to 1.
    pub fn value(&self) -> f32 {
        self.motion.value()
    }
}

/// The heights of the parts that open below a row. One is open at most, others may still close.
#[derive(Default)]
pub struct Folds(Vec<Fold>);

struct Fold {
    id: String,
    height: Motion,
    natural: Rc<Cell<f32>>,
}

impl Folds {
    /// Whether one still moves.
    pub fn step(&mut self, open: Option<&str>, now: Instant, still: bool) -> bool {
        if let Some(id) = open.filter(|id| self.find(id).is_none()) {
            let (height, natural) = (Motion::length(0.), Rc::default());
            self.0.push(Fold { id: id.into(), height, natural });
        }
        let mut moves = false;
        self.0.retain_mut(|fold| {
            let open = open == Some(&fold.id);
            fold.height.go(if open { fold.natural.get() } else { 0. }, now);
            let goes_on = fold.height.step(now, still);
            moves |= goes_on;
            open || goes_on
        });
        moves
    }

    /// `None` for what is closed.
    pub fn height(&self, id: &str) -> Option<f32> {
        Some(self.find(id)?.height.value())
    }

    /// To report how high the content is.
    pub fn natural(&self, id: &str) -> Option<Rc<Cell<f32>>> {
        Some(self.find(id)?.natural.clone())
    }

    fn find(&self, id: &str) -> Option<&Fold> {
        self.0.iter().find(|fold| fold.id == id)
    }
}

/// The room of a part that comes and goes. What is there from the start does not move.
pub struct Space {
    share: Motion,
    pub natural: Rc<Cell<f32>>,
}

impl Space {
    pub fn new(open: bool) -> Self {
        Self { share: Motion::at(if open { 1. } else { 0. }), natural: Rc::default() }
    }

    /// Whether it still moves.
    pub fn step(&mut self, open: bool, now: Instant, still: bool) -> bool {
        self.share.go(if open { 1. } else { 0. }, now);
        self.share.step(now, still)
    }

    /// How much of the part is there, from 0 to 1.
    pub fn share(&self) -> f32 {
        self.share.value()
    }

    pub fn height(&self) -> f32 {
        self.share() * self.natural.get()
    }
}

/// Where a device is drawn on the desk.
pub struct Seat {
    at: [Motion; 2],
    lift: Motion,
}

impl Seat {
    pub fn new(x: f32, y: f32) -> Self {
        Self { at: [x, y].map(Motion::length), lift: Motion::at(0.) }
    }

    /// One that is held is under the mouse without any delay. Whether something still moves.
    pub fn step(&mut self, (x, y): (f32, f32), held: bool, now: Instant, still: bool) -> bool {
        self.lift.go(if held { 1. } else { 0. }, now);
        let mut moves = self.lift.step(now, still);
        if held {
            self.at = [x, y].map(Motion::length);
            return moves;
        }
        for (side, end) in self.at.iter_mut().zip([x, y]) {
            side.go(end, now);
            moves |= side.step(now, still);
        }
        moves
    }

    pub fn at(&self) -> (f32, f32) {
        (self.at[0].value(), self.at[1].value())
    }

    /// From 0, on the desk, to 1, in the hand.
    pub fn lift(&self) -> f32 {
        self.lift.value()
    }
}

/// How strong the ground of a pressed part is, when 1 is that of one under the mouse.
const PRESSED: f32 = 2.2;

/// What the mouse does with a part that can be clicked.
pub struct Touch {
    strength: Motion,
    held: bool,
    clicked: bool,
}

impl Default for Touch {
    fn default() -> Self {
        Self { strength: Motion::at(0.), held: false, clicked: false }
    }
}

impl Touch {
    /// Shows at once, so that even a short click can be seen.
    pub fn press(&mut self) {
        (self.held, self.clicked) = (true, true);
    }

    /// Whether it was held.
    pub fn release(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    /// Whether it still moves.
    pub fn step(&mut self, over: bool, now: Instant, still: bool) -> bool {
        if std::mem::take(&mut self.clicked) {
            self.strength = Motion::at(PRESSED);
        }
        let end = match (over, self.held) {
            (false, _) => 0.,
            (true, false) => 1.,
            (true, true) => PRESSED,
        };
        self.strength.go(end, now);
        self.strength.step(now, still)
    }

    pub fn strength(&self) -> f32 {
        self.strength.value()
    }
}

/// The ground of a chosen entry, on its way from one entry to the next.
pub struct Glide {
    chosen: SharedString,
    /// Left, top, width and height.
    sides: [Motion; 4],
}

impl Glide {
    pub fn new(chosen: SharedString, at: Bounds<Pixels>) -> Self {
        Self { chosen, sides: sides(at).map(Motion::length) }
    }

    /// Follows the chosen entry to this moment. Whether it still moves.
    pub fn step(
        &mut self,
        chosen: SharedString,
        at: Bounds<Pixels>,
        now: Instant,
        still: bool,
    ) -> bool {
        let rests = !self.sides.iter().any(Motion::moves);
        if rests && self.chosen == chosen {
            // Only the layout changed.
            self.sides = sides(at).map(Motion::length);
            return false;
        }
        self.chosen = chosen;
        let mut moves = false;
        for (side, end) in self.sides.iter_mut().zip(sides(at)) {
            side.go(end, now);
            moves |= side.step(now, still);
        }
        moves
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        let [left, top, width, height] = self.sides.each_ref().map(|side| px(side.value()));
        bounds(point(left, top), size(width, height))
    }
}

fn sides(b: Bounds<Pixels>) -> [f32; 4] {
    [b.left(), b.top(), b.size.width, b.size.height].map(f32::from)
}

/// The colors and the design as they are drawn, on their way to the chosen ones.
pub struct Look {
    chosen: Paint,
    /// For Panel and for Stage.
    from: [Theme; 2],
    to: [Theme; 2],
    colors: Motion,
    /// From 0, Panel, to 1, Stage.
    design: Motion,
}

const DESIGNS: [Design; 2] = [Design::Panel, Design::Stage];

impl Look {
    pub fn new(paint: Paint, design: Design) -> Self {
        let themes = DESIGNS.map(|design| Theme::new(paint, design));
        Self {
            chosen: paint,
            from: themes,
            to: themes,
            colors: Motion::slow(1.),
            design: Motion::at(design as u8 as f32),
        }
    }

    /// Follows the choice to this moment. Whether something still moves.
    pub fn step(&mut self, paint: Paint, design: Design, now: Instant, still: bool) -> bool {
        if self.chosen != paint {
            self.from = DESIGNS.map(|design| self.colors_of(design));
            self.to = DESIGNS.map(|design| Theme::new(paint, design));
            self.chosen = paint;
            self.colors = Motion::slow(0.);
            self.colors.go(1., now);
        }
        self.design.go(design as u8 as f32, now);
        // Both go on, whatever the first one says.
        self.colors.step(now, still) | self.design.step(now, still)
    }

    /// The colors of one design, whether it is shown or not.
    pub fn colors_of(&self, design: Design) -> Theme {
        let i = design as usize;
        self.from[i].mix(self.to[i], self.colors.value())
    }

    /// What to draw now. While the design changes, the ground goes from one to the other.
    pub fn theme(&self) -> Theme {
        let [panel, stage] = DESIGNS.map(|design| self.colors_of(design));
        let share = self.stage();
        let design = if share < 0.5 { Design::Panel } else { Design::Stage };
        Theme { design, ..panel.mix(stage, share) }
    }

    /// How much of Stage there is.
    pub fn stage(&self) -> f32 {
        self.design.value()
    }

    /// How much can be seen of what is on the ground: nothing where the design changes.
    pub fn fade(&self) -> f32 {
        (1. - 2. * self.stage()).abs()
    }
}

#[cfg(test)]
mod tests {
    use gpui::WindowAppearance::{self, Dark, Light};
    use hub_core::{Palette, Settings};

    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    /// Until it rests: every value, one per frame.
    fn run(motion: &mut Motion, now: &mut Instant) -> Vec<f32> {
        let mut values = Vec::new();
        while motion.step(*now, false) {
            values.push(motion.value());
            *now += FRAME;
            assert!(values.len() < 60, "rests within a second");
        }
        values
    }

    fn paint(palette: Palette, appearance: WindowAppearance) -> Paint {
        Paint::new(&Settings { palette, ..Default::default() }, appearance)
    }

    #[test]
    fn a_motion_goes_one_way_and_rests_at_its_end() {
        let mut now = Instant::now();
        let mut motion = Motion::at(1.);
        assert!(!motion.step(now, false), "nothing moves before a choice");
        motion.go(0., now);
        let values = run(&mut motion, &mut now);
        assert!(values.len() > 10);
        assert!(values.is_sorted_by(|a, b| a >= b), "without swinging: {values:?}");
        assert_eq!(motion.value(), 0.);
    }

    #[test]
    fn a_motion_turns_around_where_it_is() {
        let mut now = Instant::now();
        let mut motion = Motion::at(0.);
        motion.go(1., now);
        for _ in 0..6 {
            now += FRAME;
            motion.step(now, false);
        }
        let there = motion.value();
        assert!(there > 0.2 && there < 0.95);
        motion.go(0., now);
        now += FRAME;
        motion.step(now, false);
        assert!((motion.value() - there).abs() < 0.2, "no jump");
        run(&mut motion, &mut now);
        assert_eq!(motion.value(), 0.);
    }

    #[test]
    fn a_slow_frame_does_not_skip_the_motion() {
        let now = Instant::now();
        let mut motion = Motion::at(0.);
        motion.go(1., now);
        assert!(motion.step(now + Duration::from_secs(2), false));
        assert!(motion.value() < 0.5);
    }

    #[test]
    fn with_reduced_motion_it_is_there_at_once() {
        let now = Instant::now();
        let mut motion = Motion::at(0.);
        motion.go(1., now);
        assert!(!motion.step(now, true));
        assert_eq!(motion.value(), 1.);
    }

    #[test]
    fn a_page_arrives_only_when_it_is_another_one() {
        let mut now = Instant::now();
        let mut arrival = Arrival::default();
        assert!(!arrival.step(&"desk", now, false), "the first page is there at once");
        assert_eq!(arrival.value(), 1.);
        assert!(!arrival.step(&"desk", now, false));
        assert!(arrival.step(&"fans", now, false));
        assert_eq!(arrival.value(), 0.);
        now += FRAME;
        assert!(arrival.step(&"fans", now, false));
        assert!(arrival.value() > 0. && arrival.value() < 1.);
        while arrival.step(&"fans", now, false) {
            now += FRAME;
        }
        assert_eq!(arrival.value(), 1.);
        assert!(!arrival.step(&"desk", now, true));
        assert_eq!(arrival.value(), 1., "at once with reduced motion");
    }

    #[test]
    fn knows_the_page_that_leaves() {
        let mut now = Instant::now();
        let mut arrival = Arrival::default();
        arrival.step(&"a", now, false);
        assert_eq!(arrival.before(), None, "nothing was there before the first page");
        arrival.step(&"b", now, false);
        assert_eq!(arrival.before(), Some(&"a"));
        while arrival.step(&"b", now, false) {
            now += FRAME;
        }
        assert_eq!(arrival.before(), None, "it is gone by now");
        arrival.step(&"a", now, true);
        assert_eq!(arrival.before(), None, "at once with reduced motion");
    }

    #[test]
    fn a_part_unfolds_to_the_height_that_it_needs() {
        let mut now = Instant::now();
        let mut folds = Folds::default();
        assert!(!folds.step(Some("a"), now, false), "its height is not known yet");
        assert_eq!(folds.height("a"), Some(0.));
        folds.natural("a").unwrap().set(200.);
        assert!(folds.step(Some("a"), now, false));
        for _ in 0..6 {
            now += FRAME;
            folds.step(Some("a"), now, false);
        }
        let half = folds.height("a").unwrap();
        assert!(half > 20. && half < 200., "{half}");
        // Another one opens, and the first closes from where it is.
        folds.step(Some("b"), now, false);
        assert_eq!(folds.height("a"), Some(half));
        folds.natural("b").unwrap().set(100.);
        while folds.step(Some("b"), now, false) {
            now += FRAME;
        }
        assert_eq!((folds.height("a"), folds.height("b")), (None, Some(100.)));
        folds.natural("b").unwrap().set(300.);
        assert!(folds.step(Some("b"), now, false), "follows what is in it");
        assert_eq!(folds.height("b"), Some(100.));
        assert!(!folds.step(Some("b"), now, true));
        assert_eq!(folds.height("b"), Some(300.), "at once with reduced motion");
        folds.step(None, now, true);
        assert_eq!(folds.height("b"), None);
    }

    #[test]
    fn a_notice_makes_room_and_gives_it_back() {
        let mut now = Instant::now();
        let mut there = Space::new(true);
        assert!(!there.step(true, now, false), "nothing moves with a new page");
        assert_eq!(there.share(), 1.);
        let mut space = Space::new(false);
        assert!(!space.step(false, now, false));
        assert!(space.step(true, now, false));
        space.natural.set(80.);
        for _ in 0..6 {
            now += FRAME;
            space.step(true, now, false);
        }
        let half = space.height();
        assert!(half > 10. && half < 80., "{half}");
        // It went before all of its room was there.
        space.step(false, now, false);
        assert_eq!(space.height(), half);
        while space.step(false, now, false) {
            now += FRAME;
        }
        assert_eq!((space.share(), space.height()), (0., 0.));
        assert!(!space.step(true, now, true));
        assert_eq!(space.height(), 80., "at once with reduced motion");
    }

    #[test]
    fn a_device_follows_the_mouse_and_settles_after_it() {
        let mut now = Instant::now();
        let mut seat = Seat::new(100., 50.);
        assert!(!seat.step((100., 50.), false, now, false));
        assert!(seat.step((300., 80.), true, now, false), "it is lifted");
        assert_eq!(seat.at(), (300., 80.), "without any delay");
        for _ in 0..6 {
            now += FRAME;
            seat.step((310., 80.), true, now, false);
        }
        assert!(seat.lift() > 0.2);
        assert_eq!(seat.at(), (310., 80.));
        while seat.step((310., 80.), false, now, false) {
            now += FRAME;
        }
        assert_eq!((seat.at(), seat.lift()), ((310., 80.), 0.));
        // An arrow key or another place from the agent.
        seat.step((320., 80.), false, now, false);
        now += FRAME;
        assert!(seat.step((320., 80.), false, now, false));
        assert!(seat.at().0 < 320.);
    }

    #[test]
    fn even_a_short_click_can_be_seen() {
        let mut now = Instant::now();
        let mut touch = Touch::default();
        assert!(!touch.step(false, now, false));
        assert!(touch.step(true, now, false));
        assert_eq!(touch.strength(), 0., "it comes in");
        while touch.step(true, now, false) {
            now += FRAME;
        }
        let over = touch.strength();
        touch.press();
        touch.release();
        touch.step(true, now, false);
        let pressed = touch.strength();
        assert!(pressed > over * 1.5, "{pressed} after {over}");
        while touch.step(true, now, false) {
            now += FRAME;
        }
        assert_eq!(touch.strength(), over);
        // Held, the mouse goes away and comes back.
        touch.press();
        while touch.step(false, now, false) {
            now += FRAME;
        }
        assert_eq!(touch.strength(), 0.);
        while touch.step(true, now, false) {
            now += FRAME;
        }
        assert_eq!(touch.strength(), pressed);
    }

    #[test]
    fn the_highlight_glides_only_to_another_choice() {
        let mut now = Instant::now();
        let at = |top: f32| bounds(point(px(10.), px(top)), size(px(200.), px(32.)));
        let mut glide = Glide::new("a".into(), at(0.));
        assert!(!glide.step("a".into(), at(50.), now, false));
        assert_eq!(glide.bounds(), at(50.), "the choice itself moved, as in a resized window");
        assert!(glide.step("b".into(), at(150.), now, false));
        assert_eq!(glide.bounds(), at(50.), "begins where it was");
        for _ in 0..6 {
            now += FRAME;
            glide.step("b".into(), at(150.), now, false);
        }
        let there = glide.bounds().top();
        assert!(there > px(60.) && there < px(150.), "{there}");
        while glide.step("b".into(), at(170.), now, false) {
            now += FRAME;
        }
        assert_eq!(glide.bounds(), at(170.), "ends where the choice is by then");
        assert!(!glide.step("a".into(), at(0.), now, true));
        assert_eq!(glide.bounds(), at(0.), "at once with reduced motion");
    }

    #[test]
    fn colors_change_from_what_is_shown() {
        let mut now = Instant::now();
        let mut look = Look::new(paint(Palette::Graphite, Light), Design::Panel);
        let first = look.theme();
        assert!(!look.step(paint(Palette::Graphite, Light), Design::Panel, now, false));
        assert!(look.step(paint(Palette::Moss, Light), Design::Panel, now, false));
        assert_eq!(look.theme().accent, first.accent, "the first frame is the old one");
        now += FRAME * 4;
        look.step(paint(Palette::Moss, Light), Design::Panel, now, false);
        let between = look.theme();
        assert_ne!(between.accent, first.accent);
        look.step(paint(Palette::Moss, Dark), Design::Panel, now, false);
        assert_eq!(look.theme().accent, between.accent, "another choice begins here");
        while look.step(paint(Palette::Moss, Dark), Design::Panel, now, false) {
            now += FRAME;
        }
        let end = Theme::new(paint(Palette::Moss, Dark), Design::Panel);
        assert_eq!(look.theme().accent, end.accent);
    }

    #[test]
    fn lights_go_to_their_new_color_and_rest() {
        let (blue, red) = ([Rgb(0, 0, 255)], [Rgb(255, 0, 0)]);
        let mut now = Instant::now();
        let mut glow = Glow::new(&blue, now);
        assert_eq!(glow.step(&blue, now, false), blue);
        assert!(!glow.moves(), "nothing changed");
        // After a long rest the first frame does not jump to the end.
        now += Duration::from_secs(60);
        let first = glow.step(&red, now, false)[0];
        assert!(first.0 > 0 && first.0 < 80 && first.2 > 175, "{first:?}");
        let mut frames = 1;
        while glow.moves() {
            now += FRAME;
            glow.step(&red, now, false);
            frames += 1;
        }
        assert!((30..90).contains(&frames), "{frames}");
        assert_eq!(glow.step(&red, now, false), red);
        assert_eq!(glow.step(&blue, now, true), blue, "at once with reduced motion");
        assert!(!glow.moves());
    }

    #[test]
    fn designs_change_while_nothing_can_be_seen() {
        let mut now = Instant::now();
        let mut look = Look::new(paint(Palette::Cobalt, Light), Design::Panel);
        assert_eq!((look.theme().design, look.fade()), (Design::Panel, 1.));
        let mut shown = Vec::new();
        while look.step(paint(Palette::Cobalt, Light), Design::Stage, now, false) {
            shown.push((look.theme().design, look.fade()));
            now += FRAME;
        }
        let at = shown.iter().position(|(design, _)| *design == Design::Stage).unwrap();
        assert!(shown[at].1 < 0.25 && shown[at - 1].1 < 0.25, "{shown:?}");
        assert_eq!((look.theme().design, look.fade()), (Design::Stage, 1.));
        assert_eq!(
            look.theme().background,
            Theme::new(paint(Palette::Cobalt, Light), Design::Stage).background
        );
    }
}
