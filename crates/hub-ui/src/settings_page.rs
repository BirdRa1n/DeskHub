//! Choices for the whole program, and the devices it cannot do anything with.

use gpui::{
    BoxShadow, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, anchored,
    deferred, div, point, prelude::*, px, relative,
};
use hub_core::{
    Borrowed, BorrowedState, Design, DeviceKind, DeviceState, Ground, HelperState, Language, Mode,
    Palette, Rgb, Settings, Snapshot, branding::APP_NAME, say,
};
use hub_ipc::{Request, Response};

use crate::lighting_page::swatches;
use crate::theme::{Paint, Theme};
use crate::theme_row::ThemeRow;
use crate::widgets::{
    caption, control, drawing_of, group, icon, option, quiet_button, segments, settings_row, small,
    switch, touch,
};
use crate::{Agent, Drag, HAS_TRAY, Main, assets, muted, wording};

/// How wide the list of the languages is.
const LIST: f32 = 200.;

/// `None` follows the system.
const LANGUAGES: [Option<Language>; 5] = {
    let [a, b, c, d] = Language::ALL;
    [None, Some(a), Some(b), Some(c), Some(d)]
};

fn language_at(language: Option<Language>) -> usize {
    LANGUAGES.iter().position(|l| *l == language).unwrap_or(0)
}

fn language_name(language: Option<Language>) -> &'static str {
    language.map_or(say!("System", "Sistema", "Sistema", "System"), Language::name)
}

#[derive(Default)]
pub struct SettingsEditor {
    /// `None` while unknown, and where it cannot be changed.
    startup: Option<bool>,
    /// One change at a time, so an older one never lands last.
    saving: bool,
    /// Windows asks, or the helper is being installed or removed.
    helper: bool,
    helper_failed: bool,
    /// The list of the languages is open, with this one marked for the keyboard.
    pub languages: Option<usize>,
    /// How much of a new version was there the last time, for the bar that closes after it.
    pub downloaded: u8,
    pub themes: ThemeRow,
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
        let label = say!(
            "Lights with OpenRGB's controllers",
            "Luzes com os controladores do OpenRGB",
            "Luces con los controladores de OpenRGB",
            "Beleuchtung mit den Controllern von OpenRGB"
        );
        let on = borrowed.state != BorrowedState::Off;
        let products = borrowed.products.clone();
        let toggle =
            switch("borrowed", label, on, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !this.settings.saving {
                    this.save(Request::SetBorrowed { products: products.clone(), on: !on }, cx);
                }
            }));
        let row = settings_row(label, Some(wording::borrowed(&borrowed.state).into()), theme);
        let retry = matches!(borrowed.state, BorrowedState::InUse(_) | BorrowedState::Failed(_));
        row.when(retry, |row| {
            row.child(
                quiet_button(
                    "borrowed-retry",
                    say!("Try again", "Tentar de novo", "Reintentar", "Erneut versuchen"),
                    theme,
                )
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
        wording::follow(&snapshot.settings);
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
        let label = say!(
            "Lights and fans inside the computer",
            "Luzes e ventoinhas dentro do computador",
            "Luces y ventiladores dentro del ordenador",
            "Beleuchtung und Lüfter im Computer"
        );
        let hint = match (self.settings.helper, self.settings.helper_failed) {
            (true, _) => say!(
                "Waiting for Windows.",
                "Aguardando o Windows.",
                "Esperando a Windows.",
                "Warten auf Windows."
            )
            .into(),
            (_, true) => say!(
                "That did not work. Try again.",
                "Isso não funcionou. Tente de novo.",
                "No funcionó. Inténtalo de nuevo.",
                "Das hat nicht funktioniert. Versuchen Sie es erneut."
            )
            .into(),
            _ => wording::helper(snapshot)?,
        };
        let row = settings_row(label, Some(hint.into()), theme);
        let repair = matches!(snapshot.helper, HelperState::Outdated | HelperState::Failed(_));
        let row = row.when(repair, |row| {
            let button = quiet_button(
                "helper-repair",
                say!("Install again", "Instalar de novo", "Reinstalar", "Neu installieren"),
                theme,
            );
            row.child(button.on_click(cx.listener(|this, _, _, cx| this.change_helper(true, cx))))
        });
        let on = snapshot.helper != HelperState::Off;
        let switch = switch("helper", label, on, theme)
            .on_click(cx.listener(move |this, _, _, cx| this.change_helper(!on, cx)));
        Some(row.child(switch))
    }

    pub fn designs(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let choices = [Design::Panel, Design::Stage].map(|design| {
            let selected = design == current.design;
            let (name, hint) = wording::design(design);
            let small_theme = match &self.look {
                Some(look) => look.colors_of(design),
                None => Theme::new(Paint::new(&current, self.appearance), design),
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

    /// An own color for the window. Closed while a ready theme is chosen.
    pub fn accent_row(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let [_, r, g, b] = current.accent.to_be_bytes();
        let color = Rgb(r, g, b);
        let dots = swatches(color, 28., Self::pick_accent, theme, cx);
        settings_row(say!("Your color", "Sua cor", "Tu color", "Eigene Farbe"), None, theme)
            .flex_wrap()
            .child(dots)
            .child(self.hue_bar(color, Drag::Accent, theme, cx).w(px(180.)).flex_none())
    }

    pub fn pick_accent(&mut self, color: Rgb, cx: &mut Context<Self>) {
        self.change_settings(|s| s.accent = number(color), cx);
    }

    /// Only here, while the mouse still moves.
    pub fn show_accent(&mut self, color: Rgb, cx: &mut Context<Self>) {
        if let Agent::Connected(snapshot) = &mut self.agent {
            snapshot.settings.accent = number(color);
            cx.notify();
        }
    }

    pub fn mode_row(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let options = Mode::ALL.map(|mode| {
            option(wording::mode(mode), mode == current.mode, theme).on_click(
                cx.listener(move |this, _, _, cx| this.change_settings(|s| s.mode = mode, cx)),
            )
        });
        let chosen = Mode::ALL.iter().position(|mode| *mode == current.mode);
        settings_row(
            say!("Light or dark", "Claro ou escuro", "Claro u oscuro", "Hell oder dunkel"),
            None,
            theme,
        )
        .child(segments("mode", chosen, options, theme))
    }

    fn ground_row(&self, current: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let options = Ground::ALL.map(|ground| {
            option(wording::ground(ground), ground == current.ground, theme).px(px(0.)).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.change_settings(|s| s.ground = ground, cx);
                }),
            )
        });
        let chosen = Ground::ALL.iter().position(|ground| *ground == current.ground);
        let columns = if self.page_width() > 700. { 6 } else { 3 };
        let grid = div().grid().grid_cols(columns).gap(px(7.));
        block(
            say!("Background", "Fundo", "Fondo", "Hintergrund"),
            Some(say!(
                "Goes with any theme",
                "Combina com qualquer tema",
                "Combina con cualquier tema",
                "Passt zu jedem Design"
            )),
            theme,
        )
        .child(crate::widgets::choices(grid, "ground", chosen, options, 9., theme))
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

    pub fn language_row(
        &self,
        current: Option<Language>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = say!("Language", "Idioma", "Idioma", "Sprache");
        let shown = language_name(current);
        let open = self.settings.languages;
        let corner = if theme.is_stage() { 10. } else { 8. };
        let field = control("language", label.into(), theme)
            .role(Role::ComboBox)
            .aria_value(shown)
            .aria_expanded(open.is_some())
            .flex()
            .items_center()
            .justify_between()
            .w(px(LIST))
            .h(px(32.))
            .pl(px(12.))
            .pr(px(8.))
            .rounded(px(corner))
            .bg(theme.fill)
            .border_color(gpui::transparent_black())
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(touch(true, corner, theme))
            .child(shown)
            .child(icon("down.svg", 16., theme.text_muted))
            .on_click(cx.listener(move |this, _, _, cx| {
                // The list covers the window, so with it open this comes from the keyboard.
                match this.settings.languages.take() {
                    Some(at) => this.choose_language(LANGUAGES[at], cx),
                    None => this.settings.languages = Some(language_at(current)),
                }
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let at = this.settings.languages;
                let to = match (event.keystroke.key.as_str(), at) {
                    ("up" | "down", None) => language_at(current),
                    ("up", Some(at)) => at.saturating_sub(1),
                    ("down", Some(at)) => (at + 1).min(LANGUAGES.len() - 1),
                    _ => return,
                };
                this.settings.languages = Some(to);
                cx.stop_propagation();
                cx.notify();
            }));
        let list = open.map(|at| self.language_list(current, at, theme, cx));
        let field = div().relative().flex_none().child(field).children(list);
        settings_row(label, None, theme).child(field)
    }

    /// Over everything else. A click beside it only closes it.
    fn language_list(
        &self,
        current: Option<Language>,
        at: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let options = LANGUAGES.into_iter().enumerate().map(|(i, language)| {
            let name = language_name(language);
            let (chosen, marked) = (language == current, i == at);
            div()
                .id(name)
                .role(Role::ListBoxOption)
                .aria_label(name)
                .aria_selected(chosen)
                .flex()
                .items_center()
                .justify_between()
                .h(px(32.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(marked, |s| s.bg(theme.fill))
                .child(name)
                .when(chosen, |s| s.child(icon("check.svg", 16., theme.text)))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.settings.languages.is_some_and(|at| at != i) {
                        this.settings.languages = Some(i);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings.languages = None;
                    this.choose_language(language, cx);
                    cx.notify();
                }))
        });
        let shadow = BoxShadow {
            color: gpui::black().opacity(0.18),
            offset: point(px(0.), px(6.)),
            blur_radius: px(20.),
            spread_radius: px(0.),
            inset: false,
        };
        let list = div()
            .id("languages")
            .role(Role::ListBox)
            .occlude()
            .w(px(LIST))
            .p(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .shadow(vec![shadow])
            .text_color(theme.text)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .children(options);
        let beside = div().w(self.size.width).h(self.size.height).occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.settings.languages = None;
                cx.notify();
            }),
        );
        let beside = anchored().position(point(px(0.), px(0.))).child(beside);
        let list = anchored().snap_to_window_with_margin(px(8.)).child(list);
        div()
            .absolute()
            .top(px(36.))
            .left_0()
            .child(deferred(beside).with_priority(1))
            .child(deferred(list).with_priority(2))
    }

    fn choose_language(&mut self, language: Option<Language>, cx: &mut Context<Self>) {
        self.change_settings(|s| s.language = language, cx);
    }

    /// `None` where the start cannot be changed.
    pub fn startup_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let label = say!(
            "Start with the system",
            "Iniciar com o sistema",
            "Iniciar con el sistema",
            "Mit dem System starten"
        );
        let on = self.settings.startup?;
        let start =
            switch("startup", label, on, theme).on_click(cx.listener(move |this, _, _, cx| {
                if !this.settings.saving {
                    this.settings.startup = Some(!on);
                    this.save(Request::SetStartup { on: !on }, cx);
                }
            }));
        let hint = say!(
            "Runs in the background, with an icon beside the clock",
            "Roda em segundo plano, com um ícone ao lado do relógio",
            "Se ejecuta en segundo plano, con un icono junto al reloj",
            "Läuft im Hintergrund, mit einem Symbol neben der Uhr"
        );
        Some(settings_row(label, Some(hint.into()), theme).child(start))
    }

    pub fn tray_row(
        &self,
        settings: Settings,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let hint = say!(
            "A click on the icon beside the clock opens a small panel. A double click \
                     opens this window",
            "Um clique no ícone ao lado do relógio abre um pequeno painel. Um clique duplo \
                     abre esta janela",
            "Un clic en el icono junto al reloj abre un pequeño panel. Un doble clic abre \
                     esta ventana",
            "Ein Klick auf das Symbol neben der Uhr öffnet ein kleines Panel. Ein \
                     Doppelklick öffnet dieses Fenster"
        );
        let change = |s: &mut Settings| s.tray_panel = !s.tray_panel;
        HAS_TRAY.then(|| {
            self.setting(
                say!(
                    "Tray panel",
                    "Painel da bandeja",
                    "Panel de la bandeja",
                    "Panel im Infobereich"
                ),
                Some(hint.into()),
                settings.tray_panel,
                change,
                theme,
                cx,
            )
        })
    }

    pub fn notify_row(&self, settings: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        let hint = say!(
            "Each device has its own limit on its page",
            "Cada dispositivo tem seu limite na própria página",
            "Cada dispositivo tiene su límite en su página",
            "Jedes Gerät hat sein eigenes Limit auf seiner Seite"
        );
        let change = |s: &mut Settings| s.notify = !s.notify;
        self.setting(
            say!(
                "Show notifications",
                "Mostrar notificações",
                "Mostrar notificaciones",
                "Benachrichtigungen anzeigen"
            ),
            Some(hint.into()),
            settings.notify,
            change,
            theme,
            cx,
        )
    }

    pub fn settings_page(&self, snapshot: &Snapshot, theme: Theme, cx: &mut Context<Self>) -> Div {
        let settings = snapshot.settings;
        let mut notifications = vec![self.notify_row(settings, theme, cx)];
        if settings.notify {
            let early = say!(
                [
                    "At about {} of use, once the pace of the device is known",
                    "Com cerca de {} de uso, quando o ritmo do dispositivo for conhecido",
                    "Con unas {} de uso, cuando se conozca el ritmo del dispositivo",
                    "Bei etwa {} Nutzung, sobald der Verbrauch des Geräts bekannt ist"
                ],
                hub_core::duration(Settings::EARLY)
            );
            notifications.push(self.setting(
                say!(
                    "When a battery is full",
                    "Quando uma bateria estiver cheia",
                    "Cuando una batería esté completa",
                    "Wenn ein Akku voll ist"
                ),
                None,
                settings.notify_charged,
                |s| s.notify_charged = !s.notify_charged,
                theme,
                cx,
            ));
            notifications.push(self.setting(
                say!(
                    "When little time is left",
                    "Quando restar pouco tempo",
                    "Cuando quede poco tiempo",
                    "Wenn wenig Zeit bleibt"
                ),
                Some(early.into()),
                settings.notify_early,
                |s| s.notify_early = !s.notify_early,
                theme,
                cx,
            ));
        }
        let unknown = match snapshot.unknown.is_empty() {
            true => vec![settings_row(say!("None", "Nenhum", "Ninguno", "Keine"), None, theme)],
            false => snapshot.unknown.iter().map(|d| unknown_row(d, theme)).collect(),
        };
        let search = quiet_button(
            "search-again",
            say!("Search again", "Procurar de novo", "Buscar de nuevo", "Erneut suchen"),
            theme,
        )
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
            vec![self.palettes(settings, theme, cx), self.mode_row(settings, theme, cx)];
        if settings.palette == Palette::Custom {
            appearance.insert(1, self.accent_row(settings, theme, cx));
        }
        appearance.push(self.ground_row(settings, theme, cx));
        appearance.push(self.designs(settings, theme, cx));
        appearance.extend(self.tray_row(settings, theme, cx));
        let mut general = vec![self.language_row(settings.language, theme, cx)];
        general.extend(self.startup_row(theme, cx));
        let about = settings_row(
            APP_NAME,
            Some(
                say!(
                    "Free software under the GPL-3.0",
                    "Software livre sob a GPL-3.0",
                    "Software libre bajo la GPL-3.0",
                    "Freie Software unter der GPL-3.0"
                )
                .into(),
            ),
            theme,
        )
        .child(muted(env!("CARGO_PKG_VERSION"), theme));
        div()
            .flex()
            .flex_col()
            .child(section(say!("Appearance", "Aparência", "Apariencia", "Darstellung"), appearance))
            .child(section(say!("General", "Geral", "General", "Allgemein"), general))
            // Near the top, as the sidebar leads here when there is a new version.
            .child(section(say!("Updates", "Atualizações", "Actualizaciones", "Updates"), self.update_rows(snapshot, theme, cx)))
            .children(
                self.helper_row(snapshot, theme, cx)
                    .map(|row| section(say!("Inside the computer", "Dentro do computador", "Dentro del ordenador", "Im Computer"), vec![row])),
            )
            .child(section(say!("Notifications", "Notificações", "Notificaciones", "Benachrichtigungen"), notifications))
            .child(section(say!("Unknown devices", "Dispositivos desconhecidos", "Dispositivos desconocidos", "Unbekannte Geräte"), unknown))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .mt(px(10.))
                    .ml(px(4.))
                    .child(
                        small(
                            say!("Connected, but without a battery or lights that can be used here.", "Conectados, mas sem bateria ou luzes que possam ser usadas aqui.", "Conectados, pero sin batería ni luces que se puedan usar aquí.", "Verbunden, aber ohne Akku oder Beleuchtung, die hier genutzt werden können."),
                            theme,
                        )
                        .flex_1(),
                    )
                    .child(search),
            )
            .child(section(say!("About", "Sobre", "Acerca de", "Info"), vec![about]))
    }
}

fn number(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.0, color.1, color.2])
}

/// A setting whose choices need the whole width, below its name.
fn block(label: &'static str, hint: Option<&'static str>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(if theme.is_stage() { 0. } else { 18. }))
        .py(px(14.))
        .child(
            div()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .children(hint.map(|hint| small(hint, theme))),
        )
}

/// What shows a theme where it is chosen.
pub fn sample(theme: Theme) -> Div {
    let bar =
        |width: f32, color| div().flex_none().w(px(width)).h(px(5.)).rounded(px(2.5)).bg(color);
    let dot = |color| div().flex_none().size(px(9.)).rounded(px(4.5)).bg(color);
    let card = div()
        .flex()
        .flex_1()
        .min_w_0()
        .flex_col()
        .justify_between()
        .p(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .child(bar(46., theme.text))
        .child(bar(28., theme.text_muted))
        .child(div().flex().gap(px(4.)).children(
            [theme.quiet_accent, theme.charging, theme.warning_strong, theme.fill].map(dot),
        ));
    div()
        .flex()
        .gap(px(6.))
        .h(px(66.))
        .p(px(6.))
        .rounded(px(9.))
        .overflow_hidden()
        .border_1()
        .border_color(theme.border)
        .bg(theme.backdrop())
        .child(div().flex_none().w(px(22.)).rounded(px(6.)).bg(theme.vivid()))
        .child(card)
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
