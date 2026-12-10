//! Which existing ports the engine should be connected to. Pure: works on port names, so the
//! watcher thread can re-check often and the main loop only reconnects what changed.
//! A controller or instrument that drops off and comes back is picked up again this way.

use crate::control::Profile;
use crate::midi::Routing;

/// Exact name first (case-insensitive), then names containing `want`. Among several matches
/// the last one wins: ALSA lists ports in creation order, and rtpmidid keeps the dead port of
/// a client that vanished without saying goodbye, so the newest port is the live one.
pub fn resolve<'a>(names: &'a [String], want: &str) -> Option<&'a String> {
    let want = want.to_lowercase();
    names
        .iter()
        .rfind(|n| n.to_lowercase() == want)
        .or_else(|| names.iter().rfind(|n| n.to_lowercase().contains(&want)))
}

/// The ports the engine wants right now; None where nothing matches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wiring {
    pub controller_in: Option<String>,
    pub feedback: Option<String>,
    /// One entry per instrument, in routing order.
    pub outputs: Vec<Option<String>>,
}

/// `inputs` are ports the engine can read from, `outputs` ports it can write to.
pub fn wiring(inputs: &[String], outputs: &[String], profile: &Profile, routing: &Routing) -> Wiring {
    Wiring {
        controller_in: resolve(inputs, &profile.port).cloned(),
        feedback: resolve(outputs, profile.feedback_port.as_deref().unwrap_or(&profile.port)).cloned(),
        outputs: routing.instruments.iter().map(|i| resolve(outputs, &i.port).cloned()).collect(),
    }
}
