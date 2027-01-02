use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use gpui_kit_assets::{Assets as ComponentIcons, icon_assets};

icon_assets!(
    AppIcons,
    [
        AArrowDown,
        AArrowUp,
        ArrowDown,
        ArrowUp,
        Bookmark,
        Book,
        BookDown,
        BookOpen,
        BookOpenText,
        BookPlus,
        Box,
        Brain,
        CalendarDays,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        CircleStop,
        Coins,
        Download,
        Ellipsis,
        ExternalLink,
        Eye,
        EyeOff,
        Feather,
        FileText,
        FolderOpen,
        Fullscreen,
        GalleryVertical,
        Glasses,
        Globe,
        Heart,
        Image,
        Infinity,
        Key,
        Library,
        Link,
        ListOrdered,
        MapPin,
        MessagesSquare,
        Palette,
        PanelLeft,
        PanelRight,
        Paperclip,
        Pencil,
        PencilLine,
        Pin,
        PinOff,
        Plus,
        Printer,
        Redo2,
        RefreshCw,
        Scroll,
        Search,
        Settings,
        Sparkles,
        SquarePen,
        Star,
        StickyNote,
        Trash,
        Type,
        Undo2,
        User,
        Users,
        WandSparkles,
        X
    ]
);

/// Icons of the application, then those the component library needs.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match AppIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => ComponentIcons.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = AppIcons.list(path)?;
        icons.extend(ComponentIcons.list(path)?);
        Ok(icons)
    }
}
