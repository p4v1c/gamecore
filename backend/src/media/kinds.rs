//! The names of the pictures, clips and papers of a game. They are file names on the players' disks, keys of the
//! API and words of the themes: none may change. Spec 03 §3.2, §3.6.

/// Type at ScreenScraper, our name, category, kind.
const SCREENSCRAPER: [(&str, &str, &str, &str); 54] = [
    ("box-2D", "box-front", "box", "image"),
    ("box-2D-back", "box-back", "box", "image"),
    ("box-2D-side", "box-spine", "box", "image"),
    ("box-3D", "box-3d", "box", "image"),
    ("box-texture", "box-texture", "box", "image"),
    ("box-scan", "box-scan", "box", "image"),
    ("support-2D", "cart-front", "cart", "image"),
    ("support-texture", "cart-texture", "cart", "image"),
    ("support-scan", "cart-scan", "cart", "image"),
    ("wheel", "clear-logo", "logo", "image"),
    ("wheel-hd", "clear-logo-hd", "logo", "image"),
    ("wheel-carbon", "clear-logo-carbon", "logo", "image"),
    ("wheel-steel", "clear-logo-steel", "logo", "image"),
    ("wheel-tarcisios", "clear-logo-tarcisio", "logo", "image"),
    ("ss", "screenshot-gameplay", "screenshot", "image"),
    ("sstitle", "screenshot-game-title", "screenshot", "image"),
    ("mixrbv1", "mix-rbv1", "mix", "image"),
    ("mixrbv2", "mix-rbv2", "mix", "image"),
    ("marquee", "arcade-marquee", "marquee", "image"),
    ("screenmarquee", "screen-marquee", "marquee", "image"),
    ("screenmarqueesmall", "screen-marquee-small", "marquee", "image"),
    ("fanart", "fanart-background", "artwork", "image"),
    ("background", "background", "artwork", "image"),
    ("steamgrid", "square", "artwork", "image"),
    ("figurine", "figurine", "artwork", "image"),
    ("flyer", "flyer", "artwork", "image"),
    ("maps", "maps", "artwork", "image"),
    ("bezel-16-9", "bezel", "bezel", "image"),
    ("bezel-16-9-v", "bezel-16-9-vertical", "bezel", "image"),
    ("bezel-16-9-cocktail", "bezel-16-9-cocktail", "bezel", "image"),
    ("bezel-4-3", "bezel-4-3", "bezel", "image"),
    ("bezel-4-3-v", "bezel-4-3-vertical", "bezel", "image"),
    ("bezel-4-3-cocktail", "bezel-4-3-cocktail", "bezel", "image"),
    ("overlay", "overlay", "bezel", "image"),
    ("pictoliste", "icon-list", "icon", "image"),
    ("pictocouleur", "icon-color", "icon", "image"),
    ("pictomonochrome", "icon-mono", "icon", "image"),
    ("video", "video", "video", "video"),
    ("video-normalized", "video-normalized", "video", "video"),
    ("manuel", "manual", "document", "document"),
    ("themehs", "theme", "theme", "archive"),
    ("themehb", "theme-hyperbat", "theme", "archive"),
    ("ssdmd", "pinball-dmd", "pinball", "image"),
    ("sstable", "pinball-table", "pinball", "image"),
    ("sstopper", "pinball-topper", "pinball", "image"),
    ("ssfronton1-1", "pinball-backglass-1-1", "pinball", "image"),
    ("ssfronton4-3", "pinball-backglass-4-3", "pinball", "image"),
    ("ssfronton16-9", "pinball-backglass-16-9", "pinball", "image"),
    ("videodmd", "pinball-dmd-video", "pinball", "video"),
    ("videotable", "pinball-table-video", "pinball", "video"),
    ("videotable4k", "pinball-table-video-4k", "pinball", "video"),
    ("videotopper", "pinball-topper-video", "pinball", "video"),
    ("videofronton4-3", "pinball-backglass-video-4-3", "pinball", "video"),
    ("videofronton16-9", "pinball-backglass-video-16-9", "pinball", "video"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    pub slug: String,
    pub category: &'static str,
    pub kind: &'static str,
}

/// A type nobody has listed yet still gets a stable name.
pub fn of_screenscraper(type_: &str) -> Kind {
    if let Some((_, slug, category, kind)) = SCREENSCRAPER.iter().find(|(known, ..)| *known == type_) {
        return Kind { slug: (*slug).to_owned(), category, kind };
    }
    let slug = slug_of(type_);
    let slug = if slug.is_empty() { "unknown".to_owned() } else { slug };
    Kind { slug, category: "unknown", kind: "image" }
}

/// The dump of LaunchBox holds pictures only, and its names say what they are.
pub fn of_launchbox(type_: &str) -> Kind {
    let slug = slug_of(type_);
    let category = category_of_launchbox(&slug);
    Kind { slug, category, kind: "image" }
}

/// Category and kind of a name written before both were kept.
pub fn described(slug: &str) -> (&'static str, &'static str) {
    let known = SCREENSCRAPER.iter().find(|(_, known, ..)| *known == slug);
    known.map_or_else(|| (category_of_launchbox(slug), "image"), |(_, _, category, kind)| (category, kind))
}

fn category_of_launchbox(slug: &str) -> &'static str {
    const RULES: [(&str, &str); 8] = [
        ("arcade-marquee", "marquee"),
        ("arcade-", "arcade"),
        ("clear-logo", "logo"),
        ("screenshot", "screenshot"),
        ("icon", "icon"),
        ("box", "box"),
        ("cart", "cart"),
        ("disc", "cart"),
    ];
    RULES.iter().find(|(part, _)| slug.contains(part)).map_or("artwork", |(_, category)| category)
}

fn slug_of(type_: &str) -> String {
    let type_ = type_.to_lowercase();
    let words = type_.split(|letter: char| !matches!(letter, 'a'..='z' | '0'..='9'));
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
}

/// It comes from an address and becomes a file name: `box-front`, never a path.
pub fn is_slug(text: &str) -> bool {
    text.split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_has_its_name_known_or_not() {
        for (type_, slug, category, kind) in [
            ("ss", "screenshot-gameplay", "screenshot", "image"),
            ("support-2D", "cart-front", "cart", "image"),
            ("manuel", "manual", "document", "document"),
            ("Screenshot Titre/2", "screenshot-titre-2", "unknown", "image"),
            ("//", "unknown", "unknown", "image"),
        ] {
            let wanted = Kind { slug: slug.into(), category, kind };
            assert_eq!(of_screenscraper(type_), wanted, "{type_}");
        }
        for (type_, slug, category) in [
            ("Box - Front", "box-front", "box"),
            ("Screenshot - Gameplay", "screenshot-gameplay", "screenshot"),
            ("Arcade - Marquee", "arcade-marquee", "marquee"),
            ("Cart - 3D", "cart-3d", "cart"),
            ("Fanart - Background", "fanart-background", "artwork"),
        ] {
            assert_eq!(of_launchbox(type_), Kind { slug: slug.into(), category, kind: "image" }, "{type_}");
        }
        assert_eq!(described("video"), ("video", "video"));
        assert_eq!(described("cart-3d"), ("cart", "image"));
    }

    // spec 03 R19
    #[test]
    fn a_path_is_no_slug() {
        assert!(is_slug("box-front") && is_slug("screenshot-gameplay-2"));
        for bad in ["", "..", "../x", "a/b", "box-", "-box", "Box", "box front", "box.png"] {
            assert!(!is_slug(bad), "{bad:?}");
        }
    }
}
