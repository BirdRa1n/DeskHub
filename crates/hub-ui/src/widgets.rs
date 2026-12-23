//! Building blocks of the Calm design. They only draw: state stays in the window.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, BoxShadow, Div, FontWeight, Hsla, Pixels, Role, SharedString, Stateful,
    StyleRefinement, Svg, Toggled, canvas, div, point, prelude::*, px, relative, svg,
};
use hub_core::{DeviceKind, DeviceState, Status};

use crate::{assets, theme::Theme};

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
    control(id, label.into(), theme)
        .flex()
        .flex_none()
        .items_center()
        .h(px(34.))
        .px(px(14.))
        .rounded(px(5.))
        .border_color(theme.accent)
        .bg(theme.accent)
        .text_color(theme.on_accent)
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.opacity(0.9))
        .child(label)
}

/// For what is not the main action.
pub fn quiet_button(
    id: impl Into<SharedString>,
    label: &'static str,
    theme: Theme,
) -> Stateful<Div> {
    control(id, label.into(), theme)
        .flex()
        .flex_none()
        .items_center()
        .h(px(34.))
        .px(px(14.))
        .rounded(px(5.))
        .border_color(theme.border)
        .bg(theme.surface)
        .hover(|s| s.bg(theme.surface_hover))
        .child(label)
}

/// Says what is going on and what to do. A button is added as a child.
pub fn notice(
    glyph: &'static str,
    title: impl Into<SharedString>,
    advice: impl Into<SharedString>,
    alert: bool,
    theme: Theme,
) -> Div {
    let (background, tint) = if alert {
        (theme.warning_subtle, theme.warning)
    } else {
        (theme.surface_hover, theme.text_muted)
    };
    card(theme)
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(54.))
        .px(px(16.))
        .py(px(8.))
        .mb(px(12.))
        .bg(background)
        .child(icon(glyph, 20., tint))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.into()))
                .child(advice.into()),
        )
}

pub fn tab(id: &'static str, label: &'static str, selected: bool, theme: Theme) -> Stateful<Div> {
    control(id, label.into(), theme)
        .role(Role::Tab)
        .aria_selected(selected)
        .relative()
        .pt(px(8.))
        .pb(px(10.))
        .border_color(gpui::transparent_black())
        .text_color(if selected { theme.text } else { theme.text_muted })
        .when(selected, |s| {
            s.font_weight(FontWeight::SEMIBOLD)
                .child(div().absolute().bottom_0().left_0().w_full().h(px(3.)).bg(theme.accent))
        })
        .child(label)
}

pub fn card(theme: Theme) -> Div {
    div().bg(theme.surface).border_1().border_color(theme.border).rounded(px(6.))
}

/// The drawing of a device, or its icon when there is none, centered in a box.
pub fn drawing(device: &DeviceState, width: f32, height: f32, theme: Theme) -> Div {
    drawing_with(device, width, height, Vec::new(), theme)
}

/// The drawing with more on top, placed by fractions of its size.
pub fn drawing_with(
    device: &DeviceState,
    width: f32,
    height: f32,
    top: Vec<Div>,
    theme: Theme,
) -> Div {
    let frame = div().flex().flex_none().items_center().justify_center().w(px(width)).h(px(height));
    let Some((_, _, ratio)) = assets::drawing(device.kind) else {
        return frame.child(icon(assets::icon(device.kind), height.min(28.), theme.text_muted));
    };
    let (w, h) =
        if width / height > ratio { (height * ratio, height) } else { (width, width / ratio) };
    frame.child(div().relative().w(px(w)).h(px(h)).children(art(device.kind, theme)).children(top))
}

/// The layers of a drawing, for a box with its proportions.
pub fn art(kind: DeviceKind, theme: Theme) -> Vec<Svg> {
    let layer = |path, color| svg().path(path).absolute().inset_0().size_full().text_color(color);
    match assets::drawing(kind) {
        Some((body, lines, _)) => {
            vec![layer(body, theme.device_body), layer(lines, theme.text_muted)]
        }
        None => vec![layer(assets::icon(kind), theme.text_muted)],
    }
}

pub fn level_bar(device: &DeviceState, theme: Theme) -> Div {
    let percent = device.level.map_or(0, |l| l.percent.min(100));
    div().h(px(6.)).w_full().rounded(px(3.)).overflow_hidden().bg(theme.border).child(
        div().h_full().rounded(px(3.)).w(relative(f32::from(percent) / 100.)).bg(level_color(
            device,
            theme.accent,
            theme,
        )),
    )
}

/// Warning when action is needed, muted when the level is old, `normal` otherwise.
pub fn level_color(device: &DeviceState, normal: Hsla, theme: Theme) -> Hsla {
    match device.status {
        Status::Active if device.is_low() => theme.warning,
        Status::Active => normal,
        _ => theme.text_muted,
    }
}

/// One choice of a segmented control.
pub fn option(label: &'static str, selected: bool, theme: Theme) -> Stateful<Div> {
    control(label, label.into(), theme)
        .aria_selected(selected)
        .flex()
        .flex_none()
        .items_center()
        .h(px(32.))
        .px(px(12.))
        .rounded(px(5.))
        .bg(if selected { theme.accent_subtle } else { theme.surface })
        .border_color(gpui::transparent_black())
        .when(selected, |s| s.font_weight(FontWeight::SEMIBOLD))
        .when(!selected, |s| s.hover(|s| s.bg(theme.surface_hover)))
        .child(label)
}

/// A setting with its name on the left. The control is added as a child.
pub fn settings_row(
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    theme: Theme,
) -> Div {
    card(theme)
        .flex()
        .items_center()
        .gap(px(14.))
        .min_h(px(54.))
        .mt(px(3.))
        .px(px(20.))
        .py(px(8.))
        .child(div().flex_1().min_w_0().child(label.into()).children(hint.map(|hint| {
            div().text_size(px(13.)).line_height(px(18.)).text_color(theme.text_muted).child(hint)
        })))
}

pub fn switch(id: &'static str, label: &'static str, on: bool, theme: Theme) -> Stateful<Div> {
    let (background, border, knob) = if on {
        (theme.accent, theme.accent, theme.on_accent)
    } else {
        (theme.surface, theme.text_muted, theme.text_muted)
    };
    control(id, label.into(), theme)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_none()
        .items_center()
        .when(on, |s| s.justify_end())
        .w(px(40.))
        .h(px(22.))
        .px(px(4.))
        .rounded(px(11.))
        .border_color(border)
        .bg(background)
        .child(div().size(px(12.)).rounded(px(6.)).bg(knob))
}

pub mod thumb {
    use gpui::{Pixels, px};

    pub const SIZE: Pixels = px(20.);
}

/// Reports the bounds of its parent, to turn mouse positions into values.
pub fn measure(bounds: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| bounds.set(b), |_, (), _, _| {}).absolute().size_full()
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
        .w(px(200.))
        .h(thumb::SIZE)
        .rounded(px(10.))
        .bg(theme.surface)
        .focus_visible(focus_ring(theme))
        .child(measure(bounds))
        .child(track(theme.text_muted).w_full())
        .child(track(theme.accent).w(relative(fraction)))
        .child(
            div().absolute().top_0().left_0().right(thumb::SIZE).h_full().child(
                div()
                    .absolute()
                    .left(relative(fraction))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(thumb::SIZE)
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.text_muted)
                    .bg(theme.surface)
                    .child(div().size(px(10.)).rounded(px(5.)).bg(theme.accent)),
            ),
        )
}
