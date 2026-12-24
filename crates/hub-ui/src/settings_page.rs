//! Choices for the whole program, and the devices it cannot do anything with.

use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use hub_core::{
    Borrowed, BorrowedState, DeviceState, HelperState, Settings, Snapshot, branding::APP_NAME,
};
use hub_ipc::{Request, Response};

use crate::theme::Theme;
use crate::widgets::{icon, quiet_button, settings_row, switch};
use crate::{Agent, Main, assets, heading, muted, wording};

#[derive(Default)]
pub struct SettingsEditor {
    /// `None` while unknown, and where it cannot be changed.
    startup: Option<bool>,
    /// One change at a time, so an older one never lands last.
    saving: bool,
    /// Windows asks, or the helper is being installed or removed.
    helper: bool,
    helper_failed: bool,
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

    fn helper_row(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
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

    pub fn settings_page(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let settings = snapshot.settings;
        let toggle = |id, label, on, change: fn(&mut Settings), cx: &mut Context<Self>| {
            switch(id, label, on, theme)
                .on_click(cx.listener(move |this, _, _, cx| this.change_settings(change, cx)))
        };
        let startup = self.settings.startup.map(|on| {
            let start = switch("startup", "Start with Windows", on, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !this.settings.saving {
                        this.settings.startup = Some(!on);
                        this.save(Request::SetStartup { on: !on }, cx);
                    }
                },
            ));
            let hint = "Runs in the background, with an icon beside the clock";
            settings_row("Start with Windows", Some(hint.into()), theme).child(start)
        });
        let early = format!(
            "At about {} of use, once the pace of the device is known",
            hub_core::duration(Settings::EARLY)
        );
        let notify = toggle(
            "notify-all",
            "Show notifications",
            settings.notify,
            |s| {
                s.notify = !s.notify;
            },
            cx,
        );
        let notifications = div()
            .child(
                settings_row(
                    "Show notifications",
                    Some("Each device has its own limit on its page".into()),
                    theme,
                )
                .child(notify),
            )
            .when(settings.notify, |s| {
                let charged = toggle(
                    "notify-charged",
                    "When a battery is full",
                    settings.notify_charged,
                    |s| s.notify_charged = !s.notify_charged,
                    cx,
                );
                let early_switch = toggle(
                    "notify-early",
                    "When little time is left",
                    settings.notify_early,
                    |s| s.notify_early = !s.notify_early,
                    cx,
                );
                s.child(settings_row("When a battery is full", None, theme).child(charged)).child(
                    settings_row("When little time is left", Some(early.into()), theme)
                        .child(early_switch),
                )
            });
        let unknown = match snapshot.unknown.is_empty() {
            true => vec![settings_row("None", None, theme)],
            false => snapshot.unknown.iter().map(|d| unknown_row(d, theme)).collect(),
        };
        let search = quiet_button("search-again", "Search again", theme)
            .on_click(cx.listener(|_, _, _, cx| Self::refresh(cx)));
        div()
            .flex()
            .flex_col()
            .child(heading("Settings"))
            .children(startup.map(|row| section("General").child(row)))
            // Near the top, as the sidebar leads here when there is a new version.
            .child(section("Updates").child(self.update_section(snapshot, theme, cx)))
            .children(
                self.helper_row(snapshot, theme, cx)
                    .map(|row| section("Inside the computer").child(row)),
            )
            .child(section("Notifications").child(notifications))
            .child(
                section("Unknown devices")
                    .child(muted(
                        "Connected, but without a battery or lights that can be used here.",
                        theme,
                    ))
                    .children(unknown)
                    .child(div().flex().mt(px(12.)).child(search)),
            )
            .child(
                section("About").child(
                    settings_row(APP_NAME, Some("Free software under the GPL-3.0".into()), theme)
                        .child(muted(env!("CARGO_PKG_VERSION"), theme)),
                ),
            )
    }
}

fn section(title: &'static str) -> Div {
    div().mt(px(20.)).child(div().mb(px(4.)).font_weight(FontWeight::SEMIBOLD).child(title))
}

fn unknown_row(device: &DeviceState, theme: Theme) -> Div {
    let hint = format!("{}. {}", wording::why_unknown(device), device.id.to_uppercase());
    // The icon goes before the text, which the row draws first.
    settings_row(device.name.clone(), Some(hint.into()), theme)
        .flex_row_reverse()
        .justify_end()
        .child(icon(assets::icon(device.kind), 20., theme.text_muted))
}
