//! DSK-03b/d: the GitHub Releases [`UpdateSource`] and the Velopack
//! [`UpdateInstaller`](bc_engine::updates::UpdateInstaller) (§6.14).
//!
//! Checks `releases/latest` without a token, verifies the signed
//! `update-v1.json` with [`bc_update`] against keys pinned in this file,
//! then downloads the installer index and the package for this target into a
//! private directory under the data directory. A Velopack installation
//! installs exactly those files after exit, checked again from disk.
use bc_engine::{
    DisabledReason, DownloadEvent, Schedule, UpdateError, UpdateMode, UpdateSource, UpdateSummary,
    Updates, updates::UpdateInstaller,
};
use bc_i18n::platform as t;
use bc_update::{
    ARCHIVE_INSTALLATION, MANIFEST_NAME, Release, SIGNATURE_SUFFIX, Target, VELOPACK_INSTALLATION,
    VerifiedManifest, VerifyError, verify_manifest,
};
use futures::future::BoxFuture;
use http::{HeaderValue, header};
use semver::Version;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

pub(crate) mod client;
pub(crate) mod download;
#[cfg_attr(
    not(any(windows, target_os = "macos", target_os = "linux")),
    allow(dead_code)
)]
mod installer;
#[cfg(any(windows, test))]
mod launch;
#[cfg(windows)]
pub use launch::start_windows_ui;
#[cfg_attr(
    not(any(windows, target_os = "macos", target_os = "linux")),
    allow(dead_code)
)]
mod recovery;
pub use recovery::{Confirmation, StartupAction, begin_startup, failed_start};
#[cfg(test)]
pub(crate) mod tests;

/// The stable channel. GitHub never returns drafts or pre-releases here.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/whoyoux/better-code-rust/releases/latest";

/// Ed25519 public keys trusted for `update-v1.json`, from
/// `cargo xtask update-keygen`. During a key change, ship a version that
/// trusts both keys first. An empty list disables updates.
pub const PRODUCTION_KEYS: &[[u8; 32]] = &[
    // 04c63a8999b1d19ec568dce409449d29aad9dd2d04f1a45c0b1b3091cc514bf2, created
    // 13 December 2026 (DSK-03c). The private key is the GitHub secret
    // BC_UPDATE_SIGNING_KEY; the owner keeps the only other copy.
    [
        0x04, 0xc6, 0x3a, 0x89, 0x99, 0xb1, 0xd1, 0x9e, 0xc5, 0x68, 0xdc, 0xe4, 0x09, 0x44, 0x9d,
        0x29, 0xaa, 0xd9, 0xdd, 0x2d, 0x04, 0xf1, 0xa4, 0x5c, 0x0b, 0x1b, 0x30, 0x91, 0xcc, 0x51,
        0x4b, 0xf2,
    ],
];

const MANIFEST_LIMIT: usize = 256 * 1024;
const SIGNATURE_LIMIT: usize = 1024;
const RELEASE_LIMIT: usize = 4 * 1024 * 1024;
const NOTES_LIMIT: usize = 20_000;

/// Only builds made by `cargo xtask release` may update themselves.
/// Cargo builds, including `cargo run --release`, never download anything.
pub fn is_packaged_build() -> bool {
    !cfg!(debug_assertions) && option_env!("BETTER_CODE_DISTRIBUTION") == Some("release")
}

/// Run Velopack's install, update and uninstall hooks. Call it first in
/// `main`, before GPUI: a hook may exit the process. Elsewhere and outside
/// a Velopack installation it returns at once. `true` when the installer has
/// just started the application for the first time.
pub fn run_installer_hooks() -> bool {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    return installer::run_hooks();
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    false
}

/// The AppUserModelID of the Windows process and of the shortcut the installer
/// makes. Another one would split the taskbar button from a pinned shortcut.
pub fn app_user_model_id() -> String {
    format!("velopack.{}", bc_update::VELOPACK_PACK_ID)
}

/// How this copy was installed: `velopack` from the Velopack setup, else
/// `archive` (ZIP or tar.gz, also Cargo builds).
pub fn installation() -> &'static str {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if installer::is_installed() {
        return VELOPACK_INSTALLATION;
    }
    ARCHIVE_INSTALLATION
}

/// This build's Rust target triple, as used in archive names.
pub fn current_target() -> Option<Target> {
    Some(Target {
        triple: current_triple()?.into(),
        installation: installation().into(),
    })
}

fn current_triple() -> Option<&'static str> {
    let triple = if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "aarch64",
        target_env = "msvc"
    )) {
        "aarch64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "x86_64-apple-darwin"
    } else if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(
        target_os = "linux",
        target_arch = "aarch64",
        target_env = "gnu"
    )) {
        "aarch64-unknown-linux-gnu"
    } else {
        return None;
    };
    Some(triple)
}

/// What a source needs. Production values come from [`source_for_this_build`].
pub struct UpdateConfig {
    pub installed: Version,
    pub trusted_keys: Vec<[u8; 32]>,
    pub target: Target,
    /// Private download directory, e.g. `data/updates`.
    pub directory: PathBuf,
    releases_url: String,
    allow_loopback_http: bool,
}

impl UpdateConfig {
    #[cfg_attr(
        not(any(windows, target_os = "macos", target_os = "linux")),
        allow(dead_code)
    )]
    fn expected(&self) -> installer::Expected {
        installer::Expected {
            trusted_keys: self.trusted_keys.clone(),
            installed: self.installed.clone(),
            target: self.target.clone(),
            directory: self.directory.clone(),
        }
    }
}

/// The production source, or why this build has updates disabled.
pub fn source_for_this_build(installed: &str) -> Result<GitHubSource, DisabledReason> {
    production_config(installed).map(GitHubSource::new)
}

fn production_config(installed: &str) -> Result<UpdateConfig, DisabledReason> {
    if !is_packaged_build() {
        return Err(DisabledReason::DevelopmentBuild);
    }
    if PRODUCTION_KEYS.is_empty() {
        return Err(DisabledReason::NoTrustedKey);
    }
    let target = current_target().ok_or(DisabledReason::UnsupportedPlatform)?;
    let installed = Version::parse(installed).map_err(|_| DisabledReason::DevelopmentBuild)?;
    let directory = crate::data_dir()
        .map_err(|_| DisabledReason::NoDataDirectory)?
        .join("updates");
    Ok(UpdateConfig {
        installed,
        trusted_keys: PRODUCTION_KEYS.to_vec(),
        target,
        directory,
        releases_url: RELEASES_URL.into(),
        allow_loopback_http: false,
    })
}

/// The installer for this installation. An archive is updated by hand.
fn installer_for(config: &UpdateConfig) -> Option<Arc<dyn UpdateInstaller>> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if config.target.installation == VELOPACK_INSTALLATION {
        return Some(Arc::new(installer::VelopackInstaller {
            expected: config.expected(),
        }));
    }
    let _ = config;
    None
}

fn start_with(
    config: UpdateConfig,
    mode: UpdateMode,
    schedule: Schedule,
    runtime: &tokio::runtime::Handle,
) -> Updates {
    let installer = installer_for(&config);
    let updates = Updates::start(GitHubSource::new(config), mode, schedule, runtime);
    match installer {
        Some(installer) => updates.with_installer(installer),
        None => updates,
    }
}

/// Start the process-wide coordinator, or a disabled one with its reason.
/// Never blocks: the first check runs about 15 s later on `runtime`.
pub fn start(installed: &str, mode: UpdateMode, runtime: &tokio::runtime::Handle) -> Updates {
    match production_config(installed) {
        Ok(config) => start_with(config, mode, Schedule::default(), runtime),
        Err(reason) => Updates::disabled(reason),
    }
}

/// A verified release with a package for this target.
pub struct Offer {
    summary: UpdateSummary,
    manifest: Vec<u8>,
    signature: Vec<u8>,
    verified: Arc<VerifiedManifest>,
    package_url: String,
    /// The installer index; `None` for archives.
    index_url: Option<String>,
}

impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offer")
            .field("summary", &self.summary)
            .field("package_url", &self.package_url)
            .finish_non_exhaustive()
    }
}

pub struct GitHubSource {
    config: UpdateConfig,
    http: OnceLock<Result<client::Http, String>>,
}

impl GitHubSource {
    pub fn new(config: UpdateConfig) -> Self {
        Self {
            config,
            http: OnceLock::new(),
        }
    }

    /// Built on first use, so reading the system roots never delays start-up.
    fn http(&self) -> Result<&client::Http, UpdateError> {
        self.http
            .get_or_init(|| {
                client::Http::new(self.config.allow_loopback_http)
                    .map_err(|_| t::no_system_certificates().to_owned())
            })
            .as_ref()
            .map_err(|error| UpdateError::Network(error.clone()))
    }

    async fn fetch(&self, url: &str, limit: usize) -> Result<Vec<u8>, UpdateError> {
        let response = self
            .http()?
            .get(
                url,
                &[(
                    header::ACCEPT,
                    HeaderValue::from_static("application/octet-stream"),
                )],
            )
            .await?;
        if !response.status().is_success() {
            return Err(client::status_error(&response));
        }
        client::read_limited(response, limit).await
    }

    async fn check_release(&self) -> Result<Option<Offer>, UpdateError> {
        let response = self
            .http()?
            .get(
                &self.config.releases_url,
                &[
                    (
                        header::ACCEPT,
                        HeaderValue::from_static("application/vnd.github+json"),
                    ),
                    (
                        header::HeaderName::from_static("x-github-api-version"),
                        HeaderValue::from_static("2022-11-28"),
                    ),
                ],
            )
            .await?;
        if response.status() == http::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(client::status_error(&response));
        }
        let body = client::read_limited(response, RELEASE_LIMIT).await?;
        let release: Value = serde_json::from_slice(&body)
            .map_err(|_| UpdateError::Network(t::invalid_github_response().into()))?;
        let Some(release) = GitHubRelease::parse(&release) else {
            return Err(UpdateError::Network(t::invalid_github_response().into()));
        };
        // Skip what can never apply before downloading anything else.
        if release.draft || release.prerelease {
            return Ok(None);
        }
        let Some(version) = release
            .tag
            .strip_prefix('v')
            .and_then(|v| Version::parse(v).ok())
        else {
            return Ok(None);
        };
        if !version.pre.is_empty() || !version.cmp_precedence(&self.config.installed).is_gt() {
            return Ok(None);
        }
        if recovery::blocked(&self.config.directory, &version)
            .map_err(|error| UpdateError::Storage(error.kind().to_string()))?
        {
            return Ok(None);
        }
        let signature_name = format!("{MANIFEST_NAME}{SIGNATURE_SUFFIX}");
        let (Some(manifest_url), Some(signature_url)) =
            (release.asset(MANIFEST_NAME), release.asset(&signature_name))
        else {
            // A release published without the signing key is not an update.
            return Ok(None);
        };
        let manifest = self.fetch(&manifest_url.url, MANIFEST_LIMIT).await?;
        let signature = self.fetch(&signature_url.url, SIGNATURE_LIMIT).await?;
        let verified = match verify_manifest(
            &manifest,
            &signature,
            &self.config.trusted_keys,
            Release {
                tag: &release.tag,
                draft: release.draft,
                prerelease: release.prerelease,
            },
            &self.config.installed,
            &self.config.target,
        ) {
            Ok(verified) => verified,
            Err(VerifyError::NotNewer | VerifyError::Unstable | VerifyError::NoPackage) => {
                return Ok(None);
            }
            Err(error) => return Err(UpdateError::Verification(error.to_string())),
        };
        let package = verified.package();
        let asset = release
            .asset(package.name())
            .filter(|asset| asset.size == package.size())
            .ok_or_else(|| UpdateError::Verification(t::package_mismatch().into()))?;
        let index_url = match verified.index() {
            Some(index) => Some(
                release
                    .asset(index.name())
                    .filter(|asset| asset.size == index.size())
                    .ok_or_else(|| UpdateError::Verification(t::index_mismatch().into()))?
                    .url
                    .clone(),
            ),
            None => None,
        };
        let notes: String = release.body.chars().take(NOTES_LIMIT).collect();
        Ok(Some(Offer {
            summary: UpdateSummary {
                version: verified.version().to_string(),
                tag: release.tag.clone(),
                size: package.size(),
                notes,
            },
            package_url: asset.url.clone(),
            index_url,
            manifest,
            signature,
            verified: Arc::new(verified),
        }))
    }
}

struct GitHubAsset {
    name: String,
    url: String,
    size: u64,
}

struct GitHubRelease {
    tag: String,
    draft: bool,
    prerelease: bool,
    body: String,
    assets: Vec<GitHubAsset>,
}

impl GitHubRelease {
    fn parse(value: &Value) -> Option<Self> {
        let assets = value["assets"]
            .as_array()?
            .iter()
            .filter_map(|asset| {
                Some(GitHubAsset {
                    name: asset["name"].as_str()?.to_owned(),
                    url: asset["browser_download_url"].as_str()?.to_owned(),
                    size: asset["size"].as_u64()?,
                })
            })
            .collect();
        Some(Self {
            tag: value["tag_name"].as_str()?.to_owned(),
            draft: value["draft"].as_bool()?,
            prerelease: value["prerelease"].as_bool()?,
            body: value["body"].as_str().unwrap_or_default().to_owned(),
            assets,
        })
    }

    fn asset(&self, name: &str) -> Option<&GitHubAsset> {
        let mut matches = self.assets.iter().filter(|asset| asset.name == name);
        // GitHub names are unique. Anything else is ambiguous.
        let asset = matches.next()?;
        matches.next().is_none().then_some(asset)
    }
}

impl UpdateSource for GitHubSource {
    type Offer = Offer;

    fn check(&self) -> BoxFuture<'_, Result<Option<Offer>, UpdateError>> {
        Box::pin(self.check_release())
    }

    fn summary(&self, offer: &Offer) -> UpdateSummary {
        offer.summary.clone()
    }

    fn download<'a>(
        &'a self,
        offer: &'a Offer,
        events: &'a (dyn Fn(DownloadEvent) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf, UpdateError>> {
        Box::pin(async move {
            if self.config.target.installation == VELOPACK_INSTALLATION
                && !self.config.allow_loopback_http
            {
                recovery::cache_previous(&self.config).await?;
            }
            let http = self.http()?;
            download::package(http, &self.config.directory, offer, events).await
        })
    }
}
