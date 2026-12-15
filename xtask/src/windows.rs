//! DSK-03k: packaged programs must start on Windows without the Visual C++
//! Redistributable.
use anyhow::{Context, Result, ensure};
use object::{LittleEndian as LE, read::pe::PeFile64};
use std::{fs, path::Path};

/// DLLs loaded at start and on first use, in lower case.
fn imports(program: &[u8]) -> Result<Vec<String>> {
    let pe = PeFile64::parse(program)?;
    let mut names = Vec::new();
    if let Some(table) = pe.import_table()? {
        let mut entries = table.descriptors()?;
        while let Some(entry) = entries.next()? {
            names.push(table.name(entry.name.get(LE))?);
        }
    }
    if let Some(table) = pe.delay_load_import_table()? {
        let mut entries = table.descriptors()?;
        while let Some(entry) = entries.next()? {
            names.push(table.name(entry.dll_name_rva.get(LE))?);
        }
    }
    let mut names: Vec<_> = names
        .into_iter()
        .map(|name| String::from_utf8_lossy(name).to_ascii_lowercase())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Build machines have these in System32, so looking there proves nothing.
/// `msvcrt.dll` and `msvcp_win.dll` do belong to Windows.
fn redistributable(dll: &str) -> bool {
    [
        "vcruntime",
        "msvcp1",
        "msvcr1",
        "concrt",
        "vccorlib",
        "vcomp",
        "mfc1",
        "atl1",
        "ucrtbased",
    ]
    .iter()
    .any(|prefix| dll.starts_with(prefix))
}

pub fn check_imports(program: &Path) -> Result<()> {
    let name = program.display();
    let names = imports(&fs::read(program)?).with_context(|| format!("Read imports of {name}"))?;
    println!("{name} imports: {}", names.join(", "));
    let extra: Vec<_> = names.iter().filter(|dll| redistributable(dll)).collect();
    ensure!(
        !names.is_empty() && extra.is_empty(),
        "{name} needs the Visual C++ Redistributable: {extra:?}. Is RUSTFLAGS set?"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_redistributable_runtimes_are_refused() {
        for dll in [
            "vcruntime140.dll",
            "vcruntime140_1.dll",
            "msvcp140.dll",
            "msvcr120.dll",
            "ucrtbased.dll",
        ] {
            assert!(redistributable(dll), "{dll}");
        }
        for dll in [
            "kernel32.dll",
            "msvcrt.dll",
            "msvcp_win.dll",
            "ucrtbase.dll",
            "api-ms-win-crt-heap-l1-1-0.dll",
            "d3dcompiler_47.dll",
        ] {
            assert!(!redistributable(dll), "{dll}");
        }
        assert!(imports(b"not a program").is_err());
    }

    /// This test is linked with the same settings as the application.
    #[cfg(windows)]
    #[test]
    fn programs_built_here_need_no_redistributable() {
        let program = std::env::current_exe().unwrap();
        let names = imports(&fs::read(&program).unwrap()).unwrap();
        assert!(names.contains(&"kernel32.dll".to_owned()), "{names:?}");
        check_imports(&program).unwrap();
    }
}
