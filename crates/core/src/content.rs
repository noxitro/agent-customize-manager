//! Content of an asset (`GET /api/assets/{id}/content`).
//!
//! The file comes from the scan result (`Asset::content_path`), never from the
//! client, and is read through [`SafeFs`] with a size limit.

use crate::model::{Asset, AssetContent};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::{MAX_CONTENT_BYTES, util::Display};

/// Reads the content file of `asset`. `Ok(None)` when it has none.
pub fn read(paths: &Paths, asset: &Asset) -> Result<Option<AssetContent>, ReadError> {
    let (Some(file), Some(path)) = (&asset.content_file, &asset.content_path) else {
        return Ok(None);
    };
    let fs = SafeFs::new(paths);
    let bytes = fs.read(path, MAX_CONTENT_BYTES)?;
    let mut data = bytes.data;
    if bytes.truncated {
        // Do not cut a UTF-8 sequence in half.
        let valid = match std::str::from_utf8(&data) {
            Ok(_) => data.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => data.len(),
        };
        data.truncate(valid);
    }
    Ok(Some(AssetContent {
        file: file.clone(),
        path: Display::new(paths.home()).path(path),
        text: String::from_utf8_lossy(&data).into_owned(),
        truncated: bytes.truncated,
    }))
}
