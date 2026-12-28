use serde::{Deserialize, Serialize};

/// The cursor states Windows lets a user assign, in the order used by cursor scheme strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CursorRole {
    Arrow,
    Help,
    AppStarting,
    Wait,
    Crosshair,
    Text,
    Handwriting,
    Unavailable,
    SizeNs,
    SizeWe,
    SizeNwse,
    SizeNesw,
    Move,
    UpArrow,
    Link,
    Pin,
    Person,
}

impl CursorRole {
    pub const ALL: [CursorRole; 17] = {
        use CursorRole::*;
        [
            Arrow,
            Help,
            AppStarting,
            Wait,
            Crosshair,
            Text,
            Handwriting,
            Unavailable,
            SizeNs,
            SizeWe,
            SizeNwse,
            SizeNesw,
            Move,
            UpArrow,
            Link,
            Pin,
            Person,
        ]
    };

    /// Name used by the Windows mouse settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::Arrow => "Normal select",
            Self::Help => "Help select",
            Self::AppStarting => "Working in background",
            Self::Wait => "Busy",
            Self::Crosshair => "Precision select",
            Self::Text => "Text select",
            Self::Handwriting => "Handwriting",
            Self::Unavailable => "Unavailable",
            Self::SizeNs => "Vertical resize",
            Self::SizeWe => "Horizontal resize",
            Self::SizeNwse => "Diagonal resize 1",
            Self::SizeNesw => "Diagonal resize 2",
            Self::Move => "Move",
            Self::UpArrow => "Alternate select",
            Self::Link => "Link select",
            Self::Pin => "Location select",
            Self::Person => "Person select",
        }
    }

    /// Value name below `HKCU\Control Panel\Cursors`.
    pub fn registry_name(self) -> &'static str {
        match self {
            Self::Arrow => "Arrow",
            Self::Help => "Help",
            Self::AppStarting => "AppStarting",
            Self::Wait => "Wait",
            Self::Crosshair => "Crosshair",
            Self::Text => "IBeam",
            Self::Handwriting => "NWPen",
            Self::Unavailable => "No",
            Self::SizeNs => "SizeNS",
            Self::SizeWe => "SizeWE",
            Self::SizeNwse => "SizeNWSE",
            Self::SizeNesw => "SizeNESW",
            Self::Move => "SizeAll",
            Self::UpArrow => "UpArrow",
            Self::Link => "Hand",
            Self::Pin => "Pin",
            Self::Person => "Person",
        }
    }

    /// The `OCR_*` / `IDC_*` identifier of the shared system cursor.
    pub fn system_id(self) -> u32 {
        match self {
            Self::Arrow => 32512,
            Self::Text => 32513,
            Self::Wait => 32514,
            Self::Crosshair => 32515,
            Self::UpArrow => 32516,
            Self::Handwriting => 32631,
            Self::SizeNwse => 32642,
            Self::SizeNesw => 32643,
            Self::SizeWe => 32644,
            Self::SizeNs => 32645,
            Self::Move => 32646,
            Self::Unavailable => 32648,
            Self::Link => 32649,
            Self::AppStarting => 32650,
            Self::Help => 32651,
            Self::Pin => 32671,
            Self::Person => 32672,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Guesses the role from a file name such as `Link Select.ani` or `aero_link.cur`.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let stem = name.rsplit(['/', '\\']).next()?.rsplit_once('.').map_or(name, |(s, _)| s);
        let key: String = stem.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        // Ordered from specific to generic, because "vertical" would otherwise match inside others.
        const RULES: [(CursorRole, &[&str]); 17] = [
            (CursorRole::SizeNwse, &["nwse", "diagonalresize1", "diagonal1", "dgn1", "diag1", "sizenwse"]),
            (CursorRole::SizeNesw, &["nesw", "diagonalresize2", "diagonal2", "dgn2", "diag2"]),
            (CursorRole::SizeNs, &["vertical", "sizens", "aerons", "vert", "sizever"]),
            (CursorRole::SizeWe, &["horizontal", "sizewe", "aeroew", "horz", "horiz", "sizehor"]),
            (CursorRole::AppStarting, &["working", "appstarting", "background", "work"]),
            (CursorRole::Wait, &["busy", "wait", "loading"]),
            (CursorRole::Help, &["help", "question"]),
            (CursorRole::Crosshair, &["precision", "cross"]),
            (CursorRole::Text, &["text", "ibeam", "beam"]),
            (CursorRole::Handwriting, &["handwriting", "pen", "nwpen"]),
            (CursorRole::Unavailable, &["unavail", "notallowed", "forbidden", "no"]),
            (CursorRole::Move, &["move", "sizeall"]),
            (CursorRole::UpArrow, &["alternate", "uparrow", "aeroup", "alt"]),
            (CursorRole::Link, &["link", "hand"]),
            (CursorRole::Pin, &["location", "pin"]),
            (CursorRole::Person, &["person"]),
            (CursorRole::Arrow, &["normal", "arrow", "pointer", "default", "cursor"]),
        ];
        RULES
            .iter()
            // "no" is only safe as a whole name: it is also the start of "normal".
            .find(|(_, words)| words.iter().any(|w| if *w == "no" { key == "no" } else { key.contains(w) }))
            .map(|(role, _)| *role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_file_names() {
        for (name, role) in [
            ("Normal Select.cur", CursorRole::Arrow),
            ("aero_link.cur", CursorRole::Link),
            ("aero_ns.cur", CursorRole::SizeNs),
            ("pack/Diagonal Resize 2.ani", CursorRole::SizeNesw),
            ("Working in Background.ani", CursorRole::AppStarting),
            ("handwriting.cur", CursorRole::Handwriting),
            ("No.cur", CursorRole::Unavailable),
            ("Alternate Select.cur", CursorRole::UpArrow),
        ] {
            assert_eq!(CursorRole::from_file_name(name), Some(role), "{name}");
        }
        assert_eq!(CursorRole::from_file_name("readme.cur"), None);
    }

    #[test]
    fn indices_follow_scheme_order() {
        for (i, role) in CursorRole::ALL.iter().enumerate() {
            assert_eq!(role.index(), i);
        }
    }
}
