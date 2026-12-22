pub const VERSION: &str = env!("PALACLIPS_APP_VERSION");
// Empty for the official one.
pub const UPDATE_KEY: &str = env!("PALACLIPS_APP_UPDATE_KEY");

#[cfg(test)]
mod tests {
    use windows::Win32::System::LibraryLoader::{
        FindResourceW, LoadResource, LockResource, SizeofResource,
    };
    use windows::core::PCWSTR;

    use super::*;
    use crate::{autostart, shell};

    const INSTALLER: &str = include_str!("../installer/palaclips.nsi");

    // The first name in the file: Windows takes the icon of the program there.
    const ICON: u16 = 32512;
    const ICONS: u16 = 14;
    const VERSIONS: u16 = 16;
    const MANIFESTS: u16 = 24;

    // The tests are linked with the resources of the program itself.
    fn resource(name: u16, kind: u16) -> Vec<u8> {
        let id = |id: u16| PCWSTR(std::ptr::without_provenance(id.into()));
        // SAFETY: a resource of the running program stays in memory as long as it runs.
        unsafe {
            let found = FindResourceW(None, id(name), id(kind));
            assert!(!found.is_invalid(), "no resource {kind}");
            let loaded = LoadResource(None, found).expect("resource");
            let bytes = LockResource(loaded).cast::<u8>();
            std::slice::from_raw_parts(bytes, SizeofResource(None, found) as usize).to_vec()
        }
    }

    #[test]
    fn windows_reads_the_name_the_version_and_the_icon_of_the_program() {
        let words: Vec<u16> = resource(1, VERSIONS)
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let described = String::from_utf16_lossy(&words);
        for (name, value) in [
            ("ProductName", "PalaClips"),
            ("FileDescription", "PalaClips"),
            ("CompanyName", "palawi"),
            ("OriginalFilename", "palaclips.exe"),
            ("FileVersion", VERSION),
            ("ProductVersion", VERSION),
        ] {
            let after = described.split_once(name).expect(name).1;
            let read = after.trim_start_matches('\0').split('\0').next();
            assert_eq!(read, Some(value), "{name}");
        }
        assert!(!resource(ICON, ICONS).is_empty());
    }

    #[test]
    fn the_program_asks_for_no_right_and_draws_at_the_scale_of_each_screen() {
        let manifest = String::from_utf8(resource(1, MANIFESTS)).expect("manifest");
        assert!(manifest.contains(r#"level="asInvoker""#));
        assert!(manifest.contains("PerMonitorV2"));
        assert!(manifest.contains("Microsoft.Windows.Common-Controls"));
    }

    #[test]
    fn the_installer_names_the_program_like_the_program_does() {
        for (name, value) in [
            ("BUNDLEID", shell::APP_ID),
            ("MAINBINARYNAME", env!("CARGO_PKG_NAME")),
            ("AUTOSTARTARGUMENT", autostart::ARGUMENT),
        ] {
            let line = format!("!define {name} \"{value}\"\n");
            assert!(INSTALLER.contains(&line), "{name}");
        }
    }

    #[test]
    fn the_installer_carries_the_files_of_the_one_built_with_tauri() {
        let config = include_str!("../../../app/src-tauri/tauri.conf.json");
        let config: serde_json::Value = serde_json::from_str(config).expect("tauri.conf.json");
        let files = config["bundle"]["resources"].as_object().expect("files");
        assert!(!files.is_empty());
        for file in files.values() {
            let name = file.as_str().expect("name").replace('/', "\\");
            let line = format!("\" \"{name}\"\n");
            assert!(INSTALLER.contains(&line), "{name}");
        }
    }
}
