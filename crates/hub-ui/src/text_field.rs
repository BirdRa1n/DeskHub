//! One line of text with the caret at its end. The system composes accents and other scripts,
//! so it types through GPUI's input handler and not from key events.

use std::ops::Range;

use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, Pixels, Point, UTF16Selection,
    Window, canvas, prelude::*,
};
use hub_core::Desk;

use crate::Main;

#[derive(Debug, Default)]
pub struct TextField {
    pub text: String,
    /// Where text that is still being composed starts, in bytes. It goes up to the end.
    composing: Option<usize>,
}

impl TextField {
    pub fn insert(&mut self, range: Option<Range<usize>>, text: &str, composing: bool) {
        let start = self.composing.take().or(range.map(|r| self.byte(r.start)));
        self.text.truncate(start.unwrap_or(self.text.len()));
        let start = self.text.len();
        let free = Desk::MAX_NAME.saturating_sub(self.text.chars().count());
        self.text.extend(text.chars().filter(|c| !c.is_control()).take(free));
        self.composing = (composing && self.text.len() > start).then_some(start);
    }

    pub fn erase(&mut self) {
        self.composing = None;
        self.text.pop();
    }

    /// The system counts in UTF-16.
    fn byte(&self, utf16: usize) -> usize {
        let mut units = 0;
        let mut starts = self.text.char_indices();
        let found = starts.find(|(_, c)| {
            let here = units >= utf16;
            units += c.len_utf16();
            here
        });
        found.map_or(self.text.len(), |(at, _)| at)
    }

    fn utf16(&self, byte: usize) -> usize {
        self.text[..byte].encode_utf16().count()
    }

    fn end(&self) -> usize {
        self.utf16(self.text.len())
    }
}

impl EntityInputHandler for Main {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let field = self.desk.name.as_ref()?;
        field.text.get(field.byte(range.start)..field.byte(range.end)).map(Into::into)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.desk.name.as_ref()?.end();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let field = self.desk.name.as_ref()?;
        Some(field.utf16(field.composing?)..field.end())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(field) = &mut self.desk.name {
            field.composing = None;
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = &mut self.desk.name {
            field.insert(range, text, false);
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = &mut self.desk.name {
            field.insert(range, text, true);
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Goes inside the focusable element of the field, to receive its text.
pub fn receiver(main: &Main, cx: &mut Context<Main>) -> impl IntoElement {
    let (focus, view) = (main.desk.name_focus.clone(), cx.entity());
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_accents_at_the_end() {
        let mut field = TextField::default();
        field.insert(None, "Trabalho ", false);
        field.insert(None, "`", true);
        assert_eq!((field.utf16(field.composing.unwrap()), field.end()), (9, 10));
        field.insert(Some(9..10), "à", false);
        assert_eq!((&*field.text, field.composing), ("Trabalho à", None));
        field.erase();
        field.insert(None, "😀b\r\n", false);
        assert_eq!((&*field.text, field.end()), ("Trabalho 😀b", 12));
        assert_eq!(field.byte(11), "Trabalho 😀".len());
        field.insert(Some(9..12), "x", false);
        assert_eq!(field.text, "Trabalho x");
        field.insert(None, &"y".repeat(99), false);
        assert_eq!(field.text.chars().count(), Desk::MAX_NAME);
    }
}
