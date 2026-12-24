//! New versions of the app, on the settings page.

use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use hub_core::{Settings, Snapshot, Update, UpdateStep, branding::APP_NAME, say};
use hub_ipc::Request;
use jiff::Zoned;

use crate::theme::Theme;
use crate::widgets::{button, percent, progress, quiet_button, room, settings_row};
use crate::{Main, muted, wording};

impl Main {
    /// The snapshot tells the result.
    fn ask_update(request: Request, cx: &mut Context<Self>) {
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = hub_ipc::call(&request) {
                    eprintln!("{error:#}");
                }
            })
            .detach();
    }

    pub fn update_rows(
        &self,
        snapshot: &Snapshot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let (update, settings) = (&snapshot.update, snapshot.settings);
        let (title, hint) = wording::update(update, env!("CARGO_PKG_VERSION"), &Zoned::now());
        let state = settings_row(title, Some(hint.into()), theme);
        if update.step == UpdateStep::Unavailable {
            return vec![state];
        }
        let idle = update.step == UpdateStep::Idle;
        let look = quiet_button(
            "update-look",
            say!("Check now", "Verificar agora", "Comprobar ahora", "Jetzt prüfen"),
            theme,
        )
        .on_click(cx.listener(|_, _, _, cx| Self::ask_update(Request::LookForUpdate, cx)));
        let install = button(
            "update-install",
            say!("Install", "Instalar", "Instalar", "Installieren"),
            theme,
        )
        .on_click(cx.listener(|_, _, _, cx| Self::ask_update(Request::InstallUpdate, cx)));
        let state = state
            .when(idle, |row| row.child(look))
            .when(idle && update.found.is_some(), |row| row.child(install))
            .when(downloading(update).is_some(), |row| {
                let number = div().flex_none().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD);
                row.child(number.child(percent(self.settings.downloaded)))
            });
        let edge = if theme.is_stage() { 0. } else { 18. };
        let bar = progress(
            say!("Download", "Download", "Descarga", "Download"),
            self.settings.downloaded,
            theme,
        );
        let bar = div().px(px(edge)).pb(px(16.)).child(bar);
        let state =
            div().child(state).child(room("download", downloading(update).is_some(), bar, theme));
        let search = self.search_row(settings, theme, cx);
        let alone = settings.update_search.then(|| {
            self.setting(
                say!(
                    "Install updates automatically",
                    "Instalar atualizações automaticamente",
                    "Instalar actualizaciones automáticamente",
                    "Updates automatisch installieren"
                ),
                Some(
                    say!(
                        "While this window is closed",
                        "Enquanto esta janela estiver fechada",
                        "Mientras esta ventana esté cerrada",
                        "Während dieses Fenster geschlossen ist"
                    )
                    .into(),
                ),
                settings.update_install,
                |s| s.update_install = !s.update_install,
                theme,
                cx,
            )
        });
        [Some(state), notes(update, theme), Some(search), alone].into_iter().flatten().collect()
    }

    pub fn search_row(&self, settings: Settings, theme: Theme, cx: &mut Context<Self>) -> Div {
        self.setting(
            say!("Search for updates automatically", "Procurar atualizações automaticamente", "Buscar actualizaciones automáticamente", "Automatisch nach Updates suchen"),
            Some(say!("Asks GitHub once a day. Nothing about you or your devices is sent", "Consulta o GitHub uma vez por dia. Nada sobre você ou seus dispositivos é enviado", "Consulta GitHub una vez al día. No se envía nada sobre ti ni tus dispositivos", "Fragt einmal täglich bei GitHub nach. Nichts über Sie oder Ihre Geräte wird gesendet").into()),
            settings.update_search,
            |s| s.update_search = !s.update_search,
            theme,
            cx,
        )
    }
}

/// The percent of a new version that is here, while it is being downloaded.
pub fn downloading(update: &Update) -> Option<u8> {
    match update.step {
        UpdateStep::Downloading(percent) => Some(percent),
        _ => None,
    }
}

fn notes(update: &Update, theme: Theme) -> Option<Div> {
    let found = update.found.as_ref().filter(|found| !found.notes.trim().is_empty())?;
    let title = say!(
        [
            "New in {APP_NAME} {}",
            "Novidades do {APP_NAME} {}",
            "Novedades de {APP_NAME} {}",
            "Neu in {APP_NAME} {}"
        ],
        found.version
    );
    Some(
        div()
            .px(px(18.))
            .py(px(12.))
            .child(div().mb(px(4.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(found.notes.trim().lines().map(|line| {
                // An empty line would have no height.
                muted(line.to_owned(), theme).min_h(px(10.))
            })),
    )
}
