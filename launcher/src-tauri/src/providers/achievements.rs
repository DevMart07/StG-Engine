//! SumoNoir Achievements is a native mod. Keep user-owned or disabled copies intact.
use super::*;

pub(super) const REPO: &str = "Sumo1433/SumoNoir-Achievements";
const VERSION: &str = "3.2.1";
const CURRENT: &str = "6C5E386FE6D20D7D93411F0E4E4FA3E1E5BE2BE3148BBF46F53E1A508E4DFD83";
const PREVIOUS: &str = "94C71B8AF22D12E646711D6F0393858861DB40CE66957F572EEABF21513E64D1";
pub(super) fn verified_version(file: &Path) -> Option<&'static str> {
    [(CURRENT, VERSION), (PREVIOUS, "3.2.0")].into_iter()
        .find_map(|(pin, version)| mods::matches_pin(file, pin).then_some(version))
}
