//! Building blocks of the window. They only draw: state stays in the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnimationExt, AnyElement, App, Background, Bounds, BoxShadow, ContentMask, DispatchPhase, Div,
    Empty, FontWeight, Hitbox, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Role, SharedString, Stateful, StyleRefinement, Svg,
    Toggled, Window, canvas, div, fill, point, prelude::*, px, relative, svg,
};
use hub_core::{DeviceKind, DeviceState, Status};

use crate::assets;
use crate::motion::{Glide, Space, Touch, between, blend, spring, toward};
use crate::theme::Theme;

pub fn icon(path: &'static str, size: f32, color: Hsla) -> Svg {
    svg().path(path).size(px(size)).flex_none().text_color(color)
}

/// The accent outline of the element that has keyboard focus. The shadow also covers the inside,
/// so the element needs an opaque background.
pub fn focus_ring(theme: Theme) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |style| {
        let ring = |width, color| BoxShadow {
            color,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(width),
            inset: false,
        };
        style.border_color(theme.accent).shadow(vec![ring(1., theme.accent)])
    }
}

/// Anything clickable: reachable with Tab, activated with Enter or Space.
pub fn control(id: impl Into<SharedString>, label: SharedString, theme: Theme) -> Stateful<Div> {
    div()
        .id(id.into())
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .border_1()
        .bg(theme.background)
        .focus_visible(focus_ring(theme))
}

pub fn button(id: &'static str, label: &'static str, theme: Theme) -> Stateful<Div> {
    pill(id, label, theme).bg(theme.vivid()).text_color(theme.on_accent)
}

/// For what is not the main action.
pub fn quiet_button(
    id: impl Into<SharedString>,
    label: &'static str,
    theme: Theme,
) -> Stateful<Div> {
    pill(id, label, theme).bg(theme.fill)
}

fn pill(id: impl Into<SharedString>, label: &'static str, theme: Theme) -> Stateful<Div> {
    let corner = if theme.is_stage() { 10. } else { 15. };
    control(id, label.into(), theme)
        .flex()
        .flex_none()
        .items_center()
        .h(px(30.))
        .px(px(13.))
        .rounded(px(corner))
        .border_color(gpui::transparent_black())
        .text_color(theme.text)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(touch(true, corner, theme))
        .child(label)
}

/// Lets a part answer to the mouse: a faint ground while that is over it, a stronger one while it
/// is pressed. A child of the part, which needs an id, and before what is on the ground. A chosen
/// part does not answer any more, but the ground from the click still has to go.
pub fn touch(answers: bool, corner: f32, theme: Theme) -> impl IntoElement {
    let paint = move |area: Bounds<Pixels>, hitbox: Hitbox, window: &mut Window, cx: &mut App| {
        let (now, still) = (Instant::now(), cx.reduce_motion());
        type State = Rc<RefCell<(Touch, bool)>>;
        let state = window.with_global_id("touch".into(), |id, window| {
            window.with_element_state(id, |state: Option<State>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            })
        });
        let (strength, moves) = {
            let (touch, away) = &mut *state.borrow_mut();
            if !answers {
                touch.release();
            }
            let moves = touch.step(answers && hitbox.is_hovered(window) && !*away, now, still);
            (touch.strength(), moves)
        };
        if moves {
            window.request_animation_frame();
        }
        if strength > 0. {
            let ground = theme.text.opacity(0.07 * strength);
            window.paint_quad(fill(area.dilate(px(1.)), ground).corner_radii(px(corner)));
        }
        if !answers {
            return;
        }
        let view = window.current_view();
        let (over, moved) = (Cell::new(hitbox.is_hovered(window)), state.clone());
        let target = hitbox.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let back = std::mem::take(&mut moved.borrow_mut().1);
                let now = target.is_hovered(window);
                if over.replace(now) != now || back && now {
                    cx.notify(view);
                }
            }
        });
        let pressed = state.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let left = event.button == MouseButton::Left && phase == DispatchPhase::Capture;
            if left && hitbox.is_hovered(window) {
                pressed.borrow_mut().0.press();
                cx.notify(view);
            }
        });
        let released = state.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            let left = event.button == MouseButton::Left && phase == DispatchPhase::Capture;
            if left && released.borrow_mut().0.release() {
                cx.notify(view);
            }
        });
        // The last known place of the mouse is still over the part then.
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && !std::mem::replace(&mut state.borrow_mut().1, true)
            {
                cx.notify(view);
            }
        });
    };
    let place =
        |b, window: &mut Window, _: &mut App| window.insert_hitbox(b, HitboxBehavior::Normal);
    canvas(place, paint).absolute().inset_0()
}

/// What a button of a notice does.
pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// Says what is going on and what to do.
#[derive(Clone)]
pub struct Notice {
    pub glyph: &'static str,
    pub title: SharedString,
    pub advice: SharedString,
    pub alert: bool,
    /// The name of a button and what it does.
    pub act: Option<(&'static str, Act)>,
}

impl Notice {
    pub fn draw(self, theme: Theme) -> Div {
        let (background, border, text, tint) = if self.alert {
            (theme.warning_subtle, theme.warning_subtle, theme.on_warning, theme.warning_strong)
        } else {
            (theme.surface, theme.border, theme.text, theme.quiet_accent)
        };
        card(theme)
            .flex()
            // Where there is little room, a button goes below the text.
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .min_h(px(64.))
            .px(px(18.))
            .py(px(10.))
            .bg(background)
            .border_color(border)
            .text_color(text)
            .child(icon(self.glyph, 24., tint))
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .child(div().font_weight(FontWeight::BOLD).child(self.title))
                    .child(self.advice),
            )
            .children(self.act.map(|(label, act)| {
                quiet_button(label, label, theme).on_click(move |_, window, cx| act(window, cx))
            }))
    }
}

enum Inside {
    Part(AnyElement),
    /// The last one is kept until it is gone.
    Notice(Option<Notice>),
}

/// A part that comes and goes. It makes room for itself instead of moving everything at once.
#[derive(IntoElement)]
pub struct Room {
    id: SharedString,
    open: bool,
    inside: Inside,
    theme: Theme,
    above: f32,
    below: f32,
    gap: f32,
}

/// `content` is also needed while the part closes.
pub fn room(
    id: impl Into<SharedString>,
    open: bool,
    content: impl IntoElement,
    theme: Theme,
) -> Room {
    let inside = Inside::Part(content.into_any_element());
    Room { id: id.into(), open, inside, theme, above: 0., below: 0., gap: 0. }
}

/// The room of a notice, for as long as there is one.
pub fn notices(id: impl Into<SharedString>, notice: Option<Notice>, theme: Theme) -> Room {
    let (open, inside) = (notice.is_some(), Inside::Notice(notice));
    Room { id: id.into(), open, inside, theme, above: 0., below: 0., gap: 0. }
}

impl Room {
    /// Space that comes and goes along with the part.
    pub fn above(self, above: f32) -> Self {
        Self { above, ..self }
    }

    pub fn below(self, below: f32) -> Self {
        Self { below, ..self }
    }

    /// For a list that has this gap between its parts.
    pub fn gap(self, gap: f32) -> Self {
        Self { gap, ..self }
    }
}

impl RenderOnce for Room {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (open, now, still) = (self.open, Instant::now(), cx.reduce_motion());
        let new = match &self.inside {
            Inside::Notice(notice) => notice.clone(),
            Inside::Part(_) => None,
        };
        type State = (Space, Option<Notice>);
        let (share, height, natural, moves, last) =
            window.with_global_id(self.id.clone().into(), |id, window| {
                window.with_element_state(id, |state: Option<State>, _| {
                    let (mut space, last) = state.unwrap_or_else(|| (Space::new(open), None));
                    let moves = space.step(open, now, still);
                    let last = new.or(last).filter(|_| open || moves);
                    let (share, height) = (space.share(), space.height());
                    ((share, height, space.natural.clone(), moves, last.clone()), (space, last))
                })
            });
        if moves {
            window.request_animation_frame();
        }
        if share == 0. && !moves {
            return Empty.into_any_element();
        }
        let content = match self.inside {
            Inside::Part(content) => content,
            Inside::Notice(_) => {
                div().children(last.map(|n| n.draw(self.theme))).into_any_element()
            }
        };
        let content = div().pt(px(self.above)).pb(px(self.below)).child(content);
        fold((share < 1.).then_some(height), natural, content)
            .flex_none()
            .id(self.id)
            .when(share < 1., |s| s.opacity(share).mt(px(-self.gap * (1. - share))))
            // What goes away must not catch a click any more.
            .when(!open, |s| s.child(div().absolute().inset_0().occlude()))
            .into_any_element()
    }
}

/// In the Stage everything is on the same ground, so there it has no edge.
pub fn card(theme: Theme) -> Div {
    let edge = if theme.is_stage() { theme.surface } else { theme.border };
    div()
        .bg(theme.surface)
        .border_1()
        .border_color(edge)
        .rounded(px(16.))
        .when(!theme.is_stage(), |s| s.shadow(lifted()))
}

/// The shadow of what lies on the ground of the window.
pub fn lifted() -> Vec<BoxShadow> {
    let shadow = |down, blur, spread, strength| BoxShadow {
        color: gpui::black().opacity(strength),
        offset: point(px(0.), px(down)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    vec![shadow(1., 2., 0., 0.05), shadow(8., 20., -6., 0.1)]
}

/// An icon on a round ground in the color of the palette.
pub fn chip(glyph: &'static str, size: f32, theme: Theme) -> Div {
    let tint = theme.tint();
    square(size).bg(theme.tinted(tint)).child(icon(glyph, size * 0.55, tint))
}

/// The sign of the app, in the accent itself.
pub fn logo(size: f32, theme: Theme) -> Div {
    square(size).bg(theme.vivid()).child(icon("device.svg", size * 0.55, theme.on_accent))
}

fn square(size: f32) -> Div {
    div().flex().flex_none().items_center().justify_center().size(px(size)).rounded(px(size * 0.32))
}

/// Rows that belong together: one card, with a line between them.
pub fn group(rows: impl IntoIterator<Item = AnyElement>, theme: Theme) -> Div {
    card(theme).children(rows.into_iter().enumerate().map(|(i, row)| {
        div().when(i > 0, |s| s.border_t_1().border_color(theme.border)).child(row)
    }))
}

/// The name of a group, above it.
pub fn caption(text: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .mt(px(20.))
        .mb(px(8.))
        .ml(px(4.))
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(text.into())
}

/// The drawing of a device, or its icon when there is none, centered in a box.
pub fn drawing(device: &DeviceState, width: f32, height: f32, theme: Theme) -> Div {
    drawing_of(device.kind, width, height, Vec::new(), theme)
}

/// The drawing with more on top, placed by fractions of its size.
pub fn drawing_of(kind: DeviceKind, width: f32, height: f32, top: Vec<Div>, theme: Theme) -> Div {
    let frame = div().flex().flex_none().items_center().justify_center().w(px(width)).h(px(height));
    let Some(assets::Drawing { ratio, .. }) = assets::drawing(kind) else {
        return frame.child(icon(assets::icon(kind), height.min(28.), theme.text_muted));
    };
    let (w, h) =
        if width / height > ratio { (height * ratio, height) } else { (width, width / ratio) };
    frame.child(div().relative().w(px(w)).h(px(h)).children(art(kind, theme)).children(top))
}

/// The layers of a drawing, for a box with its proportions.
pub fn art(kind: DeviceKind, theme: Theme) -> Vec<Svg> {
    match assets::drawing(kind) {
        Some(drawing) => vec![
            layer(drawing.body, theme.device_body),
            layer(drawing.shade, gpui::black()),
            layer(drawing.lines, theme.text_muted),
        ],
        None => vec![layer(assets::icon(kind), theme.text_muted)],
    }
}

fn layer(path: &'static str, color: Hsla) -> Svg {
    svg().path(path).absolute().inset_0().size_full().text_color(color)
}

/// So close to the right number, one on its way to it is there.
const REST_PERCENT: f32 = 0.05;

/// A level that counts to a new one. One for each part with an id.
pub fn percent(percent: u8) -> impl IntoElement {
    div().with_spring("percent", toward(percent.into(), REST_PERCENT), |s, percent| {
        s.child(format!("{}%", percent.round() as u8))
    })
}

/// The level of a device, which is an old one where `level_color` is muted.
pub fn level_now(device: &DeviceState) -> Option<impl IntoElement> {
    device.level.map(|level| percent(level.percent))
}

pub fn level_bar(device: &DeviceState, theme: Theme) -> Div {
    let percent = device.level.map_or(0, |l| l.percent.min(100));
    let (color, empty) = match device.status {
        Status::Active if device.is_low() => (theme.warning_strong, theme.warning_fill),
        Status::Active if device.is_charging() => (theme.charging, theme.fill),
        Status::Active => (theme.quiet_accent, theme.fill),
        _ => (theme.text_muted, theme.fill),
    };
    bar(percent, color, empty)
}

/// Its end goes to a new number.
fn bar(percent: u8, color: Hsla, empty: Hsla) -> Div {
    let filled = div().h_full().rounded_full().bg(color).with_spring(
        "level",
        toward(percent.into(), REST_PERCENT),
        |s, percent| s.w(relative(percent / 100.)),
    );
    div().h(px(6.)).w_full().rounded_full().overflow_hidden().bg(empty).child(filled)
}

/// How far something has come that takes a while.
pub fn progress(label: &'static str, percent: u8, theme: Theme) -> Stateful<Div> {
    bar(percent, theme.accent, theme.fill)
        .id(label)
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .aria_numeric_value(percent.into())
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
}

/// Warning when action is needed, muted when the level is old, `normal` otherwise.
pub fn level_color(device: &DeviceState, normal: Hsla, theme: Theme) -> Hsla {
    match device.status {
        Status::Active if device.is_low() => theme.warning,
        Status::Active => normal,
        _ => theme.text_muted,
    }
}

/// Where a chosen entry is, and what of that can be seen while its list scrolls. Known before
/// anything is painted.
pub type Spot = Rc<Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>>>;

/// Reports the entry that it is a child of, together with its border.
pub fn mark(spot: Spot) -> impl IntoElement {
    let report = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        spot.set(Some((b.dilate(px(1.)), window.content_mask().bounds)));
    };
    canvas(report, |_, (), _, _| {}).absolute().inset_0()
}

/// The ground of the chosen entry, which glides to the next one. Goes before the entries, which
/// have no ground of their own.
pub fn glide(
    id: &'static str,
    chosen: impl Into<SharedString>,
    spot: Spot,
    corner: f32,
    color: Background,
) -> impl IntoElement {
    let chosen = chosen.into();
    let paint = move |area: Bounds<Pixels>, (): (), window: &mut Window, cx: &mut App| {
        let Some((place, seen)) = spot.get() else { return };
        // From here, so that it goes along when all of this moves.
        let goal = Bounds::new(place.origin - area.origin, place.size);
        let (now, still) = (Instant::now(), cx.reduce_motion());
        let (at, moves) = window.with_global_id(id.into(), |id, window| {
            window.with_element_state(id, |glide: Option<Glide>, _| {
                let mut glide = glide.unwrap_or_else(|| Glide::new(chosen.clone(), goal));
                let moves = glide.step(chosen, goal, now, still);
                ((glide.bounds(), moves), glide)
            })
        });
        if moves {
            window.request_animation_frame();
        }
        let at = Bounds::new(at.origin + area.origin, at.size);
        // On its way it can leave a list that scrolls.
        let mask = (!moves).then_some(ContentMask { bounds: seen });
        window.with_content_mask(mask, |window| {
            window.paint_quad(fill(at, color).corner_radii(px(corner)));
        });
    };
    canvas(|_, _, _| {}, paint).absolute().inset_0()
}

/// Puts choices made with `option` in a row or a grid. `chosen` counts from 0.
pub fn choices(
    into: Div,
    id: &'static str,
    chosen: Option<usize>,
    options: impl IntoIterator<Item = Stateful<Div>>,
    corner: f32,
    theme: Theme,
) -> Div {
    let spot = Spot::default();
    let grounds: Rc<RefCell<Vec<Bounds<Pixels>>>> = Rc::default();
    let options: Vec<_> = options
        .into_iter()
        .enumerate()
        .map(|(i, option)| {
            let grounds = grounds.clone();
            let ground = canvas(
                move |b, _, _| grounds.borrow_mut().push(b.dilate(px(1.))),
                |_, (), _, _| {},
            );
            option
                .rounded(px(corner))
                .child(ground.absolute().inset_0())
                .child(touch(chosen != Some(i), corner, theme))
                .when(chosen == Some(i), |s| s.child(mark(spot.clone())))
        })
        .collect();
    let paint = move |_, (): (), window: &mut Window, _: &mut App| {
        for ground in grounds.borrow().iter() {
            window.paint_quad(fill(*ground, theme.fill).corner_radii(px(corner)));
        }
    };
    let key = chosen.map_or(String::new(), |i| i.to_string());
    into.child(canvas(|_, _, _| {}, paint).absolute().inset_0())
        .child(glide(id, key, spot, corner, theme.vivid()))
        .children(options)
}

/// Choices side by side, made with `option`.
pub fn segments(
    id: &'static str,
    chosen: Option<usize>,
    options: impl IntoIterator<Item = Stateful<Div>>,
    theme: Theme,
) -> Div {
    let row = div().flex().flex_none();
    let (row, corner) = if theme.is_stage() {
        (row.gap(px(6.)), 10.)
    } else {
        (row.p(px(2.)).rounded(px(9.)).bg(theme.fill), 7.)
    };
    choices(row, id, chosen, options, corner, theme)
}

/// Text in the color `alone`, or on the ground of the chosen entry with `on`.
pub fn ink(text: impl IntoElement, alone: Hsla, on: bool, theme: Theme) -> impl IntoElement {
    div().child(text).with_spring("ink", spring(on), move |s, share| {
        s.text_color(blend(alone, theme.on_accent, share))
    })
}

/// What is on the ground of a chosen entry, drawn in the color of the moment. That goes from 0 to
/// 1 while the ground arrives.
pub fn inked(
    on: bool,
    theme: Theme,
    build: impl FnOnce(Div, Hsla, f32) -> Div + 'static,
) -> impl IntoElement {
    div().with_spring("ink", spring(on), move |s, share| {
        let ink = blend(theme.text, theme.on_accent, share);
        build(s.text_color(ink), ink, share)
    })
}

/// A part that has `height` for now, or as much as it needs. Reports how much that is.
pub fn fold(height: Option<f32>, natural: Rc<Cell<f32>>, content: impl IntoElement) -> Div {
    let report = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let needed = f32::from(b.size.height);
        if (natural.replace(needed) - needed).abs() > 0.1 && height.is_some() {
            window.request_animation_frame();
        }
    };
    let content = div().child(content).child(canvas(report, |_, (), _, _| {}).absolute().inset_0());
    match height {
        Some(height) => div()
            .relative()
            .overflow_hidden()
            .h(px(height))
            .child(content.absolute().top_0().left_0().w_full()),
        None => div().relative().child(content.relative()),
    }
}

/// One of several choices, for `choices` or `segments`, which draw the ground.
pub fn option(label: impl Into<SharedString>, selected: bool, theme: Theme) -> Stateful<Div> {
    let label = label.into();
    let ground = if selected { theme.accent } else { theme.fill };
    control(label.clone(), label.clone(), theme)
        .aria_selected(selected)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(if theme.is_stage() { 34. } else { 28. }))
        .px(px(14.))
        .bg(gpui::transparent_black())
        .focus_visible(move |s| focus_ring(theme)(s).bg(ground))
        .border_color(gpui::transparent_black())
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(ink(label, theme.text, selected, theme))
}

/// A setting with its name on the left, for a `group`. The control is added as a child.
pub fn settings_row(
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    theme: Theme,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .min_h(px(if hint.is_some() { 60. } else { 50. }))
        .px(px(if theme.is_stage() { 0. } else { 18. }))
        .py(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label.into()))
                .children(hint.map(|hint| small(hint, theme))),
        )
}

/// What explains the line above it.
pub fn small(text: impl Into<SharedString>, theme: Theme) -> Div {
    div().text_size(px(13.)).line_height(px(18.)).text_color(theme.text_muted).child(text.into())
}

pub fn switch(id: &'static str, label: &'static str, on: bool, theme: Theme) -> Stateful<Div> {
    let (ground, border) =
        if on { (theme.accent, theme.accent) } else { (theme.surface, theme.text_muted) };
    let knob = move |inside: Div, share| {
        inside.bg(blend(theme.surface, theme.accent, share)).child(
            div()
                .absolute()
                .top(px(4.))
                .left(px(between(4., 22., share)))
                .size(px(12.))
                .rounded(px(6.))
                .bg(blend(theme.text_muted, theme.on_accent, share)),
        )
    };
    control(id, label.into(), theme)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex_none()
        .w(px(40.))
        .h(px(22.))
        .rounded(px(11.))
        .border_color(border)
        .bg(ground)
        .child(div().absolute().inset_0().rounded(px(10.)).with_spring("knob", spring(on), knob))
}

pub mod thumb {
    use gpui::{Pixels, px};

    pub const SIZE: Pixels = px(20.);
}

/// Reports the bounds of its parent, to turn mouse positions into values.
pub fn measure(bounds: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| bounds.set(b), |_, (), _, _| {}).absolute().inset_0()
}

pub struct Slider {
    pub label: &'static str,
    pub value: u8,
    pub min: u8,
    pub max: u8,
}

pub fn slider(s: Slider, bounds: Rc<Cell<Bounds<Pixels>>>, theme: Theme) -> Stateful<Div> {
    let fraction = f32::from(s.value.saturating_sub(s.min)) / f32::from(s.max - s.min);
    let track = |color| div().absolute().top(px(8.)).left_0().h(px(4.)).rounded(px(2.)).bg(color);
    div()
        .id(s.label)
        .role(Role::Slider)
        .aria_label(s.label)
        .aria_numeric_value(s.value.into())
        .aria_min_numeric_value(s.min.into())
        .aria_max_numeric_value(s.max.into())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .relative()
        .flex_none()
        .w(px(300.))
        .h(thumb::SIZE)
        .rounded(px(10.))
        .bg(theme.surface)
        .focus_visible(focus_ring(theme))
        .child(measure(bounds))
        .child(track(theme.fill).w_full())
        .child(track(theme.accent).w(relative(fraction)))
        .child(
            div().absolute().top_0().left_0().right(thumb::SIZE).h_full().child(
                div()
                    .absolute()
                    .left(relative(fraction))
                    .size(thumb::SIZE)
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.text_muted)
                    .bg(gpui::white()),
            ),
        )
}
