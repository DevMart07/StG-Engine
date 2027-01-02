//! Kerosene is distributed by VISE in the bundled-loader layout.
use super::*;

const ACTIVE: &str = "plugins/Kerosene.asi";
const PARKED: &str = "plugins/Kerosene.asi.disabled";
const PREVIOUS: &str = "B494E73BE65BECAD41958E3625811750ADDAA68816007E312DCA3C85BFA19B99";
const CURRENT: &str = "6DAA7D6BBDC27DEFFC791898D262D6F075C9F659A11D296479FCC9CB03754D95";
pub(super) const VERSIONS: [(&str, &str); 2] = [(PREVIOUS, "0.14.5-alpha"), (CURRENT, "0.15.0-alpha")];
const HOOK: &str = "269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54";
const TARGET: &str = "1.2.1";
pub(super) const VISE_122_RUNNER: &str = "06f92c6684e45f3eb51930889db33a2e8033fbecb0dd18bd5c2ab4086c249cdd";
pub(super) const VISE_122_HOOK: &str = "2A006C2FB1532A7D496FD7C6753493864BA6A39E03C024C3022D40CC6000497A";

pub(super) fn bundled_slot(root: &Path) -> Result<Option<&'static str>> {
    mods::check_dir(&root.join("plugins"))?;
    mods::check_dir(&root.join("plugins/.disabled"))?;
    let candidates = [ACTIVE, PARKED, "plugins/.disabled/Kerosene.asi", "plugins/Kerosene.asi.off"];
    let mut slot = None;
    for name in candidates {
        if let Some(meta) = mods::metadata(&root.join(name))? {
            ensure!(meta.is_file() && slot.is_none(), "Resolve duplicate bundled Kerosene files");
            slot = Some(name);
        }
    }
    if slot.is_some() {
        for name in ["mods/Kerosene.asi", "mods/Kerosene.asi.disabled", "mods/Kerosene.asi.off",
            "mods/ViceHook.dll", "mods/ViceHook.dll.disabled", "mods/ViceHook.dll.off"] {
            ensure!(mods::metadata(&root.join(name))?.is_none(), "Conflicting loader or plug-in: {name}");
        }
    }
    Ok(slot)
}
