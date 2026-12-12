use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    Icons,
    [
        SquarePen,
        MessageSquare,
        ArrowUp,
        Square,
        Sun,
        Moon,
        Copy,
        X,
        Clock3,
        CircleCheck,
        Circle,
        ShieldCheck
    ]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "brand.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("brand.svg"))));
        }
        if let Some(bytes) = Icons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = gpui_kit::assets::Assets.list(path)?;
        items.extend(Icons.list(path)?);
        if path.is_empty() {
            items.push("brand.svg".into());
        }
        Ok(items)
    }
}
