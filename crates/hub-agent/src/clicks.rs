//! Tells a click on the tray icon from a double click.

/// The button also comes up at the end of a double click, which is no click of its own.
#[derive(Default)]
pub struct Clicks {
    double: bool,
}

impl Clicks {
    pub fn double(&mut self) {
        self.double = true;
    }

    /// The button came up. Whether that was a click.
    pub fn up(&mut self) -> bool {
        !std::mem::take(&mut self.double)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_click_does_not_also_count_as_a_second_click() {
        let mut clicks = Clicks::default();
        assert!(clicks.up());
        assert!(clicks.up(), "two slow clicks");
        // Windows sends: down, up, double, up.
        assert!(clicks.up());
        clicks.double();
        assert!(!clicks.up());
        assert!(clicks.up(), "the next one counts again");
    }
}
