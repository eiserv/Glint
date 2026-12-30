//! Recognizes games by what is known about their window. Reading more, for example the modules of
//! the process, would alarm the cheat protection of some games.

/// Window classes of engines and libraries that hardly anything but games uses.
const CLASSES: [&str; 12] = [
    "UnityWndClass",
    "UnrealWindow",
    "LaunchUnrealUWindowsClient",
    "SDL_app",
    "GLFW30",
    "LWJGL",
    "Valve001",
    "CryENGINE",
    "Engine", // Godot
    "YYGameMakerYY",
    "grcWindow", // Rockstar
    "Frostbite",
];

/// Whether a full screen window most likely belongs to a game. `path` is the one of its program.
pub fn is_likely(path: &str, class: &str) -> bool {
    // Steam, and folders such as "Epic Games", "XboxGames" or simply "Games".
    let library = |folder: &str| folder == "steamapps" || folder.ends_with("games");
    let path = path.to_lowercase();
    let folders = path.rsplit_once('\\').map_or("", |(folders, _)| folders);
    CLASSES.contains(&class) || folders.split('\\').any(library)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_and_engines_are_recognized() {
        for path in [
            r"D:\SteamLibrary\steamapps\common\TPH\TPH.exe",
            r"C:\Program Files\Epic Games\Sifu\Sifu.exe",
            r"C:\XboxGames\Forza\Content\Forza.exe",
            r"D:\games\skate\skate.exe",
        ] {
            assert!(is_likely(path, "Other"), "{path}");
        }
        assert!(is_likely(r"C:\Tools\javaw.exe", "GLFW30"));
        assert!(is_likely("", "UnityWndClass"));
        for path in [r"C:\Program Files\VideoLAN\VLC\vlc.exe", r"C:\Tools\games.exe", "games", ""] {
            assert!(!is_likely(path, "Chrome_WidgetWin_1"), "{path}");
        }
    }
}
