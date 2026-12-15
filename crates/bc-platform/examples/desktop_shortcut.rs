//! What Settings → General does with the desktop shortcut, for
//! `scripts/tests/desktop-shortcut.ps1`: `desktop_shortcut add|remove|state`.
use bc_platform::desktop_shortcut::DesktopShortcut;

fn main() -> anyhow::Result<()> {
    let shortcut = DesktopShortcut::of_user()
        .ok_or_else(|| anyhow::anyhow!("the desktop folder is unknown"))?;
    match std::env::args().nth(1).as_deref() {
        Some("add") => shortcut.add()?,
        Some("remove") => shortcut.remove()?,
        Some("state") => {}
        _ => anyhow::bail!("desktop_shortcut add|remove|state"),
    }
    println!("{}", shortcut.exists());
    Ok(())
}
