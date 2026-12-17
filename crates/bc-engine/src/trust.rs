//! Folders the user trusts (THR-01b). In any other one files can be read and
//! edited, but nothing runs: no agent, terminal, language server or Git. Each
//! of them can start a program or use a setting found in the folder.
use crate::{BoxFuture, Change, EngineHandle};
use anyhow::{Result, bail};
use bc_i18n::engine as t;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
};

/// Only the very folder counts: trust in a home folder must not cover what is
/// later unpacked somewhere in it.
#[derive(Clone, Default)]
pub(crate) struct Trusted(Arc<RwLock<HashSet<PathBuf>>>);

impl Trusted {
    pub(crate) fn add(&self, folder: PathBuf) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        known.insert(folder);
    }

    pub(crate) fn has(&self, folder: &Path) -> bool {
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner);
        known.contains(folder)
    }

    pub(crate) fn check(&self, folder: &Path) -> Result<()> {
        if !self.has(folder) {
            bail!(t::folder_not_trusted());
        }
        Ok(())
    }
}

impl EngineHandle {
    /// Folders trusted before, as the store has them.
    pub fn with_trusted(self, folders: Vec<PathBuf>) -> Self {
        for folder in folders {
            self.trusted.add(folder);
        }
        self
    }

    pub fn trusted(&self, folder: &Path) -> bool {
        self.trusted.has(folder)
    }

    /// Works at once; the result says whether the next start will know it too.
    pub fn trust(&self, folder: PathBuf) -> BoxFuture<'static, Result<()>> {
        self.trusted.add(folder.clone());
        self.on_runtime(self.store.commit(vec![Change::TrustFolder(folder)]))
    }
}
