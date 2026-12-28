use super::ProviderStats;
use anyhow::{bail, Context, Result};
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::marker::PhantomData;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

const DIRECTORY: &str = ".yana-ai";
const FILE_NAME: &str = "provider-stats.json";

/// Load project-local stats. An absent file means empty history. Missing
/// fields in an older record take their defaults. Invalid contents are errors.
pub fn load_stats(root: &Path) -> Result<HashMap<String, ProviderStats>> {
    let directory = root.join(DIRECTORY);
    let path = directory.join(FILE_NAME);
    if !inspect(&directory, true)? || !inspect(&path, false)? {
        return Ok(HashMap::new());
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options
        .open(&path)
        .with_context(|| format!("cannot open provider stats {}", path.display()))?;
    if !file.metadata()?.is_file() {
        bail!("provider stats must be a regular file: {}", path.display());
    }
    let mut reader = serde_json::Deserializer::from_reader(io::BufReader::new(file));
    let stats = reader
        .deserialize_map(StatsMap)
        .and_then(|stats| reader.end().map(|()| stats))
        .map_err(|error| {
            anyhow::anyhow!(
                "cannot read provider stats {} ({:?} at line {}, column {})",
                path.display(),
                error.classify(),
                error.line(),
                error.column()
            )
        })?;
    validate(&stats).with_context(|| format!("invalid provider stats {}", path.display()))?;
    Ok(stats)
}

/// Replace one snapshot atomically. Callers coordinating read/modify/write
/// updates must serialize those transactions. Concurrent saves are last-writer-wins.
pub fn save_stats(root: &Path, stats: &HashMap<String, ProviderStats>) -> Result<()> {
    validate(stats)?;
    let directory = root.join(DIRECTORY);
    if !inspect(&directory, true)? {
        fs::create_dir_all(&directory).with_context(|| {
            format!(
                "cannot create provider stats directory {}",
                directory.display()
            )
        })?;
        inspect(&directory, true)?;
    }
    let path = directory.join(FILE_NAME);
    inspect(&path, false)?;
    let bytes = serde_json::to_vec_pretty(stats).context("cannot encode provider stats")?;
    let temporary = directory.join(format!(".{FILE_NAME}.{}.tmp", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&temporary).with_context(|| {
        format!(
            "cannot create temporary provider stats {}",
            temporary.display()
        )
    })?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, &path));
    if let Err(error) = result {
        let error = anyhow::Error::new(error)
            .context(format!("cannot replace provider stats {}", path.display()));
        return match fs::remove_file(&temporary) {
            Ok(()) => Err(error),
            Err(cleanup) => Err(error.context(format!(
                "cannot remove temporary provider stats {}: {cleanup}",
                temporary.display()
            ))),
        };
    }
    #[cfg(unix)]
    fs::File::open(&directory)
        .and_then(|dir| dir.sync_all())
        .with_context(|| {
            format!(
                "cannot sync provider stats directory {}",
                directory.display()
            )
        })?;
    Ok(())
}

fn inspect(path: &Path, directory: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if directory && metadata.is_dir() => Ok(true),
        Ok(metadata) if !directory && metadata.is_file() => Ok(true),
        Ok(_) => bail!(
            "unexpected file type for provider stats path {}",
            path.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error)
            .with_context(|| format!("cannot inspect provider stats path {}", path.display())),
    }
}

fn validate(stats: &HashMap<String, ProviderStats>) -> Result<()> {
    for (id, stats) in stats {
        if id.trim().is_empty() {
            bail!("provider stats contains an empty provider ID");
        }
        if stats.total_failures > stats.total_calls {
            bail!("provider stats failure count exceeds the call count");
        }
        let valid_amount = |amount: f64| amount.is_finite() && amount >= 0.0;
        if !valid_amount(stats.quota.cost_usd_total)
            || stats
                .quota
                .quota_remaining
                .is_some_and(|amount| !valid_amount(amount))
        {
            bail!("provider stats contains an invalid quota or cost");
        }
    }
    Ok(())
}

struct StatsMap;

impl<'de> Visitor<'de> for StatsMap {
    type Value = HashMap<String, ProviderStats>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map of unique provider IDs to stats objects")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut stats = HashMap::new();
        while let Some((id, value)) = map.next_entry::<String, Object<ProviderStats>>()? {
            if stats.insert(id, value.0).is_some() {
                return Err(serde::de::Error::custom("duplicate provider ID"));
            }
        }
        Ok(stats)
    }
}

// Struct deserialization also accepts positional arrays. Require named
// fields for on-disk provider records and their nested quota objects.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        object(deserializer).map(Self)
    }
}

pub(super) fn object<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object with named fields")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}
