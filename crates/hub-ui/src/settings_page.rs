//! Choices for the whole program, and the devices it cannot do anything with.

use gpui::{
    Context, Div, FontWeight, Role, SharedString, div, linear_color_stop, linear_gradient,
    prelude::*, px, relative,
};
use hub_core::{
    Borrowed, BorrowedState, Design, DeviceKind, DeviceState, HelperState, Palette, Settings,
    Snapshot, branding::APP_NAME,
};
use hub_ipc::{Request, Response};

use crate::theme::{Theme, swatch};
use crate::widgets::{
    caption, control, drawing_of, group, icon, quiet_button, settings_row, small, switch, touch,
};
use crate::{Agent, HAS_TRAY, Main, assets, muted, wording};

#[derive(Default)]
pub struct SettingsEditor {
    /// `None` while unknown, and where it cannot be changed.
    startup: Option<bool>,
    /// One change at a time, so an older one never lands last.
    saving: bool,
    /// Windows asks, or the helper is being installed or removed.
    helper: bool,
    helper_failed: bool,
    /// How much of a new version was there the last time, for the bar that closes after it.
    pub downloaded: u8,
}

impl SettingsEditor {
    /// For the answer to what Windows asks.
    pub fn is_waiting(&self) -> bool {
        self.helper
    }
}

impl Main {
    pub fn load_startup(&mut self, cx: &mut Context<Self>) {
        let reply = cx.background_executor().spawn(async { hub_ipc::call(&Request::Startup) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            // Fails only when the window was closed meanwhile.
            let _ = this.update(cx, |this, cx| {
                this.settings.startup = match reply {
                    Ok(Response::Startup(on)) => on,
                    other => {
                        eprintln!("the start is unknown: {other:?}");
                        None
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets the controllers of OpenRGB light this device, or stops them.
    pub fn borrowed_row(&self, borrowed: &Borrowed, theme: Theme, cx: &mut Context<Self>) -> Div {
        const LABEL: &str = "Lights with OpenRGB's controllers";
        let on = borrowed.state != BorrowedState::Off;
        let products = borrowed.products.clone();
        let toggle =
            switch("borrowed", LABEL, on, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !this.settings.saving {
                    this.save(Request::SetBorrowed { products: products.clone(), on: !on }, cx);
                }
            }));
        let row = settings_row(LABEL, Some(wording::borrowed(&borrowed.state).into()), theme);
        let retry = matches!(borrowed.state, BorrowedState::InUse(_) | BorrowedState::Failed(_));
        row.when(retry, |row| {
            row.child(
                quiet_button("borrowed-retry", "Try again", theme)
                    .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx))),
            )
        })
        .child(toggle)
    }

    fn save(&mut self, request: Request, cx: &mut Context<Self>) {
        self.settings.saving = true;
        cx.notify();
        let reply = cx.background_executor().spawn(async move { hub_ipc::call(&request) });
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.settings.saving = false;
                if !matches!(reply, Ok(Response::Ok)) {
                    eprintln!("not saved: {reply:?}");
                }
                this.load_startup(cx);
            });
        })
        .detach();
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        if self.settings.saving {
            return;
        }
        let Agent::Connected(snapshot) = &mut self.agent else { return };
        change(&mut snapshot.settings);
        let request = Request::SetSettings(snapshot.settings);
        self.save(request, cx);
    }

    /// Windows asks the user first, so this can take long.
    pub fn change_helper(&mut self, install: bool, cx: &mut Context<Self>) {
        if self.settings.helper {
            return;
        }
        (self.settings.helper, self.settings.helper_failed) = (true, false);
        cx.notify();
        let done = cx.background_executor().spawn(async move {
            let path = std::env::current_exe()?.with_file_name("hub-helper.exe");
            let option = if install { "--install" } else { "--uninstall" };
            std::process::Command::new(path).arg(option).status()
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.settings.helper = false;
                // 2 when the user said no.
                let code = done.as_ref().ok().and_then(|status| status.code());
                this.settings.helper_failed = !matches!(code, Some(0 | 2));
                if this.settings.helper_failed {
                    eprintln!("the helper did not change: {done:?}");
                }
                Self::refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn helper_row(
        &self,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        const LABEL: &str = "Lights and fans inside the computer";
        let hint = match (self.settings.helper, self.settings.helper_failed) {
            (true, _) => "Waiting for Windows.".into(),
            (_, true) => "That did not work. Try again.".into(),
            _ => wording::helper(snapshot)?,
        };
        let row = settings_row(LABEL, Some(hint.into()), theme);
        let repair = matches!(snapshot.helper, HelperState::Outdated | HelperState::Failed(_));
        let row = row.when(repair, |row| {
            let button = quiet_button("helper-repair", "Install again", theme);
            row.child(button.on_click(cx.listener(|this, _, _, cx| this.change_helper(true, cx))))
        });
        let on = snapshot.helper != HelperState::Off;
        let switch = switch("helper", LABEL, on, theme)
            .on_click(cx.listener(move |this, _, _, cx| this.change_helper(!on, cx)));
        Some(row.child(switch))
    }

    pub fn designs(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let choices = [Design::Panel, Design::Stage].map(|design| {
            let selected = design == current.design;
            let (name, hint) = wording::design(design);
            let small_theme = match &self.look {
                Some(look) => look.colors_of(design),
                None => Theme::new(current.palette, design, self.appearance),
            };
            let edge = if selected { theme.accent } else { theme.border };
            let mark = div().size(px(8.)).rounded(px(4.)).when(selected, |s| s.bg(theme.accent));
            control(name, format!("{name}. {hint}").into(), theme)
                .role(Role::RadioButton)
                .aria_selected(selected)
                .flex_1()
                .min_w_0()
                .p(px(8.))
                .rounded(px(14.))
                .border_2()
                .border_color(edge)
                .bg(theme.surface)
                .child(touch(!selected, 14., theme))
                .child(thumbnail(design, small_theme))
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .px(px(6.))
                        .pt(px(10.))
                        .pb(px(4.))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(px(16.))
                                .mt(px(2.))
                                .rounded(px(8.))
                                .border_2()
                                .border_color(if selected {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                })
                                .child(mark),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                                .child(small(hint, theme)),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_settings(|s| s.design = design, cx);
                }))
        });
        let edge = if theme.is_stage() { 0. } else { 14. };
        div().flex().gap(px(12.)).px(px(edge)).py(px(14.)).children(choices)
    }

    pub fn palettes(&self, current: Palette, theme: Theme, cx: &mut Context<Self>) -> Div {
        let choices = Palette::ALL.map(|palette| {
            let selected = palette == current;
            let label = wording::palette(palette);
            let [left, right] = swatch(palette);
            let (left, right) = (linear_color_stop(left, 0.499), linear_color_stop(right, 0.501));
            control(label, label.into(), theme)
                .role(Role::RadioButton)
                .aria_selected(selected)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(36.))
                .pl(px(1.))
                .pr(px(8.))
                .rounded(px(18.))
                .border_color(gpui::transparent_black())
                .bg(theme.surface)
                .font_weight(FontWeight::SEMIBOLD)
                .child(touch(!selected, 18., theme))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .p(px(2.))
                        .rounded(px(16.))
                        .border_2()
                        .border_color(if selected { theme.accent } else { theme.surface })
                        .child(
                            div()
                                .size(px(24.))
                                .rounded(px(12.))
                                .bg(linear_gradient(90., left, right)),
                        ),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_settings(|s| s.palette = palette, cx);
                }))
        });
        settings_row("Colors", Some("Light or dark follows the system".into()), theme)
            .child(div().flex().flex_none().gap(px(4.)).children(choices))
    }

    /// A choice that is on or off.
    pub fn setting(
        &self,
        label: &'static str,
        hint: Option<SharedString>,
        on: bool,
        change: fn(&mut Settings),
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let switch = switch(label, label, on, theme)
            .on_click(cx.listener(move |this, _, _, cx| this.change_settings(change, cx)));
        settings_row(label, hint, theme).child(switch)
    }

    /// `None` where the start cannot be changed.
    pub fn startup_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        const LABEL: &str = "Start with the system";
        let on = self.settings.startup?;
        let start =
            switch("startup", LABEL, on, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !this.settings.saving {
                    this.settings.startup = Some(!on);
                    this.save(Request::SetStartup { on: !on }, cx);
                }
            }));
        let hint = "Runs in the background, with an icon beside the clock";
        Some(settings_row(LABEL, Some(hint.into()), theme).child(start))
    }

    pub fn tray_row(
        &self,
        settings: Settings,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let hint = "A click on the icon beside the clock opens a small panel. A double click opens \
                    this window";
        let change = |s: &mut Settings| s.tray_panel = !s.tray_panel;
        HAS_TRAY.then(|| {
            self.setting("Tray panel", Some(hint.into()), settings.tray_panel, change, theme, cx)
        })
    }

    pub fn notify_row(&self, settings: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let hint = "Each device has its own limit on its page";
        let change = |s: &mut Settings| s.notify = !s.notify;
        self.setting("Show notifications", Some(hint.into()), settings.notify, change, theme, cx)
    }

    pub fn settings_page(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let settings = snapshot.settings;
        let mut notifications = vec![self.notify_row(settings, theme, cx)];
        if settings.notify {
            let early = format!(
                "At about {} of use, once the pace of the device is known",
                hub_core::duration(Settings::EARLY)
            );
            notifications.push(self.setting(
                "When a battery is full",
                None,
                settings.notify_charged,
                |s| s.notify_charged = !s.notify_charged,
                theme,
                cx,
            ));
            notifications.push(self.setting(
                "When little time is left",
                Some(early.into()),
                settings.notify_early,
                |s| s.notify_early = !s.notify_early,
                theme,
                cx,
            ));
        }
        let unknown = match snapshot.unknown.is_empty() {
            true => vec![settings_row("None", None, theme)],
            false => snapshot.unknown.iter().map(|d| unknown_row(d, theme)).collect(),
        };
        let search = quiet_button("search-again", "Search again", theme)
            .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)));
        let section = |title: &'static str, rows: Vec<Div>| {
            let rows = group(rows.into_iter().map(IntoElement::into_any_element), theme);
            if !theme.is_stage() {
                return div().child(caption(title, theme)).child(rows);
            }
            let name = div()
                .flex_none()
                .w(px(220.))
                .pt(px(12.))
                .text_size(px(20.))
                .line_height(px(26.))
                .font_weight(FontWeight::BOLD)
                .child(title);
            div()
                .flex()
                .py(px(6.))
                .border_t_1()
                .border_color(theme.border)
                .child(name)
                .child(rows.flex_1().min_w_0())
        };
        let mut appearance =
            vec![self.designs(settings, theme, cx), self.palettes(settings.palette, theme, cx)];
        appearance.extend(self.tray_row(settings, theme, cx));
        let about = settings_row(APP_NAME, Some("Free software under the GPL-3.0".into()), theme)
            .child(muted(env!("CARGO_PKG_VERSION"), theme));
        div()
            .flex()
            .flex_col()
            .child(section("Appearance", appearance))
            .children(self.startup_row(theme, cx).map(|row| section("General", vec![row])))
            // Near the top, as the sidebar leads here when there is a new version.
            .child(section("Updates", self.update_rows(snapshot, theme, cx)))
            .children(
                self.helper_row(snapshot, theme, cx)
                    .map(|row| section("Inside the computer", vec![row])),
            )
            .child(section("Notifications", notifications))
            .child(section("Unknown devices", unknown))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .mt(px(10.))
                    .ml(px(4.))
                    .child(
                        small(
                            "Connected, but without a battery or lights that can be used here.",
                            theme,
                        )
                        .flex_1(),
                    )
                    .child(search),
            )
            .child(section("About", vec![about]))
    }
}

/// The window in small, in the colors that it would have.
fn thumbnail(design: Design, theme: Theme) -> Div {
    let bar = |width: f32, height: f32, color| {
        div().flex_none().w(relative(width)).h(px(height)).rounded(px(height / 2.)).bg(color)
    };
    let frame = div()
        .flex()
        .h(px(132.))
        .rounded(px(9.))
        .overflow_hidden()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background);
    let keyboard = |width, height| {
        let art = Theme { text_muted: theme.text, ..theme };
        drawing_of(DeviceKind::Keyboard, width, height, Vec::new(), art)
    };
    match design {
        Design::Panel => {
            let entry = |width, color| bar(width, 5., color);
            let sidebar = div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(7.))
                .w(relative(0.24))
                .m(px(6.))
                .p(px(8.))
                .rounded(px(6.))
                .bg(theme.sidebar)
                .child(bar(1., 9., theme.accent))
                .children([0.7, 0.85, 0.6, 0.75].map(|width| entry(width, theme.text_muted)));
            let row = |width| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(entry(width, theme.text))
                    .child(entry(0.24, theme.quiet_accent))
            };
            let alert = div()
                .h(px(38.))
                .p(px(9.))
                .rounded(px(6.))
                .bg(theme.warning_subtle)
                .child(bar(0.45, 5., theme.on_warning))
                .child(bar(0.3, 5., theme.warning_strong).mt(px(8.)));
            let list = div()
                .flex()
                .flex_1()
                .flex_col()
                .justify_around()
                .px(px(9.))
                .rounded(px(6.))
                .bg(theme.surface)
                .children([0.4, 0.5, 0.35].map(row));
            frame.child(sidebar).child(
                div().flex().flex_1().flex_col().gap(px(7.)).p(px(8.)).child(alert).child(list),
            )
        }
        Design::Stage => frame
            .flex_col()
            .justify_between()
            .p(px(12.))
            .text_color(theme.text)
            .child(
                div()
                    .text_size(px(22.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::BOLD)
                    .child("K86"),
            )
            .child(
                div().flex().items_center().gap(px(16.)).child(keyboard(110., 46.)).child(
                    div()
                        .text_size(px(22.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .child("82%"),
                ),
            )
            .child(div().flex().gap(px(4.)).children([0, 1, 2, 3, 4].map(|i| {
                let color = if i == 0 { theme.accent } else { theme.fill };
                div().flex_1().h(px(12.)).rounded(px(4.)).bg(color)
            }))),
    }
}

fn unknown_row(device: &DeviceState, theme: Theme) -> Div {
    let hint = format!("{}. {}", wording::why_unknown(device), device.id.to_uppercase());
    // The icon goes before the text, which the row draws first.
    settings_row(device.name.clone(), Some(hint.into()), theme)
        .flex_row_reverse()
        .justify_end()
        .child(icon(assets::icon(device.kind), 20., theme.text_muted))
}
