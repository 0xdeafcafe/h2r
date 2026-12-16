//! Reuse an explicitly imported source at game start, converting only stale data.
//!
//! The registration contains paths and freshness evidence, never asset copies.
//! Outputs remain in the central tag repository. The content converter owns
//! its normal store lock; the separate registration lock serializes the
//! freshness check, conversion and success stamp across game/Studio processes.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};
use tags::repo::TagSource;

use crate::objects::{self, ContentReport};

const REGISTRATION: &str = "content-source.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Metadata {
    bytes: u64,
    modified_seconds: u64,
    modified_nanos: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Fingerprint {
    toc: [u8; 32],
    bulk: Metadata,
    definitions: [u8; 32],
    #[serde(default)]
    companions: BTreeMap<String, Metadata>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Output {
    group: String,
    path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Registration {
    version: u32,
    container: PathBuf,
    definitions: PathBuf,
    fingerprint: Fingerprint,
    outputs: Vec<Output>,
}

fn directory(store: &Path) -> PathBuf {
    store.join(crate::game().dir())
}

fn registration_lock(store: &Path) -> Result<File, String> {
    let dir = directory(store);
    fs::create_dir_all(&dir).map_err(|e| format!("create Evolved source registration: {e}"))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("content-source.lock"))
        .map_err(|e| format!("open Evolved source registration lock: {e}"))?;
    file.lock()
        .map_err(|e| format!("lock Evolved source registration: {e}"))?;
    Ok(file)
}

fn metadata(path: &Path) -> Result<Metadata, String> {
    let info = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !info.is_file() {
        return Err(format!("{} is not a source file", path.display()));
    }
    let modified = info
        .modified()
        .map_err(|e| e.to_string())?
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    Ok(Metadata {
        bytes: info.len(),
        modified_seconds: modified.as_secs(),
        modified_nanos: modified.subsec_nanos(),
    })
}

fn json_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            json_files(&entry.path(), out)?;
        } else if kind.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            out.push(entry.path());
        }
    }
    Ok(())
}

fn fingerprint(container: &Path, definitions: &Path) -> Result<Fingerprint, String> {
    let toc = fs::read(container).map_err(|e| format!("{}: {e}", container.display()))?;
    // The TOC includes the cooked chunk hashes. Hashing it detects changed
    // payload identities without rereading a multi-gigabyte UCAS at every boot.
    let bulk = metadata(&container.with_extension("ucas"))?;
    let mut files = Vec::new();
    json_files(definitions, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "{} contains no JSON definitions",
            definitions.display()
        ));
    }
    let mut layouts = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(definitions)
            .map_err(|e| e.to_string())?
            .to_string_lossy();
        layouts.extend_from_slice(&(relative.len() as u64).to_le_bytes());
        layouts.extend_from_slice(relative.as_bytes());
        layouts.extend_from_slice(&tags::repo::sha256(
            &fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?,
        ));
    }
    let mut companions = BTreeMap::new();
    let pak = container.with_extension("pak");
    if pak.is_file() {
        companions.insert("project-pak".into(), metadata(&pak)?);
    }
    if let Some(paks) = container.parent() {
        for name in ["global.utoc", "global.ucas"] {
            let path = paks.join(name);
            if path.is_file() {
                companions.insert(name.to_owned(), metadata(&path)?);
            }
        }
        if let Some(install) = paks.parent().and_then(Path::parent) {
            let path = install.join("Binaries/Win64/HaloCampaignEvolved.exe");
            if path.is_file() {
                companions.insert("reflection-image".into(), metadata(&path)?);
            }
        }
    }
    Ok(Fingerprint {
        toc: tags::repo::sha256(&toc),
        bulk,
        definitions: tags::repo::sha256(&layouts),
        companions,
    })
}

fn outputs_present(store: &Path, outputs: &[Output]) -> Result<bool, String> {
    if outputs.is_empty() {
        return Ok(false);
    }
    let mut repo = tags::repo::TagRepo::gameplay(store, map::CacheType::Campaign)
        .map_err(|e| e.to_string())?;
    for output in outputs {
        let group: [u8; 4] = output
            .group
            .as_bytes()
            .try_into()
            .map_err(|_| "invalid stored Evolved output group")?;
        let key = tags::repo::TagKey::new(map::FourCC(group), &output.path);
        if repo.read(&key).map_err(|e| e.to_string())?.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

fn write_registration(store: &Path, registration: &Registration) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = directory(store);
    let temp = dir.join(format!(
        ".{REGISTRATION}.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let bytes = serde_json::to_vec_pretty(registration).map_err(|e| e.to_string())?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&temp, dir.join(REGISTRATION)).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn execute<T>(
    store: &Path,
    container: &Path,
    definitions: &Path,
    version: u32,
    convert: impl FnOnce() -> Result<(T, Vec<Output>), String>,
) -> Result<T, String> {
    let before = fingerprint(container, definitions)?;
    let (result, outputs) = convert()?;
    if fingerprint(container, definitions)? != before {
        return Err(
            "Evolved source changed during conversion; no freshness stamp was written".into(),
        );
    }
    write_registration(
        store,
        &Registration {
            version,
            container: container.to_owned(),
            definitions: definitions.to_owned(),
            fingerprint: before,
            outputs,
        },
    )?;
    Ok(result)
}

fn report_outputs(report: &ContentReport) -> Vec<Output> {
    report
        .objects
        .iter()
        .map(|object| Output {
            group: object.group.clone(),
            path: object.path.clone(),
        })
        .collect()
}

/// Explicit Studio/CLI import and source registration. The same converter is
/// used at startup. A failed conversion never marks the source current.
pub fn import_source(
    store: &Path,
    container: &Path,
    definitions: &Path,
) -> Result<ContentReport, String> {
    let _lock = registration_lock(store)?;
    let container = container
        .canonicalize()
        .map_err(|e| format!("{}: {e}", container.display()))?;
    let definitions = definitions
        .canonicalize()
        .map_err(|e| format!("{}: {e}", definitions.display()))?;
    execute(
        store,
        &container,
        &definitions,
        objects::converter_version(),
        || {
            let report = objects::import_player_weapons(store, &container, &definitions)?;
            let outputs = report_outputs(&report);
            Ok((report, outputs))
        },
    )
}

/// Refresh an explicitly registered source, returning `None` when no source
/// is registered or every fingerprint and central output remains current.
/// The caller controls startup import switches and refreshes the levels index
/// after `Some`. Errors retain the previous stamp and are retried next start.
pub fn import_registered(store: &Path) -> Result<Option<ContentReport>, String> {
    let path = directory(store).join(REGISTRATION);
    if !path.is_file() {
        return Ok(None);
    }
    let _lock = registration_lock(store)?;
    refresh_with(
        store,
        objects::converter_version(),
        outputs_present,
        |container, definitions| {
            let report = objects::import_player_weapons(store, container, definitions)?;
            let outputs = report_outputs(&report);
            Ok((report, outputs))
        },
    )
}

fn refresh_with<T>(
    store: &Path,
    version: u32,
    present: impl FnOnce(&Path, &[Output]) -> Result<bool, String>,
    convert: impl FnOnce(&Path, &Path) -> Result<(T, Vec<Output>), String>,
) -> Result<Option<T>, String> {
    let path = directory(store).join(REGISTRATION);
    let registered: Registration =
        serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    if registered.version == version
        && registered.fingerprint == fingerprint(&registered.container, &registered.definitions)?
        && present(store, &registered.outputs)?
    {
        return Ok(None);
    }
    execute(
        store,
        &registered.container,
        &registered.definitions,
        version,
        || convert(&registered.container, &registered.definitions),
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let store = temp.path().join("tags");
        let container = temp.path().join("pool.utoc");
        let definitions = temp.path().join("defs");
        fs::create_dir_all(&definitions).unwrap();
        fs::write(&container, b"toc").unwrap();
        fs::write(container.with_extension("ucas"), b"bulk").unwrap();
        fs::write(definitions.join("weap.json"), b"{}").unwrap();
        fs::create_dir_all(directory(&store)).unwrap();
        execute(&store, &container, &definitions, 1, || {
            Ok((
                (),
                vec![Output {
                    group: "weap".into(),
                    path: "source\\gun".into(),
                }],
            ))
        })
        .unwrap();
        (temp, store, container, definitions)
    }

    #[test]
    fn current_source_never_calls_converter_and_missing_output_does() {
        let (_temp, store, _, _) = setup();
        let result = refresh_with::<()>(
            &store,
            1,
            |_, _| Ok(true),
            |_, _| panic!("current source must not extract"),
        )
        .unwrap();
        assert!(result.is_none());
        let result = refresh_with(&store, 1, |_, _| Ok(false), |_, _| Ok((7, Vec::new()))).unwrap();
        assert_eq!(result, Some(7));
    }

    #[test]
    fn changed_source_definitions_and_converter_version_convert_again() {
        let (_temp, store, container, definitions) = setup();
        fs::write(&container, b"new toc").unwrap();
        assert_eq!(
            refresh_with(&store, 1, |_, _| Ok(true), |_, _| Ok((1, Vec::new()))).unwrap(),
            Some(1)
        );
        fs::write(definitions.join("weap.json"), b"{\"new\":true}").unwrap();
        assert_eq!(
            refresh_with(&store, 1, |_, _| Ok(true), |_, _| Ok((2, Vec::new()))).unwrap(),
            Some(2)
        );
        assert_eq!(
            refresh_with(&store, 2, |_, _| Ok(true), |_, _| Ok((3, Vec::new()))).unwrap(),
            Some(3)
        );
    }

    #[test]
    fn changed_project_and_global_companions_refresh_the_registered_source() {
        let (_temp, store, container, _) = setup();
        let global = container.parent().unwrap().join("global.utoc");
        // Adding a required decoding companion invalidates an older stamp.
        fs::write(&global, b"global object identities").unwrap();
        assert_eq!(
            refresh_with(&store, 1, |_, _| Ok(true), |_, _| Ok((1, Vec::new()))).unwrap(),
            Some(1)
        );
        assert!(
            refresh_with::<()>(
                &store,
                1,
                |_, _| Ok(true),
                |_, _| panic!("unchanged companions must skip conversion")
            )
            .unwrap()
            .is_none()
        );
        fs::write(container.with_extension("pak"), b"new project config").unwrap();
        assert_eq!(
            refresh_with(&store, 1, |_, _| Ok(true), |_, _| Ok((2, Vec::new()))).unwrap(),
            Some(2)
        );
        fs::write(&global, b"changed global object identities").unwrap();
        assert_eq!(
            refresh_with(&store, 1, |_, _| Ok(true), |_, _| Ok((3, Vec::new()))).unwrap(),
            Some(3)
        );
    }

    #[test]
    fn failed_conversion_keeps_previous_success_and_retries() {
        let (_temp, store, _, _) = setup();
        let path = directory(&store).join(REGISTRATION);
        let before = fs::read(&path).unwrap();
        for _ in 0..2 {
            assert!(
                refresh_with::<()>(&store, 2, |_, _| Ok(true), |_, _| Err("not decoded".into()))
                    .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn source_changing_during_conversion_is_not_marked_current() {
        let (_temp, store, container, _) = setup();
        let path = directory(&store).join(REGISTRATION);
        let before = fs::read(&path).unwrap();
        let error = refresh_with(
            &store,
            2,
            |_, _| Ok(true),
            |_, _| {
                fs::write(&container, b"changed while converting").unwrap();
                Ok(((), Vec::new()))
            },
        )
        .unwrap_err();
        assert!(error.contains("changed during conversion"));
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}
