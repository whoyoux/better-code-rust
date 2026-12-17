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
        Monitor,
        Copy,
        X,
        Clock3,
        CircleCheck,
        Circle,
        ShieldCheck,
        ChevronDown,
        ChevronRight,
        Brain,
        Search,
        Archive,
        Settings,
        ArrowLeft,
        RefreshCw,
        Download,
        LogIn,
        LogOut,
        SquareTerminal,
        ExternalLink,
        LoaderCircle,
        Info,
        CircleAlert,
        Ban,
        FileText,
        FilePen,
        FileDiff,
        Trash,
        ArrowRight,
        Globe,
        Wrench,
        FolderTree,
        Folder,
        FolderOpen,
        File,
        GitBranch,
        GitBranchPlus,
        Image,
        Paperclip,
        Pencil,
        Pin,
        ChevronUp,
        Bot,
        Maximize2,
        CornerLeftUp,
        Smartphone,
        Tablet,
        House,
        Camera,
        RotateCcwSquare,
        Power,
        ListTree
    ]
);

/// Model vendor logos; see `logos/SOURCES.md`.
const MODEL_LOGOS: [(&str, &[u8]); 17] = [
    (
        "logos/models/alibaba.svg",
        include_bytes!("logos/models/alibaba.svg"),
    ),
    (
        "logos/models/cohere.svg",
        include_bytes!("logos/models/cohere.svg"),
    ),
    (
        "logos/models/deepseek.svg",
        include_bytes!("logos/models/deepseek.svg"),
    ),
    (
        "logos/models/google.svg",
        include_bytes!("logos/models/google.svg"),
    ),
    (
        "logos/models/llama.svg",
        include_bytes!("logos/models/llama.svg"),
    ),
    (
        "logos/models/minimax.svg",
        include_bytes!("logos/models/minimax.svg"),
    ),
    (
        "logos/models/mistral.svg",
        include_bytes!("logos/models/mistral.svg"),
    ),
    (
        "logos/models/moonshotai.svg",
        include_bytes!("logos/models/moonshotai.svg"),
    ),
    (
        "logos/models/nova.svg",
        include_bytes!("logos/models/nova.svg"),
    ),
    (
        "logos/models/nvidia.svg",
        include_bytes!("logos/models/nvidia.svg"),
    ),
    (
        "logos/models/openai.svg",
        include_bytes!("logos/models/openai.svg"),
    ),
    (
        "logos/models/openrouter.svg",
        include_bytes!("logos/models/openrouter.svg"),
    ),
    (
        "logos/models/perplexity.svg",
        include_bytes!("logos/models/perplexity.svg"),
    ),
    (
        "logos/models/tencent.svg",
        include_bytes!("logos/models/tencent.svg"),
    ),
    (
        "logos/models/xai.svg",
        include_bytes!("logos/models/xai.svg"),
    ),
    (
        "logos/models/xiaomi.svg",
        include_bytes!("logos/models/xiaomi.svg"),
    ),
    (
        "logos/models/zai.svg",
        include_bytes!("logos/models/zai.svg"),
    ),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let embedded: Option<&'static [u8]> = match path {
            "logos/claude.svg" => Some(include_bytes!("logos/claude.svg")),
            "logos/openai.svg" => Some(include_bytes!("logos/openai.svg")),
            "logos/kilo.svg" => Some(include_bytes!("logos/kilo.svg")),
            _ => MODEL_LOGOS
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, bytes)| *bytes),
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
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::Assets;
    use gpui_kit::AssetSource as _;

    /// An icon that is not embedded leaves an empty place and no error.
    #[test]
    fn every_icon_used_here_is_embedded() {
        let sources = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap();
        let mut missing = std::collections::BTreeSet::new();
        for source in sources {
            let path = source.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            for rest in text.split("Glyph::").skip(1) {
                let name: String = rest
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                // `FolderOpen` is `icons/folder-open.svg`, `Clock3` is `clock-3`.
                let mut file = String::new();
                for c in name.chars() {
                    if !file.is_empty() && !c.is_ascii_lowercase() {
                        file.push('-');
                    }
                    file.push(c.to_ascii_lowercase());
                }
                let path = format!("icons/{file}.svg");
                if !name.is_empty() && !matches!(Assets.load(&path), Ok(Some(_))) {
                    missing.insert(name);
                }
            }
        }
        assert!(missing.is_empty(), "not embedded: {missing:?}");
    }
}
