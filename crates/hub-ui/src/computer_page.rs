//! Numbers of the parts of the computer. Asks for them only while the page is open.

use gpui::{Context, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use hub_core::{Unit, UnitKind, say};
use hub_ipc::{Request, Response};

use crate::fans_page::{EVERY, SELDOM};
use crate::stage::Scene;
use crate::theme::Theme;
use crate::widgets::{card, chip, progress, small};
use crate::{Main, Page, muted};

#[derive(Default)]
pub struct Computer {
    units: Option<Vec<Unit>>,
    following: bool,
}

impl Main {
    /// Until another page is opened.
    pub fn follow_computer(&mut self, cx: &mut Context<Self>) {
        if self.computer.following {
            return;
        }
        self.computer.following = true;
        cx.spawn(async move |this, cx| {
            loop {
                let ask = async { hub_ipc::call(&Request::Computer) };
                let reply = cx.background_executor().spawn(ask).await;
                let wait = this.update(cx, |this, cx| {
                    if this.page != Page::Computer {
                        this.computer = Computer::default();
                        return None;
                    }
                    match reply {
                        Ok(Response::Computer(units)) => this.computer.units = Some(units),
                        // The page of the agent says it when it does not answer.
                        other => eprintln!("no numbers: {other:?}"),
                    }
                    cx.notify();
                    Some(if this.active { EVERY } else { SELDOM })
                });
                let Ok(Some(wait)) = wait else { return };
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    pub fn computer_page(&self, theme: Theme) -> Div {
        let page = div().mt(px(16.));
        match &self.computer.units {
            None => page.child(muted(
                say!(
                    "Reading the sensors.",
                    "Lendo os sensores.",
                    "Leyendo los sensores.",
                    "Sensoren werden gelesen."
                ),
                theme,
            )),
            Some(units) if units.is_empty() => page.child(muted(
                say!(
                    "This system does not tell these numbers yet.",
                    "Este sistema ainda não informa esses números.",
                    "Este sistema aún no informa estos números.",
                    "Dieses System nennt diese Werte noch nicht."
                ),
                theme,
            )),
            Some(units) => {
                let columns = if self.page_width() > 1080. { 3 } else { 2 };
                let cards = units.iter().enumerate().map(|(i, unit)| unit_card(i, unit, theme));
                page.grid().grid_cols(columns).gap(px(14.)).children(cards)
            }
        }
    }

    pub fn computer_scene(&self, theme: Theme) -> Scene {
        let body = self.computer_page(theme);
        Scene {
            title: say!("Computer", "Computador", "Computadora", "Computer").into(),
            beside: None,
            body,
            film: None,
        }
    }
}

fn unit_card(at: usize, unit: &Unit, theme: Theme) -> impl IntoElement {
    let (glyph, kind, bar) = match unit.kind {
        UnitKind::Processor => (
            "device.svg",
            say!("Processor", "Processador", "Procesador", "Prozessor"),
            say!("In use", "Em uso", "En uso", "In Gebrauch"),
        ),
        UnitKind::Memory => (
            "memory.svg",
            say!("Memory", "Memória", "Memoria", "Speicher"),
            say!("In use", "Em uso", "En uso", "In Gebrauch"),
        ),
        UnitKind::Graphics => (
            "graphics.svg",
            say!("Graphics card", "Placa de vídeo", "Tarjeta gráfica", "Grafikkarte"),
            say!("In use", "Em uso", "En uso", "In Gebrauch"),
        ),
        UnitKind::Motherboard => (
            "lighting.svg",
            say!("Motherboard", "Placa-mãe", "Placa base", "Mainboard"),
            say!("In use", "Em uso", "En uso", "In Gebrauch"),
        ),
        UnitKind::Disk => (
            "disk.svg",
            say!("Disk", "Disco", "Disco", "Laufwerk"),
            say!("Full", "Cheio", "Lleno", "Voll"),
        ),
    };
    let celsius = unit.celsius.map(|c| format!("{c} °C"));
    let facts = facts(unit);
    let percent = unit.percent.map(|p| format!("{bar}: {p}%"));
    let said = [Some(kind.to_owned()), Some(unit.name.clone()), celsius.clone(), percent.clone()];
    let said: Vec<_> = said.into_iter().flatten().chain([facts.clone()]).collect();
    card(theme)
        .id(SharedString::from(format!("unit-{at}")))
        .role(Role::Group)
        .aria_label(said.join(", "))
        .min_w_0()
        .p(px(16.))
        .when(theme.is_stage(), |s| s.bg(theme.spotlight()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(chip(glyph, 38., theme))
                .child(div().flex_1().min_w_0().child(small(kind, theme)).child(
                    div().truncate().font_weight(FontWeight::SEMIBOLD).child(unit.name.clone()),
                ))
                .children(celsius.map(|celsius| {
                    div()
                        .flex_none()
                        .text_size(px(22.))
                        .font_weight(FontWeight::BOLD)
                        .when(unit.is_hot(), |s| s.text_color(theme.warning))
                        .child(celsius)
                })),
        )
        .children(unit.percent.map(|p| div().mt(px(14.)).child(progress(bar, p, theme))))
        .child(
            div()
                .flex()
                .justify_between()
                .gap(px(12.))
                .mt(px(8.))
                .child(small(percent.unwrap_or_default(), theme).flex_none())
                .child(small(facts, theme).truncate()),
        )
}

fn facts(unit: &Unit) -> String {
    let bytes = unit.bytes.map(|(used, all)| match unit.kind {
        UnitKind::Graphics => say!(
            [
                "memory {} of {} GB",
                "memória {} de {} GB",
                "memoria {} de {} GB",
                "Speicher {} von {} GB"
            ],
            gigabytes(used),
            gigabytes(all)
        ),
        _ => say!(
            ["{} of {} GB", "{} de {} GB", "{} de {} GB", "{} von {} GB"],
            gigabytes(used),
            gigabytes(all)
        ),
    });
    let megahertz = unit.megahertz.map(|m| format!("{m} MHz"));
    let watts = unit.watts.map(|w| format!("{w} W"));
    [bytes, megahertz, watts].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// As Windows counts them.
fn gigabytes(bytes: u64) -> String {
    let number = bytes as f64 / f64::from(1 << 30);
    if number < 10. { crate::wording::decimal(number) } else { format!("{number:.0}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_only_what_is_known() {
        let unit = Unit::new(UnitKind::Processor, "a");
        assert_eq!(facts(&unit), "");
        let unit = Unit { megahertz: Some(2550), watts: Some(41), ..unit };
        assert_eq!(facts(&unit), "2550 MHz · 41 W");
        let card = Unit::new(UnitKind::Graphics, "a").holds(1 << 30, 32 << 30);
        assert_eq!(facts(&card), "memory 1.0 of 32 GB");
    }
}
