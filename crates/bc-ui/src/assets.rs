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
        let embedded: Option<&'static [u8]> = match path {
            "brand.svg" => Some(include_bytes!("brand.svg")),
            "logos/claude.svg" => Some(include_bytes!("logos/claude.svg")),
            "logos/openai.svg" => Some(include_bytes!("logos/openai.svg")),
            "logos/kilo.svg" => Some(include_bytes!("logos/kilo.svg")),
            _ => None,
        };
        if let Some(bytes) = embedded {
            return Ok(Some(Cow::Borrowed(bytes)));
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
