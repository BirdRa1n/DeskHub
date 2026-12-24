//! Local protocol between the agent and its clients: a little-endian u32 length, then JSON.
//! The version travels outside the body so mismatched builds fail with a clear message.

use std::io::{self, Read, Write};

pub mod helper;
pub mod usb;
pub mod window;

use anyhow::{Context, Result, bail};
use hub_core::{
    AlertRule, FanMode, FanReport, FanRule, HelperState, Lighting, Place, Sample, Settings,
    Snapshot, Unit, branding::APP_ID,
};
pub use interprocess::local_socket::{Listener, Stream};
use interprocess::local_socket::{ListenerOptions, Name, prelude::*};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const VERSION: u32 = 9;
const MAX_FRAME: u32 = 1 << 20;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Status,
    /// Answers at once when the current revision is not `after`. Otherwise waits for a change,
    /// up to about a minute, so clients follow changes without polling.
    Snapshot {
        after: Option<u64>,
    },
    /// Look for devices and read them all again.
    Refresh,
    /// The last 30 days of one device, oldest first.
    History {
        id: String,
    },
    SetAlert {
        id: String,
        rule: AlertRule,
    },
    /// `None` leaves the lights of the device alone from now on.
    SetLighting {
        id: String,
        lighting: Option<Lighting>,
    },
    /// One effect for all devices. `None` gives them their own choices back.
    SetShared {
        lighting: Option<Lighting>,
    },
    /// Where a device is on the desk.
    SetPlace {
        id: String,
        place: Place,
    },
    /// Saves the current lights, replacing the profile with the same name.
    SaveProfile {
        name: String,
    },
    ApplyProfile {
        name: String,
    },
    DeleteProfile {
        name: String,
    },
    /// Fans and temperatures as they are now. Reads them each time, so ask only while someone
    /// looks.
    Fans,
    /// Load, temperatures and room of the parts of the computer. Reads them each time too.
    Computer,
    SetFan {
        id: String,
        mode: FanMode,
    },
    SetSettings(Settings),
    /// Whether the controllers of OpenRGB may control this device.
    SetBorrowed {
        products: Vec<String>,
        on: bool,
    },
    /// Whether the agent starts with the session of the user.
    Startup,
    SetStartup {
        on: bool,
    },
    /// Look for a new version of the app now. The snapshot tells the result.
    LookForUpdate,
    /// Install the version that the snapshot has. The agent ends for that and comes back.
    InstallUpdate,
    /// Opens the window, or brings it to the front.
    OpenWindow,
    Shutdown,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    Status {
        agent_version: String,
        pid: u32,
    },
    Snapshot {
        revision: u64,
        snapshot: Box<Snapshot>,
    },
    History(Vec<Sample>),
    Fans {
        /// Why there is no report, if there is none.
        helper: HelperState,
        report: FanReport,
        /// What the user chose. All other fans are left to the computer.
        rules: Vec<FanRule>,
    },
    Computer(Vec<Unit>),
    /// `None` where it cannot be changed from here.
    Startup(Option<bool>),
    Ok,
    Error(String),
}

/// The other side is of another version of the app.
#[derive(Debug)]
pub struct WrongVersion(pub u32);

impl std::fmt::Display for WrongVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "protocol version {} is not supported (expected {VERSION})", self.0)
    }
}

impl std::error::Error for WrongVersion {}

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    body: T,
}

pub fn send<T: Serialize>(writer: &mut impl Write, body: &T) -> Result<()> {
    let bytes = serde_json::to_vec(&Envelope { version: VERSION, body })?;
    let len = u32::try_from(bytes.len())?;
    if len > MAX_FRAME {
        bail!("message too large: {len} bytes");
    }
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    Ok(writer.flush()?)
}

pub fn receive<T: DeserializeOwned>(reader: &mut impl Read) -> Result<T> {
    let mut len = [0; 4];
    reader.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_FRAME {
        bail!("message too large: {len} bytes");
    }
    let mut bytes = vec![0; len as usize];
    reader.read_exact(&mut bytes)?;
    let envelope: Envelope<serde_json::Value> = serde_json::from_slice(&bytes)?;
    if envelope.version != VERSION {
        return Err(WrongVersion(envelope.version).into());
    }
    Ok(serde_json::from_value(envelope.body)?)
}

/// Sends one request to the running agent.
pub fn call(request: &Request) -> Result<Response> {
    let mut stream = Stream::connect(endpoint()?).context("the agent is not running")?;
    send(&mut stream, request)?;
    receive(&mut stream)
}

/// Creates the agent's endpoint, reachable by the current user only.
/// Returns `None` when another agent already owns it.
pub fn listen() -> Result<Option<Listener>> {
    if Stream::connect(endpoint()?).is_ok() {
        return Ok(None);
    }
    let options = restrict(ListenerOptions::new().name(endpoint()?).try_overwrite(true))?;
    match options.create_sync() {
        Ok(listener) => Ok(Some(listener)),
        // Lost a race against another agent that is starting.
        Err(e)
            if matches!(e.kind(), io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied) =>
        {
            Ok(None)
        }
        Err(e) => Err(e).context("cannot create the agent endpoint"),
    }
}

/// Accepts clients forever, skipping failed connections.
pub fn incoming(listener: &Listener) -> impl Iterator<Item = Stream> + '_ {
    listener.incoming().filter_map(Result::ok)
}

#[cfg(windows)]
fn endpoint() -> Result<Name<'static>> {
    use interprocess::local_socket::GenericNamespaced;
    // Pipe names are shared by all users of the machine.
    let user = std::env::var("USERNAME").context("USERNAME is not set")?;
    Ok(format!("{APP_ID}-agent-{user}").to_ns_name::<GenericNamespaced>()?)
}

#[cfg(windows)]
fn restrict(options: ListenerOptions<'_>) -> Result<ListenerOptions<'_>> {
    use interprocess::os::windows::{
        local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
    };
    // Protected DACL: full access for the owner and SYSTEM, nobody else.
    let sddl = widestring::u16cstr!("D:P(A;;GA;;;OW)(A;;GA;;;SY)");
    Ok(options.security_descriptor(SecurityDescriptor::deserialize(sddl)?))
}

#[cfg(unix)]
fn endpoint() -> Result<Name<'static>> {
    use interprocess::local_socket::GenericFilePath;
    // Both are private to the user. A shared /tmp is not, so there is no fallback.
    let variable = if cfg!(target_os = "macos") { "TMPDIR" } else { "XDG_RUNTIME_DIR" };
    let dir = std::env::var_os(variable).with_context(|| format!("{variable} is not set"))?;
    let path = std::path::PathBuf::from(dir).join(format!("{APP_ID}-agent.sock"));
    Ok(path.into_os_string().to_fs_name::<GenericFilePath>()?)
}

#[cfg(unix)]
fn restrict(options: ListenerOptions<'_>) -> Result<ListenerOptions<'_>> {
    // The parent directory is already private (0700), see `endpoint`.
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut wire = Vec::new();
        let request = Request::Snapshot { after: Some(7) };
        send(&mut wire, &request).unwrap();
        assert_eq!(receive::<Request>(&mut wire.as_slice()).unwrap(), request);
    }

    #[test]
    fn reports_version_mismatch_before_reading_the_body() {
        let json = br#"{"version":99,"body":{"FromTheFuture":1}}"#;
        let mut wire = (json.len() as u32).to_le_bytes().to_vec();
        wire.extend_from_slice(json);
        let error = receive::<Request>(&mut wire.as_slice()).unwrap_err().to_string();
        assert!(error.contains("version 99"), "{error}");
    }

    #[test]
    fn refuses_oversized_and_truncated_frames() {
        assert!(receive::<Request>(&mut u32::MAX.to_le_bytes().as_slice()).is_err());
        assert!(receive::<Request>(&mut [9, 0, 0, 0, b'{'].as_slice()).is_err());
    }
}
