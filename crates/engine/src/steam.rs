use std::path::Path;

// What Steam installs beside the games, or sells to use along with them.
const TOOLS: [&str; 6] = [
    "steamworks shared",
    "steamvr",
    "wallpaper_engine",
    "obs studio",
    "soundpad",
    "lossless scaling",
];

pub(crate) fn is_game(exe: &Path) -> bool {
    let folders = exe.parent().into_iter().flat_map(Path::components);
    let folders: Vec<_> = folders
        .map(|folder| folder.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    folders.windows(3).any(|found| {
        found[0] == "steamapps" && found[1] == "common" && !TOOLS.contains(&found[2].as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_the_folder_of_a_steam_game_is_a_game() {
        for exe in [
            r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe",
            r"D:\SteamLibrary\SteamApps\Common\Celeste\Celeste.exe",
            r"\\?\E:\Jeux\steamapps\common\Été\Game.exe",
        ] {
            assert!(is_game(Path::new(exe)), "{exe}");
        }
    }

    #[test]
    fn steam_itself_its_tools_and_other_folders_are_not_games() {
        for exe in [
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\SteamVR\bin\win64\vrmonitor.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\Steamworks Shared\setup.exe",
            r"D:\SteamLibrary\steamapps\common\OBS Studio\bin\64bit\obs64.exe",
            r"D:\SteamLibrary\steamapps\common\Soundpad\Soundpad.exe",
            r"D:\SteamLibrary\steamapps\common\Lossless Scaling\LosslessScaling.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\loose.exe",
            r"C:\Program Files (x86)\Steam\steamapps\workshop\content\Tool\tool.exe",
            r"D:\backup\steamapps\old\common\Game\game.exe",
            r"C:\Games\common\Game\game.exe",
            "game.exe",
        ] {
            assert!(!is_game(Path::new(exe)), "{exe}");
        }
    }
}
