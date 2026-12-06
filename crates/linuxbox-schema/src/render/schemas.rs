use std::fs;
use std::path::{Path, PathBuf};

use schemars::schema_for;

use crate::board::BoardSpec;
use crate::config::{SourcesManifest, UserConfig};
use crate::edition::EditionSpec;
use crate::profile::ProfileSpec;
use crate::remote::RemoteSpec;
use crate::SchemaError;

/// Exports all 8 SSOT JSON Schemas into `out_dir`.
///
/// # Errors
/// Returns `SchemaError::Io` or `SchemaError::Json` if serialization or writing fails.
pub fn export_json_schemas(out_dir: &Path) -> Result<Vec<PathBuf>, SchemaError> {
    fs::create_dir_all(out_dir)?;
    let schemas = [
        ("board.schema.json", serde_json::to_string_pretty(&schema_for!(BoardSpec))?),
        ("config.schema.json", serde_json::to_string_pretty(&schema_for!(UserConfig))?),
        (
            "defaults.schema.json",
            serde_json::to_string_pretty(&schema_for!(crate::defaults::DefaultsSpec))?,
        ),
        ("edition.schema.json", serde_json::to_string_pretty(&schema_for!(EditionSpec))?),
        (
            "i18n.schema.json",
            serde_json::to_string_pretty(&schema_for!(linuxbox_i18n::I18nCatalogSchema))?,
        ),
        ("profile.schema.json", serde_json::to_string_pretty(&schema_for!(ProfileSpec))?),
        ("remote.schema.json", serde_json::to_string_pretty(&schema_for!(RemoteSpec))?),
        ("sources.schema.json", serde_json::to_string_pretty(&schema_for!(SourcesManifest))?),
    ];

    let mut written = Vec::with_capacity(schemas.len());
    for (fname, content) in schemas {
        let path = out_dir.join(fname);
        fs::write(&path, content + "\n")?;
        written.push(path);
    }
    Ok(written)
}
