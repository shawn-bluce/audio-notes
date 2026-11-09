//! Extra Lucide icons (ISC license, `assets/icons/LICENSE-LUCIDE`) on top of
//! gpui-kit's default set, without embedding the whole catalog.

use std::borrow::Cow;

use gpui_kit::assets::IconNamed;
use gpui_kit::*;

macro_rules! extra_icons {
    ($($name:ident => $file:literal,)*) => {
        #[derive(Clone, Copy)]
        pub enum AppIcon { $($name,)* }

        impl IconNamed for AppIcon {
            fn path(self) -> SharedString {
                match self { $(AppIcon::$name => concat!("icons/", $file).into(),)* }
            }
        }

        const EXTRA: &[(&str, &[u8])] = &[
            $((concat!("icons/", $file), include_bytes!(concat!("../../assets/icons/", $file))),)*
        ];
    };
}

extra_icons! {
    Waveform => "audio-waveform.svg",
    Sparkles => "sparkles.svg",
    Share => "share.svg",
    Pencil => "pencil.svg",
    Tag => "tag.svg",
    BookText => "book-open-text.svg",
    Trash => "trash.svg",
    Lightbulb => "lightbulb.svg",
}

/// gpui-kit's default assets plus [`AppIcon`]s.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = EXTRA.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(
            EXTRA
                .iter()
                .filter(|(p, _)| p.starts_with(path))
                .map(|(p, _)| SharedString::from(*p)),
        );
        Ok(all)
    }
}
