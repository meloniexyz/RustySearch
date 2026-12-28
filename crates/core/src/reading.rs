//! Reading mode: the article of a page, without everything around it. A script does the work inside the
//! page, so both engines share it, and a page that nobody reads this way never runs it.

use egui::Color32;

use crate::store::Theme;
use crate::theme::Palette;

/// Finds the article. Made by Mozilla for Firefox, and kept here unchanged from version 0.6.0.
const READABILITY: &str = include_str!("reading/Readability.js");
const READING: &str = include_str!("reading/reading.js");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Close,
    /// Use other colours, if the article is open.
    Recolor,
}

/// What the script says is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Article,
    Page,
    /// The page, because it has no article.
    NoArticle,
}

impl Shown {
    pub fn from_answer(answer: &str) -> Option<Self> {
        Some(match answer {
            "on" => Self::Article,
            "off" => Self::Page,
            "none" => Self::NoArticle,
            _ => return None,
        })
    }
}

/// A script to run in the page. Its value is an answer for [`Shown::from_answer`].
pub fn script(command: Command, theme: Theme, palette: &Palette) -> String {
    let command = match command {
        Command::Toggle => "toggle",
        Command::Close => "close",
        Command::Recolor => "recolor",
    };
    let colors = serde_json::json!({
        "scheme": match theme {
            Theme::Dark => "dark",
            Theme::Light => "light",
        },
        "background": css(palette.background),
        "surface": css(palette.control),
        "text": css(palette.text),
        "muted": css(palette.muted),
        "accent": css(palette.accent),
    });
    let readability = if command == "toggle" { READABILITY } else { "" };
    // Some pages have a `module` of their own, which must not get this one.
    format!(
        "({})(\"{command}\", {colors}, () => {{ let module;\n{readability}\nreturn Readability; }})",
        READING.trim_end()
    )
}

fn css(color: Color32) -> String {
    let [red, green, blue, _] = color.to_array();
    format!("rgb({red} {green} {blue})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Accent;

    #[test]
    fn only_opening_an_article_needs_the_whole_script() {
        let palette = Palette::of(Theme::Dark, Accent::Blue);
        let toggle = script(Command::Toggle, Theme::Dark, &palette);
        assert!(toggle.contains(READABILITY));
        assert!(toggle.contains(r#""background":"rgb(12 12 12)""#));
        assert!(script(Command::Close, Theme::Dark, &palette).len() < 10_000);
    }

    #[test]
    fn answers_are_understood() {
        assert_eq!(Shown::from_answer("on"), Some(Shown::Article));
        assert_eq!(Shown::from_answer("none"), Some(Shown::NoArticle));
        assert_eq!(Shown::from_answer("null"), None);
    }
}
