//! What the agent asks of the window process that it started. One word per line, on its input.

/// The option that makes the process wait for these.
pub const ARGUMENT: &str = "--commands";
/// Open the window, or bring it to the front.
pub const WINDOW: &str = "window";
/// Open the panel beside the clock, or close it.
pub const PANEL: &str = "panel";
