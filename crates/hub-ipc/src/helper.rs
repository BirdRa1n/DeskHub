//! Protocol of the helper, the service that reaches the lights and fans inside the computer. It
//! runs with all rights, so it takes only these requests, which name a part and an effect, or a
//! fan and its speeds, and never an address or a value to write.

use anyhow::{Context, Result};
use hub_core::{FanReport, FanRule, Lighting, Part, branding::APP_ID};
use interprocess::local_socket::{Listener, ListenerOptions, Name, Stream, prelude::*};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Parts,
    Apply {
        id: String,
        lighting: Lighting,
    },
    /// Fans and temperatures as they are now.
    Fans,
    /// All rules for the fans. Fans without one go back to the computer. The helper follows them
    /// for half a minute, so whoever sends them has to repeat them.
    Control(Vec<FanRule>),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    Parts {
        parts: Vec<Part>,
        /// Whether the driver for memory modules is installed.
        pawnio: bool,
    },
    /// `pawnio` as above, here for the motherboard and the processor.
    Fans {
        report: FanReport,
        pawnio: bool,
    },
    Ok,
    Error(String),
}

/// The name of the service too.
pub fn name() -> String {
    format!("{APP_ID}-helper")
}

fn endpoint() -> Result<Name<'static>> {
    #[cfg(windows)]
    return Ok(name().to_ns_name::<interprocess::local_socket::GenericNamespaced>()?);
    #[cfg(unix)]
    Ok(format!("/run/{}.sock", name())
        .to_fs_name::<interprocess::local_socket::GenericFilePath>()?)
}

/// Sends one request to the running helper.
pub fn call(request: &Request) -> Result<Response> {
    let mut stream = Stream::connect(endpoint()?).context("the helper is not running")?;
    crate::send(&mut stream, request)?;
    crate::receive(&mut stream)
}

/// Open to whoever sits at this computer, and to nobody over the network.
pub fn listen() -> Result<Listener> {
    let options = ListenerOptions::new().name(endpoint()?);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::{
            local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
        };
        let sddl = widestring::u16cstr!("D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;OW)(A;;GRGW;;;IU)");
        options.security_descriptor(SecurityDescriptor::deserialize(sddl)?)
    };
    options.create_sync().context("cannot create the endpoint of the helper")
}
