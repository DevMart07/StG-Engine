//! All paths and both generations of allowed bytes come from the compiled release audit.
//! Disk receipts only select indices. They cannot introduce a new destination or hash.
use super::*;
const HOOK: &str = "52D79F182A0486EDDD4FCC830918D12BA18F92AAC5DB484493AF648F5B3D726B";
const NEXT_HOOK: &str = "DA4A5764DB08CA018E5F50C747FEC3D836994F03FD14404FA42ACA9A755D5AD4";
struct Item {
    path: &'static str,
    sha: &'static str,
    previous: &'static str,
    old: &'static str,
}
fn files() -> Vec<Item> {
    include_str!("kerosene.sha256")
        .lines()
        .map(|line| {
            let mut p = line.splitn(4, ' ');
            Item {
                sha: p.next().unwrap(),
                previous: p.next().unwrap(),
                old: p.next().unwrap(),
                path: p.next().unwrap(),
            }
        })
        .collect()
}
pub(super) fn verified_version(file: &Path) -> Option<&'static str> {
    let binary = &files()[0];
    [(binary.sha, CURRENT), (binary.previous, "0.14.2-alpha"), (binary.old, "0.13.5-alpha")]
        .into_iter().find_map(|(pin, release)| mods::matches_pin(file, pin).then_some(release))
}
fn base(root: &Path) -> PathBuf {
    root.join(".stg-kerosene")
}
fn destination(root: &Path, item: &Item) -> PathBuf {
    if item.path.starts_with("licenses/") {
        base(root).join(item.path)
    } else {
        root.join(item.path)
    }
}
fn active(root: &Path) -> PathBuf {
    root.join("mods/Kerosene.asi")
}
fn off(root: &Path) -> PathBuf {
    active(root).with_extension("asi.disabled")
}
fn exists(path: &Path) -> Result<bool> {
    if !mods::check_dir(path.parent().context("No parent")?)? {
        return Ok(false);
    }
    let Some(m) = mods::metadata(path)? else {
        return Ok(false);
    };
    ensure!(m.is_file(), "Unexpected folder at {}", path.display());
    Ok(true)
}
pub(super) fn guard(root: &Path) -> Result<()> {
    let p = root.join("mods/ViceHook.dll");
    ensure!(
        exists(&p)? && (mods::matches_pin(&p, HOOK) || mods::matches_pin(&p, NEXT_HOOK)),
        "Requires an enabled, reviewed ViceHook in mods. Shared loaders are never overwritten."
    );
    for n in [
        "ViceHook.dll",
        "plugins/Kerosene.asi",
        "mods/Kerosene.asi.off",
        "mods/ViceHook.dll.disabled",
    ] {
        ensure!(
            !exists(&root.join(n))?,
            "Resolve duplicate or parked {n} first"
        );
    }
    Ok(())
}
#[derive(Serialize, Deserialize, Default, Clone)]
struct Receipt {
    // dev.9 receipts and journals predate the first managed upgrade.
    #[serde(default)]
    current: bool,
    // true indicates that a manual release file is parked
    owned: std::collections::BTreeMap<usize, bool>,
}
#[derive(Serialize, Deserialize)]
struct Plan {
    #[serde(default)]
    replaced: std::collections::BTreeSet<usize>,
    prior: Receipt,
    after: Receipt,
    indices: Vec<usize>,
    remove: bool,
}
fn receipt(root: &Path) -> PathBuf {
    base(root).join("owned.json")
}
fn work(root: &Path) -> PathBuf {
    base(root).join("pending")
}
fn saved(root: &Path, i: usize) -> PathBuf {
    base(root).join(format!("{i}.original"))
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(
        exists(path)? && fs::metadata(path)?.len() < 65536,
        "Missing or oversized transaction record"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn get(root: &Path) -> Result<Receipt> {
    let path = receipt(root);
    if !exists(&path)? {
        return Ok(Receipt::default());
    }
    let r: Receipt = read(&path)?;
    ensure!(
        r.owned.contains_key(&0) && r.owned.keys().all(|i| *i < files().len()),
        "Invalid ownership file"
    );
    Ok(r)
}
pub(super) fn inventory(root: &Path, r: &mut Row) -> Result<()> {
    if mods::check_dir(&work(root))? {
        r.installed = "Interrupted".into();
        r.status
            .push_str("Restore the interrupted operation before launching.");
        r.actions.push("rollback".into());
        return Ok(());
    }
    let (on, parked) = (exists(&active(root))?, exists(&off(root))?);
    ensure!(!(on && parked), "Both active and disabled copies exist");
    let receipt = get(root)?;
    let owned = receipt.owned.contains_key(&0);
    let file = if parked { off(root) } else { active(root) };
    let f = &files()[0];
    let latest = mods::matches_pin(&file, f.sha);
    let previous = mods::matches_pin(&file, f.previous);
    let old = mods::matches_pin(&file, f.old);
    let missing = !on && !parked;
    r.installed = if latest {
        CURRENT
    } else if previous {
        "0.14.2-alpha"
    } else if old {
        "0.13.5-alpha"
    } else if missing {
        "Missing"
    } else {
        "Unknown"
    }
    .into();
    r.manual = !owned && !missing;
    if parked {
        r.status.push_str("Disabled. ")
    }
    if owned {
        r.status
            .push_str("StG managed. Removal restores any previous manual version. ");
        ensure!((if receipt.current { latest } else { previous }) || missing, "Modified local binary. Preserved.");
        if !missing {
            r.actions
                .push(if parked { "enable" } else { "disable" }.into())
        }
        if !parked {
            r.actions.push("remove".into())
        }
    } else if !missing {
        r.status.push_str("Manual installation. ")
    }
    if parked || r.latest.is_empty() {
        return Ok(());
    }
    if r.latest != CURRENT {
        r.status.push_str("Release pending compatibility review.");
        return Ok(());
    }
    if let Err(e) = guard(root) {
        r.status.push_str(&format!("Blocked. {e}"));
        return Ok(());
    }
    if owned {
        r.actions.push(if previous { "update" } else { "repair" }.into())
    } else if missing {
        r.actions.push("install".into())
    } else if old || previous {
        r.status
            .push_str("Update adopts reviewed files with rollback.");
        r.actions.push("update".into())
    } else if !latest {
        r.status.push_str("Unknown manual files preserved.")
    }
    Ok(())
}
pub(super) fn toggle(root: &Path, enable: bool) -> Result<()> {
    let (a, b) = (active(root), off(root));
    let (src, dst) = if enable {
        guard(root)?;
        (b, a)
    } else {
        (a, b)
    };
    ensure!(
        exists(&src)? && managed_pin(&src, &files()[0], get(root)?.current),
        "Binary changed"
    );
    mods::rename_new(&src, &dst)?;
    Ok(())
}
fn managed_pin(path: &Path, item: &Item, current: bool) -> bool {
    mods::matches_pin(path, if current { item.sha } else { item.previous })
}
fn original(path: &Path, item: &Item) -> Result<()> {
    ensure!(mods::matches_pin(path, item.old) || mods::matches_pin(path, item.previous), "Previous file changed");
    Ok(())
}
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
fn stage(root: &Path, plan: &Plan) -> Result<PathBuf> {
    mods::create_dir(&base(root))?;
    let tmp = tempfile::Builder::new()
        .prefix("stage-")
        .tempdir_in(base(root))?;
    write(&tmp.path().join("plan.json"), &serde_json::to_vec(plan)?)?;
    if !plan.after.owned.is_empty() {
        write(&tmp.path().join("next"), &serde_json::to_vec(&plan.after)?)?
    }
    let w = work(root);
    mods::rename_new(tmp.path(), &w)?;
    Ok(w)
}
fn exact(path: &Path, sha: &str) -> Result<()> {
    ensure!(
        exists(path)? && mods::matches_pin(path, sha),
        "Missing or changed file {}. Check antivirus history and resolve conflicts.",
        path.display()
    );
    Ok(())
}
fn commit(root: &Path, plan: &Plan) -> Result<()> {
    let w = work(root);
    if !plan.prior.owned.is_empty() {
        mods::rename_new(&receipt(root), &w.join("prior"))?
    }
    if !plan.after.owned.is_empty() {
        mods::rename_new(&w.join("next"), &receipt(root))?
    }
    // Renaming the journal commits. Only our known metadata and removed managed files remain.
    retire(&w)
}
fn retire(w: &Path) -> Result<()> {
    let f = files();
    for entry in fs::read_dir(w)? {
        let path = entry?.path();
        ensure!(exists(&path)?, "Unknown entry in pending operation");
        let name = path
            .file_name()
            .unwrap()
            .to_str()
            .context("Unknown transaction file")?;
        if !matches!(name, "next" | "prior" | "plan.json") {
            let i = name.trim_start_matches("replaced-").parse::<usize>()?;
            let item = f.get(i).context("Unknown transaction file")?;
            ensure!(mods::matches_pin(&path, item.previous) || mods::matches_pin(&path, item.sha), "Changed transaction file");
        }
    }
    let temp = tempfile::Builder::new()
        .prefix("finished-")
        .tempdir_in(w.parent().unwrap())?;
    mods::rename_new(w, &temp.path().join("receipt"))?;
    Ok(())
}
fn revert(root: &Path, result: Result<()>) -> Result<()> {
    if let Err(e) = result {
        recover(root).context(format!("{e}. Rollback pending, retry before playing"))?;
        bail!("{e}. Restored previous state.")
    }
    Ok(())
}
pub(super) fn install(
    root: &Path,
    z: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    action: &str,
    progress: Option<&Channel<String>>,
    interrupt: bool,
) -> Result<()> {
    let f = files();
    let prior = get(root)?;
    let mut after = prior.clone();
    after.current = true;
    let mut replaced = std::collections::BTreeSet::new();
    let mut indices = vec![];
    let tmp = tempfile::Builder::new()
        .prefix(".stg-package-")
        .tempdir_in(root)?;
    for (i, item) in f.iter().enumerate() {
        if progress.is_some() {
            cancelled()?
        }
        let path = destination(root, item);
        let present = exists(&path)?;
        if present && mods::matches_pin(&path, item.sha) {
            ensure!(i != 0 || action == "repair", "Existing manual copy");
            continue;
        }
        if present && prior.owned.contains_key(&i) && !prior.current && mods::matches_pin(&path, item.previous) {
            replaced.insert(i);
        } else if present && (prior.owned.contains_key(&i) || original(&path, item).is_err()) {
            ensure!(i != 0, "Unknown or edited ASI preserved");
            continue; // keep personal data
        }
        if i == 0 {
            ensure!(present == (action == "update"), "Installation changed")
        }
        if !prior.owned.contains_key(&i) {
            ensure!(!exists(&saved(root, i))?, "Old backup present");
            after.owned.insert(i, present);
        }
        let mut bytes = Vec::new();
        z.by_name(item.path)?
            .take(32 << 20)
            .read_to_end(&mut bytes)?;
        ensure!(
            format!("{:X}", Sha256::digest(&bytes)) == item.sha,
            "Unexpected file in package"
        );
        write(&tmp.path().join(i.to_string()), &bytes)?;
        indices.push(i)
    }
    if let Some(ch) = progress {
        cancelled()?;
        let _ = ch.send("Installing verified files. Do not exit.".to_string());
    }
    let plan = Plan {
        prior,
        after,
        replaced,
        indices,
        remove: false,
    };
    stage(root, &plan)?;
    let result = (|| {
        for &i in plan.indices.iter().rev() {
            let item = &f[i];
            let path = destination(root, item);
            mods::create_dir(path.parent().unwrap())?;
            if plan.replaced.contains(&i) {
                exact(&path, item.previous)?;
                mods::rename_new(&path, &work(root).join(format!("replaced-{i}")))?
            } else if !plan.prior.owned.contains_key(&i) && plan.after.owned[&i] {
                original(&path, item)?;
                mods::rename_new(&path, &saved(root, i))?
            }
            mods::rename_new(&tmp.path().join(i.to_string()), &path)?;
            exact(&path, item.sha)?;
        }
        exact(&active(root), f[0].sha)?;
        if interrupt {
            bail!("Simulated interruption")
        }
        commit(root, &plan)
    })();
    if interrupt {
        return result;
    }
    revert(root, result)
}
pub(super) fn remove(root: &Path) -> Result<()> {
    let f = files();
    let prior = get(root)?;
    let mut indices = Vec::new();
    for (&i, &backup) in &prior.owned {
        let path = destination(root, &f[i]);
        if backup {
            original(&saved(root, i), &f[i])?
        }
        if exists(&path)? && !managed_pin(&path, &f[i], prior.current) {
            ensure!(
                !backup && i != 0,
                "Modified file blocks restoring previous copy. Preserve edits separately first."
            );
            continue;
        }
        indices.push(i)
    }
    let plan = Plan {
        prior,
        after: Receipt::default(),
        replaced: Default::default(),
        indices,
        remove: true,
    };
    let w = stage(root, &plan)?;
    revert(
        root,
        (|| {
            for &i in &plan.indices {
                let path = destination(root, &f[i]);
                if exists(&path)? {
                    ensure!(managed_pin(&path, &f[i], plan.prior.current), "Managed file changed");;
                    mods::rename_new(&path, &w.join(i.to_string()))?
                }
                if plan.prior.owned[&i] {
                    mods::rename_new(&saved(root, i), &path)?;
                    original(&path, &f[i])?
                }
            }
            commit(root, &plan)
        })(),
    )
}
pub(super) fn recover(root: &Path) -> Result<()> {
    let w = work(root);
    let plan: Plan = read(&w.join("plan.json"))?;
    let f = files();
    let mut unique = std::collections::BTreeSet::new();
    for &i in &plan.indices {
        ensure!(
            i < f.len() && unique.insert(i),
            "Corrupt or duplicate recovery index"
        );
        if plan.remove {
            ensure!(
                plan.prior.owned.contains_key(&i) && plan.after.owned.is_empty(),
                "Bad removal receipt"
            );
        } else {
            ensure!(
                plan.after.owned.contains_key(&i)
                    && plan
                        .prior
                        .owned
                        .get(&i)
                        .is_none_or(|b| *b == plan.after.owned[&i]),
                "Bad install receipt"
            );
        }
    }
    for &i in plan.indices.iter().rev() {
        let item = f.get(i).context("Corrupt journal")?;
        let path = destination(root, item);
        let backup = saved(root, i);
        let slot = w.join(i.to_string());
        if plan.remove {
            if *plan.prior.owned.get(&i).context("Bad ownership")? && !exists(&backup)? {
                original(&path, item)?;
                mods::rename_new(&path, &backup)?
            }
            if exists(&slot)? {
                ensure!(managed_pin(&slot, item, plan.prior.current), "Restore file changed");;
                mods::rename_new(&slot, &path)?
            }
        } else {
            if exists(&path)? && managed_pin(&path, item, plan.after.current) {
                mods::rename_new(&path, &slot)?
            }
            if plan.replaced.contains(&i) {
                let prior = w.join(format!("replaced-{i}"));
                if exists(&prior)? {
                    exact(&prior, item.previous)?;
                    mods::rename_new(&prior, &path)?;
                }
                exact(&path, item.previous)?;
            }
            if !plan.prior.owned.contains_key(&i)
                && *plan.after.owned.get(&i).context("Bad ownership")?
            {
                if exists(&backup)? {
                    original(&backup, item)?;
                    mods::rename_new(&backup, &path)?
                }
                original(&path, item)?
            }
        }
    }
    if !plan.after.owned.is_empty() && !exists(&w.join("next"))? && exists(&receipt(root))? {
        mods::rename_new(&receipt(root), &w.join("next"))?
    }
    if exists(&w.join("prior"))? {
        mods::rename_new(&w.join("prior"), &receipt(root))?
    }
    retire(&w)
}
