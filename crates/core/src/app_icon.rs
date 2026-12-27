//! The icons RustySearch can wear. The drawings are in `assets/icons`, and the number in front of each
//! name is its number among the program's resources.

use egui::{Context, Id, TextureHandle, TextureId, TextureOptions};
use serde::{Deserialize, Serialize};

use crate::favicons;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppIcon {
    #[default]
    CatFace,
    RustyCat,
    Dunes,
    DuneCat,
    CatAndSun,
    SleepingCat,
    NightDunes,
}

impl AppIcon {
    pub const ALL: [Self; 7] = [
        Self::CatFace,
        Self::RustyCat,
        Self::Dunes,
        Self::DuneCat,
        Self::CatAndSun,
        Self::SleepingCat,
        Self::NightDunes,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::CatFace => "Cat face",
            Self::RustyCat => "Rusty cat",
            Self::Dunes => "Dunes",
            Self::DuneCat => "Dune cat",
            Self::CatAndSun => "Cat and sun",
            Self::SleepingCat => "Sleeping cat",
            Self::NightDunes => "Night dunes",
        }
    }

    /// The number of the icon in both programs, which their build scripts take from the file names.
    pub fn resource(self) -> u16 {
        match self {
            Self::CatFace => 1,
            Self::RustyCat => 2,
            Self::Dunes => 3,
            Self::DuneCat => 4,
            Self::CatAndSun => 5,
            Self::SleepingCat => 6,
            Self::NightDunes => 7,
        }
    }

    fn picture(self) -> &'static [u8] {
        match self {
            Self::CatFace => include_bytes!("../../../assets/icons/1-cat-face.png"),
            Self::RustyCat => include_bytes!("../../../assets/icons/2-rusty-cat.png"),
            Self::Dunes => include_bytes!("../../../assets/icons/3-dunes.png"),
            Self::DuneCat => include_bytes!("../../../assets/icons/4-dune-cat.png"),
            Self::CatAndSun => include_bytes!("../../../assets/icons/5-cat-and-sun.png"),
            Self::SleepingCat => include_bytes!("../../../assets/icons/6-sleeping-cat.png"),
            Self::NightDunes => include_bytes!("../../../assets/icons/7-night-dunes.png"),
        }
    }

    /// The icon for the interface, `points` wide. It is only read once somebody looks at it.
    pub fn texture(self, context: &Context, points: f32) -> Option<TextureId> {
        let size = (points * context.pixels_per_point()).round() as usize;
        let id = Id::new(("app icon", self, size));
        if let Some(known) = context.data(|data| data.get_temp::<TextureHandle>(id)) {
            return Some(known.id());
        }
        let image = favicons::decode(self.picture(), size)
            .inspect_err(|error| log::error!("could not read the icon {}: {error}", self.name()))
            .ok()?;
        let texture = context.load_texture(self.name(), image, TextureOptions::LINEAR);
        let shown = texture.id();
        context.data_mut(|data| data.insert_temp(id, texture));
        Some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_its_picture_and_its_file() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons");
        for (index, icon) in AppIcon::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(icon.resource()), index + 1);
            assert_eq!(favicons::decode(icon.picture(), 44).unwrap().size, [44, 44]);
            let name = icon.name().to_lowercase().replace(' ', "-");
            let file = format!("{folder}/{}-{name}.ico", icon.resource());
            assert!(std::path::Path::new(&file).is_file(), "{file} is missing");
        }
    }
}
