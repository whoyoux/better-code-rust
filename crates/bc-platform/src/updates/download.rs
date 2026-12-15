//! Download into `<directory>/<tag>/<name>.part`, verify, then rename.
//!
//! Only a file whose size and SHA-256 match the signed manifest gets its
//! final name. A complete file found on disk is verified again before it is
//! reported as ready, and a partial one is resumed and the whole file hashed.
//! The installer index is small: fetched again each time and checked before
//! it is written.
use super::{Offer, client};
use bc_engine::{DownloadEvent, UpdateError};
use bc_i18n::platform as t;
use bc_update::{MANIFEST_NAME, SIGNATURE_SUFFIX, verify_velopack_index};
use http::{HeaderValue, StatusCode, header};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};
use tokio::io::AsyncWriteExt;

/// Report progress at most this often.
const PROGRESS_STEP: u64 = 256 * 1024;

fn storage(error: io::Error) -> UpdateError {
    UpdateError::Storage(error.kind().to_string())
}

pub(super) async fn package(
    http: &client::Http,
    directory: &Path,
    offer: &Offer,
    events: &(dyn Fn(DownloadEvent) + Send + Sync),
) -> Result<PathBuf, UpdateError> {
    let asset = offer.verified.package();
    let size = asset.size();
    let folder = prepare(directory, &offer.summary.tag).map_err(storage)?;
    // Keep the signed manifest next to the package for the installer (stage 2).
    fs::write(folder.join(MANIFEST_NAME), &offer.manifest).map_err(storage)?;
    fs::write(
        folder.join(format!("{MANIFEST_NAME}{SIGNATURE_SUFFIX}")),
        &offer.signature,
    )
    .map_err(storage)?;
    if let Some(index) = offer.verified.index() {
        let url = offer
            .index_url
            .as_deref()
            .ok_or_else(|| UpdateError::Verification(t::no_installer_index().into()))?;
        let response = http.get(url, &[]).await?;
        if !response.status().is_success() {
            return Err(client::status_error(&response));
        }
        let bytes = client::read_limited(response, super::installer::INDEX_LIMIT).await?;
        verify_velopack_index(index, &bytes, asset, offer.verified.version())
            .map_err(|error| UpdateError::Verification(error.to_string()))?;
        fs::write(folder.join(index.name()), &bytes).map_err(storage)?;
    }

    let target = folder.join(asset.name());
    let partial = folder.join(format!("{}.part", asset.name()));
    if regular_file(&target) {
        events(DownloadEvent::Verifying);
        if verify(offer, &target).await.is_ok() {
            return Ok(target);
        }
        remove(&target)?;
    }

    let mut offset = if regular_file(&partial) {
        fs::metadata(&partial).map_err(storage)?.len()
    } else {
        let _ = fs::remove_file(&partial);
        0
    };
    if offset > size {
        remove(&partial)?;
        offset = 0;
    }
    if offset < size {
        fetch(http, &offer.package_url, &partial, offset, size, events).await?;
    }

    events(DownloadEvent::Verifying);
    if let Err(error) = verify(offer, &partial).await {
        remove(&partial)?;
        return Err(error);
    }
    fs::rename(&partial, &target).map_err(storage)?;
    Ok(target)
}

/// The private directory and an empty folder for `tag`. Older downloads go.
fn prepare(directory: &Path, tag: &str) -> io::Result<PathBuf> {
    match fs::symlink_metadata(directory) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if let Some(parent) = directory.parent() {
                fs::create_dir_all(parent)?;
            }
            private_dir(directory)?;
        }
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_name() == tag {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    let folder = directory.join(tag);
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            fs::remove_file(&folder)?;
            private_dir(&folder)?;
        }
        Err(_) => private_dir(&folder)?,
    }
    Ok(folder)
}

fn private_dir(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

fn remove(path: &Path) -> Result<(), UpdateError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(storage(error)),
        _ => Ok(()),
    }
}

async fn verify(offer: &Offer, path: &Path) -> Result<(), UpdateError> {
    let verified = offer.verified.clone();
    let path = path.to_owned();
    // Hash on a blocking thread through bc-update's signed expectation.
    tokio::task::spawn_blocking(move || {
        let file = fs::File::open(&path).map_err(storage)?;
        let package = verified.package();
        package
            .verify_reader(package.name(), io::BufReader::new(file))
            .map_err(|error| UpdateError::Verification(error.to_string()))
    })
    .await
    .map_err(|_| UpdateError::Storage(t::verification_interrupted().into()))?
}

/// Append bytes `offset..size` to `partial`, resuming with a Range request.
pub(crate) async fn fetch(
    http: &client::Http,
    url: &str,
    partial: &Path,
    offset: u64,
    size: u64,
    events: &(dyn Fn(DownloadEvent) + Send + Sync),
) -> Result<(), UpdateError> {
    let mut headers = vec![(
        header::ACCEPT,
        HeaderValue::from_static("application/octet-stream"),
    )];
    if offset > 0 {
        let range = HeaderValue::from_str(&format!("bytes={offset}-"))
            .map_err(|_| UpdateError::Network(t::invalid_range().into()))?;
        headers.push((header::RANGE, range));
    }
    let response = http.get(url, &headers).await?;
    let mut received = match response.status() {
        StatusCode::PARTIAL_CONTENT if offset > 0 => {
            let expected = format!("bytes {offset}-{}/{size}", size - 1);
            let range = response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok());
            if range != Some(expected.as_str()) {
                remove(partial)?;
                return Err(UpdateError::Network(t::other_range().into()));
            }
            offset
        }
        StatusCode::OK => 0,
        StatusCode::RANGE_NOT_SATISFIABLE => {
            remove(partial)?;
            return Err(UpdateError::Network(t::cannot_resume().into()));
        }
        _ => return Err(client::status_error(&response)),
    };
    let too_large = || UpdateError::Verification(t::package_too_large().into());
    if client::content_length(&response).is_some_and(|len| received.saturating_add(len) > size) {
        remove(partial)?;
        return Err(too_large());
    }

    let mut options = tokio::fs::OpenOptions::new();
    options.create(true).write(true);
    if received == 0 {
        options.truncate(true);
    } else {
        options.append(true);
    }
    let mut file = options.open(partial).await.map_err(storage)?;
    events(DownloadEvent::Progress { received });
    let mut reported = received;
    let mut body = response.into_body();
    loop {
        let chunk = match client::next_chunk(&mut body).await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) => {
                // Keep what arrived. The next attempt resumes and rehashes.
                file.flush().await.map_err(storage)?;
                return Err(error);
            }
        };
        if received.saturating_add(chunk.len() as u64) > size {
            drop(file);
            remove(partial)?;
            return Err(too_large());
        }
        file.write_all(&chunk).await.map_err(storage)?;
        received += chunk.len() as u64;
        if received - reported >= PROGRESS_STEP || received == size {
            reported = received;
            events(DownloadEvent::Progress { received });
        }
    }
    file.flush().await.map_err(storage)?;
    file.sync_all().await.map_err(storage)?;
    if received < size {
        return Err(UpdateError::Network(t::incomplete_download().into()));
    }
    Ok(())
}
